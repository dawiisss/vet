interface ThemeConfig {
  background: string;
  foreground: string;
  accent?: string;
  cursor: string;
  cursorAccent?: string;
  selection: string;
  black: string;
  red: string;
  green: string;
  yellow: string;
  blue: string;
  magenta: string;
  cyan: string;
  white: string;
  brightBlack: string;
  brightRed: string;
  brightGreen: string;
  brightYellow: string;
  brightBlue: string;
  brightMagenta: string;
  brightCyan: string;
  brightWhite: string;
}

interface Profile {
  id: string;
  name: string;
  shell: string;
  args: string[];
  cwd?: string;
  env?: Record<string, string>;
}

interface SshHost {
  id: string;
  name: string;
  host: string;
  port: number;
  username: string;
  authType: "password" | "key" | "agent";
  password?: string;
  privateKeyPath?: string;
  passphrase?: string;
}

interface Config {
  shell: string;
  fontFamily: string;
  fontSize: number;
  opacity: number;
  theme: string | ThemeConfig;
  customThemes?: Record<string, ThemeConfig>;
  cursorStyle: "block" | "underline" | "bar";
  cursorBlink: boolean;
  historyLoggingEnabled: boolean;
  historyDatabaseLimitMb: number;
  historyKeepDays: number;
  virtualScrollbackEnabled: boolean;
  virtualScrollbackBufferSize: number;
  keybindings: Record<string, string>;
  sidebarPlacement?: "left" | "right";
  sidebarOpen?: boolean;
  sidebarWidth?: number;
  disabledSidebarPanels?: string[] | undefined;
  sidebarPanelsOrder?: string[] | undefined;
  clipboardHistoryKeepDays?: number;
  tabBarPosition?: "top" | "left" | "right";
  webglEnabled?: boolean;
  maxActiveTerminals?: number;
  sshParseGlobal?: boolean;
  sshHosts?: SshHost[] | Array<{ name: string; command: string }>;
  dockerDefaultShell?: string;
  profiles?: Profile[];
  browserHomepage?: string;
  browserSearchEngine?: "duckduckgo" | "google" | "bing";
  browserAdblockEnabled?: boolean;
  showIntroOnStartup?: boolean;
  showStatusBar?: boolean | undefined;
  editorMode?: "modal" | "split" | "tab";
  allowedShells?: string[];
  vibrancy?: string;
}

interface TerminalInfo {
  title: string;
  cwd: string;
  sshHostId?: string | undefined;
  sshConnectionId?: string | undefined;
}

interface TerminalApi {
  create: (opts?: {
    cwd?: string | undefined;
    forward?: boolean | undefined;
    isRestore?: boolean | undefined;
    profileId?: string | undefined;
    sshHostId?: string | undefined;
  }) => Promise<{ id: string }>;
  enableForwarding: (id: string) => Promise<void>;
  write: (id: string, data: string) => void;
  resize: (id: string, cols: number, rows: number) => Promise<void>;
  getHistory: (id: string) => Promise<{ data: string; oldestTimestamp: number; oldestId: number }>;
  destroy: (id: string) => Promise<void>;
  detachTab: (
    tabId: string,
    terminalIds: string[],
    tab: TabTransferState,
  ) => Promise<{ success: boolean }>;
  reattachTab: (
    terminalIds: string[],
    tab: TabTransferState,
  ) => Promise<{ success: boolean }>;
  onData: (callback: (id: string, data: string) => void) => () => void;
  onExit: (callback: (id: string, exitCode: number) => void) => () => void;
  getTabTransfer: (transferId: string) => Promise<TabTransferState | null>;
  completeTabTransfer: (transferId: string) => Promise<{ success: boolean }>;
  onReattachTab: (callback: (transferId: string) => void) => () => void;
  getTerminalInfo: (
    id: string,
  ) => Promise<TerminalInfo>;
  setForeground: (ids: string[]) => Promise<void>;
  saveSession: (state: any) => Promise<void>;
  getSession: () => Promise<any>;
  saveProfile: (name: string, state: any) => Promise<void>;
  getProfiles: () => Promise<Record<string, any>>;
  deleteProfile: (name: string) => Promise<void>;
}

interface WindowApi {
  minimize: () => Promise<void>;
  maximize: () => Promise<void>;
  toggleFullscreen: () => Promise<void>;
  close: () => Promise<void>;
  quit: () => Promise<void>;
  getVersion: () => Promise<string>;
  isMaximized: () => Promise<boolean>;
  openExternal: (url: string) => Promise<void>;
  getErrorLogPath: () => Promise<string | null>;
  onMaximizeChange: (callback: (maximized: boolean) => void) => () => void;
  onWebviewKeydown: (
    callback: (data: {
      key: string;
      code: string;
      ctrlKey: boolean;
      shiftKey: boolean;
      altKey: boolean;
      metaKey: boolean;
    }) => void,
  ) => () => void;
  logToTerminal?: (msg: string) => Promise<void>;
}

interface ConfigApi {
  get: () => Promise<Config>;
  set: (partialConfig: Partial<Config>) => Promise<void>;
  openInEditor: () => Promise<void>;
  onChanged: (callback: (config: Config) => void) => () => void;
  getError: () => Promise<string | null>;
  onError: (callback: (err: string | null) => void) => () => void;
}

interface HistoryApi {
  search: (query: string) => Promise<any[]>;
  getSessions: () => Promise<any[]>;
  getSessionTranscript: (id: string) => Promise<string>;
  getScrollbackChunk: (
    id: string,
    beforeTimestamp: number,
    beforeId?: number,
  ) => Promise<{ id: number; data: string; timestamp: number }[]>;
  clear: () => Promise<void>;
  deleteSession: (id: string) => Promise<void>;
  addBrowserVisit: (url: string, title: string) => Promise<void>;
  getBrowserHistory: () => Promise<any[]>;
  searchBrowserHistory: (query: string) => Promise<any[]>;
  deleteBrowserVisit: (id: number) => Promise<void>;
  clearBrowserHistory: () => Promise<void>;
  getDbError: () => Promise<string | null>;
}

interface ClipboardApi {
  getHistory: () => Promise<{ id: string; text: string; timestamp: number }[]>;
  setHistory: (
    items: { id: string; text: string; timestamp: number }[],
  ) => Promise<void>;
}

interface WorkspaceItem {
  name: string;
  isDirectory: boolean;
  size: number;
  ext: string;
}

interface WorkspaceTask {
  name: string;
  command: string;
  source: "npm" | "make" | "cargo" | "python" | "docker" | "deno" | "task" | "custom";
  description?: string | undefined;
}

interface WorkspaceScriptsResult {
  cwd: string;
  scripts: Record<string, string>;
  tasks: WorkspaceTask[];
}

interface FileContentMatch {
  filePath: string;
  relativePath: string;
  line: number;
  column: number;
  lineContent: string;
  matchLength: number;
}

interface GitDetailedStatus {
  isGit: boolean;
  repoRoot: string;
  branch: string;
  ahead: number;
  behind: number;
  staged: Array<{ path: string; status: string }>;
  unstaged: Array<{ path: string; status: string }>;
  untracked: Array<{ path: string }>;
}

type GitDiffScope = "staged" | "unstaged";

interface EditorOpenOptions {
  diffScope?: GitDiffScope | undefined;
  line?: number | undefined;
  column?: number | undefined;
  view?: "text" | "git-diff" | undefined;
  sshConnectionId?: string | undefined;
}

type OpenWorkspaceFile = (filePath: string, sshHostId?: string | null, options?: EditorOpenOptions) => void;

interface TabTransferNode {
  terminalId?: string | undefined;
  browserId?: string | undefined;
  editorId?: string | undefined;
  filePath?: string | undefined;
  editorOptions?: EditorOpenOptions | undefined;
  sshHostId?: string | null | undefined;
  url?: string | undefined;
  direction?: "horizontal" | "vertical" | undefined;
  children?: TabTransferNode[] | undefined;
  sizes?: number[] | undefined;
}

interface WorkspaceSnapshot {
  tabs: Array<{ id: string; label: string; root: TabTransferNode; focusedPath?: number[] | undefined }>;
  activeTabId?: string | null | undefined;
}

interface TabTransferState {
  label: string;
  root: TabTransferNode;
  focusedPath: number[];
  editorDocuments: EditorDocumentSnapshot[];
}

interface EditorDocumentSnapshot {
  editorId: string;
  filePath: string;
  sshHostId?: string | null | undefined;
  content: string;
  isDirty: boolean;
  connectionId?: string | undefined;
}

interface GitCommitInfo {
  hash: string;
  author: string;
  date: string;
  message: string;
}

interface DockerContainerDetailed {
  id: string;
  name: string;
  image: string;
  state: "running" | "exited" | "paused" | "created" | "restarting" | "dead" | "unknown";
  status: string;
  ports: string;
  created: string;
}

interface DockerImageInfo {
  id: string;
  repository: string;
  tag: string;
  size: string;
  created: string;
}

interface FileContentSearchOptions {
  caseSensitive?: boolean | undefined;
  isRegex?: boolean | undefined;
  wholeWord?: boolean | undefined;
  maxResults?: number | undefined;
  filePattern?: string | undefined;
}

type WorkspaceSearchResult =
  | { status: "success"; matches: FileContentMatch[] }
  | { status: "cancelled" }
  | { status: "error"; code: "invalid-query" | "timeout" | "failed"; message: string };

interface WorkspaceApi {
  getScripts: (cwd: string) => Promise<WorkspaceScriptsResult | null>;
  listDir: (dirPath: string) => Promise<WorkspaceItem[]>;
  searchFiles: (
    dirPath: string,
    query: string,
  ) => Promise<Array<{ relativePath: string; absolutePath: string }>>;
  searchFileContents: (
    dirPath: string,
    query: string,
    options?: FileContentSearchOptions | undefined,
  ) => Promise<WorkspaceSearchResult>;
  cancelSearch: () => Promise<void>;
  revealPath: (itemPath: string) => Promise<void>;
  fileExists: (filePath: string) => Promise<boolean>;
  readFileHead: (filePath: string) => Promise<string>;
  readFile: (filePath: string) => Promise<string>;
  writeFile: (filePath: string, content: string) => Promise<void>;
  getGitStatus: (cwd: string) => Promise<Record<string, "M" | "U" | "A" | "D">>;
  getGitDetailedStatus: (cwd: string) => Promise<GitDetailedStatus>;
  gitStage: (cwd: string, files?: string[]) => Promise<{ success: boolean; error?: string }>;
  gitUnstage: (cwd: string, files?: string[]) => Promise<{ success: boolean; error?: string }>;
  gitDiscard: (cwd: string, files: string[]) => Promise<{ success: boolean; error?: string }>;
  gitCommit: (cwd: string, message: string) => Promise<{ success: boolean; output?: string; error?: string }>;
  gitPush: (cwd: string) => Promise<{ success: boolean; output?: string; error?: string }>;
  gitPull: (cwd: string) => Promise<{ success: boolean; output?: string; error?: string }>;
  getGitBranches: (cwd: string) => Promise<{ current: string; all: string[] }>;
  gitCheckout: (cwd: string, branch: string) => Promise<{ success: boolean; output?: string; error?: string }>;
  getGitLog: (cwd: string, limit?: number) => Promise<GitCommitInfo[]>;
  getGitDiff: (cwd: string, filePath: string, scope?: GitDiffScope) => Promise<string>;
}

interface RemoteEditorFile {
  content: string;
  connectionId: string;
}

interface SftpApi {
  setTempPassword: (sshHostId: string, password: string, connectionId?: string) => Promise<void>;
  listDir: (sshHostId: string, dirPath: string, connectionId?: string) => Promise<WorkspaceItem[]>;
  readFileHead: (sshHostId: string, filePath: string) => Promise<string>;
  readFile: (sshHostId: string, filePath: string, connectionId?: string) => Promise<RemoteEditorFile>;
  writeFile: (sshHostId: string, filePath: string, content: string, connectionId: string | undefined) => Promise<void>;
  fileExists: (sshHostId: string, filePath: string) => Promise<boolean>;
  getHomeDir: (sshHostId: string, connectionId?: string) => Promise<string>;
}

interface UpdateInfo {
  version: string;
  releaseDate: string;
  releaseNotes?: string;
}

interface UpdateProgress {
  percent: number;
  bytesPerSecond: number;
  transferred: number;
  total: number;
}

interface UpdaterApi {
  checkForUpdates: () => Promise<{ success: boolean; error?: string }>;
  downloadUpdate: () => Promise<{ success: boolean; error?: string }>;
  quitAndInstall: () => Promise<{ success: boolean; error?: string }>;
  simulateUpdate: () => Promise<void>;
  onStatusChange: (
    callback: (
      status:
        | "idle"
        | "checking"
        | "available"
        | "uptodate"
        | "downloading"
        | "downloaded"
        | "error",
      info?: UpdateInfo | string,
    ) => void,
  ) => () => void;
  onDownloadProgress: (
    callback: (progress: UpdateProgress) => void,
  ) => () => void;
}

interface SysinfoApi {
  start: () => Promise<void>;
  stop: () => Promise<void>;
  onUpdate: (callback: (data: any) => void) => () => void;
}

interface PortsApi {
  list: () => Promise<any[]>;
  kill: (pid: number) => Promise<void>;
}

interface ConnectionsApi {
  getSshHosts: () => Promise<any[]>;
  getDockerContainers: () => Promise<any[]>;
  getDockerDetailed: () => Promise<DockerContainerDetailed[]>;
  dockerAction: (
    target: string,
    action: "start" | "stop" | "restart" | "rm",
  ) => Promise<{ success: boolean; error?: string }>;
  dockerLogs: (target: string, tail?: number) => Promise<string>;
  getDockerImages: () => Promise<DockerImageInfo[]>;
}

interface Window {
  terminalApi: TerminalApi;
  windowApi: WindowApi;
  configApi: ConfigApi;
  historyApi: HistoryApi;
  workspaceApi: WorkspaceApi;
  sftpApi: SftpApi;
  clipboardApi: ClipboardApi;
  updaterApi: UpdaterApi;
  sysinfoApi: SysinfoApi;
  portsApi: PortsApi;
  connectionsApi: ConnectionsApi;
  serializeAddons: Map<string, any>;
  adblockerApi: {
    toggle: (enabled: boolean) => Promise<boolean>;
    getStats: (webContentsId: number) => Promise<number>;
    clearStats: (webContentsId: number) => Promise<number>;
    getHtmlReplaceRules: (
      url: string,
    ) => Promise<{
      pruneKeys: string[];
      replaceRules: Array<{
        regex: string;
        flags: string;
        replacement: string;
      }>;
    }>;
    getAppPreloadPath: () => Promise<string>;
    onBlockedEvent: (
      callback: (data: {
        webContentsId: number;
        url: string;
        count: number;
      }) => void,
    ) => () => void;
  };
}

declare module "*?asset" {
  const content: string;
  export default content;
}
