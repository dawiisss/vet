use std::collections::BTreeMap;

/// 24-bit RGB colour token independent of any UI renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn from_u32(hex: u32) -> Self {
        Self {
            r: ((hex >> 16) & 0xff) as u8,
            g: ((hex >> 8) & 0xff) as u8,
            b: (hex & 0xff) as u8,
        }
    }

    pub fn from_hex(input: &str) -> Result<Self, String> {
        let trimmed = input.trim();
        let raw = trimmed
            .strip_prefix('#')
            .ok_or_else(|| format!("expected #RRGGBB hex colour, got '{trimmed}'"))?;
        if raw.len() != 6 || !raw.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("expected #RRGGBB hex colour, got '{trimmed}'"));
        }
        let val =
            u32::from_str_radix(raw, 16).map_err(|_| format!("invalid hex colour '{trimmed}'"))?;
        Ok(Self::from_u32(val))
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// Relative luminance heuristic in [0.0, 1.0].
    pub fn luminance(self) -> f32 {
        (0.2126 * f32::from(self.r) + 0.7152 * f32::from(self.g) + 0.0722 * f32::from(self.b))
            / 255.0
    }

    pub fn is_light(self) -> bool {
        self.luminance() > 0.5
    }

    /// Linearly blend `self` toward `other` by `t` in [0.0, 1.0].
    pub fn blend(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let inv = 1.0 - t;
        Self {
            r: (f32::from(self.r) * inv + f32::from(other.r) * t).round() as u8,
            g: (f32::from(self.g) * inv + f32::from(other.g) * t).round() as u8,
            b: (f32::from(self.b) * inv + f32::from(other.b) * t).round() as u8,
        }
    }
}

/// Canonical 22 colour token names matching Vet's theme schema.
pub const REQUIRED_COLOR_KEYS: [&str; 22] = [
    "background",
    "foreground",
    "accent",
    "cursor",
    "cursorAccent",
    "selection",
    "black",
    "red",
    "green",
    "yellow",
    "blue",
    "magenta",
    "cyan",
    "white",
    "brightBlack",
    "brightRed",
    "brightGreen",
    "brightYellow",
    "brightBlue",
    "brightMagenta",
    "brightCyan",
    "brightWhite",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemePalette {
    pub background: RgbColor,
    pub foreground: RgbColor,
    pub accent: RgbColor,
    pub cursor: RgbColor,
    pub cursor_accent: RgbColor,
    pub selection: RgbColor,
    pub ansi: [RgbColor; 16],
}

impl ThemePalette {
    pub fn is_light(&self) -> bool {
        self.background.is_light()
    }

    /// Secondary chrome surface (headers, status bars, editor background).
    pub fn mantle(&self) -> RgbColor {
        if self.is_light() {
            self.background.blend(RgbColor::new(0, 0, 0), 0.04)
        } else {
            self.background.blend(RgbColor::new(0, 0, 0), 0.18)
        }
    }

    /// Deepest chrome strip (tab bar backdrop, gutter).
    pub fn crust(&self) -> RgbColor {
        if self.is_light() {
            self.background.blend(RgbColor::new(0, 0, 0), 0.08)
        } else {
            self.background.blend(RgbColor::new(0, 0, 0), 0.34)
        }
    }

    /// Subtle elevated surface (active editor line, hovered button).
    pub fn surface(&self) -> RgbColor {
        self.background.blend(self.foreground, 0.07)
    }

    /// Divider and inactive pane border colour.
    pub fn border(&self) -> RgbColor {
        self.background.blend(self.foreground, 0.16)
    }

    /// Muted secondary label / comment colour.
    pub fn muted(&self) -> RgbColor {
        self.background
            .blend(self.foreground, if self.is_light() { 0.79 } else { 0.70 })
    }

    /// Resolve an alacritty / xterm palette index (0..=268) against this theme.
    pub fn term_color(&self, index: usize) -> RgbColor {
        match index {
            0..=15 => self.ansi[index],
            16..=231 => {
                let i = index - 16;
                let c = |value: usize| [0, 95, 135, 175, 215, 255][value % 6];
                RgbColor::new(c(i / 36), c(i / 6), c(i))
            }
            232..=255 => {
                let v = ((index - 232) * 10 + 8) as u8;
                RgbColor::new(v, v, v)
            }
            257 | 268 => self.background,
            258 => self.cursor,
            259..=266 => self.ansi[index - 259],
            _ => self.foreground,
        }
    }

    pub fn get_token(&self, key: &str) -> Option<RgbColor> {
        Some(match key {
            "background" => self.background,
            "foreground" => self.foreground,
            "accent" => self.accent,
            "cursor" => self.cursor,
            "cursorAccent" => self.cursor_accent,
            "selection" => self.selection,
            "black" => self.ansi[0],
            "red" => self.ansi[1],
            "green" => self.ansi[2],
            "yellow" => self.ansi[3],
            "blue" => self.ansi[4],
            "magenta" => self.ansi[5],
            "cyan" => self.ansi[6],
            "white" => self.ansi[7],
            "brightBlack" => self.ansi[8],
            "brightRed" => self.ansi[9],
            "brightGreen" => self.ansi[10],
            "brightYellow" => self.ansi[11],
            "brightBlue" => self.ansi[12],
            "brightMagenta" => self.ansi[13],
            "brightCyan" => self.ansi[14],
            "brightWhite" => self.ansi[15],
            _ => return None,
        })
    }

    pub fn set_token(&mut self, key: &str, color: RgbColor) -> bool {
        match key {
            "background" => self.background = color,
            "foreground" => self.foreground = color,
            "accent" => self.accent = color,
            "cursor" => self.cursor = color,
            "cursorAccent" => self.cursor_accent = color,
            "selection" => self.selection = color,
            "black" => self.ansi[0] = color,
            "red" => self.ansi[1] = color,
            "green" => self.ansi[2] = color,
            "yellow" => self.ansi[3] = color,
            "blue" => self.ansi[4] = color,
            "magenta" => self.ansi[5] = color,
            "cyan" => self.ansi[6] = color,
            "white" => self.ansi[7] = color,
            "brightBlack" => self.ansi[8] = color,
            "brightRed" => self.ansi[9] = color,
            "brightGreen" => self.ansi[10] = color,
            "brightYellow" => self.ansi[11] = color,
            "brightBlue" => self.ansi[12] = color,
            "brightMagenta" => self.ansi[13] = color,
            "brightCyan" => self.ansi[14] = color,
            "brightWhite" => self.ansi[15] = color,
            _ => return false,
        }
        true
    }

    pub fn to_hex_map(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for key in REQUIRED_COLOR_KEYS {
            if let Some(c) = self.get_token(key) {
                out.insert(key.to_owned(), c.to_hex());
            }
        }
        out
    }

    pub fn from_hex_map(map: &BTreeMap<String, String>) -> Result<Self, String> {
        let parse = |key: &str| -> Result<RgbColor, String> {
            let raw = map
                .get(key)
                .ok_or_else(|| format!("missing required theme colour '{key}'"))?;
            RgbColor::from_hex(raw)
        };
        Ok(Self {
            background: parse("background")?,
            foreground: parse("foreground")?,
            accent: parse("accent")?,
            cursor: parse("cursor")?,
            cursor_accent: parse("cursorAccent")?,
            selection: parse("selection")?,
            ansi: [
                parse("black")?,
                parse("red")?,
                parse("green")?,
                parse("yellow")?,
                parse("blue")?,
                parse("magenta")?,
                parse("cyan")?,
                parse("white")?,
                parse("brightBlack")?,
                parse("brightRed")?,
                parse("brightGreen")?,
                parse("brightYellow")?,
                parse("brightBlue")?,
                parse("brightMagenta")?,
                parse("brightCyan")?,
                parse("brightWhite")?,
            ],
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BuiltinTheme {
    pub id: &'static str,
    pub label: &'static str,
    pub palette: ThemePalette,
}

pub const DEFAULT_THEME_ID: &str = "catppuccin-mocha";

pub const BUILTIN_THEMES: [BuiltinTheme; 20] = [
    BuiltinTheme {
        id: "catppuccin-mocha",
        label: "Catppuccin Mocha",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x1e1e2e),
            foreground: RgbColor::from_u32(0xcdd6f4),
            accent: RgbColor::from_u32(0xcba6f7),
            cursor: RgbColor::from_u32(0xf5e0dc),
            cursor_accent: RgbColor::from_u32(0x1e1e2e),
            selection: RgbColor::from_u32(0x585b70),
            ansi: [
                RgbColor::from_u32(0x45475a),
                RgbColor::from_u32(0xf38ba8),
                RgbColor::from_u32(0xa6e3a1),
                RgbColor::from_u32(0xf9e2af),
                RgbColor::from_u32(0x89b4fa),
                RgbColor::from_u32(0xf5c2e7),
                RgbColor::from_u32(0x94e2d5),
                RgbColor::from_u32(0xbac2de),
                RgbColor::from_u32(0x585b70),
                RgbColor::from_u32(0xf38ba8),
                RgbColor::from_u32(0xa6e3a1),
                RgbColor::from_u32(0xf9e2af),
                RgbColor::from_u32(0x89b4fa),
                RgbColor::from_u32(0xf5c2e7),
                RgbColor::from_u32(0x94e2d5),
                RgbColor::from_u32(0xa6adc8),
            ],
        },
    },
    BuiltinTheme {
        id: "nord",
        label: "Nord",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x2e3440),
            foreground: RgbColor::from_u32(0xd8dee9),
            accent: RgbColor::from_u32(0x88c0d0),
            cursor: RgbColor::from_u32(0xd8dee9),
            cursor_accent: RgbColor::from_u32(0x2e3440),
            selection: RgbColor::from_u32(0x4c566a),
            ansi: [
                RgbColor::from_u32(0x3b4252),
                RgbColor::from_u32(0xbf616a),
                RgbColor::from_u32(0xa3be8c),
                RgbColor::from_u32(0xebcb8b),
                RgbColor::from_u32(0x81a1c1),
                RgbColor::from_u32(0xb48ead),
                RgbColor::from_u32(0x88c0d0),
                RgbColor::from_u32(0xe5e9f0),
                RgbColor::from_u32(0x4c566a),
                RgbColor::from_u32(0xbf616a),
                RgbColor::from_u32(0xa3be8c),
                RgbColor::from_u32(0xebcb8b),
                RgbColor::from_u32(0x81a1c1),
                RgbColor::from_u32(0xb48ead),
                RgbColor::from_u32(0x8fbcbb),
                RgbColor::from_u32(0xeceff4),
            ],
        },
    },
    BuiltinTheme {
        id: "dracula",
        label: "Dracula",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x282a36),
            foreground: RgbColor::from_u32(0xf8f8f2),
            accent: RgbColor::from_u32(0xbd93f9),
            cursor: RgbColor::from_u32(0xf8f8f2),
            cursor_accent: RgbColor::from_u32(0x282a36),
            selection: RgbColor::from_u32(0x44475a),
            ansi: [
                RgbColor::from_u32(0x21222c),
                RgbColor::from_u32(0xff5555),
                RgbColor::from_u32(0x50fa7b),
                RgbColor::from_u32(0xf1fa8c),
                RgbColor::from_u32(0xbd93f9),
                RgbColor::from_u32(0xff79c6),
                RgbColor::from_u32(0x8be9fd),
                RgbColor::from_u32(0xf8f8f2),
                RgbColor::from_u32(0x6272a4),
                RgbColor::from_u32(0xff6e6e),
                RgbColor::from_u32(0x69ff94),
                RgbColor::from_u32(0xffffa5),
                RgbColor::from_u32(0xd6acff),
                RgbColor::from_u32(0xff92df),
                RgbColor::from_u32(0xa4ffff),
                RgbColor::from_u32(0xffffff),
            ],
        },
    },
    BuiltinTheme {
        id: "onedark",
        label: "One Dark",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x282c34),
            foreground: RgbColor::from_u32(0xabb2bf),
            accent: RgbColor::from_u32(0x61afef),
            cursor: RgbColor::from_u32(0x528bff),
            cursor_accent: RgbColor::from_u32(0x282c34),
            selection: RgbColor::from_u32(0x3e4451),
            ansi: [
                RgbColor::from_u32(0x282c34),
                RgbColor::from_u32(0xe06c75),
                RgbColor::from_u32(0x98c379),
                RgbColor::from_u32(0xd19a66),
                RgbColor::from_u32(0x61afef),
                RgbColor::from_u32(0xc678dd),
                RgbColor::from_u32(0x56b6c2),
                RgbColor::from_u32(0xabb2bf),
                RgbColor::from_u32(0x5c6370),
                RgbColor::from_u32(0xe06c75),
                RgbColor::from_u32(0x98c379),
                RgbColor::from_u32(0xd19a66),
                RgbColor::from_u32(0x61afef),
                RgbColor::from_u32(0xc678dd),
                RgbColor::from_u32(0x56b6c2),
                RgbColor::from_u32(0xffffff),
            ],
        },
    },
    BuiltinTheme {
        id: "monokai",
        label: "Monokai",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x272822),
            foreground: RgbColor::from_u32(0xf8f8f2),
            accent: RgbColor::from_u32(0xf92672),
            cursor: RgbColor::from_u32(0xf8f8f0),
            cursor_accent: RgbColor::from_u32(0x272822),
            selection: RgbColor::from_u32(0x49483e),
            ansi: [
                RgbColor::from_u32(0x272822),
                RgbColor::from_u32(0xf92672),
                RgbColor::from_u32(0xa6e22e),
                RgbColor::from_u32(0xf4bf75),
                RgbColor::from_u32(0x66d9ef),
                RgbColor::from_u32(0xae81ff),
                RgbColor::from_u32(0xa1efe4),
                RgbColor::from_u32(0xf8f8f2),
                RgbColor::from_u32(0x75715e),
                RgbColor::from_u32(0xf92672),
                RgbColor::from_u32(0xa6e22e),
                RgbColor::from_u32(0xf4bf75),
                RgbColor::from_u32(0x66d9ef),
                RgbColor::from_u32(0xae81ff),
                RgbColor::from_u32(0xa1efe4),
                RgbColor::from_u32(0xf9f8f5),
            ],
        },
    },
    BuiltinTheme {
        id: "tokyo-night",
        label: "Tokyo Night",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x1a1b26),
            foreground: RgbColor::from_u32(0xc0caf5),
            accent: RgbColor::from_u32(0x7aa2f7),
            cursor: RgbColor::from_u32(0xc0caf5),
            cursor_accent: RgbColor::from_u32(0x1a1b26),
            selection: RgbColor::from_u32(0x283457),
            ansi: [
                RgbColor::from_u32(0x15161e),
                RgbColor::from_u32(0xf7768e),
                RgbColor::from_u32(0x9ece6a),
                RgbColor::from_u32(0xe0af68),
                RgbColor::from_u32(0x7aa2f7),
                RgbColor::from_u32(0xbb9af7),
                RgbColor::from_u32(0x7dcfff),
                RgbColor::from_u32(0xa9b1d6),
                RgbColor::from_u32(0x414868),
                RgbColor::from_u32(0xf7768e),
                RgbColor::from_u32(0x9ece6a),
                RgbColor::from_u32(0xe0af68),
                RgbColor::from_u32(0x7aa2f7),
                RgbColor::from_u32(0xbb9af7),
                RgbColor::from_u32(0x7dcfff),
                RgbColor::from_u32(0xc0caf5),
            ],
        },
    },
    BuiltinTheme {
        id: "solarized-dark",
        label: "Solarized Dark",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x002b36),
            foreground: RgbColor::from_u32(0x839496),
            accent: RgbColor::from_u32(0x268bd2),
            cursor: RgbColor::from_u32(0x839496),
            cursor_accent: RgbColor::from_u32(0x002b36),
            selection: RgbColor::from_u32(0x073642),
            ansi: [
                RgbColor::from_u32(0x073642),
                RgbColor::from_u32(0xdc322f),
                RgbColor::from_u32(0x859900),
                RgbColor::from_u32(0xb58900),
                RgbColor::from_u32(0x268bd2),
                RgbColor::from_u32(0xd33682),
                RgbColor::from_u32(0x2aa198),
                RgbColor::from_u32(0xeee8d5),
                RgbColor::from_u32(0x002b36),
                RgbColor::from_u32(0xcb4b16),
                RgbColor::from_u32(0x586e75),
                RgbColor::from_u32(0x657b83),
                RgbColor::from_u32(0x839496),
                RgbColor::from_u32(0x6c71c4),
                RgbColor::from_u32(0x93a1a1),
                RgbColor::from_u32(0xfdf6e3),
            ],
        },
    },
    BuiltinTheme {
        id: "gruvbox-dark",
        label: "Gruvbox Dark",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x282828),
            foreground: RgbColor::from_u32(0xebdbb2),
            accent: RgbColor::from_u32(0xd65d0e),
            cursor: RgbColor::from_u32(0xa89984),
            cursor_accent: RgbColor::from_u32(0x282828),
            selection: RgbColor::from_u32(0x504945),
            ansi: [
                RgbColor::from_u32(0x282828),
                RgbColor::from_u32(0xcc241d),
                RgbColor::from_u32(0x98971a),
                RgbColor::from_u32(0xd79921),
                RgbColor::from_u32(0x458588),
                RgbColor::from_u32(0xb16286),
                RgbColor::from_u32(0x689d6a),
                RgbColor::from_u32(0xa89984),
                RgbColor::from_u32(0x928374),
                RgbColor::from_u32(0xfb4934),
                RgbColor::from_u32(0xb8bb26),
                RgbColor::from_u32(0xfabd2f),
                RgbColor::from_u32(0x83a598),
                RgbColor::from_u32(0xd3869b),
                RgbColor::from_u32(0x8ec07c),
                RgbColor::from_u32(0xebdbb2),
            ],
        },
    },
    BuiltinTheme {
        id: "rose-pine",
        label: "Rosé Pine",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x191724),
            foreground: RgbColor::from_u32(0xe0def4),
            accent: RgbColor::from_u32(0xebbcba),
            cursor: RgbColor::from_u32(0x555169),
            cursor_accent: RgbColor::from_u32(0x191724),
            selection: RgbColor::from_u32(0x2a2837),
            ansi: [
                RgbColor::from_u32(0x26233a),
                RgbColor::from_u32(0xeb6f92),
                RgbColor::from_u32(0x31748f),
                RgbColor::from_u32(0xf6c177),
                RgbColor::from_u32(0x9ccfd8),
                RgbColor::from_u32(0xc4a7e7),
                RgbColor::from_u32(0xebbcba),
                RgbColor::from_u32(0xe0def4),
                RgbColor::from_u32(0x6e6a86),
                RgbColor::from_u32(0xeb6f92),
                RgbColor::from_u32(0x31748f),
                RgbColor::from_u32(0xf6c177),
                RgbColor::from_u32(0x9ccfd8),
                RgbColor::from_u32(0xc4a7e7),
                RgbColor::from_u32(0xebbcba),
                RgbColor::from_u32(0xe0def4),
            ],
        },
    },
    BuiltinTheme {
        id: "github-dark",
        label: "GitHub Dark",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x0d1117),
            foreground: RgbColor::from_u32(0xc9d1d9),
            accent: RgbColor::from_u32(0x58a6ff),
            cursor: RgbColor::from_u32(0xc9d1d9),
            cursor_accent: RgbColor::from_u32(0x0d1117),
            selection: RgbColor::from_u32(0x1f6feb),
            ansi: [
                RgbColor::from_u32(0x161b22),
                RgbColor::from_u32(0xff7b72),
                RgbColor::from_u32(0x7ee787),
                RgbColor::from_u32(0xd29922),
                RgbColor::from_u32(0x58a6ff),
                RgbColor::from_u32(0xbc8cff),
                RgbColor::from_u32(0x39c5cf),
                RgbColor::from_u32(0xd1d5db),
                RgbColor::from_u32(0x484f58),
                RgbColor::from_u32(0xff7b72),
                RgbColor::from_u32(0x7ee787),
                RgbColor::from_u32(0xd29922),
                RgbColor::from_u32(0x58a6ff),
                RgbColor::from_u32(0xbc8cff),
                RgbColor::from_u32(0x39c5cf),
                RgbColor::from_u32(0xffffff),
            ],
        },
    },
    BuiltinTheme {
        id: "catppuccin-latte",
        label: "Catppuccin Latte",
        palette: ThemePalette {
            background: RgbColor::from_u32(0xeff1f5),
            foreground: RgbColor::from_u32(0x4c4f69),
            accent: RgbColor::from_u32(0x8839ef),
            cursor: RgbColor::from_u32(0xdc8a78),
            cursor_accent: RgbColor::from_u32(0xeff1f5),
            selection: RgbColor::from_u32(0xacb0be),
            ansi: [
                RgbColor::from_u32(0x5c5f77),
                RgbColor::from_u32(0xd20f39),
                RgbColor::from_u32(0x40a02b),
                RgbColor::from_u32(0xdf8e1d),
                RgbColor::from_u32(0x1e66f5),
                RgbColor::from_u32(0xea76cb),
                RgbColor::from_u32(0x179299),
                RgbColor::from_u32(0xacb0be),
                RgbColor::from_u32(0x6c6f85),
                RgbColor::from_u32(0xd20f39),
                RgbColor::from_u32(0x40a02b),
                RgbColor::from_u32(0xdf8e1d),
                RgbColor::from_u32(0x1e66f5),
                RgbColor::from_u32(0xea76cb),
                RgbColor::from_u32(0x179299),
                RgbColor::from_u32(0x4c4f69),
            ],
        },
    },
    BuiltinTheme {
        id: "catppuccin-macchiato",
        label: "Catppuccin Macchiato",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x24273a),
            foreground: RgbColor::from_u32(0xcad3f5),
            accent: RgbColor::from_u32(0xc6a0f6),
            cursor: RgbColor::from_u32(0xf4dbd6),
            cursor_accent: RgbColor::from_u32(0x24273a),
            selection: RgbColor::from_u32(0x5b6078),
            ansi: [
                RgbColor::from_u32(0x494d64),
                RgbColor::from_u32(0xed8796),
                RgbColor::from_u32(0xa6da95),
                RgbColor::from_u32(0xeed49f),
                RgbColor::from_u32(0x8aadf4),
                RgbColor::from_u32(0xf5bde6),
                RgbColor::from_u32(0x8bd5ca),
                RgbColor::from_u32(0xb8c0e0),
                RgbColor::from_u32(0x5b6078),
                RgbColor::from_u32(0xed8796),
                RgbColor::from_u32(0xa6da95),
                RgbColor::from_u32(0xeed49f),
                RgbColor::from_u32(0x8aadf4),
                RgbColor::from_u32(0xf5bde6),
                RgbColor::from_u32(0x8bd5ca),
                RgbColor::from_u32(0xa5adcb),
            ],
        },
    },
    BuiltinTheme {
        id: "catppuccin-frappe",
        label: "Catppuccin Frappé",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x303446),
            foreground: RgbColor::from_u32(0xc6d0f5),
            accent: RgbColor::from_u32(0xca9ee6),
            cursor: RgbColor::from_u32(0xf2d5cf),
            cursor_accent: RgbColor::from_u32(0x303446),
            selection: RgbColor::from_u32(0x51576d),
            ansi: [
                RgbColor::from_u32(0x414559),
                RgbColor::from_u32(0xe78284),
                RgbColor::from_u32(0xa6d189),
                RgbColor::from_u32(0xe5c890),
                RgbColor::from_u32(0x8caaee),
                RgbColor::from_u32(0xf4b8e4),
                RgbColor::from_u32(0x81c8be),
                RgbColor::from_u32(0xb5bfe2),
                RgbColor::from_u32(0x51576d),
                RgbColor::from_u32(0xe78284),
                RgbColor::from_u32(0xa6d189),
                RgbColor::from_u32(0xe5c890),
                RgbColor::from_u32(0x8caaee),
                RgbColor::from_u32(0xf4b8e4),
                RgbColor::from_u32(0x81c8be),
                RgbColor::from_u32(0xa5adce),
            ],
        },
    },
    BuiltinTheme {
        id: "rose-pine-moon",
        label: "Rosé Pine Moon",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x232136),
            foreground: RgbColor::from_u32(0xe0def4),
            accent: RgbColor::from_u32(0xea9a97),
            cursor: RgbColor::from_u32(0x56526e),
            cursor_accent: RgbColor::from_u32(0x232136),
            selection: RgbColor::from_u32(0x3a3551),
            ansi: [
                RgbColor::from_u32(0x2a273f),
                RgbColor::from_u32(0xeb6f92),
                RgbColor::from_u32(0x3e8fb0),
                RgbColor::from_u32(0xf6c177),
                RgbColor::from_u32(0x9ccfd8),
                RgbColor::from_u32(0xc4a7e7),
                RgbColor::from_u32(0xea9a97),
                RgbColor::from_u32(0xe0def4),
                RgbColor::from_u32(0x817c9c),
                RgbColor::from_u32(0xeb6f92),
                RgbColor::from_u32(0x3e8fb0),
                RgbColor::from_u32(0xf6c177),
                RgbColor::from_u32(0x9ccfd8),
                RgbColor::from_u32(0xc4a7e7),
                RgbColor::from_u32(0xea9a97),
                RgbColor::from_u32(0xe0def4),
            ],
        },
    },
    BuiltinTheme {
        id: "rose-pine-dawn",
        label: "Rosé Pine Dawn",
        palette: ThemePalette {
            background: RgbColor::from_u32(0xfaf4ed),
            foreground: RgbColor::from_u32(0x575279),
            accent: RgbColor::from_u32(0xd7827e),
            cursor: RgbColor::from_u32(0x907aa9),
            cursor_accent: RgbColor::from_u32(0xfaf4ed),
            selection: RgbColor::from_u32(0xf2e9e1),
            ansi: [
                RgbColor::from_u32(0xf2e9e1),
                RgbColor::from_u32(0xb75566),
                RgbColor::from_u32(0x286983),
                RgbColor::from_u32(0xea9d34),
                RgbColor::from_u32(0x56949f),
                RgbColor::from_u32(0x907aa9),
                RgbColor::from_u32(0xd7827e),
                RgbColor::from_u32(0x575279),
                RgbColor::from_u32(0x797593),
                RgbColor::from_u32(0xb75566),
                RgbColor::from_u32(0x286983),
                RgbColor::from_u32(0xea9d34),
                RgbColor::from_u32(0x56949f),
                RgbColor::from_u32(0x907aa9),
                RgbColor::from_u32(0xd7827e),
                RgbColor::from_u32(0x575279),
            ],
        },
    },
    BuiltinTheme {
        id: "everforest-dark",
        label: "Everforest Dark",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x2b3339),
            foreground: RgbColor::from_u32(0xd3c6aa),
            accent: RgbColor::from_u32(0xdbbc7f),
            cursor: RgbColor::from_u32(0xd3c6aa),
            cursor_accent: RgbColor::from_u32(0x2b3339),
            selection: RgbColor::from_u32(0x503945),
            ansi: [
                RgbColor::from_u32(0x323c41),
                RgbColor::from_u32(0xe67e80),
                RgbColor::from_u32(0xa7c080),
                RgbColor::from_u32(0xdbbc7f),
                RgbColor::from_u32(0x7fbbb3),
                RgbColor::from_u32(0xd699b6),
                RgbColor::from_u32(0x83c092),
                RgbColor::from_u32(0xd3c6aa),
                RgbColor::from_u32(0x5c6a72),
                RgbColor::from_u32(0xf85552),
                RgbColor::from_u32(0x8da101),
                RgbColor::from_u32(0xdfa000),
                RgbColor::from_u32(0x3a94c5),
                RgbColor::from_u32(0xdf69ba),
                RgbColor::from_u32(0x35a77f),
                RgbColor::from_u32(0xdfd7c5),
            ],
        },
    },
    BuiltinTheme {
        id: "synthwave-84",
        label: "SynthWave 84",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x262335),
            foreground: RgbColor::from_u32(0xffffff),
            accent: RgbColor::from_u32(0xfe4450),
            cursor: RgbColor::from_u32(0xf92aad),
            cursor_accent: RgbColor::from_u32(0x262335),
            selection: RgbColor::from_u32(0x35264a),
            ansi: [
                RgbColor::from_u32(0x241b2f),
                RgbColor::from_u32(0xfe4450),
                RgbColor::from_u32(0x72f1b8),
                RgbColor::from_u32(0xfede5d),
                RgbColor::from_u32(0x36f9f6),
                RgbColor::from_u32(0xf92aad),
                RgbColor::from_u32(0x36f9f6),
                RgbColor::from_u32(0xb3b1b5),
                RgbColor::from_u32(0x4c3e5c),
                RgbColor::from_u32(0xfe4450),
                RgbColor::from_u32(0x72f1b8),
                RgbColor::from_u32(0xfede5d),
                RgbColor::from_u32(0x36f9f6),
                RgbColor::from_u32(0xf92aad),
                RgbColor::from_u32(0x36f9f6),
                RgbColor::from_u32(0xffffff),
            ],
        },
    },
    BuiltinTheme {
        id: "monokai-pro",
        label: "Monokai Pro",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x2d2a2e),
            foreground: RgbColor::from_u32(0xfcfcfa),
            accent: RgbColor::from_u32(0xffd866),
            cursor: RgbColor::from_u32(0xfcfcfa),
            cursor_accent: RgbColor::from_u32(0x2d2a2e),
            selection: RgbColor::from_u32(0x403e41),
            ansi: [
                RgbColor::from_u32(0x403e41),
                RgbColor::from_u32(0xff6188),
                RgbColor::from_u32(0xa9dc76),
                RgbColor::from_u32(0xffd866),
                RgbColor::from_u32(0xfc9867),
                RgbColor::from_u32(0xab9df2),
                RgbColor::from_u32(0x78dce8),
                RgbColor::from_u32(0xfcfcfa),
                RgbColor::from_u32(0x727072),
                RgbColor::from_u32(0xff6188),
                RgbColor::from_u32(0xa9dc76),
                RgbColor::from_u32(0xffd866),
                RgbColor::from_u32(0xfc9867),
                RgbColor::from_u32(0xab9df2),
                RgbColor::from_u32(0x78dce8),
                RgbColor::from_u32(0xfcfcfa),
            ],
        },
    },
    BuiltinTheme {
        id: "night-owl",
        label: "Night Owl",
        palette: ThemePalette {
            background: RgbColor::from_u32(0x011627),
            foreground: RgbColor::from_u32(0xd6deeb),
            accent: RgbColor::from_u32(0x7fdbca),
            cursor: RgbColor::from_u32(0x80a4c2),
            cursor_accent: RgbColor::from_u32(0x011627),
            selection: RgbColor::from_u32(0x1d3b53),
            ansi: [
                RgbColor::from_u32(0x01111d),
                RgbColor::from_u32(0xef5350),
                RgbColor::from_u32(0x22da6e),
                RgbColor::from_u32(0xaddb67),
                RgbColor::from_u32(0x82aaff),
                RgbColor::from_u32(0xc792ea),
                RgbColor::from_u32(0x7fdbca),
                RgbColor::from_u32(0xd6deeb),
                RgbColor::from_u32(0x5f7e97),
                RgbColor::from_u32(0xef5350),
                RgbColor::from_u32(0x22da6e),
                RgbColor::from_u32(0xaddb67),
                RgbColor::from_u32(0x82aaff),
                RgbColor::from_u32(0xc792ea),
                RgbColor::from_u32(0x7fdbca),
                RgbColor::from_u32(0xffffff),
            ],
        },
    },
    BuiltinTheme {
        id: "github-light",
        label: "GitHub Light",
        palette: ThemePalette {
            background: RgbColor::from_u32(0xffffff),
            foreground: RgbColor::from_u32(0x24292f),
            accent: RgbColor::from_u32(0x0969da),
            cursor: RgbColor::from_u32(0x24292f),
            cursor_accent: RgbColor::from_u32(0xffffff),
            selection: RgbColor::from_u32(0xadd6ff),
            ansi: [
                RgbColor::from_u32(0x24292f),
                RgbColor::from_u32(0xcf222e),
                RgbColor::from_u32(0x1a7f37),
                RgbColor::from_u32(0x9a6700),
                RgbColor::from_u32(0x0969da),
                RgbColor::from_u32(0x8250df),
                RgbColor::from_u32(0x1f883d),
                RgbColor::from_u32(0x6e7781),
                RgbColor::from_u32(0x57606a),
                RgbColor::from_u32(0xcf222e),
                RgbColor::from_u32(0x1a7f37),
                RgbColor::from_u32(0x9a6700),
                RgbColor::from_u32(0x0969da),
                RgbColor::from_u32(0x8250df),
                RgbColor::from_u32(0x1f883d),
                RgbColor::from_u32(0x24292f),
            ],
        },
    },
];

pub fn builtin_theme(id: &str) -> Option<&'static BuiltinTheme> {
    BUILTIN_THEMES.iter().find(|t| t.id == id)
}

pub fn default_palette() -> ThemePalette {
    BUILTIN_THEMES[0].palette
}

pub fn resolve_theme(id: &str, custom: &BTreeMap<String, ThemePalette>) -> ThemePalette {
    if let Some(palette) = custom.get(id) {
        return *palette;
    }
    if let Some(builtin) = builtin_theme(id) {
        return builtin.palette;
    }
    default_palette()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_twenty_builtin_themes_have_valid_roundtrip_tokens() {
        assert_eq!(BUILTIN_THEMES.len(), 20);
        assert_eq!(BUILTIN_THEMES[0].id, DEFAULT_THEME_ID);
        for theme in BUILTIN_THEMES {
            let map = theme.palette.to_hex_map();
            assert_eq!(map.len(), REQUIRED_COLOR_KEYS.len(), "{}", theme.id);
            for key in REQUIRED_COLOR_KEYS {
                let hex = map.get(key).expect(key);
                assert!(
                    hex.starts_with('#') && hex.len() == 7,
                    "{} {key} {hex}",
                    theme.id
                );
            }
            let reparsed = ThemePalette::from_hex_map(&map).unwrap();
            assert_eq!(reparsed, theme.palette, "{}", theme.id);
        }
    }

    #[test]
    fn light_and_dark_themes_classify_accurately() {
        for light_id in ["catppuccin-latte", "rose-pine-dawn", "github-light"] {
            assert!(
                builtin_theme(light_id).unwrap().palette.is_light(),
                "{light_id}"
            );
        }
        for dark_id in [
            "catppuccin-mocha",
            "nord",
            "dracula",
            "tokyo-night",
            "github-dark",
        ] {
            assert!(
                !builtin_theme(dark_id).unwrap().palette.is_light(),
                "{dark_id}"
            );
        }
    }

    #[test]
    fn custom_theme_resolution_and_validation() {
        let mut custom = BTreeMap::new();
        let mut mine = default_palette();
        mine.accent = RgbColor::from_hex("#ff8800").unwrap();
        custom.insert("my-custom".to_owned(), mine);

        assert_eq!(resolve_theme("my-custom", &custom), mine);
        assert_eq!(
            resolve_theme("nord", &custom),
            builtin_theme("nord").unwrap().palette
        );
        assert_eq!(resolve_theme("nonexistent", &custom), default_palette());
        assert!(RgbColor::from_hex("not-hex").is_err());
        assert!(RgbColor::from_hex("#12345").is_err());
    }
}
