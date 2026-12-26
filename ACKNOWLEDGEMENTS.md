# Third-Party Software Acknowledgements

Vet is built on top of open-source Rust crates and bundled C libraries. We gratefully acknowledge the authors and maintainers of these projects.

Vet's own source code is licensed under the [MIT License](LICENSE). The compiled `vet` binary statically links the dependencies below (including Public Domain SQLite and Unicode data tables); see [packaging/THIRD_PARTY_NOTICES.md](packaging/THIRD_PARTY_NOTICES.md) for the complete transitive crate inventory.

> Looking for the dependencies of the previous Electron version? See [legacy-electron/ACKNOWLEDGEMENTS.md](legacy-electron/ACKNOWLEDGEMENTS.md).

## Primary Dependencies

| Dependency | Version | License | Repository |
| ---------- | ------- | ------- | ---------- |
| `alacritty_terminal` | 0.26.0 | Apache-2.0 | [alacritty/alacritty](https://github.com/alacritty/alacritty) |
| `async-channel` | 2.5.0 | Apache-2.0 OR MIT | [smol-rs/async-channel](https://github.com/smol-rs/async-channel) |
| `iced` | 0.14.0 | MIT | [iced-rs/iced](https://github.com/iced-rs/iced) |
| `log` | 0.4.35 | MIT OR Apache-2.0 | [rust-lang/log](https://github.com/rust-lang/log) |
| `png` | 0.18.1 | MIT OR Apache-2.0 | [image-rs/image-png](https://github.com/image-rs/image-png) |
| `portable-pty` | 0.9.0 | MIT | [wezterm/wezterm](https://github.com/wezterm/wezterm) |
| `regex` | 1.13.1 | MIT OR Apache-2.0 | [rust-lang/regex](https://github.com/rust-lang/regex) |
| `rusqlite` (bundled SQLite) | 0.44.0 | MIT / Public Domain | [rusqlite/rusqlite](https://github.com/rusqlite/rusqlite) |
| `rustix` (Unix targets) | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | [bytecodealliance/rustix](https://github.com/bytecodealliance/rustix) |
| `unicode-segmentation` | 1.14.0 | MIT OR Apache-2.0 | [unicode-rs/unicode-segmentation](https://github.com/unicode-rs/unicode-segmentation) |

## Bundled Native Components

| Component | License | Notes |
| --------- | ------- | ----- |
| SQLite (`libsqlite3-sys` `bundled`) | Public Domain | Statically linked for FTS5 terminal history |
| Unicode tables (`unicode-*`) | Unicode-3.0 / MIT / Apache-2.0 | Grapheme, display width, bidi, and script tables |

---

*For the full automatically generated list of all resolved transitive Cargo dependencies and their license expressions, see [packaging/THIRD_PARTY_NOTICES.md](packaging/THIRD_PARTY_NOTICES.md).*
