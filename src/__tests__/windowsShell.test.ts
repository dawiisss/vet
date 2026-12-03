jest.mock("electron", () => ({ app: { getPath: () => "C:\\Users\\fixture" }, BrowserWindow: {} }));
jest.mock("path", () => jest.requireActual("node:path").win32);
jest.mock("os", () => ({ ...jest.requireActual("node:os"), platform: () => "win32", homedir: () => "C:\\Users\\fixture" }));
jest.mock("chokidar", () => ({}));
jest.mock("../main/historyDb", () => ({ startSession: jest.fn() }));
jest.mock("node-pty", () => ({
  spawn: jest.fn(() => ({ onData: jest.fn(), onExit: jest.fn(), process: "cmd.exe" })),
}));

test.each([undefined, "C:\\Windows\\System32\\cmd.exe"])("a fresh Windows config launches its native shell with ComSpec %s", (comSpec) => {
  const originalPlatform = Object.getOwnPropertyDescriptor(process, "platform")!;
  const originalEnv = process.env;
  try {
    process.env = { ...originalEnv };
    delete process.env.SHELL;
    if (comSpec) process.env.ComSpec = comSpec;
    else delete process.env.ComSpec;
    Object.defineProperty(process, "platform", { ...originalPlatform, value: "win32" });
    jest.isolateModules(() => {
      const { getConfig } = require("../main/config");
      const { createTerminal } = require("../main/pty");
      const expected = comSpec || "cmd.exe";
      expect(getConfig().shell).toBe(expected);
      expect(getConfig().profiles[0].shell).toBe(expected);
      createTerminal({});
      expect(require("node-pty").spawn.mock.calls[0][0]).toBe(expected);
    });
  } finally {
    Object.defineProperty(process, "platform", originalPlatform);
    process.env = originalEnv;
  }
});
