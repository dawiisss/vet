export function defaultShell(): string {
  if (process.env.SHELL) return process.env.SHELL;
  return process.platform === "win32" ? process.env.ComSpec || "cmd.exe" : "/bin/bash";
}
