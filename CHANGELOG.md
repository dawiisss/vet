# Changelog

All notable changes to this project will be documented in this file.

## [Unreleased]

### Added

- **Safe `OSC 52` copy-only clipboard support**: Remote SSH sessions, `tmux`, and terminal editors can copy to the system clipboard (configurable via `osc52Copy` in Settings/`config.json5`, with clipboard reads permanently disabled).
- **`OSC 133` shell integration and background notifications**: Tracks semantic prompt/command boundaries with left-edge exit-status indicators, prompt navigation (`Ctrl+Shift+Up` / `Ctrl+Shift+Down`), one-action copy of the last command's output (`Ctrl+Shift+Y`), and alerts (`BEL`, `OSC 9`, `OSC 777`, and long-running background command completion) surfaced via tab badges, status bar notices, and desktop notifications on Linux (`terminalNotifications`).
- **Broadcast / synchronized input across split panes**: Press `Ctrl+Shift+B` (or use the status bar / context menu) to send keystrokes and pastes simultaneously to every live terminal split in the active tab, with a clear visual border and `BROADCAST ON` indicator.
- **Kitty Graphics Protocol**: Added bounded direct/chunked RGB (`f=24`), RGBA (`f=32`), and PNG (`f=100`) inline image rendering alongside Sixel, including capability queries (`a=q`), stored image placement (`a=p`), and deletion (`a=d`) while blocking untrusted file-path transmissions.
- **Editor ergonomics pack**: Added Go to Line (`Ctrl+G`, supporting `line` and `line:col`), soft word wrap (`Alt+Z` / `editorWordWrap`), matching bracket highlighting (`()`, `[]`, `{}`), and VS Code-style multi-cursor selection (`Ctrl+D` for next occurrence, atomic multi-cursor editing/undo, and `Escape` to collapse extra cursors).
- **SSH port forwarding and tunnels**: Configure local (`-L`), remote (`-R`), and dynamic SOCKS (`-D`) tunnels per saved SSH host profile, start/stop managed background `ssh -N` tunnels with strict host-key verification, and monitor or stop active tunnels from both the Connections and Listening Ports panels.
- **Git stash, branch creation/deletion, and hunk staging**: Added `+ New Branch` and branch deletion in the Branches tab, a dedicated Stashes tab (`Stash`, `Stash +Untracked`, `Pop`, `Apply`, `Drop`), and inline `Stage Hunk`, `Unstage Hunk`, and `Discard Hunk` controls on every diff hunk.

## [2.1.0] - 2026-12-27

### Added

- Press `Ctrl+Shift+O` or choose **Tabs & panes** to search the current window by tab name, tab or pane number, filename, directory or shell. The switcher lists recently used tabs first and focuses the selected split directly.
- The switcher marks unsaved editors and live terminals. On Linux it also shows searchable foreground job names when available. Generic terminal titles include the working folder to distinguish similar shells.
- Quick Open (`Ctrl+P`) now follows the focused local editor or terminal. It shows the search folder and uses the enclosing Git repository, the nearest recognized project manifest or the current folder, in that order.
- Navigate palette results with the mouse wheel, **Prev** and **Next**, `Page Up` and `Page Down`, or `Home` and `End`. Use **Clear** or `Ctrl+U` to reset the query.
- Install or update Vet on Linux with `install.sh` and on Windows with `install.ps1`. The README now covers installation, updates, configuration and keyboard shortcuts.

### Changed

- The top tab bar groups tabs when space runs out. Arrows switch groups while the active tab and new tab button stay visible.
- Quick Open shows filenames separately from their folders. The palette displays the visible range, total matches and the current Enter action. The Find bar distinguishes plain text from regular expressions and shows navigation shortcuts when space allows.
- The Workspace sidebar shows the current folder path, uses clearer labels for shell navigation, hidden files and previews, and leaves more room for the terminal in narrow windows.
- Workspace folders now navigate in sync with the active terminal tab. Changing directories or switching terminal tabs and splits updates the Workspace sidebar automatically (using `/proc` on Linux and OSC 7 / OSC 9;9), while opening a folder or clicking **Up** navigates both the sidebar (including parent folders above the starting directory) and an idle local shell.
- Increased secondary text contrast and made the Settings header, theme grid, color fields and keybindings adapt to smaller windows.

### Fixed

- Quick Open keeps recent files distinct across projects, opens each result relative to the folder it scanned and ignores late results from previous searches.
- Corrected a SHA-256 calculation error that could cause the updater to reject valid downloads. The updater and SSH client now share one implementation.
- Removed the 12-result cutoff in the command palette and Quick Open. The selection stays visible across pages, and pressing Enter with no matches keeps the search open.
- Fixed a crash when fuzzy matching Unicode characters that expand into multiple characters when lowercased.
- Added **Show more** so files and folders beyond the first 80 entries are accessible in the Workspace sidebar.
- Kept window controls, palette actions and the Settings **Reload** and **Close** buttons within reach at window sizes down to 400 × 300.
- Fixed Linux package upgrades blocked by the unowned `/usr/bin/vet` symlink left by the 1.x Electron installer.

### Maintenance

- Consolidated prompt editing and rendering, tab controls, history previews, pane menus, terminal and editor text layout, and SSH process discovery.
- Settings, sessions and collections now use the same atomic save routine. Save errors identify the affected path.
- Added regression tests for update checksums, prompt editing, history ordering, Unicode search, palette navigation, tab selection and overflow, large workspace folders, OSC 7 / OSC 9;9 directory reporting, and two-way workspace/terminal folder navigation.

## [2.0.0] - 2026-12-26

### Added

- **Native Rust rewrite promoted to primary app (`vet`)**: Replaced the Electron + React runtime at the repository root with a pure-Rust native desktop app built on Iced (`wgpu` GPU renderer with `tiny-skia` software fallback), `alacritty_terminal`, `portable-pty`, and bundled SQLite FTS5.
- **Linux and Windows 10/11 support**: Native Wayland/X11 + Unix PTY support on Linux and Win32/DX12 + ConPTY, DPAPI keyring, CIM/netstat metrics & listening ports, loopback `SSH_ASKPASS`, and `scripts/package_windows.ps1` on Windows.
- **Full workspace feature set**: Multi-window/tab/recursive split terminal (Top/Left/Right tab bars, drag-and-drop detaching, right-click context menus, terminal hibernation, Sixel, `Ctrl+Click` links), 52-language native code editor with inline Tab completion and native diff viewer, 20 color themes + JSON5 hot-reloading settings, unified Command Palette and Quick Open, and all 12 sidebar panels (Workspace, Search, Git, Profiles, Scripts, Docker, Listening Ports, System Monitor, Snippets, Clipboard, SSH/SFTP, and History).
- **CI and Release automation**: Added Linux + Windows GitHub Actions build, test, and packaging workflows (`.github/workflows/ci.yml`, `.github/workflows/release.yml`).
- Added Linux packaging support for Arch Linux pacman packages (`.pkg.tar.zst`) and AppImage.

### Changed

- Moved the previous Electron implementation into `legacy-electron/`, retained its dedicated CI workflow (`electron-ci.yml`) and removed its release workflow.
- Quick Open and workspace views use forward slashes for relative paths on Windows. Home directory expansion uses native path separators.
- Retired the embedded browser in the native Rust build; external links open in the system browser.

### Legacy Electron Notes (moved to `legacy-electron/`)

- Foreground terminals forward the first echo immediately and batch rapid output. Each pane receives only its own output and exit events.
- History now uses indexed scrollback, transcript and recent visit queries. Bursts of terminal output are written in batches.
- Vet loads CodeMirror when an editor opens. On Linux, idle terminal title updates read procfs directly to avoid spawning `ps` for each tab.

## [1.5.5] - 2026-12-03

### Security

- SFTP now fails closed if its known-hosts file cannot be read or a new host key cannot be saved. Temporary passwords are tied to the connection revision and cleared after use or expiry.

### Fixed

- Failed editor reads no longer leave a writable empty buffer. Floating-editor saves are serialized, and local and SFTP writes share the same UTF-8 byte limit as reads.
- A failed workspace restore pauses autosave until recovery or an explicit reset. An intentionally empty layout stays empty, and unreadable profile files are no longer treated as empty.
- Tab creation, selection, closing, and transfer now share the same foreground and hibernation logic, including in detached windows.
- Source Control shows staged and unstaged diffs separately and opens untracked files as text. Find in Files resolves the terminal’s current directory for each search.
- Restored the embedded browser’s bundled preload and corrected the default terminal shell on Windows.
- Terminal history now handles logging changes and unavailable SQLite storage more reliably. System Monitor reports Electron memory in the correct units.

## [1.5.4] - 2026-11-25

### Security

- **Webview Attachment Isolation (`will-attach-webview`)**: Added a `will-attach-webview` handler in `src/main/index.ts` to strictly pin guest preloads to `preload/browser.js`, enforce `nodeIntegration: false`, `contextIsolation: true`, `sandbox: true`, and `webSecurity: true`, and block non-allowlisted attachment URLs.
- **Preload Event Boundary Hardening**: Wrapped `adblockerApi.onBlockedEvent` in `src/preload/index.ts` so Electron's raw `IpcRendererEvent` object is never exposed across `contextBridge`.
- **Browser Preload and Adblocker IPC Hardening**: Validated `url` protocol and length in `adblocker:get-html-replace-rules`, removed the legacy unguarded `window.addEventListener("message")` bridge in `src/preload/browser.ts`, added cycle protection (`WeakSet`) to `pruneKeysDeep`, and cleared cached XHR response modifications on `XMLHttpRequest.prototype.open`.
- **Shell Argument Quoting for SSH and Docker Commands**: Added shared `quotePosixArg` escaping for SSH aliases, app SSH profiles, and Docker container exec commands across `src/main/connections.ts` and `DockerPanel.tsx` to prevent shell metacharacter injection.
- **Config, Session Profile, and Known-Hosts Hardening**: Switched `config:open-in-editor` to `shell.openPath`, rejected prototype-polluting keys (`__proto__`, `constructor`, `prototype`) in config maps and workspace profiles, wrote `profiles.json` atomically with `0o600` permissions via a serialized write queue, and restricted `sftp_known_hosts.json` writes to `0o600`.
- **Dependency Vulnerability Remediation**: Upgraded `electron` to `^43.8.13` (and aligned `allowScripts`), `electron-builder` to `^26.18.1`, and `typescript-eslint` to `^8.74.0`, and pinned patched transitive overrides for `undici` (`^7.30.2`), `fast-uri` (`^3.1.9`), `vite` (`^7.3.8`), `minimatch` (`^11.0.9` for `>=7.0.0 <11.0.1`), and `glob` (`^14.0.6` for `>=9.0.0 <=14.0.1`), bringing `npm audit` from 25 advisories (3 high, 22 moderate) to 0 vulnerabilities.

### Fixed

- **SFTP IPC Error Handling and Validation**: Awaited inner promises in `sftp:list-dir`, `sftp:read-file-head`, `sftp:read-file`, and `sftp:write-file` so SFTP rejections are consistently caught and returned as structured `__ipcError` payloads, added a 10 MB write size limit on `sftp:write-file`, and expanded `~` private key paths using `os.homedir()` for Windows compatibility.
- **Empty File Saves in Floating Editor**: Fixed `EditorModal` `Ctrl+S` / `Cmd+S` to use nullish coalescing (`??`) instead of `||` so clearing a file to an empty string saves properly instead of reverting to the prior buffer.
- **System Monitor Broadcasting and Linux Disk Filtering**: Broadcasted `sysinfo:update` across all active `BrowserWindow` instances (fixing stopped telemetry after macOS window reactivation and in detached windows), filtered `/dev/loop*`, `/dev/fuse`, `/dev/ram*`, and `/dev/zram*` mounts on Linux, and unescaped `\040` spaces in `/proc/mounts` paths.
- **Multi-Window Foreground Terminals and Detached Window Styling**: Scoped foreground terminal tracking per `BrowserWindow` in `src/main/pty.ts` (cleaning up on window close) so detached windows no longer throttle active terminals in the main window, and applied configured opacity/vibrancy to detached windows.
- **Cross-Platform Workspace and Git Handling**: Fixed `expandHome` so relative filenames starting with `~` are not redirected to the home directory, supported Windows path separators when highlighting parent folders in `getGitStatus`, and switched `getGitBranches` to `--format=%(HEAD)%00%(refname:short)` for git worktree compatibility.
- **UI Scrollbars and Sidebar Hook Stability**: Added `.app-scrollbar` to `UpdateModal` release notes, memoized `Sidebar` panel ordering/filtering to resolve `react-hooks/exhaustive-deps`, and removed an unused import in `GitPanel.test.tsx`.

### Changed

- **TypeScript Strictness Cleanup**: Eliminated ~150 `@typescript-eslint/no-explicit-any` warnings by typing Zustand store actions (`splitActions.ts`, `tabActions.ts`, `windowActions.ts`), `ThemeProvider.tsx`, `sftp.ts`, `session.ts`, and `ipcUtils.ts`.
- **Single Source of Truth for Config Path and Production Logging**: Reused `CONFIG_FILE` from `config.ts` during startup and restricted verbose renderer `console-message` forwarding in production to warnings and errors.

## [1.5.3] - 2026-10-17

### Fixed

- **Floating Editor Unsaved Changes**: Included floating editor modals in the application window-close guard, with one confirmation for dirty modal and tab editors. Completing an earlier modal save now preserves the dirty state of newer edits.
- **Blank Tab After Close**: Closing an active tab now wakes the next tab when it was hibernated, preserving its existing shell and restoring terminal input and output. The same wake-up applies when closing a tab's final pane or moving its tab to another window.
- **Git Status and File Operations**: Resolved Git paths from the repository root for stage, unstage, and discard operations, and switched status parsing to NUL-delimited porcelain records so filenames with whitespace, Unicode, and renames remain valid. Unstaging a rename now restores both index paths without leaving its source staged for deletion. Source Control now refreshes the active terminal's current directory while it is open.
- **Editor and Detached Tab State**: Kept unsaved editor content, dirty state, pending saves, and language support across layout remounts. Completing a save preserves any newer edits. Detaching and reattaching now transfers the complete pane tree and editor buffers through IPC, including browser URLs and remote editor metadata, validates PTY ownership separately, and keeps the source until the destination acknowledges receipt. Editors remain read-only and pane layout changes are blocked during transfer; failed transfers restore editing without removing the source tab. Reattachment preserves any other tabs in the source window. Pane close, tab close, profile replacement, and window shutdown now check for unsaved editor changes before discarding them.
- **Browser Request Handling**: Removed the retry of failed fetch requests from the adblock response filter and read response bodies from a clone, preventing duplicate side effects and preserving the original response.
- **SFTP Host Verification**: Updated SSH host-key verification to use the `Buffer` supplied by `ssh2`, restoring host pinning for real SFTP connections.
- **Workspace Search**: Made the command palette search the active terminal's current workspace as the query changes, preserving `filename:line` navigation by excluding the line suffix from file matching. Regular-expression content searches now run in a worker that can be stopped when it exceeds its time limit.
- **History Reliability**: Clearing history now preserves active terminal session records, and pruning skips active sessions. Scrollback pagination now uses the timestamp and chunk ID together so equal-timestamp chunks are not skipped.
- **Keyboard and SSH Profile Forms**: Forwarded webview shortcuts through a single bubbling event, and kept the new SSH host form selected while existing hosts are present.
- **Terminal Settings**: Preserved `0` for the unlimited active-terminal setting and applied the configured global shell to new default terminals while retaining explicit profile shell selection.

## [1.5.2] - 2026-10-15

### Security

- **IPC Sender Verification Hardening**:
  - Enforced `isTrustedSender(event)` across all registered IPC channels (`window`, `history`, `updater`, `config`, `session`, `clipboard`, `sysinfo`, and `adblocker`), preventing unauthorized invocation from webview guest contexts.
- **Sensitive Path and Symlink Protection**:
  - Added user startup scripts (`.bashrc`, `.zshrc`, `.profile`, `.bash_profile`) to restricted paths in `workspace:write-file`.
  - Added realpath resolution to prevent symlink traversal write attacks into sensitive directories.
- **Command and Flag Injection Prevention**:
  - Added `--` end-of-options delimiters and flag validation to `gitCheckout`, SSH connections (`sshPty`), and directory navigation commands (`cd -- '...'`).
  - Filtered wildcards and flag-like names from SSH host profiles.
  - Replaced shell execution `client.exec("pwd")` in SFTP with native `sftp.realpath` directory resolution.

### Added

- **Full-File Reading for Built-in Editor**:
  - Added `workspace:read-file` and `sftp:read-file` IPC APIs with 10 MB limits and path hash stripping, eliminating the 50 KB truncation limitation when editing large local or remote files.
- **Theme Editor Accent Color Support**:
  - Added `accent` to editable Core Colors, hex color validation for native color picker inputs, and full hyphen replacement in theme labels.
- **Docker Shell Configuration**:
  - Supported configuring the default shell for interactive container sessions via `config.dockerDefaultShell`.

### Fixed

- **Tab Drag State and Split Context Menu**:
  - Fixed stuck `dragState` during tab reordering and eliminated duplicate reorder event processing.
  - Forwarded context menu actions in split containers so right-click actions work consistently across nested splits.
- **Split and Session State Preservation**:
  - Preserved active URLs when unsplitting browser tabs or merging tabs as splits.
  - Preserved editor file paths and remote SSH host IDs when merging editor tabs into split layouts.
  - Ensured resilient fallback and prevented orphan terminal references when restoring sessions or layout profiles.
- **Script Runner Active Directory Tracking**:
  - Resolved the active terminal's current working directory dynamically so runnable scripts are detected for the active pane rather than only the workspace root.
- **SSH Credential Masking and Preservation**:
  - Masked saved SSH passwords and passphrases with placeholder text and prevented accidental overwrite or corruption of redacted credentials upon saving.
- **Browser Adblock Sync and Window Broadcasting**:
  - Synced browser view adblocker toggle actions with `config.browserAdblockEnabled` and broadcasted configuration updates to all open windows.
- **Installer Debian Fallback**:
  - Handled Debian package installation failures gracefully under `set -e` in `install.sh` by falling back to the AppImage.

### Changed

- **Dependency Alignment**:
  - Aligned `node-pty` to `^1.1.0` in `package.json` to match package lock and allowScripts definitions.

## [1.5.1] - 2026-10-13

### Security

- **ReDoS Vulnerability in Browser Omnibox URL Resolution**:
  - Replaced the nested-quantifier regular expression in `resolveUrl` (`BrowserView.tsx`) with a linear, non-backtracking domain pattern, preventing renderer process denial of service and freeze on spaced or malformed inputs.
- **Docker CLI Flag Injection Hardened**:
  - Added leading hyphen rejection and passed `--` end-of-options delimiters in `connections:docker-action` and `connections:docker-logs` to protect Docker CLI commands from flag injection attacks.
- **SFTP Hash Fragment Sanitization**:
  - Sanitized file paths in `sftp:read-file-head` and `sftp:write-file` by stripping `#` hash fragments (`#git-diff`, `#L<line>`), preventing remote `ENOENT` / `No such file` errors when virtual sub-views or editor tabs interact with remote files.
- **Dependency Vulnerability Remediation**:
  - Upgraded direct dependencies `dompurify` to `^3.4.17` and `electron` to `^43.7.10` to resolve DOM XSS and sandbox restriction bypass advisories.
  - Pinned secure transitive dependency versions in package overrides for `brace-expansion` (`^5.0.12` and `^1.1.21`), `fast-uri` (`^3.1.8`), `undici` (`^7.30.0`), `nanoid` (`^3.3.20`), `source-map-js` (`^1.2.2`), `@xmldom/xmldom` (`^0.9.12`), `handlebars` (`^4.7.10`), `http-cache-semantics` (`^4.3.0`), `js-yaml` (`^4.3.2`), and `global-agent` (`^4.1.3`), bringing `npm audit` to 0 vulnerabilities.

### Changed

- **Package Management Cleanup**:
  - Removed obsolete orphaned `pnpm-workspace.yaml` from workspace root in strict compliance with the workspace `npm` invariant.
  - Added `electron@43.7.10` to `allowScripts` in `package.json` to ensure automated binary download and lifecycle script execution during clean installs.
- **Type Safety and Preload API**:
  - Replaced loose `options?: any` in `workspaceApi.searchFileContents` with an explicit `FileContentSearchOptions` interface in `types.d.ts` and `preload/index.ts`.
- **Preload Script Formatting**:
  - Standardized empty catch blocks in `preload/browser.ts` to follow workspace catch formatting conventions.

## [1.5.0] - 2026-08-15

### Added

- **Workspace-Wide "Find in Files" (Global Text Search Panel)**:
  - Added global text search panel with Case Sensitive (`Aa`), Whole Word (`\b`), and Regular Expression (`.*`) options.
  - Interactive line match previews grouped by file with expandable/collapsible file groups and match counters.
  - Direct line and column navigation into the built-in editor (`#L<line>:<col>`).
  - Added global "Expand All" and "Collapse All" toggle controls.
- **Visual Source Control and Git Management Panel**:
  - Added dedicated Source Control sidebar panel for branch switching and checkout, ahead/behind commit tracking, and remote pull/push sync.
  - Staged changes, unstaged changes, and untracked file management with individual stage, unstage, discard, and diff inspection.
  - Commit message composer with `Ctrl+Enter` shortcut.
  - Recent commit history graph log viewer.
- **Docker Container and Image Monitor Panel**:
  - Added interactive Docker management panel with live container state tracking (running, stopped, paused, restarting).
  - Container lifecycle management with one-click start, stop, restart, and remove actions.
  - Live container log viewer modal with configurable line tailing.
  - One-click interactive container shell execution directly into the active terminal split.
  - Clickable exposed port links to immediately open web services in the built-in browser.
  - Docker image inventory viewer displaying image repository, tag, size, and creation timestamp.
- **Multi-Ecosystem Automatic Task and Script Discovery**:
  - Expanded project task detection to automatically parse and index runnable tasks across NPM (`package.json`), GNU Make (`Makefile`), Rust Cargo (`Cargo.toml`), Python (`pyproject.toml` / `requirements.txt`), Docker Compose (`compose.yml` / `docker-compose.yml`), Deno (`deno.json` / `deno.jsonc`), and Taskfile (`Taskfile.yml` / `Taskfile.yaml`).
  - Added ecosystem filter chips, instant task search, color-coded source tags, and one-click execution or keyboard navigation.
- **Customizable Sidebar Panels (Show, Hide, and Reorder)**:
  - Added the ability to hide, show, and reorder any of the 12 sidebar panels (Workspace, Search, Source Control, Profiles, Scripts, Docker, Ports, System, Snippets, Clipboard, Connections, History).
  - Added drag-and-drop reordering directly on the sidebar tab strip with instant preview and position swapping.
  - Added right-click context menu options to move panels up, down, to top, or to bottom, alongside direct checkmark toggles and quick "Show All Panels" / "Reset Default Order" actions.
  - Added panel reordering controls (Move Up / Move Down) and visibility checkboxes under **Settings -> Sidebar**.
  - Persists custom panel sequence and visibility preferences across application relaunches via `sidebarPanelsOrder` and `disabledSidebarPanels` in `config.json5`.
  - Automatically preserves active tab state by switching to the next available visible panel when an active panel is hidden, with built-in protection to ensure at least one panel remains visible.

### Fixed

- **Layout-Aware File and Diff Opening**:
  - Updated file opening in Workspace Explorer, Find in Files, and Source Control to strictly respect `config.editorMode` (Split Pane Tiling, New Tab, or Floating Modal) rather than unconditionally forcing open the read-only preview modal.
- **Flexbox Panel Layout Scrolling**:
  - Fixed an issue where search results and large lists in sidebar panels could be compressed into thin horizontal lines by adding `flex-shrink: 0` on list cards and `min-height: 0` on panel scroll containers.
- **Docker Image IPC Channel Alignment**:
  - Resolved a runtime handler mismatch error by aligning the IPC channel name to `connections:get-docker-images` across the main process handler, preload bridge, and unit test mocks.
- **Context Menu Viewport Boundary Clamping and Single-Active Mutual Exclusion**:
  - Added smart viewport edge detection and auto-flipping to context menus so right-clicking near bottom or right window edges keeps the entire menu within the application window view.
  - Enforced single active context menu behavior across the entire application with global mutual exclusion event broadcasting and capture listeners, ensuring right-clicking a new area instantly dismisses any existing context menu.

## [1.4.1] - 2026-08-12

### Fixed

- Disabled RPM build-id links to prevent file conflicts with dzlinux on Fedora and other RPM-based systems.
- Made RPM installation failures fall back to the AppImage for fresh installations while preserving existing Vet installations during failed updates.

## [1.4.0] - 2026-08-12

### Added

- **Session Manager**: Added the ability to save and load named workspace profiles. Includes a new Sidebar panel and interactive Command Palette integration for quickly switching between saved layouts.
- Added Arch Linux pacman packaging and AUR binary packaging support.
- Added package-aware installer updates for AUR, pacman, Debian, and RPM installations.
- Improved Linux desktop-entry metadata for application menu integration.

### Security

- **Navigation Guard Hardened**: Removed insecure `.endsWith("index.html")` fallback in `will-navigate` to only allow strict equality against the app's renderer HTML.
- **SFTP IPC Sender Verification**: Added `isTrustedSender(event)` checks to all SFTP handlers to reject untrusted webview guests.
- **Ports & Connections IPC Sender Verification**: Added `isTrustedSender(event)` to port and connection handlers to prevent untrusted webviews from enumerating or killing processes.

### Fixed

- **SQLite Pruning Crash Fix**: Replaced dynamic `IN (?, ?, ...)` clause with a SQL subquery in `historyDb.ts` for pruning history.
- **Atomic Database Operations**: Wrapped `deleteSession` and `clearHistory` in `db.transaction()` to prevent orphaned FTS records on crash.
- **PTY Cleanup Fix**: Wrapped `destroyTerminal` map cleanup in a `try/finally` block to ensure it always runs.
- **Zustand Selectors Optimization**: Refactored `ClipboardHistoryPanel` and `TitleBar` to use granular Zustand selectors, preventing unnecessary re-renders.
- **Hash Fragment Sanitization**: Improved file path sanitization by replacing `split('#')[0]` with `indexOf('#')` in `workspace.ts` and added hash stripping to the `get-git-diff` handler.

### Changed

- Updated the application version to `1.4.0`.
- **TypeScript Config Hardening**: Enabled `strict: true` mode in `tsconfig.test.json` and added it to references in `tsconfig.json`.
- **Test Mock Updates**: Updated test mocks to support `isTrustedSender` checks (added `BrowserWindow` mock) and Zustand selector functions.
- **Catch Block Cleanup**: Removed unused `err` parameters in `sftp.ts` and `WorkspacePanel.tsx` catch blocks.

## [1.3.0] - 2026-08-06

### Added

- **Command Palette Right Arrow Autocomplete**: Pressing the Right Arrow key in the Command Palette prefills the highlighted file path or command into the search query, allowing quick path editing and line-number appending.

### Security

- **Browser Webview Preload Isolation**: Guest browser tabs now load a dedicated minimal preload shim (`preload/browser.js`) exposing only the adblocker rule API, instead of the full application preload. Arbitrary websites can no longer reach `terminal`, `workspace`, `config`, `sftp`, `history`, `clipboard`, or `updater` IPC channels from inside the built-in browser.
- **Workspace IPC Sender Validation**: All `workspace:*` handlers now reject requests from untrusted senders (webview guests) and validate path/query input types and lengths before any filesystem access.
- **Sensitive Path Write Protection**: `workspace:write-file` now blocks writes to sensitive directories (`~/.ssh`, `~/.gnupg`, `~/.aws`, `~/.config/vet`) instead of only logging them, and caps content size at 10 MB.
- **Navigation Hardening**: `will-navigate` now permits `file:` navigation only to the app's own built `renderer/index.html`, preventing attacker-planted local HTML pages from inheriting the full preload API surface.
- **Webview Popup Governance**: Guest webviews now deny popup window creation and route `http`/`https`/`mailto` links through the OS browser, matching the main window's protocol allowlist.
- **Terminal Create Authorization**: `terminal:create` rejects non-window senders and validates `cwd`/`profileId`/`sshHostId` input bounds, closing the renderer-driven shell spawn chain.
- **Config Set Validation**: `config:set` now rejects non-object payloads and caps `profiles`, `sshHosts`, `allowedShells`, `keybindings`, and `customThemes` sizes before persisting.
- **SFTP Host-Key Verification**: SFTP connections now use Trust-On-First-Use host-key pinning persisted in the application data directory, rejecting connections whose host key changes (MITM protection).

### Fixed

- **Command Palette Line Number Jump**: Fixed line number target parsing (`filename:line`) and viewport scrolling across Split Tab, New Tab, and Floating Modal editor modes so opening files jumps and centers directly on specified line numbers.
- **Command Palette File Search**: Fixed `workspace:search-files` IPC path validation so requesting empty directory paths searches the active workspace root directory instead of returning empty results.
- **Tab Hibernation Data Loss**: Terminal-count-based hibernation no longer evicts browser and editor tabs (which contain no PTYs), preventing webview state loss (page scroll, forms) when `maxActiveTerminals` is exceeded.
- **Shortcut Recording Key Hijack**: The keybinding recorder now requires a modifier (or function key) before committing a binding, so bare keys like `a` can no longer be saved and globally intercept typing.
- **History FTS Index Growth**: Day-based history pruning now deletes the corresponding `session_search` rows in the same transaction as `sessions`, preventing unbounded full-text search index growth.
- **Terminal Output Loss on Close**: `destroyTerminal` now flushes buffered output (up to 10 ms) to the live view and history database before killing the PTY process, mirroring the `onExit` flush instead of silently dropping it.
- **First Session History Loss**: The history database now initializes before the window loads rather than after a 100 ms delay, so the first terminal session's start and output are no longer silently dropped.
- **History Viewer Write-after-Dispose**: Session transcript loading is now guarded by a disposed flag, preventing `term.write`/`fit` calls on a disposed xterm when the modal closes before the fetch resolves.
- **History Panel Query Race**: History loading now uses a single debounced loader with a request-sequence guard, eliminating the duplicate initial fetch and stale responses overwriting newer results.
- **Hibernation Accounting after Unsplit/Close**: Extracted tabs from unsplit and closed splits are now correctly registered in (or removed from) the tab activation order, keeping `maxActiveTerminals` hibernation math accurate.
- **Snippet Library Corrupt Storage**: `vet:snippets` localStorage data is now shape-validated before use; malformed payloads are discarded instead of crashing the panel.
- **Update Size Display**: `formatBytes` now handles sizes ≥ 1 TB instead of rendering `undefined`.
- **Editor Fragment Paths**: Editor file paths are now cleaned with `split("#")[0]` consistently with the main process, so non-`#git-diff` fragments no longer cause read failures.

### Changed

- **Lint Scope**: `eslint.config.mjs` now ignores the renderer build output (`src/renderer/dist/`), so `npm run lint` reports source issues instead of thousands of errors from compiled bundles.
- **Scrollbar Consistency**: Applied the `.app-scrollbar` CSS class to the vertical tab bar list, the Command Palette results list, and the clipboard preview code view, aligning with the UI scrollbar guideline.

## [1.2.2] - 2026-07-25

### Added

- **Context-Aware Status Bar**: Added a persistent, theme-aligned Status Bar component (`StatusBar.tsx`) positioned at the bottom of the workspace shell in standard and detached layouts.
- **Dynamic Status Bar State Store**: Created `useStatusBarStore.ts` to manage active pane metadata across terminal, browser, and code editor splits.
- **Code Editor Caret and Selection Tracking**: Integrated CodeMirror 6 update listeners to display real-time line and column coordinates, syntax language names, and modified save state indicators.
- **Browser Address Bar Auto-Selection**: Address bar input now automatically selects the full URL string when clicked/focused.
- **Status Bar Toggle Setting**: Added a **Status Bar Visibility** (`showStatusBar`) toggle control under **Settings -> General** and `config.json5` to hide or show the workspace status bar.
- **Fuzzy File Search and Command Palette Enhancements (`Ctrl+P`)**: Added workspace-wide fuzzy file searching, line number navigation (`:42`), mode switching (`📄 Files` vs `⚡ Commands`), recent items history, and global `Ctrl+P` hotkey support.
- **Tab Drag-and-Drop Reordering**: Added drag-and-drop tab reordering within the TabBar layout across top, left, and right tab bar placements with live drop target indicators.

### Fixed

- **Browser Security Indicator Persistence**: Security status (`🔒 Secure` vs `⚠️ Insecure`) and status bar URL tracking are now bound to the active loaded page (`loadedUrl`) rather than transient text in the address bar input.
- **Terminal CWD Readlink Fallback**: Fixed `/proc/PID/cwd` `readlink` `ENOENT` errors on process termination by caching initial/last-known working directories and ignoring expected process exit race conditions while preserving `console.warn` for genuine system errors.
- **Dependency Vulnerability Overrides**: Added a nested dependency override for `brace-expansion` (`^5.0.7`) in `package.json` to resolve legacy 1.x/2.x ReDoS vulnerabilities across build, test, and lint dependencies.
- **Editor Split Fallback**: Updated `openEditorInSplitAction` so that attempting to open a file in split mode when all workspace tabs are closed automatically falls back to creating a new editor tab.
- **SplitContainer Detach Guard**: Added nullish guards and `childrenNodes` array checking in `SplitPane.tsx` to prevent `TypeError: Cannot read properties of undefined (reading 'map')` when detaching split tabs.

## [1.2.1] - 2026-07-19

### Added

- **Git Status Indicators in Workspace**: File and directory items in the Workspace explorer now display color-coded status badges (`M` Modified, `U` Untracked, `A` Added, `D` Deleted) aligned to the right edge with friendly hover tooltips.
- **Line-Numbered Git Diff Viewer**: Added an **"Edit / Diff"** toggle in CodeMirror editor tabs and modals to view line-numbered Git diffs with syntax-highlighted additions and deletions.
- **Interactive Split Resizing Handles**: Dragging split pane handles now displays glowing visual feedback and a live percentage ratio overlay (`40% / 60%`), with double-click handle equalization.

### Fixed

- **Application Window Re-Activation**: Fixed an issue where re-opening the application window when all windows were closed displayed a blank window.
- **SFTP Stability & Connection Pooling**: Resolved connection race conditions and fixed stale session caching when navigating remote files over SFTP.
- **IPC & Config Security**: Improved safe credential fallback defaults when encryption is unavailable and standardized error payload formats across IPC bridges.
- **Type Safety & Build Infrastructure**: Restored strict type-checking in CI and fixed optional property handling across modal and editor components.

## [1.2.0] - 2026-07-10

### Added

- **Custom Error Logging**: Added a new background error logger utility (`logger.ts`) that safely catches and writes unhandled main process exceptions and rejections to `vet-error.log` in the application data directory. The logger automatically rotates out logs older than 7 days to prevent unbounded file growth.
- **Error Log UI Integration**: Added a new "Open Error Log" button within the About Modal that seamlessly opens the log file inside a new built-in Editor Tab rather than an external application.

### Fixed

- **Scrollbar Consistency**: Applied the custom `.app-scrollbar` CSS class to multiple scrollable panels (Workspace, Theme Editor, Keybindings, Profile Tabs, Clipboard History, Connections, and SSH Profiles) to fix styling inconsistencies and align with UI guidelines.
- **Markdown Headers**: Renamed the `Contributing & Community` section in `README.md` to use TOC-safe header characters.
- **Empty Catch Blocks**: Enforced error-handling linting invariants by explicitly tagging over 15 empty catch blocks across the codebase with `/* intentional ignore */` to satisfy ESLint's `no-empty` rule.
- **React Hook Dependencies (`exhaustive-deps`)**: Added missing dependencies and memoized helper functions using `useCallback` and `useMemo` in `HistoryPanel`, `KeybindingsManager`, `ModalManager`, `ClipboardHistoryPanel`, and `SshProfilesManager` to prevent stale state closures.
- **Unused Variables (`no-unused-vars`)**: Cleaned up unused error variables and definitions across backend managers (`workspace.ts`, `connections.ts`, `historyDb.ts`, `windowHandlers.ts`) and test suites.

## [1.1.0] - 2026-07-05

### Added

- **Tiling Code Editor (CodeMirror 6)**: Integrated the CodeMirror 6 code editor directly into the split-pane layout manager. It features double-click file triggers in the workspace explorer (along with terminal command shortcuts like `e filename`), dynamic syntax highlighting supporting 50+ languages, auto-indentation, autocomplete, local filesystem reads/writes, and remote SSH/SFTP connection integrations.
- **Editor Modes settings**: Added a configurable user setting in the settings panel ("Default Editor Layout") to let users choose how files are opened: "Split Pane (Tiling)" (default), "New Tab" (opens in a standalone tab), or "Floating Modal" (opens in the original modal popup).
- **Tab split extraction and Unsplit integration**: Wired the editor node to the layout extraction actions (`extractToTab`) and unsplit actions (`unsplitTab`). Editor split panes can be extracted into their own standalone workspace tabs or preserved in the active tab root when unsplit is triggered, rather than being lost.
- **Dedicated Editor View Component**: Created `EditorView.tsx` with a monospace header, save/unsaved change indicators, clean file naming, remote environment flags, context menu mappings (Horizontal/Vertical splitting, closing), and unsaved changes warnings.
- **"Preview File" workspace sidebar context option**: Replaced direct single-click previews on files with an explicit "Preview File" action in the sidebar right-click context menu, preventing accidental preview panels from opening while navigating the file tree.
- **Built-in Application Themes**: Added thirteen premium new themes to the application's built-in theme choices: Gruvbox Dark, Rose Pine, Github Dark, Catppuccin Latte, Catppuccin Macchiato, Catppuccin Frappe, Rose Pine Moon, Rose Pine Dawn, Everforest Dark, Synthwave '84, Monokai Pro, Night Owl, and Github Light.

### Fixed

- **Layout Tree Traversals (`editorId` support)**: Updated core split tree helpers (`leafPaths`, `leafCount`, `firstLeafId`, `collectLeafIds`) inside `splitTree.ts` to recognize `editorId` leaf nodes, resolving asynchronous state syncing bugs where splits rendered empty or "Untitled".
- **Defensive File Path Safeguards**: Implemented defensive defaults and checks for `filePath` prop within `EditorView.tsx` to handle asynchronous state updates or layout persistence without throwing `TypeError: Cannot read properties of undefined (reading 'split')`.
- **Close Actions Pipeline**: Resolved routing bugs in `closeSplitAction` and `handleContextMenuAction` to support editor pane termination via the close `x` button and pane-close menus.
- **TS compiler warnings**: Cleared out warnings regarding `disabled` properties inside `ContextMenuAction` by conditionally loading options.
- **Sidebar context menu clipping (`createPortal`)**: Wrapped the workspace explorer's context menu in a React portal to render at the document body level. This resolves containment offsets and clipping issues caused by `backdrop-filter: blur(10px)` on the parent sidebar container.
- **Portalled CSS theme variables inheritance**: Synced CSS variables to `document.body` inside `ThemeProvider.tsx` to ensure that portalled overlays, modals, and context menus correctly inherit theme background, foreground, and accent styling rather than falling back to default black text.

### Changed

- **Electron 43**: Upgraded Electron from `42.x` to `43.0.0`, bringing the latest Chromium and Node.js runtime improvements, security patches, and API updates.
- **electron-builder 26.15**: Updated `electron-builder` from `26.8.1` to `26.15.3` for improved build tooling and bug fixes.
- **@electron/rebuild 4.1**: Updated `@electron/rebuild` from `4.0.4` to `4.1.0`.
- **Native module rebuild**: Recompiled `better-sqlite3` and `node-pty` against the new Electron 43 Node.js ABI (`NODE_MODULE_VERSION 148`).
- **Unified ContextMenu component reuse**: Refactored the custom context menu inside `WorkspacePanel.tsx` to consume the shared `ContextMenu` component directly, ensuring full alignment with the application's overall design, shadows, and hover styles.

## [1.0.9] - 2026-06-27

### Fixed

- **FTS5 query injection in history search**: User-provided search queries are now sanitized before being passed to the SQLite FTS5 `MATCH` operator. Each term is double-quote escaped and wrapped, preventing special characters (`"`, `*`, `(`, `)`, `OR`, `NOT`) from causing FTS5 syntax parse errors and silent search failures.
- **Synchronous file I/O in updater handlers**: Replaced blocking `fs.existsSync` and `fs.writeFileSync` calls in `updaterHandlers.ts` with async `fs.promises.access` and `fs.promises.writeFile` to avoid blocking the Electron main thread during dev startup. Inline `require("fs")`/`require("path")` replaced with top-level ES imports.

### Changed

- **Docker shell allowlist validation**: The `dockerDefaultShell` config value in `connections.ts` is now validated against an allowlist of known shell paths (`/bin/bash`, `/bin/sh`, `/bin/zsh`, `/usr/bin/fish`, etc.) before interpolation into the Docker exec command string. Unrecognized values fall back to `/bin/bash`.
- **Adblocker window notification optimization**: Replaced `BrowserWindow.getAllWindows()` iteration in the high-frequency `request-blocked` handler and navigation reset handler in `adblocker.ts` with a direct `getMainWindow()` reference, eliminating unnecessary window enumeration on every blocked ad request. The `registerAdblockerIpcHandlers` function now accepts a `getMainWindow` getter, matching the existing `registerUpdaterHandlers` pattern.

## [1.0.8] - 2026-06-20

### Added

- **better-sqlite3 migration**: Replaced `node:sqlite` (`DatabaseSync`) with `better-sqlite3` for the history database, providing ~5-10x faster synchronous SQLite operations and significantly reduced main thread blocking.
- **WAL journal mode**: History database now uses WAL (Write-Ahead Logging) for improved concurrent read performance.
- **SQLite write performance (`synchronous = NORMAL`)**: Added `db.pragma("synchronous = NORMAL")` to database initialization to bypass immediate disk synchronization under WAL mode, dramatically optimizing write speeds.
- **Cached prepared statements**: Frequently-used SQL statements (`INSERT INTO sessions`, `INSERT INTO session_chunks`, `INSERT INTO session_search`, `UPDATE sessions SET closed_at`) are now prepared once at init and reused, eliminating per-call prepare overhead.
- **WAL checkpoint on shutdown**: `cleanupHistoryDb()` now checkpoints the WAL before closing, ensuring a clean `.db` file on exit.
- **`expandHome` utility**: Proper `~` and `~user` path expansion for workspace file operations, replacing fragile regex-based tilde expansion.
- **`logSensitivePathAccess` function**: Replaces the previously-unconditional `isPathAllowed()` (which always returned `true`) with a function that resolves and logs access to sensitive paths (`.ssh`, `.gnupg`, `.aws`, vet config) while still allowing full filesystem access.
- **`.agents/` and `.Jules/` in `.gitignore`**: Added per project's own convention.

### Fixed

- **Config password redaction for new SSH hosts**: New SSH hosts submitted with `__redacted__` passwords now have the key deleted rather than set to `""`, preventing accidental credential loss.
- **Docker shell `connectionTarget` off-by-one**: `args.indexOf("-it")` returning `-1` caused `args[0]` to be used as the container name. Now correctly handles missing `-it` flag.
- **`useConfigStore` race condition**: `isInitialized` was set to `true` synchronously before `configApi.get()` resolved. Moved into the `.then()` callback so the state reflects actual initialization.
- **Adblocker memory leak**: `blockedCounts` and `lastHostname` Maps now clean up on webview `destroyed` event instead of growing indefinitely.
- **LIKE wildcard injection in browser history search**: User-provided `%` and `_` characters in search queries are now escaped, and the `ESCAPE '\\'` clause is explicitly specified.
- **`structuredClone` instead of `JSON.parse(JSON.stringify(...))`**: Config deep cloning now uses `structuredClone()` instead of the lossy, slow JSON round-trip.
- **`process.env` spread drops `undefined` values**: Replaced unsafe `{ ...process.env } as Record<string, string>` with `Object.fromEntries(Object.entries(process.env).filter(...))` to correctly handle `undefined` env values.
- **Pre-existing `mainWindow` null bug**: `mainWindow = createWindow(isTransparent)` is now called before `initConfigManager(mainWindow)`, fixing a null pointer crash in the main process startup flow.
- **TitleBar Button Hover States**: Fixed an issue where inline `background` and `color` styles in `TitleBar.tsx` overrode the hover styles in `global.css` (caused by the removal of `!important` flags in version `1.0.7`), by moving base backgrounds and colors directly to CSS classes.
- **Welcome Modal Race Condition**: Fixed a race condition where the onboarding welcome modal would trigger on app startup before the persisted configuration was loaded from disk, by checking the config store's `isInitialized` state before evaluating `showIntroOnStartup`.
- **Adblocker catch block formatting**: Fixed the indentation formatting of the navigation error catcher block in `adblocker.ts`.
- **Deterministic sorting on history queries**: Modified history and chunk queries in `historyDb.ts` to include secondary sort keys (`s.id DESC` / `id ASC`) to ensure consistent sorting order and prevent test non-determinism.
- **Empty catch blocks annotated**: Added explanatory comments to previously-silent catch blocks in `adblocker.ts`, `sysinfo.ts`, `index.ts`, and `splitActions.ts`.
- **Debug log removed**: Removed `console.log("[adblocker] cosmetic filter for", url)` that fired on every cosmetic filter application.
- **`install.sh` version mismatch**: `FALLBACK_VERSION` updated from `1.0.6` to `1.0.7` to match `package.json`.
- **`EventEmitter.defaultMaxListeners` comment**: Added documentation explaining why the global override exists and that per-emitter limits are preferred.
- **`mainIndex.test.ts`**: Updated mocks for `electron` (added `shell`), `fs`, `json5`, and fixed `initAdblocker` assertion for lazy-loading change.
- **`sysinfo.test.ts`**: Added mocks for `../main/pty` (`getPtyPids`) and `app.getAppMetrics` to prevent ESM `uuid` import failure.
- **Prune batch size**: Size-based history pruning now deletes 100 sessions per iteration (up from 10), reducing loop iterations from potentially 1000 to 100.
- **Prune batch deletes wrapped in transaction**: Size-based deletes now use `db.transaction()` for atomicity.

### Changed

- **Workspace `DirectoryItem` interface**: Replaced `any[]` with a typed `DirectoryItem` interface in workspace directory listings.
- **`flushBuffer` transaction**: Manual `BEGIN TRANSACTION`/`COMMIT`/`ROLLBACK` replaced with `better-sqlite3`'s `db.transaction()` for automatic rollback on errors.
- **PRAGMA API**: All `db.exec("PRAGMA ...")` calls replaced with `db.pragma()` (better-sqlite3 idiomatic API; `getLogicalDatabaseSizeMb` now uses `{ simple: true }` for direct number returns).
- **Adblocker `web-contents-created`**: `wcId` is now captured outside the navigation handler so it's available in the `destroyed` cleanup listener.
- **Adblocker lists simplification**: Removed redundant/overlapping filter lists (AdGuard, Fanboy, and custom uBlock repos) and simplified to `@ghostery/adblocker-electron`'s consolidated `fullLists` CDN asset, optimizing memory, parsing speed, and network usage.
- **System Info Polling Split**: Polling logic in `sysinfo.ts` has been optimized. Fast-changing metrics (CPU, memory, network, disk IO, temperature) continue to poll every 2s, while slow-changing/static metrics (mounted disks size, battery, graphics info) are cached and queried only once every 10s, reducing system call and subprocess spawn CPU overhead.

## [1.0.7] - 2026-06-20

### Added

- **Dedicated Test Suites**: Added new test suites [adblocker.test.ts](file:///home/dawiisss/Documents/GitHub/vet2/src/__tests__/adblocker.test.ts) and [sftp.test.ts](file:///home/dawiisss/Documents/GitHub/vet2/src/__tests__/sftp.test.ts) to cover critical adblocking and SFTP connection logic.
- **Cross-Platform CI**: Added Windows (matrix) testing to [ci.yml](file:///home/dawiisss/Documents/GitHub/vet2/.github/workflows/ci.yml) to detect cross-platform compile/runtime errors.
- **Advanced System Metrics**: Expanded the System Metrics tab to monitor real-time network speeds, disk read/write throughput rates, graphics (GPU) usage and temperature, battery charging levels, and Vet's own CPU/RAM resource footprint.
- **Visual Dashboard Cards**: Redesigned the metrics panel into beautiful, theme-aligned dashboard cards with clean progress indicators and custom scrollbars.

### Fixed

- **History Database Pruning**: Resolved the infinite loop and size-based pruning bug using logical database page metrics and replaced synchronous blocking `VACUUM` commands with incremental vacuuming.
- **IPC Security Redaction**: Redacted plaintext SSH passwords/passphrases sent over IPC in renderer config queries, and securely merged them in the main process when setting configurations.
- **Path Traversal Warnings**: Enforced warning telemetry on sensitive path operations (such as `.ssh` and `.gnupg` access) inside workspace directory listings.
- **Terminal Session Ownership**: Implemented terminal write and destroy ownership checks via sender verification.
- **Shell Validation Bypass**: Removed executable verification bypasses and implemented a user-configurable whitelist option.
- **Lifecycle Resource Leaks**: Fixed event listener and process/interval leaks by establishing explicit cleanup handlers (`FSWatcher`, sysinfo pollers, adblocker webRequest events, updater intervals, SFTP connections) triggered on app quit.
- **Jest Test Compilation**: Created [tsconfig.test.json](file:///home/dawiisss/Documents/GitHub/vet2/tsconfig.test.json) to resolve TS5023 `files` override issues in Jest diagnostic runs, and fixed the `fs` mock issue in `pty.test.ts`.
- **CSS Hover Variables**: Removed `!important` flags from hover classes to restore CSS theme customizability, and scoped `.extract-btn` positioning rules to `.terminal-container`.
- **Assertion-Less and Empty Tests**: Added valid assertions to tab-switching tests in `Sidebar.test.tsx` and rendering assertions to `SnippetLibraryPanel`.
- **TypeScript Strict Warnings**: Resolved all remaining compiler errors and warnings in both node and web renderer processes (e.g. missing `shell` import, strict size destructuring, and undefined object properties).
- **Disk Space Partition Deduplication**: Filtered out non-physical virtual filesystems (e.g. `efivarfs`, `tmpfs`, loop/FUSE mounts) and deduplicated multiple mounts mapping to the same physical device partition (such as Btrfs subvolumes).

### Changed

- **Shared Utilities Refactoring**: Extracted duplicated `pathsEqual`, directory sort, and default browser homepage strings into a single shared utility [pathUtils.ts](file:///home/dawiisss/Documents/GitHub/vet2/src/shared/utils/pathUtils.ts) consumed by both main and renderer processes.
- **Removed macOS targets**: Excluded unsupported macOS build tasks from `package.json` and workflow scripts.
- **Top-Level Imports**: Cleaned up inline require statements in `index.ts` and `session.ts` to improve dependency loading performance.

## [1.0.5] - 2026-06-18

### Added

- **User Onboarding Welcome Guide**: Designed and implemented an interactive, multi-slide onboarding welcome guide (`IntroModal`) to showcase key features on startup (Multi-Pane Splits, Web Browser, Sidebar panels, Command Palette, SQLite History, and Keyboard Shortcuts).
- **Live Theme Customizer**: Added a live theme selector on the final onboarding slide to let users preview and select built-in application themes (Dracula, Nord, Catppuccin, One Dark) in real time.
- **Onboarding Config Persistence**: Saved the onboarding state (`showIntroOnStartup`) to `config.json5` so the welcome guide won't reappear on launch once skipped or completed, but remains replayable via the About Modal and Command Palette.

### Fixed

- **Session Layout Persistence**: Wired up window terminal API session saving and loading to automatically persist and restore complex tab and split-pane layouts across app restarts.
- **React Key Collision & Tab Counters**: Fixed duplicate tab key warnings (e.g. duplicate `tab-2` keys) on session restoration by migrating tab ID and shell counters to Zustand state, resolving circular dependency initialization issues between `useTabStore.ts` and `tabActions.ts`.
- **Fastfetch/Startup Size Persistence**: Fixed rendering layout artifacts and horizontal clipping on startup commands (like `fastfetch`) in narrow/midsize terminals by calculating estimated dimensions from Electron window bounds on spawn and executing initial ResizeObserver layouts instantly (without 50ms debounces).

### Changed

- **Major Refactoring and Architecture Improvements**:
  - **Preload Isolation & Dry IPC**: Reduced preload code by 150+ lines using declarative factory helpers (`invoke`, `send`, `on`).
  - **God Component Decompositions**: Split the giant 800+ lines `App.tsx` into clean components: `AppShell` container, `ThemeProvider` CSS injector, `ModalManager`, and a `useKeybindings` hook.
  - **useTabStore Split**: Decomposed `useTabStore.ts` by extracting action files for tab CRUD, split pane layout, and window detaching, fixing tab hibernation bugs.
  - **Terminal Lifecycle Extraction**: Moved all xterm and fit/webgl/links/image addon lifecycle/mounting logic into a reusable `useTerminal` hook.
  - **Local/SSH PTY Isolation**: Separated local PTY spawning from SSH PTY spawning in `pty.ts` and `sshPty.ts`, fixing memory leaks on exit.
  - **Standardized UI Components**: Created reusable shared `<Panel>`, `<SettingsField>`, and `<ModalOverlay>` components, consolidating backdrop/ESC/focus-trap behaviors.
  - **Custom useSearchableList Hook**: Extracted list filtering and keyboard selection/scrolling logic into a custom hook consumed by the Command Palette and Clipboard.
  - **Declarative Sidebar Mapping**: Replaced duplicate JSX blocks in `Sidebar.tsx` with a mapped array configuration.
  - **Runtime Config Validation**: Implemented settings sanitization/clamping and syntax error broadcasting (`config:error`) via IPC, rendering warnings on a non-disruptive banner.
  - **Stricter Type Safety**: Enabled strict TypeScript flags (`noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`) in all config files and resolved all compiler issues.
  - **CSS Design Tokens**: Added font-size, spacing, border-radius, shadows, and transitions scales to `global.css` and replaced hardcoded values.
  - **ESLint React Config**: Configured `react: { version: "detect" }` in the flat ESLint configuration to enable hooks lint checks.

## [1.0.4] - 2026-06-17

### Added

- **Persistent Browser History**: Implemented automated web browsing history tracking. Visited pages are persisted in the SQLite history database with automatic deduplication of consecutive identical URLs and automatic database pruning.
- **Unified Sidebar History Panel**: Integrated a high-fidelity toggle control (`[ Terminal ] [ Browser ]`) in the sidebar **History** panel. Users can view, search (by URL or title), clear, and delete specific visited page records. Clicking a history item opens a new Web Browser tab navigated to that URL.
- **Browser Find-in-Page Overlay**: Integrated the reusable `SearchOverlay` component inside the sandboxed Web Browser view, enabling unified `Ctrl+F` text searching with match counts, Next/Previous controls, case-sensitivity toggles, and smooth dark-theme styling.
- **Browser DevTools Integration**: Added support for launching the guest browser's developer console directly via a new toolbar button (`</>`) or configurable keyboard shortcuts (defaulting to `F12`).
- **Command Palette Browser Actions**: Integrated **"Browser: Open Developer Tools"** and **"Browser: Find in Page"** commands into the Command Palette, appearing dynamically only when a browser pane/split is active.
- **Editable Keybindings**: Added `browser:devtools` to the Settings Keybindings list, allowing users to customize the devtools shortcut.
- **Community Standard Files**: Added a repository Code of Conduct (`CODE_OF_CONDUCT.md`) based on Contributor Covenant v2.1 and a Pull Request template (`.github/pull_request_template.md`).

### Fixed

- **Dependency Security Vulnerabilities**: Resolved all 18 moderate-security warnings for `js-yaml` (Dependabot Alert #4), the high-severity alert for `form-data` (Dependabot Alert #5), and the high-severity RCE alert for `esbuild` (Dependabot Alert #3) by adding nested dependency overrides.
- **pnpm v11 Configuration**: Migrated package overrides and build scripts allowance into a root `pnpm-workspace.yaml` to comply with pnpm v11 specification, resolving package manager warnings.
- **Detached Window Styling**: Fixed a bug where detached tabs lost the theme's CSS variables, resulting in an unstyled top bar layout. The detached container now receives the exact same theme variables style mapping.
- **Detached Web Browser Layout & State Preservation**: Fixed a bug where detaching or reattaching a web browser tab caused it to lose its layout (loading as an empty terminal) and reset to the homepage. The tab is now correctly reconstructed as a browser tab, and the active page URL is preserved using dynamic DOM query serializations.
- **TypeScript Ambient Type Resolution**: Added `src/types.d.ts` to the `include` arrays in `tsconfig.node.json` and `tsconfig.web.json`, fixing `Cannot find name` errors for ambient interfaces like `SftpApi`, `TerminalApi`, etc.
- **Terminal Write Return Type**: Corrected the `TerminalApi.write` return type from `Promise<void>` to `void` to match the fire-and-forget `ipcRenderer.send()` implementation.
- **Null Safety in Tab Extraction**: Added explicit null guard for `activeTabId` before passing it to `extractToTab()`, resolving a strict-mode type error.
- **SSH Host Type Narrowing**: Added a type guard filter on `config.sshHosts` in the command palette to handle the `SshHost | { name: string; command: string }` union, preventing property access errors on command-based SSH entries.
- **Browser Split Pane Navigation & Loops**: Fixed issues with Electron webview browser panes where splitting a tab resulted in the split pane opening the homepage instead of preserving the current page URL. Resolved double-loading abort errors on mount and resolved navigation loops (spamming back-and-forth between a new URL and the homepage) by removing legacy navigation override checks.
- **Browser Split Pane Focus & Context Menu**: Captured standard DOM focus and mousedown events inside `<webview>` elements to ensure that clicking inside a webview correctly updates the active focused pane and keeps keyboard input correctly routed. Also added context menu close support for browser panes.

## [1.0.3] - 2026-06-16

### Added

- **Auto-Updater Integration**: Implemented a secure, user-controlled auto-updater for Windows (NSIS/ZIP) and Linux (AppImage) using `electron-updater`.
- **TitleBar Update Notification**: Added a download icon with a pulsing green notification badge next to the "About" button in the TitleBar that appears only when an update is available.
- **Dedicated Update Modal**: Created a high-fidelity modal that presents release details, release notes, and a live download progress bar (displaying percentage, download speed, and bytes transferred).
- **Update Simulator**: Added a simulation mode in development environments (accessible via "About Vet" developer controls) to allow end-to-end testing of the update flow (including live download animations and hot-relaunching).

### Fixed

- **Theme Accent Color Persistence**: Resolved a bug where the application highlight color (`--app-accent`) remained purple across different themes. Defined signature accent colors for all built-in themes (e.g., Frost Cyan for Nord, One Dark Blue for One Dark) and updated the accent resolution logic.
