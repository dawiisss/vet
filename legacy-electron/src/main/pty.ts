import { defaultShell } from "./defaultShell";
import { spawn } from "node-pty";
import { randomUUID } from "node:crypto";
import * as fs from "fs";
import path from "path";
import { execFile } from "child_process";
import { promisify } from "util";
import { platform, homedir } from "os";
import { getConfig } from "./config";
import * as historyDb from "./historyDb";
import { createSshPty } from "./sshPty";
import { getSftpConnectionId } from "./sftp";

const execFileAsync = promisify(execFile);

interface PtyProcess {
  pty: ReturnType<typeof spawn>;
  id: string;
  flushOutput: () => void;
  initialCwd?: string | undefined;
  lastCwd?: string | undefined;
}

const terminals: Map<string, PtyProcess> = new Map();
const forwardTargets: Map<string, (event: string, ...args: unknown[]) => void> =
  new Map();
const terminalHistories: Map<string, string> = new Map();
const terminalSshHosts = new Map<string, { id: string; connectionId: string }>();
const OUTPUT_INTERVAL_MS = 10;
const HISTORY_LENGTH = 100_000;
const foregroundTerminalIds: Set<string> = new Set();
const windowForegroundTerminals: Map<number, Set<string>> = new Map();
const terminalHistoryOrder: string[] = [];
const MAX_BACKGROUND_TERMINAL_HISTORIES = 4;

const SAFE_COMMANDS = new Set([
  "bash",
  "sh",
  "zsh",
  "fish",
  "dash",
  "ksh",
  "csh",
  "tcsh",
  "ash",
  "git-bash.exe",
  "git-bash",
  "tmux",
  "screen",
  "node",
  "python",
  "python3",
  "python2",
  "ssh",
  "docker",
  "kubectl",
  "cmd.exe",
  "cmd",
  "powershell.exe",
  "powershell",
  "pwsh.exe",
  "pwsh",
  "wsl.exe",
  "wsl",
]);

export function isValidShell(shellPath: string): boolean {
  if (!shellPath) return false;
  const baseName = path.basename(shellPath).toLowerCase();
  if (SAFE_COMMANDS.has(baseName)) {
    return true;
  }
  
  // Option B: Allow user-configured shells from config
  try {
    const config = getConfig();
    if (config.allowedShells && Array.isArray(config.allowedShells)) {
      const userAllowed = config.allowedShells.map((s: string) =>
        path.basename(s).toLowerCase(),
      );
      if (userAllowed.includes(baseName)) {
        return true;
      }
    }
  } catch (e) {
    console.warn("Failed to retrieve allowed shells from config:", e);
  }
  
  return false;
}

export function setForwardTarget(
  terminalId: string,
  target: (event: string, ...args: unknown[]) => void,
): void {
  forwardTargets.set(terminalId, target);
}

export function removeForwardTarget(terminalId: string): void {
  forwardTargets.delete(terminalId);
}

export function getHistory(id: string): {
  data: string;
  oldestTimestamp: number;
  oldestId: number;
} {
  const config = getConfig();
  if (config.historyLoggingEnabled === false || !historyDb.isHistoryAvailable()) {
    return {
      data: terminalHistories.get(id)?.slice(-HISTORY_LENGTH) || "",
      oldestTimestamp: Date.now(),
      oldestId: Number.MAX_SAFE_INTEGER,
    };
  } else {
    const chunks = historyDb.getScrollbackChunk(id, Date.now() + 100000);
    if (!chunks || chunks.length === 0) {
      return { data: "", oldestTimestamp: Date.now(), oldestId: Number.MAX_SAFE_INTEGER };
    }
    return {
      data: chunks.map((c) => c.data).join(""),
      oldestTimestamp: chunks[0]!.timestamp,
      oldestId: chunks[0]!.id,
    };
  }
}

function recomputeForegroundTerminals(): void {
  const nextUnion = new Set<string>();
  for (const set of windowForegroundTerminals.values()) {
    for (const id of set) nextUnion.add(id);
  }

  for (const id of foregroundTerminalIds) {
    if (!nextUnion.has(id)) {
      const idx = terminalHistoryOrder.indexOf(id);
      if (idx !== -1) {
        terminalHistoryOrder.splice(idx, 1);
      }
      terminalHistoryOrder.unshift(id);
    }
  }

  for (const id of nextUnion) {
    const idx = terminalHistoryOrder.indexOf(id);
    if (idx !== -1) {
      terminalHistoryOrder.splice(idx, 1);
    }
  }

  while (terminalHistoryOrder.length > MAX_BACKGROUND_TERMINAL_HISTORIES) {
    const evicted = terminalHistoryOrder.pop()!;
    terminalHistories.delete(evicted);
  }

  foregroundTerminalIds.clear();
  for (const id of nextUnion) {
    foregroundTerminalIds.add(id);
  }
}

export function setForegroundTerminals(ids: string[], windowId = 0): void {
  windowForegroundTerminals.set(windowId, new Set(ids));
  recomputeForegroundTerminals();
}

export function clearForegroundTerminalsForWindow(windowId: number): void {
  if (!windowForegroundTerminals.delete(windowId)) return;
  recomputeForegroundTerminals();
}

export function createTerminal(options: {
  cwd?: string | undefined;
  profileId?: string | undefined;
  sshHostId?: string | undefined;
  cols?: number;
  rows?: number;
}): string {
  const id = randomUUID();
  const config = getConfig();

  let pty: ReturnType<typeof spawn>;
  let connectionType = "local";
  let connectionTarget = "localhost";
  let resolvedCwd = options.cwd || process.cwd();

  const cleanEnv: Record<string, string> = Object.fromEntries(
    Object.entries(process.env).filter((entry): entry is [string, string] => entry[1] !== undefined),
  );

  let sshHost: SshHost | undefined;
  if (options.sshHostId) {
    sshHost = (config.sshHosts || []).find(
      (host: SshHost) => host.id === options.sshHostId,
    );
  }

  try {
    if (sshHost) {
      const connectionId = getSftpConnectionId(sshHost.id);
      connectionType = "ssh";
      connectionTarget = `${sshHost.username}@${sshHost.host}`;
      pty = createSshPty(sshHost, cleanEnv, options.cols, options.rows);
      terminalSshHosts.set(id, { id: sshHost.id, connectionId });
    } else {
      if (options.sshHostId) throw new Error("SSH Host profile not found");
      let shell = config.shell || defaultShell();
      let args: string[] = [];
      let env = { ...process.env } as Record<string, string>;

      if (
        config.profiles &&
        Array.isArray(config.profiles) &&
        config.profiles.length > 0
      ) {
        const profile = options.profileId
          ? config.profiles.find((p: any) => p.id === options.profileId)
          : config.profiles.find((p: any) => p.id === "default") ||
            config.profiles[0];
        if (profile) {
          if (options.profileId && profile.shell) shell = profile.shell;
          if (profile.args) args = profile.args;
          if (profile.env) env = { ...env, ...profile.env };
          if (profile.cwd && !options.cwd) resolvedCwd = profile.cwd;
        }
      }

      if (!isValidShell(shell)) {
        console.warn(
          `Blocked attempt to launch invalid shell: ${shell}. Falling back to default shell.`,
        );
        const fallback = defaultShell();
        shell = isValidShell(fallback) ? fallback : process.platform === "win32" ? "cmd.exe" : "/bin/bash";
      }

      // Handle ~ in resolvedCwd manually
      if (resolvedCwd.startsWith("~") && process.env.HOME) {
        resolvedCwd = resolvedCwd.replace(/^~/, process.env.HOME);
      }

      // Validate resolvedCwd exists and is a directory
      try {
        if (fs.existsSync(resolvedCwd)) {
          const stat = fs.statSync(resolvedCwd);
          if (!stat.isDirectory()) {
            resolvedCwd = process.env.HOME || process.cwd();
          }
        } else {
          resolvedCwd = process.env.HOME || process.cwd();
        }
      } catch (err) {
        console.warn(`Failed to validate/resolve cwd '${resolvedCwd}', falling back:`, err);
        resolvedCwd = process.env.HOME || process.cwd();
      }

      const cleanEnvLocal = { ...cleanEnv };
      if (env && typeof env === "object") {
        for (const [key, value] of Object.entries(env)) {
          if (typeof key === "string" && typeof value === "string") {
            if (key.length < 256 && value.length < 8192) {
              cleanEnvLocal[key] = value;
            }
          }
        }
      }

      // Prepend ~/.config/vet/bin to PATH for local terminal commands (cross-platform safe)
      try {
        const isWin = platform() === "win32";
        const home = typeof homedir === "function" ? homedir() : (process.env.HOME || process.env.USERPROFILE || "");
        if (home) {
          const binPath = path.join(home, ".config", "vet", "bin");
          const delimiter = isWin ? ";" : ":";
          const pathKey = Object.keys(cleanEnvLocal).find(k => k.toLowerCase() === "path") || "PATH";
          const existingPath = cleanEnvLocal[pathKey] || "";
          if (existingPath) {
            cleanEnvLocal[pathKey] = `${binPath}${delimiter}${existingPath}`;
          } else {
            cleanEnvLocal[pathKey] = binPath;
          }
        }
      } catch (err) {
        console.warn("Failed to prepend ~/.config/vet/bin to PATH:", err);
      }

      pty = spawn(shell, args, {
        name: "xterm-256color",
        cols: options.cols || 80,
        rows: options.rows || 24,
        cwd: resolvedCwd,
        env: cleanEnvLocal,
      });

      if (shell.endsWith("ssh")) {
        connectionType = "ssh";
        connectionTarget = args[0] || "remote";
      } else if (shell.endsWith("docker") && args[0] === "exec") {
        connectionType = "docker";
        const itIdx = args.indexOf("-it");
        connectionTarget = itIdx >= 0 ? args[itIdx + 1] || "container" : "container";
      }
    }
  } catch (err: any) {
    console.error("Failed to spawn PTY process:", err);
    throw new Error(`Failed to spawn terminal process: ${err?.message || err}`);
  }

  try {
    historyDb.startSession(
      id,
      `${path.basename(resolvedCwd || "unknown")} : ${path.basename(pty.process || "unknown")}`,
      connectionType,
      connectionTarget,
    );
  } catch (e) {
    console.error("Failed to start database session for terminal:", e);
  }

  let pending = "";
  let timer: NodeJS.Timeout | undefined;
  let lastDelivery = -Infinity;

  function flushOutput() {
    if (timer) clearTimeout(timer);
    timer = undefined;
    if (!pending) return;

    const data = pending;
    pending = "";
    lastDelivery = performance.now();
    // Trim periodically so a single key echo doesn't copy the entire tail.
    const history = (terminalHistories.get(id) || "") + data;
    terminalHistories.set(id, history.length > HISTORY_LENGTH + 8192
      ? history.slice(-HISTORY_LENGTH)
      : history);
    forwardTargets.get(id)?.("terminal:data", { id, data });
  }

  pty.onData((data: string) => {
    // Apply the logging preference at arrival, before the UI's delivery debounce.
    try {
      historyDb.logOutput(id, data);
    } catch (e) {
      console.error("Failed to log terminal output:", e);
    }
    pending += data;
    if (timer) return;

    // Deliver the first foreground echo immediately. Keep sustained streams
    // batched, with only one pending timer per PTY.
    const delay = foregroundTerminalIds.has(id)
      ? OUTPUT_INTERVAL_MS - (performance.now() - lastDelivery)
      : OUTPUT_INTERVAL_MS;
    if (delay <= 0) flushOutput();
    else timer = setTimeout(flushOutput, Math.ceil(delay));
  });

  pty.onExit(({ exitCode }: { exitCode: number }) => {
    try {
      flushOutput();
      const target = forwardTargets.get(id);
      if (target) {
        target("terminal:exit", { id, exitCode });
      }
      try {
        historyDb.closeSession(id);
      } catch (e) {
        console.error("Failed to close database session on exit:", e);
      }
    } finally {
      terminals.delete(id);
      forwardTargets.delete(id);
      terminalHistories.delete(id);
      terminalSshHosts.delete(id);
    }
  });

  terminals.set(id, { pty, id, flushOutput, initialCwd: resolvedCwd, lastCwd: resolvedCwd });
  return id;
}

export function writeToTerminal(id: string, data: string): void {
  const terminal = terminals.get(id);
  if (terminal) {
    try {
      terminal.pty.write(data);
    } catch (e) {
      console.error(`Failed to write to terminal ${id}:`, e);
    }
  }
}

export function resizeTerminal(id: string, cols: number, rows: number): void {
  const terminal = terminals.get(id);
  if (terminal) {
    try {
      terminal.pty.resize(cols, rows);
    } catch (e) {
      console.error(`Failed to resize terminal ${id}:`, e);
    }
  }
}

export function destroyTerminal(id: string): void {
  const terminal = terminals.get(id);
  if (terminal) {
    try {
      terminal.flushOutput();

      try {
        terminal.pty.kill();
      } catch (e) {
        console.error(`Failed to kill terminal PTY process ${id}:`, e);
      }
      try {
        historyDb.closeSession(id);
      } catch (e) {
        console.error(`Failed to close database session for terminal ${id}:`, e);
      }
    } finally {
      terminals.delete(id);
      forwardTargets.delete(id);
      terminalHistories.delete(id);
      terminalSshHosts.delete(id);
      foregroundTerminalIds.delete(id);
      for (const set of windowForegroundTerminals.values()) {
        set.delete(id);
      }
      const orderIdx = terminalHistoryOrder.indexOf(id);
      if (orderIdx !== -1) {
        terminalHistoryOrder.splice(orderIdx, 1);
      }
    }
  }
}

async function foregroundGroup(pid: number): Promise<string> {
  if (platform() === "linux") {
    try {
      // Avoid spawning ps for every tab on every label poll. The command
      // (field 2) may itself contain spaces and ')' characters.
      const stat = await fs.promises.readFile(`/proc/${pid}/stat`, "utf8");
      const end = stat.lastIndexOf(")");
      if (end !== -1) {
        const group = stat.slice(end + 2).split(" ", 6)[5]; // tpgid, field 8
        if (group && /^-?\d+$/.test(group)) return group;
      }
    } catch { /* Fall back to ps if procfs is unavailable. */ }
  }
  const { stdout } = await execFileAsync("ps", ["-o", "tpgid=", "-p", String(pid)]);
  return stdout.trim();
}

export async function getTerminalInfo(
  id: string,
): Promise<TerminalInfo> {
  const terminal = terminals.get(id);
  const sshHost = terminalSshHosts.get(id);
  const sshHostId = sshHost?.id;
  if (!terminal) return { title: "Terminal", cwd: "", sshHostId };

  let cwd = terminal.lastCwd || terminal.initialCwd || "";
  let dynamicSshTarget = "";
  let finalProcName = path.basename(terminal.pty.process || "shell");

  try {
    if (platform() === "linux" || platform() === "darwin") {
      const tpgid = await foregroundGroup(terminal.pty.pid);
      if (Number(tpgid) > 0 && tpgid !== String(terminal.pty.pid)) {
        const { stdout: pgrepOut } = await execFileAsync("pgrep", [
          "-g",
          tpgid,
        ]);
        const pids = pgrepOut.trim().split("\n").filter(Boolean);
        const cleanPids = pids.filter((p) => /^\d+$/.test(p));
        if (cleanPids.length > 0) {
          const { stdout: psOut } = await execFileAsync("ps", [
            "-o",
            "comm=,args=",
            "-p",
            cleanPids.join(","),
          ]);
          const lines = psOut.trim().split("\n");
          for (const line of lines) {
            const cmd = line.trim();
            if (!cmd) continue;
            const parts = cmd.split(/\s+/);
            const comm = parts[0];
            if (comm && (comm === "ssh" || comm.endsWith("/ssh"))) {
              finalProcName = "ssh";
              const args = cmd.substring(comm.length).trim().split(/\s+/);
              for (let i = args.length - 1; i >= 0; i--) {
                const arg = args[i];
                if (arg && !arg.startsWith("-")) {
                  dynamicSshTarget = arg;
                  break;
                }
              }
            }
          }
        }
      }
    }
  } catch (err) {
    console.warn("Failed to resolve dynamic foreground process ssh target:", err);
  }

  try {
    if (platform() === "linux") {
      cwd = await fs.promises.readlink(`/proc/${terminal.pty.pid}/cwd`);
      terminal.lastCwd = cwd;
    } else if (platform() === "darwin") {
      const { stdout } = await execFileAsync("lsof", [
        "-a",
        "-d",
        "cwd",
        "-p",
        String(terminal.pty.pid),
        "-Fn",
      ]);
      const lines = stdout.split("\n");
      for (const line of lines) {
        if (line.startsWith("n")) {
          cwd = line.slice(1);
          terminal.lastCwd = cwd;
          break;
        }
      }
    }
  } catch (err: any) {
    if (err?.code !== "ENOENT") {
      console.warn("Failed to resolve terminal cwd path:", err);
    }
  }

  const resolvedCwd = cwd || process.cwd();
  const folder = resolvedCwd
    ? resolvedCwd === "/"
      ? "/"
      : path.basename(resolvedCwd)
    : "?";

  let effectiveSshHostId = sshHostId;
  if (!effectiveSshHostId && dynamicSshTarget) {
    effectiveSshHostId = `auto-${dynamicSshTarget}`;
  }

  return {
    title: `${folder} : ${finalProcName}`,
    cwd: resolvedCwd,
    sshHostId: effectiveSshHostId,
    sshConnectionId: sshHost?.connectionId ?? (effectiveSshHostId ? getSftpConnectionId(effectiveSshHostId) : undefined),
  };
}

export function getPtyPids(): number[] {
  return Array.from(terminals.values()).map((t) => t.pty.pid);
}
