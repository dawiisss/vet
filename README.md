# Vet

**Vet** is a native, GPU-accelerated terminal emulator, code editor, and integrated developer workspace written in Rust (Iced + `wgpu`/`tiny-skia`, `alacritty_terminal`, `portable-pty`, bundled SQLite FTS5) for **Linux** (Wayland/X11) and **Windows 10/11** (ConPTY).

> Looking for the previous Electron implementation? It has been preserved intact in [`legacy-electron/`](legacy-electron/README.md).

## Highlights

- **Multi-window, multi-tab, recursive split terminal** — Top/Left/Right tab bars, drag-and-drop tab/pane splitting & detaching across windows, right-click context menus, foreground-priority terminal hibernation (`--max-active-terminals N`), Sixel graphics, scrollback regex search (`Ctrl+F`), and `Ctrl+Click` file paths (`:line:col`) and safe URLs.
- **Native 52-language code editor** — Side-by-side editor (`--edit PATH`, `Ctrl+O`, or `e <file[:line[:col]]>` from the terminal), syntax highlighting, Tab-priority inline completion, find & replace (`Ctrl+H`), undo/redo, ordered saves (`Ctrl+S`), dirty-close protection, and themed native diff viewer.
- **12 integrated sidebar panels** — Workspace Explorer, Global Search (`Aa`/`W`/`.+`), Git Source Control (Changes / Graph / Branches), Shell Profiles, Project Scripts discovery (npm, Cargo, Make, Python, Docker Compose, Deno, Taskfile), Docker Manager, Listening Ports (identity-verified stop), System Monitor (CPU, RAM, GPU, battery, deduplicated physical disks), Snippets, Clipboard History, SSH/SFTP Connections (OS keyring, strict host-key verification, remote editing & SHA-256 verified transfers), and SQLite FTS5 Terminal History.
- **Themes, Command Palette, and Settings** — 20 built-in color palettes + custom theme editor, live JSON5 hot-reloading settings (`Ctrl+,`), unified Command Palette (`Ctrl+Shift+P`), fuzzy Quick Open (`Ctrl+P`), and configurable keybindings.
- **GPU and software rendering** — Hardware-accelerated `wgpu` by default with automatic/selectable `ICED_BACKEND=tiny-skia` software rendering fallback.

## Quick Start

### Linux

Requires stable Rust (`rust-toolchain.toml`) and X11/Wayland development headers (`libxkbcommon-dev`, `libwayland-dev`, `libx11-dev`, `libvulkan-dev`, `pkg-config`).

```sh
cargo run --release --locked -- --paths
cargo run --release --locked
cargo run --release --locked -- --max-active-terminals 2 --edit README.md
```

To run against an isolated disposable profile directory:

```sh
cargo run --release --locked -- --profile "$(mktemp -d)"
```

Package local Linux release artifacts (`.tar.gz`, `.deb`, `.rpm`, `.pkg.tar.zst`, `.AppImage`, `SHA256SUMS`):

```sh
./scripts/package_linux.sh
./scripts/verify_package.sh
```

### Windows

Requires stable Rust (`rust-toolchain.toml`) with the MSVC toolchain on Windows 10/11.

```powershell
cargo run --release --locked -- --paths
cargo run --release --locked
powershell -ExecutionPolicy Bypass -File .\scripts\package_windows.ps1
```

## Development and Verification

Run the full local check suite (`fmt`, `check`, `clippy -D warnings`, workspace tests, release build, `cargo deny`, `cargo audit`):

```sh
./scripts/check.sh
```

## Repository Layout

```text
.
├── Cargo.toml, Cargo.lock, rust-toolchain.toml, deny.toml
├── crates/
│   ├── app/          `vet` executable, Iced windows, widgets, themes, command routing
│   ├── core/         IDs, split tree, focus, layouts, commands, shared contracts
│   ├── terminal/     PTY/ConPTY lifecycle, VT parser, grid, scrollback, links, Sixel
│   ├── editor/       buffer, edit revisions, undo/redo, 52-language syntax, search
│   ├── storage/      JSON5 settings, session snapshots, SQLite FTS5 history, collections
│   ├── workspace/    file browser, global search, Git CLI, script discovery
│   ├── remote/       SSH config, host trust, OS keyring (Secret Service / DPAPI), SFTP v3
│   └── platform/     Docker, listening ports, system monitor, signed update verification
├── assets/           application icons
├── packaging/        Linux desktop entry and third-party license notices
├── scripts/          check, packaging, verification, and live desktop test scripts
└── legacy-electron/  archived previous Electron + React implementation
```

## Project Documentation

- [Legacy Electron app](legacy-electron/README.md)
- [Acknowledgements](ACKNOWLEDGEMENTS.md) and [Third-party notices](packaging/THIRD_PARTY_NOTICES.md)
- [Changelog](CHANGELOG.md)
- [License](LICENSE)
