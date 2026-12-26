/**
 * @jest-environment node
 */

jest.mock("node-pty", () => ({
  spawn: jest.fn(() => ({
    write: jest.fn(),
    resize: jest.fn(),
    kill: jest.fn(),
    onData: jest.fn(),
    onExit: jest.fn(),
    pid: 12345,
    process: "/bin/bash",
  })),
}));

jest.mock("node:crypto", () => ({
  randomUUID: jest.fn(() => "mock-uuid-1234"),
}));

jest.mock("fs", () => {
  const actual = jest.requireActual("fs");
  return {
    ...actual,
    promises: {
      ...actual.promises,
      readlink: jest.fn(),
      readFile: jest.fn(),
    },
  };
});

jest.mock("child_process", () => ({
  exec: jest.fn((_cmd, cb) => {
    if (typeof cb === "function") {
      cb(null, { stdout: "", stderr: "" });
    }
  }),
  execFile: jest.fn((_file, _args, cb) => {
    if (typeof cb === "function") {
      cb(null, { stdout: "", stderr: "" });
    }
  }),
}));

jest.mock("os", () => ({
  platform: jest.fn(() => "linux"),
}));

jest.mock("../main/config", () => ({
  getConfig: jest.fn(() => ({
    shell: "/bin/bash",
    historyLoggingEnabled: false,
    profiles: [
      { id: "default", name: "Default", shell: "/bin/bash", args: [] },
      { id: "ssh-profile", name: "SSH", shell: "ssh", args: ["user@host"] },
    ],
  })),
}));

jest.mock("../main/sftp", () => ({
  getSftpConnectionId: jest.fn(() => "ssh-revision"),
}));

jest.mock("../main/historyDb", () => ({
  startSession: jest.fn(),
  closeSession: jest.fn(),
  logOutput: jest.fn(),
  isHistoryAvailable: jest.fn(() => true),
  getScrollbackChunk: jest.fn(() => []),
}));

import { spawn } from "node-pty";
import {
  createTerminal,
  writeToTerminal,
  resizeTerminal,
  destroyTerminal,
  setForwardTarget,
  setForegroundTerminals,
  removeForwardTarget,
  getHistory,
  getTerminalInfo,
} from "../main/pty";

describe("pty", () => {
  let terminalId: string;

  beforeEach(() => {
    jest.useFakeTimers();
    jest.clearAllMocks();
    const config = require("../main/config");
    config.getConfig.mockReturnValue({
      shell: "/bin/bash",
      historyLoggingEnabled: false,
      profiles: [
        { id: "default", name: "Default", shell: "/bin/bash", args: [] },
        { id: "ssh-profile", name: "SSH", shell: "ssh", args: ["user@host"] },
      ],
    });
    terminalId = createTerminal({});
  });

  afterEach(() => {
    destroyTerminal(terminalId);
    setForegroundTerminals([]);
    jest.useRealTimers();
  });

  describe("createTerminal", () => {
    it("keeps the original SSH connection identity in terminal info", async () => {
      const { getConfig } = require("../main/config");
      const { getSftpConnectionId } = require("../main/sftp");
      const config = getConfig();
      getConfig.mockReturnValue({
        ...config, sshHosts: [{ id: "remote", host: "original.example.invalid", username: "tester", authType: "agent" }],
      });
      const id = createTerminal({ sshHostId: "remote" });
      getConfig.mockReturnValue({ ...config, sshHosts: [] });
      expect(await getTerminalInfo(id)).toMatchObject({
        sshHostId: "remote", sshConnectionId: "ssh-revision",
      });
      expect(getSftpConnectionId).toHaveBeenCalledTimes(1);
      destroyTerminal(id);
    });

    it("returns a uuid", () => {
      expect(terminalId).toBe("mock-uuid-1234");
    });

    it("spawns a pty process with expected shell", () => {
      expect(spawn).toHaveBeenCalledWith(
        "/bin/bash",
        [],
        expect.objectContaining({
          name: "xterm-256color",
          cols: 80,
          rows: 24,
        }),
      );
    });

    it("calls historyDb.startSession", () => {
      const historyDb = require("../main/historyDb");
      expect(historyDb.startSession).toHaveBeenCalledWith(
        terminalId,
        expect.any(String),
        "local",
        "localhost",
      );
    });

    it("detects SSH connections by shell name", () => {
      const config = require("../main/config");
      config.getConfig.mockReturnValue({
        profiles: [
          { id: "ssh-profile", name: "SSH", shell: "ssh", args: ["user@host"] },
        ],
      });
      createTerminal({ profileId: "ssh-profile" });
      const historyDb = require("../main/historyDb");
      expect(historyDb.startSession).toHaveBeenCalledWith(
        expect.any(String),
        expect.any(String),
        "ssh",
        "user@host",
      );
    });

    it("registers onData handler that saves to history buffer", () => {
      const mockSpawn = spawn as jest.Mock;
      const mockPty = mockSpawn.mock.results[
        mockSpawn.mock.results.length - 1
      ].value;
      const onDataCallback = mockPty.onData.mock.calls[0][0];

      onDataCallback("test data");
      jest.advanceTimersByTime(15);
      expect(getHistory(terminalId).data).toContain("test data");
    });

    it("registers onData handler that calls forward target", () => {
      const forwardFn = jest.fn();
      setForwardTarget(terminalId, forwardFn);

      const mockSpawn = spawn as jest.Mock;
      const mockPty = mockSpawn.mock.results[
        mockSpawn.mock.results.length - 1
      ].value;
      const onDataCallback = mockPty.onData.mock.calls[0][0];

      onDataCallback("fwd data");
      jest.advanceTimersByTime(15);
      expect(forwardFn).toHaveBeenCalledWith(
        "terminal:data",
        expect.objectContaining({ id: terminalId, data: "fwd data" }),
      );
    });

    it("forwards foreground echoes immediately and coalesces bursts in order", () => {
      const pty = (spawn as jest.Mock).mock.results.at(-1)!.value;
      const emit = pty.onData.mock.calls[0][0];
      const forward = jest.fn();
      setForwardTarget(terminalId, forward);
      setForegroundTerminals([terminalId]);
      emit("a");
      expect(forward).toHaveBeenCalledWith("terminal:data", { id: terminalId, data: "a" });
      emit("b");
      emit("c");
      expect(forward).toHaveBeenCalledTimes(1);
      expect(require("../main/historyDb").logOutput).toHaveBeenCalledTimes(3);
      jest.advanceTimersByTime(10);
      expect(forward).toHaveBeenLastCalledWith("terminal:data", { id: terminalId, data: "bc" });
      jest.advanceTimersByTime(20);
      emit("d");
      expect(getHistory(terminalId).data).toBe("abcd");
      expect(forward).toHaveBeenCalledTimes(3);
    });

    it.each(["exit", "destroy"])("drains pending background output once on %s", (end) => {
      const pty = (spawn as jest.Mock).mock.results.at(-1)!.value;
      const forward = jest.fn();
      setForwardTarget(terminalId, forward);
      const emit = pty.onData.mock.calls[0][0];
      emit("first");
      emit("last");
      expect(forward).not.toHaveBeenCalled();
      if (end === "exit") pty.onExit.mock.calls[0][0]({ exitCode: 0 });
      else destroyTerminal(terminalId);
      jest.runOnlyPendingTimers();
      expect(forward).toHaveBeenNthCalledWith(1, "terminal:data", { id: terminalId, data: "firstlast" });
      expect(forward).toHaveBeenCalledTimes(end === "exit" ? 2 : 1);
      if (end === "exit") {
        expect(forward).toHaveBeenLastCalledWith("terminal:exit", { id: terminalId, exitCode: 0 });
      }
      expect(getHistory(terminalId).data).toBe("");
    });

    it("uses bounded scrollback when logging is enabled and the database is unavailable", () => {
      require("../main/config").getConfig.mockReturnValue({ historyLoggingEnabled: true });
      require("../main/historyDb").isHistoryAvailable.mockReturnValueOnce(false);
      const pty = (spawn as jest.Mock).mock.results.at(-1)!.value;
      pty.onData.mock.calls[0][0]("x".repeat(150000) + "last line");
      jest.advanceTimersByTime(15);
      const history = getHistory(terminalId);
      expect(history.data).toHaveLength(100000);
      expect(history.data.endsWith("last line")).toBe(true);
      expect(require("../main/historyDb").getScrollbackChunk).not.toHaveBeenCalled();
    });

    it("caps history buffer at 100KB", () => {
      const mockSpawn = spawn as jest.Mock;
      const mockPty = mockSpawn.mock.results[
        mockSpawn.mock.results.length - 1
      ].value;
      const onDataCallback = mockPty.onData.mock.calls[0][0];

      const bigData = "x".repeat(150000);
      onDataCallback(bigData);
      jest.advanceTimersByTime(15);
      const history = getHistory(terminalId);
      expect(history.data.length).toBeLessThanOrEqual(100000);
    });
  });

  describe("writeToTerminal", () => {
    it("writes data to the pty", () => {
      writeToTerminal(terminalId, "echo hello");
      const mockPty = (spawn as jest.Mock).mock.results[0].value;
      expect(mockPty.write).toHaveBeenCalledWith("echo hello");
    });

    it("does nothing for unknown terminal", () => {
      writeToTerminal("unknown-id", "data");
    });
  });

  describe("resizeTerminal", () => {
    it("resizes the pty", () => {
      resizeTerminal(terminalId, 120, 40);
      const mockPty = (spawn as jest.Mock).mock.results[0].value;
      expect(mockPty.resize).toHaveBeenCalledWith(120, 40);
    });

    it("does nothing for unknown terminal", () => {
      resizeTerminal("unknown-id", 120, 40);
    });
  });

  describe("destroyTerminal", () => {
    it("kills the pty and cleans up", () => {
      destroyTerminal(terminalId);
      const mockPty = (spawn as jest.Mock).mock.results[0].value;
      expect(mockPty.kill).toHaveBeenCalled();
    });

    it("does nothing for unknown terminal", () => {
      destroyTerminal("unknown-id");
    });
  });

  describe("setForwardTarget / removeForwardTarget", () => {
    it("sets and removes forward target", () => {
      const fn = jest.fn();
      setForwardTarget(terminalId, fn);
      expect(fn).not.toHaveBeenCalled();
      removeForwardTarget(terminalId);
    });
  });

  describe("getTerminalInfo", () => {
    it("reads the Linux foreground group without launching ps for an idle shell", async () => {
      const fs = require("fs");
      fs.promises.readFile.mockResolvedValueOnce("12345 (shell ) name) S 1 12345 12345 42 12345 0");
      fs.promises.readlink.mockResolvedValueOnce("/tmp/project");
      expect(await getTerminalInfo(terminalId)).toMatchObject({ cwd: "/tmp/project" });
      expect(fs.promises.readFile).toHaveBeenCalledWith("/proc/12345/stat", "utf8");
      expect(require("child_process").execFile).not.toHaveBeenCalled();
    });

    it("keeps SSH detection for a foreground job", async () => {
      const fs = require("fs");
      fs.promises.readFile.mockResolvedValueOnce("12345 (bash) S 1 12345 12345 42 34567 0");
      fs.promises.readlink.mockResolvedValueOnce("/tmp/project");
      const { execFile } = require("child_process");
      execFile.mockImplementationOnce((_file: string, _args: string[], done: (error: null, output: { stdout: string }) => void) =>
        done(null, { stdout: "34567" }));
      execFile.mockImplementationOnce((_file: string, _args: string[], done: (error: null, output: { stdout: string }) => void) =>
        done(null, { stdout: "ssh ssh user@remote" }));
      expect(await getTerminalInfo(terminalId)).toMatchObject({ sshHostId: "auto-user@remote" });
      expect(execFile).toHaveBeenCalledWith("pgrep", ["-g", "34567"], expect.any(Function));
    });

    it("returns terminal info on linux", async () => {
      const fs = require("fs");
      fs.promises.readFile.mockRejectedValueOnce(new Error("No procfs"));
      fs.promises.readlink.mockResolvedValue("/home/user/projects");

      const info = await getTerminalInfo(terminalId);
      expect(require("child_process").execFile).toHaveBeenCalledWith("ps", ["-o", "tpgid=", "-p", "12345"], expect.any(Function));
      expect(info.title).toContain("projects");
      expect(info.cwd).toBe("/home/user/projects");
    });

    it("returns fallback for unknown terminal", async () => {
      const info = await getTerminalInfo("unknown-id");
      expect(info.cwd).toBe("");
    });
  });
});
