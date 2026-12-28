# Vet — Native GPU-Accelerated Terminal Emulator and Developer Workspace

[![GitHub Release](https://img.shields.io/github/v/release/dawiisss/vet?color=blue&logo=github)](https://github.com/dawiisss/vet/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-orange.svg?logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Platforms](https://img.shields.io/badge/platform-Linux%20%7C%20Windows-blue.svg)](https://github.com/dawiisss/vet/releases)
[![PRs Welcome](https://img.shields.io/badge/PRs-welcome-brightgreen.svg?logo=git)](https://github.com/dawiisss/vet/pulls)

**Vet** (Very Easy Terminal) is a free, open-source, native GPU-accelerated terminal emulator and developer productivity workspace written in **Rust** for **Linux** (Wayland and X11) and **Windows 10/11** (ConPTY).

Designed for software engineers, systems administrators, DevOps professionals, and power users, Vet packs a fast, low-memory native terminal, a 52-language code editor, an integrated SSH/SFTP client, visual Git source control, Docker management, listening port inspection, live system diagnostics, and searchable SQLite terminal history into a single lightweight ~6–8 MiB native binary.

> Looking for the previous Electron v1.x version? It is archived in [`legacy-electron/`](legacy-electron/README.md).

## Table of Contents

1. [Key Highlights](#key-highlights)
2. [Features Breakdown](#features-breakdown)
   * [1. GPU-Accelerated Native Terminal](#1-gpu-accelerated-native-terminal)
   * [2. Multi-Window, Multi-Tab, and Split-Pane Layouts](#2-multi-window-multi-tab-and-split-pane-layouts)
   * [3. Native 52-Language Code Editor](#3-native-52-language-code-editor)
   * [4. Integrated SSH and SFTP Client](#4-integrated-ssh-and-sftp-client)
   * [5. Visual Source Control and Git Management](#5-visual-source-control-and-git-management)
   * [6. Workspace Explorer and Global Text Search](#6-workspace-explorer-and-global-text-search)
   * [7. Docker Container and Image Monitor](#7-docker-container-and-image-monitor)
   * [8. Listening Ports and System Monitor](#8-listening-ports-and-system-monitor)
   * [9. Multi-Ecosystem Script and Task Runner](#9-multi-ecosystem-script-and-task-runner)
   * [10. SQLite Terminal History, Profiles, Snippets, and Clipboard](#10-sqlite-terminal-history-profiles-snippets-and-clipboard)
   * [11. Themes, Command Palette, and Quick Open](#11-themes-command-palette-and-quick-open)
   * [12. Verified Updates and Safe Restart Protection](#12-verified-updates-and-safe-restart-protection)
3. [Installation](#installation)
4. [Default Keyboard Shortcuts](#default-keyboard-shortcuts)
5. [Configuration](#configuration)
6. [Frequently Asked Questions](#frequently-asked-questions)
7. [Contributing and Community](#contributing-and-community)
8. [License](#license)

---

## Key Highlights

* **Native Rust Performance**: Built on `iced` (`wgpu` GPU rendering with automatic `tiny-skia` software fallback), `alacritty_terminal`, and `portable-pty` — fast startup, low memory footprint, and smooth high-throughput output on Linux and Windows.
* **Flexible Multi-Window Tiling and Context Menus**: Arrange tabs across **Top**, **Left**, or **Right** tab bars, split panes recursively, drag-and-drop tabs or panes into splits or separate windows, right-click anywhere (tab bar, tabs, panes, sidebar) for quick actions, and double-click split dividers to equalize sizes.
* **Built-In 52-Language Code Editor and Diff Viewer**: Open local or remote files from the sidebar, Quick Open (`Ctrl+P`), or directly from your shell with `e filename[:line[:col]]`. Supports syntax highlighting across 52 languages, Tab-priority inline completion, find & replace (`Ctrl+H`), undo/redo, unsaved-changes protection, and a themed Git diff viewer.
* **12 Integrated Sidebar Panels**: Switch between Workspace Explorer, Global Search, Git Source Control, Profiles & Workspaces, Project Scripts, Docker, Listening Ports, System Monitor, Snippets, Clipboard History, SSH/SFTP Connections, and Terminal History — reorderable via drag-and-drop and dockable on the left or right.
* **Secure SSH and SFTP Client**: Reads `~/.ssh/config` aliases (read-only), stores host secrets safely in your OS keyring (Linux Secret Service / Windows DPAPI) with zero plaintext passwords on disk, enforces strict host-key verification with changed-key blocking, and supports live SFTP browsing, remote file editing, and SHA-256 verified transfers.
* **Searchable SQLite FTS5 Terminal History**: Automatically logs terminal sessions to a local bundled SQLite database for instant full-text command/output search and virtual scrollback playback.
* **Workspace Session Persistence and Hibernation**: Automatically restores your tabs, split layouts, and named workspaces across restarts, with foreground-priority terminal hibernation to keep resource usage low when many tabs are open.
* **20 Built-In Themes and Live JSON5 Config**: Choose from 20 built-in dark and light palettes (Catppuccin, Dracula, Nord, Tokyo Night, Gruvbox, GitHub, One Dark, Solarized, and more) or build your own custom theme with live hot-reloading `config.json5`.

---

## Features Breakdown

### 1. GPU-Accelerated Native Terminal
Vet delivers a responsive command-line experience on **Linux** (native Wayland and X11) and **Windows 10/11** (ConPTY with automatic `pwsh.exe`, `powershell.exe`, or `cmd.exe` detection). Features include truecolor output, Sixel inline images, Unicode grapheme handling, regex scrollback search (`Ctrl+F`), and `Ctrl+Click` support for URLs and file paths (including paths with spaces and `:line:col` locations).

### 2. Multi-Window, Multi-Tab, and Split-Pane Layouts
Organize your work with nested horizontal and vertical splits, interactive resize dividers (double-click to reset to 50/50), and drag-and-drop tab or pane splitting. Detach individual panes, tabs, or entire workspaces into new native windows while keeping live shell processes and unsaved editor buffers intact. Right-click the tab bar to move tabs between **Top**, **Left**, and **Right** positions, or right-click any tab, terminal, editor, or sidebar item for context actions.

### 3. Native 52-Language Code Editor
Launch files right from your shell with `e path/to/file.rs:42:5`, via Quick Open (`Ctrl+P`), or from the Workspace, Search, Git, and SFTP panels. Vet's native editor supports 52 languages, Tab-priority inline autocompletion, find & replace (`Ctrl+H`), ordered atomic saves (`Ctrl+S`), and configurable open modes (split pane, new tab, floating modal, or separate window). Unsaved edits survive pane moves and window transfers, and Vet prompts before closing a dirty editor.

### 4. Integrated SSH and SFTP Client
Manage saved SSH hosts alongside your existing `~/.ssh/config` aliases without modifying your system SSH config. Connect to interactive SSH terminals or open live SFTP v3 sessions to browse remote directories, preview and edit remote files directly in `[SSH:<host>]` editor tabs (up to 10 MiB), and transfer files with conflict prompts, progress tracking, cancellation, and SHA-256 checksum verification.

### 5. Visual Source Control and Git Management
Inspect staged, unstaged, and untracked changes directly from the Git sidebar panel. Stage or unstage individual files (including filenames with spaces, Unicode, or brackets), review line-numbered unified diffs in the themed Diff Viewer, inspect the commit graph, switch branches, pull/push with remotes, discard tracked changes with confirmation, and compose commits cleanly.

### 6. Workspace Explorer and Global Text Search
Browse project directories with symlink-safe boundaries and instant inline file previews. Search across your entire workspace with the Find in Files panel supporting Case Sensitive (`Aa`), Whole Word (`W`), and Regex (`.*`) modes, automatic superseding cancellation while typing, and direct jumps to the exact file, line, and column.

### 7. Docker Container and Image Monitor
Monitor local Docker containers and images in real time. Start, stop, restart, or remove containers (with confirmation), inspect container logs, open interactive container exec shells in a terminal pane (configurable `dockerDefaultShell`), and click published host ports to open them in your default browser.

### 8. Listening Ports and System Monitor
* **Listening Ports**: Discover active TCP IPv4/IPv6 listening ports along with their owning process and command line, open `http://127.0.0.1:<port>` links directly, and safely stop processes with live identity and port re-verification before termination.
* **System Monitor**: Live CPU, RAM, swap, Vet process memory/CPU, uptime, network & disk I/O throughput, GPU utilization/VRAM, battery status, thermal sensors, and deduplicated physical disk usage bars.

### 9. Multi-Ecosystem Script and Task Runner
Automatically discovers runnable project tasks without executing untrusted project code — supporting **npm** (`package.json`), **Cargo** (`Cargo.toml`), **Make** (`Makefile`), **Python** (`pyproject.toml` / `pytest`), **Docker Compose** (`compose.yml`), **Deno** (`deno.json`), and **Taskfile** (`Taskfile.yml`). Launch any discovered task directly into a terminal pane with one click.

### 10. SQLite Terminal History, Profiles, Snippets, and Clipboard
* **Terminal History**: Full-text indexed via bundled SQLite FTS5 with virtual scrollback pagination, configurable retention, and one-click logging toggle.
* **Shell Profiles and Named Workspaces**: Save custom shell launch profiles (program, args, working directory) and save/restore named multi-tab workspace layouts.
* **Snippets and Clipboard History**: Store reusable multiline command snippets for one-click terminal injection, and browse/paste from deduplicated clipboard history.

### 11. Themes, Command Palette, and Quick Open
Press `Ctrl+Shift+P` for the Command Palette. Switch between **Commands**, **Quick Open** and **Tabs & panes** at the top.

**Switch tabs and panes** with `Ctrl+Shift+O` or the **Tabs** button on the top tab bar. The current window's tabs appear in recent-use order, with the last focused pane first in each tab. Search by title, file, folder, shell or number. Enter `2` for the last focused pane in tab 2, or `2.1` for its first split. The list shows unsaved files, live terminals and, when available on Linux, foreground jobs at the time you open it.

**Quick Open** (`Ctrl+P`) shows the folder it searches below the input. It starts from the focused local file's parent folder or the terminal's working directory. Vet uses the enclosing Git repository first, then the nearest recognized project manifest (such as `Cargo.toml`, `package.json` or `pyproject.toml`), then the starting folder. On systems without live shell directory detection, Vet uses the terminal's launch folder. Remote editors use local terminal context for Quick Open. Browse remote files through SFTP.

Use the arrow keys to move through matches, `Page Up` and `Page Down` to move a page at a time, or `Home` and `End` to jump to the first or last match. Press `Tab` or the right arrow to accept a suggestion, `Ctrl+U` to clear the search, and `Enter` to run a command, open a file, or switch tabs.

Open Settings (`Ctrl+,`) to switch between all 20 built-in palettes, edit custom colors live, adjust fonts/cursor/renderer preferences, or inspect and override keybindings.

### 12. Verified Updates and Safe Restart Protection
Vet supports OpenSSH Ed25519 signed update manifest verification and SHA-256 artifact staging, automatically detects package-managed installations (`pacman`, `apt`, `dnf`, `winget`, `scoop`), and blocks update restarts whenever an editor has unsaved changes.

---

## Installation

### Automated Installer and Updater

Install the latest version of Vet — or upgrade an existing v1.x/v2.x installation in place — with a single command:

* **Linux** (auto-detects Arch `pacman`, Debian/Ubuntu `apt`, Fedora/RHEL `dnf`/`rpm`, or falls back to AppImage, with SHA-256 verification):
  ```bash
  curl -fsSL https://raw.githubusercontent.com/dawiisss/vet/main/install.sh | bash
  ```
* **Windows 10 and 11** (downloads the latest Windows release, verifies SHA-256, installs to `%LOCALAPPDATA%\Programs\Vet`, updates `PATH`, and adds a Start Menu shortcut):
  ```powershell
  irm https://raw.githubusercontent.com/dawiisss/vet/main/install.ps1 | iex
  ```

Running the installer again automatically detects your existing Vet installation and updates it in place.

### Manual Package Installation

Download release binaries directly from the **[GitHub Releases](https://github.com/dawiisss/vet/releases)** page.

#### Linux

* **AppImage (Universal — works on most Linux distros)**:
  ```bash
  chmod +x vet-2.1.0-x86_64.AppImage
  ./vet-2.1.0-x86_64.AppImage
  ```
* **Arch Linux (`.pkg.tar.zst`)**:
  ```bash
  sudo pacman -U ./vet-2.1.0-1-x86_64.pkg.tar.zst
  ```
* **Debian / Ubuntu (`.deb`)**:
  ```bash
  sudo apt install ./vet_2.1.0_amd64.deb
  ```
* **Fedora / RHEL (`.rpm`)**:
  ```bash
  sudo dnf install ./vet-2.1.0-1.x86_64.rpm
  ```
* **Portable Archive (`.tar.gz`)**:
  ```bash
  tar -xzf vet-2.1.0-linux-x86_64.tar.gz
  ./vet-2.1.0-linux-x86_64/bin/vet
  ```

#### Windows 10 and 11

1. Download **`vet-2.1.0-windows-x86_64.zip`** from [GitHub Releases](https://github.com/dawiisss/vet/releases).
2. Extract the archive to any folder (for example, `C:\Users\<you>\Apps\Vet`).
3. Run **`vet.exe`**.

### Building from Source

Requires [stable Rust](https://www.rust-lang.org/tools/install) (and on Linux, X11/Wayland development libraries: `libxkbcommon-dev`, `libwayland-dev`, `libx11-dev`, `libvulkan-dev`, `pkg-config`).

```bash
git clone https://github.com/dawiisss/vet.git
cd vet
cargo run --release --locked
```

---

## Default Keyboard Shortcuts

All shortcuts can be customized in `config.json5` (including editor-only and terminal-only scopes).

| Shortcut | Description |
| --- | --- |
| `Ctrl+Shift+P` | Open Command Palette |
| `Ctrl+P` | Quick Open Project Files |
| `Ctrl+Shift+O` | Switch Tabs and Panes |
| `Ctrl+,` | Open Settings and Theme Customizer |
| `Ctrl+B` | Toggle Sidebar |
| `Ctrl+Shift+T` | Open New Tab |
| `Ctrl+Tab` / `Ctrl+PageDown` | Switch to Next Tab |
| `Ctrl+Shift+Tab` / `Ctrl+PageUp` | Switch to Previous Tab |
| `Ctrl+Shift+PageUp` / `PageDown` | Move Tab Left / Right |
| `Ctrl+Shift+R` | Rename Active Tab |
| `Ctrl+Shift+H` | Split Pane Horizontally |
| `Ctrl+Shift+K` | Split Pane Vertically |
| `Ctrl+Shift+X` | Extract Focused Pane to New Tab |
| `Ctrl+Shift+U` | Unsplit Active Tab |
| `Ctrl+Alt+W` | Close Focused Pane |
| `Alt+Right` / `Alt+Left` | Focus Next / Previous Split Pane |
| `Ctrl+Shift+D` | Detach Pane to New Window |
| `Ctrl+Alt+T` | Detach Tab to New Window |
| `Ctrl+Shift+M` | Detach Workspace to New Window |
| `Ctrl+O` | Open File in Code Editor |
| `Ctrl+S` | Save File (in Code Editor) |
| `Ctrl+H` | Find and Replace (in Code Editor) |
| `Ctrl+G` | Go to Line (`line` or `line:col`, in Code Editor) |
| `Ctrl+D` | Add Cursor to Next Occurrence (in Code Editor; `Esc` collapses) |
| `Alt+Z` | Toggle Soft Word Wrap (in Code Editor) |
| `Ctrl+F` | Find in Terminal Scrollback |
| `Ctrl+Shift+B` | Toggle Broadcast Input to All Split Panes in Active Tab |
| `Ctrl+Shift+Up` / `Down` | Jump to Previous / Next Shell Prompt (`OSC 133`, in Terminal) |
| `Ctrl+Shift+Y` | Copy Last Command Output (`OSC 133`, in Terminal) |
| `Ctrl+Plus` / `Ctrl+Minus` / `Ctrl+0` | Zoom In / Zoom Out / Reset Font Size |
| `Ctrl+Shift+F` | Toggle Fullscreen Mode |
| `Ctrl+Shift+W` | Close Window |
| `e <file[:line[:col]]>` | Open File in Editor from Terminal |

---

## Configuration

Vet stores its configuration in a live hot-reloading JSON5 file:

* **Linux:** `~/.config/vet/config.json5`
* **Windows:** `%APPDATA%\vet\config\config.json5`

You can inspect all resolved config, data, state, and cache paths without launching the UI by running:

```bash
vet --paths
```

Configurable options include:
* **Appearance & Themes**: Active theme (20 built-in themes + custom palettes), font size, cursor style & blink, tab bar position (`top`, `left`, `right`), and sidebar placement (`left`, `right`).
* **Renderer**: Hardware GPU (`wgpu`) by default, or force software rendering with `ICED_BACKEND=tiny-skia` (useful on headless VMs or older GPUs).
* **Behavior**: Terminal hibernation limit (`--max-active-terminals N`), default editor & preview open modes, Docker default shell, history logging, and scoped custom keybindings.

---

## Frequently Asked Questions

### Is Vet GPU-accelerated?
Yes. Vet renders its UI, terminal grid, and editor using `wgpu` (Vulkan on Linux, DirectX 12/Vulkan on Windows). If no GPU is available — or if you prefer software rendering — Vet automatically supports `tiny-skia` CPU rendering (`ICED_BACKEND=tiny-skia`).

### Does Vet work on both Linux and Windows?
Yes. Vet v2.0.0 natively supports Linux (Wayland and X11) and Windows 10/11 (ConPTY with PowerShell/cmd, Windows DPAPI keyring, CIM system metrics, and listening port discovery).

### What happened to the embedded web browser from v1.x?
To keep Vet fast, lightweight (~6–8 MiB), and free of bundled Chromium overhead, the embedded web browser was retired in v2.0.0. Clicking any URL in the terminal or sidebar opens it safely in your system web browser. If you specifically need the Electron v1.x version with the embedded browser, its source remains available in [`legacy-electron/`](legacy-electron/README.md).

### Where are terminal history and SSH credentials stored?
* **Terminal history** is stored locally in an SQLite FTS5 database inside Vet's data directory (`~/.local/share/vet/vet_history.db` on Linux, `%LOCALAPPDATA%\vet\data\vet_history.db` on Windows).
* **SSH credentials** are never written to disk in plaintext — they are stored in your OS keyring (Freedesktop Secret Service on Linux, DPAPI on Windows) or held in memory as one-shot prompted secrets.

---

## Contributing and Community

Contributions to Vet are welcome! Please review our **[Contributing Guidelines](CONTRIBUTING.md)** for details on coding standards and submitting pull requests.

* **[Changelog](CHANGELOG.md)**: Full release history from v1.x through v2.1.0.
* **[Security Policy](SECURITY.md)**: How to report security vulnerabilities responsibly.
* **[Get Support](SUPPORT.md)**: Channels for questions, troubleshooting, and discussions.
* **[Third-Party Acknowledgements](ACKNOWLEDGEMENTS.md)** and **[Full Notices](packaging/THIRD_PARTY_NOTICES.md)**: License credits for Vet's open-source dependencies.

---

## License

Vet is distributed under the MIT License. See [LICENSE](LICENSE) for details.
