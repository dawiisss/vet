use crate::json5;
use std::{
    collections::{BTreeMap, hash_map::DefaultHasher},
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    time::SystemTime,
};
use vet_core::{DEFAULT_THEME_ID, REQUIRED_COLOR_KEYS, ThemePalette, resolve_theme};

const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorPreference {
    #[default]
    Block,
    Beam,
    Underline,
}

impl CursorPreference {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Beam => "bar",
            Self::Underline => "underline",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "block" => Some(Self::Block),
            "bar" | "beam" => Some(Self::Beam),
            "underline" => Some(Self::Underline),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RendererPreference {
    #[default]
    Auto,
    Wgpu,
    TinySkia,
}

impl RendererPreference {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Wgpu => "wgpu",
            Self::TinySkia => "tiny-skia",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "wgpu" | "gpu" => Some(Self::Wgpu),
            "tiny-skia" | "software" => Some(Self::TinySkia),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabBarPosition {
    #[default]
    Top,
    Left,
    Right,
}

impl TabBarPosition {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "top" => Some(Self::Top),
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            _ => None,
        }
    }
}

pub const ALL_SIDEBAR_PANELS: [&str; 12] = [
    "workspace",
    "search",
    "git",
    "profiles",
    "scripts",
    "docker",
    "ports",
    "system",
    "snippets",
    "clipboard",
    "connections",
    "history",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SidebarPlacement {
    Left,
    #[default]
    Right,
}

impl SidebarPlacement {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            _ => None,
        }
    }
}

/// How editors open when opening a local or remote file (matches Electron `editorMode` plus `window`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditorOpenMode {
    #[default]
    Split,
    Tab,
    Modal,
    Window,
}

impl EditorOpenMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Split => "split",
            Self::Tab => "tab",
            Self::Modal => "modal",
            Self::Window => "window",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "split" => Some(Self::Split),
            "tab" => Some(Self::Tab),
            "modal" => Some(Self::Modal),
            "window" => Some(Self::Window),
            _ => None,
        }
    }
}

/// How previews (Diff, Clipboard, History, Workspace file preview, SFTP preview) open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreviewOpenMode {
    #[default]
    Inline,
    Modal,
    Split,
    Tab,
    Window,
}

impl PreviewOpenMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Inline => "inline",
            Self::Modal => "modal",
            Self::Split => "split",
            Self::Tab => "tab",
            Self::Window => "window",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "inline" | "sidebar" => Some(Self::Inline),
            "modal" => Some(Self::Modal),
            "split" => Some(Self::Split),
            "tab" => Some(Self::Tab),
            "window" => Some(Self::Window),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppSettings {
    pub theme: String,
    pub custom_themes: BTreeMap<String, ThemePalette>,
    pub font_family: String,
    pub font_size: f32,
    pub opacity: f32,
    pub renderer: RendererPreference,
    pub cursor_style: CursorPreference,
    pub cursor_blink: bool,
    pub max_active_terminals: usize,
    pub tab_bar_position: TabBarPosition,
    pub editor_mode: EditorOpenMode,
    pub preview_mode: PreviewOpenMode,
    pub show_status_bar: bool,
    pub sidebar_open: bool,
    pub sidebar_placement: SidebarPlacement,
    pub sidebar_width: u16,
    pub sidebar_panels_order: Vec<String>,
    pub disabled_sidebar_panels: Vec<String>,
    pub history_logging_enabled: bool,
    pub history_retention_days: u32,
    pub history_max_mb: u32,
    pub clipboard_retention_max: usize,
    pub docker_default_shell: String,
    pub osc52_copy: bool,
    pub terminal_notifications: bool,
    pub editor_word_wrap: bool,
    pub keybindings: BTreeMap<String, String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: DEFAULT_THEME_ID.to_owned(),
            custom_themes: BTreeMap::new(),
            font_family: "monospace".to_owned(),
            font_size: 15.0,
            opacity: 1.0,
            renderer: RendererPreference::Auto,
            cursor_style: CursorPreference::Block,
            cursor_blink: false,
            max_active_terminals: 8,
            tab_bar_position: TabBarPosition::Top,
            editor_mode: EditorOpenMode::Split,
            preview_mode: PreviewOpenMode::Inline,
            show_status_bar: true,
            sidebar_open: false,
            sidebar_placement: SidebarPlacement::Right,
            sidebar_width: 290,
            sidebar_panels_order: ALL_SIDEBAR_PANELS.iter().map(|s| (*s).to_owned()).collect(),
            disabled_sidebar_panels: Vec::new(),
            history_logging_enabled: true,
            history_retention_days: 30,
            history_max_mb: 100,
            clipboard_retention_max: 100,
            docker_default_shell: "/bin/bash".to_owned(),
            osc52_copy: true,
            terminal_notifications: true,
            editor_word_wrap: false,
            keybindings: BTreeMap::new(),
        }
    }
}

impl AppSettings {
    pub fn active_palette(&self) -> ThemePalette {
        resolve_theme(&self.theme, &self.custom_themes)
    }

    pub fn from_json5_str(input: &str) -> Result<Self, String> {
        let root = json5::parse(input)?;
        let obj = root
            .as_object()
            .ok_or_else(|| "config root must be a JSON5 object".to_owned())?;
        let mut settings = Self::default();

        if let Some(v) = obj.get("theme") {
            let name = v
                .as_str()
                .ok_or_else(|| "'theme' must be a string".to_owned())?;
            if !name.trim().is_empty() {
                settings.theme = name.trim().to_owned();
            }
        }
        if let Some(v) = obj.get("fontFamily") {
            let fam = v
                .as_str()
                .ok_or_else(|| "'fontFamily' must be a string".to_owned())?;
            if !fam.trim().is_empty() {
                settings.font_family = fam.trim().to_owned();
            }
        }
        if let Some(v) = obj.get("fontSize") {
            let n = v
                .as_f64()
                .ok_or_else(|| "'fontSize' must be a number".to_owned())?;
            settings.font_size = (n as f32).clamp(9.0, 32.0);
        }
        if let Some(v) = obj.get("opacity") {
            let n = v
                .as_f64()
                .ok_or_else(|| "'opacity' must be a number".to_owned())?;
            settings.opacity = (n as f32).clamp(0.3, 1.0);
        }
        if let Some(v) = obj.get("renderer") {
            let s = v
                .as_str()
                .ok_or_else(|| "'renderer' must be a string".to_owned())?;
            settings.renderer = RendererPreference::from_str_opt(s).ok_or_else(|| {
                format!("unknown renderer '{s}' (expected auto, wgpu, tiny-skia)")
            })?;
        }
        if let Some(v) = obj.get("cursorStyle") {
            let s = v
                .as_str()
                .ok_or_else(|| "'cursorStyle' must be a string".to_owned())?;
            settings.cursor_style = CursorPreference::from_str_opt(s).ok_or_else(|| {
                format!("unknown cursorStyle '{s}' (expected block, bar, underline)")
            })?;
        }
        if let Some(v) = obj.get("cursorBlink") {
            settings.cursor_blink = v
                .as_bool()
                .ok_or_else(|| "'cursorBlink' must be a boolean".to_owned())?;
        }
        if let Some(v) = obj.get("maxActiveTerminals") {
            let n = v
                .as_f64()
                .ok_or_else(|| "'maxActiveTerminals' must be a number".to_owned())?;
            if n < 1.0 || n > 64.0 {
                return Err("'maxActiveTerminals' must be between 1 and 64".to_owned());
            }
            settings.max_active_terminals = n.round() as usize;
        }
        if let Some(v) = obj.get("tabBarPosition") {
            let s = v
                .as_str()
                .ok_or_else(|| "'tabBarPosition' must be a string".to_owned())?;
            settings.tab_bar_position = TabBarPosition::from_str_opt(s).ok_or_else(|| {
                format!("unknown tabBarPosition '{s}' (expected top, left, right)")
            })?;
        }
        if let Some(v) = obj.get("editorMode") {
            let s = v
                .as_str()
                .ok_or_else(|| "'editorMode' must be a string".to_owned())?;
            settings.editor_mode = EditorOpenMode::from_str_opt(s).ok_or_else(|| {
                format!("unknown editorMode '{s}' (expected split, tab, modal, window)")
            })?;
        }
        if let Some(v) = obj.get("previewMode") {
            let s = v
                .as_str()
                .ok_or_else(|| "'previewMode' must be a string".to_owned())?;
            settings.preview_mode = PreviewOpenMode::from_str_opt(s).ok_or_else(|| {
                format!("unknown previewMode '{s}' (expected inline, modal, split, tab, window)")
            })?;
        }
        if let Some(v) = obj.get("showStatusBar") {
            settings.show_status_bar = v
                .as_bool()
                .ok_or_else(|| "'showStatusBar' must be a boolean".to_owned())?;
        }
        if let Some(v) = obj.get("sidebarOpen") {
            settings.sidebar_open = v
                .as_bool()
                .ok_or_else(|| "'sidebarOpen' must be a boolean".to_owned())?;
        }
        if let Some(v) = obj.get("sidebarPlacement") {
            let s = v
                .as_str()
                .ok_or_else(|| "'sidebarPlacement' must be a string".to_owned())?;
            settings.sidebar_placement = SidebarPlacement::from_str_opt(s)
                .ok_or_else(|| format!("unknown sidebarPlacement '{s}' (expected left, right)"))?;
        }
        if let Some(v) = obj.get("sidebarWidth") {
            let n = v
                .as_f64()
                .ok_or_else(|| "'sidebarWidth' must be a number".to_owned())?;
            settings.sidebar_width = (n.round() as u16).clamp(200, 600);
        }
        if let Some(json5::Json5Value::Array(arr)) = obj.get("sidebarPanelsOrder") {
            let mut order = Vec::new();
            for item in arr {
                if let Some(s) = item.as_str()
                    && ALL_SIDEBAR_PANELS.contains(&s)
                    && !order.iter().any(|x| x == s)
                {
                    order.push(s.to_owned());
                }
            }
            for &panel in &ALL_SIDEBAR_PANELS {
                if !order.iter().any(|x| x == panel) {
                    order.push(panel.to_owned());
                }
            }
            settings.sidebar_panels_order = order;
        }
        if let Some(json5::Json5Value::Array(arr)) = obj.get("disabledSidebarPanels") {
            let mut disabled = Vec::new();
            for item in arr {
                if let Some(s) = item.as_str()
                    && ALL_SIDEBAR_PANELS.contains(&s)
                    && !disabled.iter().any(|x| x == s)
                {
                    disabled.push(s.to_owned());
                }
            }
            settings.disabled_sidebar_panels = disabled;
        }
        if let Some(v) = obj.get("historyLoggingEnabled") {
            settings.history_logging_enabled = v
                .as_bool()
                .ok_or_else(|| "'historyLoggingEnabled' must be a boolean".to_owned())?;
        }
        if let Some(v) = obj.get("historyRetentionDays") {
            let n = v
                .as_f64()
                .ok_or_else(|| "'historyRetentionDays' must be a number".to_owned())?;
            settings.history_retention_days = (n.round() as u32).clamp(1, 3650);
        }
        if let Some(v) = obj.get("historyDatabaseLimitMb") {
            let n = v
                .as_f64()
                .ok_or_else(|| "'historyDatabaseLimitMb' must be a number".to_owned())?;
            settings.history_max_mb = (n.round() as u32).clamp(1, 4096);
        }
        if let Some(v) = obj.get("clipboardRetentionMax") {
            let n = v
                .as_f64()
                .ok_or_else(|| "'clipboardRetentionMax' must be a number".to_owned())?;
            settings.clipboard_retention_max = (n.round() as usize).clamp(5, 500);
        }
        if let Some(v) = obj.get("dockerDefaultShell") {
            let s = v
                .as_str()
                .ok_or_else(|| "'dockerDefaultShell' must be a string".to_owned())?
                .trim();
            if !s.is_empty()
                && !s.starts_with('-')
                && !s.chars().any(|c| c.is_control() || c.is_whitespace())
            {
                settings.docker_default_shell = s.to_owned();
            }
        }
        if let Some(v) = obj.get("osc52Copy") {
            settings.osc52_copy = v
                .as_bool()
                .ok_or_else(|| "'osc52Copy' must be a boolean".to_owned())?;
        }
        if let Some(v) = obj.get("terminalNotifications") {
            settings.terminal_notifications = v
                .as_bool()
                .ok_or_else(|| "'terminalNotifications' must be a boolean".to_owned())?;
        }
        if let Some(v) = obj.get("editorWordWrap") {
            settings.editor_word_wrap = v
                .as_bool()
                .ok_or_else(|| "'editorWordWrap' must be a boolean".to_owned())?;
        }
        if let Some(v) = obj.get("customThemes") {
            let map = v
                .as_object()
                .ok_or_else(|| "'customThemes' must be an object".to_owned())?;
            for (name, theme_val) in map {
                let theme_obj = theme_val
                    .as_object()
                    .ok_or_else(|| format!("customThemes.{name} must be an object"))?;
                let mut hex_map = BTreeMap::new();
                for (k, cval) in theme_obj {
                    let s = cval
                        .as_str()
                        .ok_or_else(|| format!("customThemes.{name}.{k} must be a hex string"))?;
                    hex_map.insert(k.clone(), s.to_owned());
                }
                let palette = ThemePalette::from_hex_map(&hex_map)
                    .map_err(|e| format!("customThemes.{name}: {e}"))?;
                settings.custom_themes.insert(name.clone(), palette);
            }
        }
        if let Some(v) = obj.get("keybindings") {
            let map = v
                .as_object()
                .ok_or_else(|| "'keybindings' must be an object".to_owned())?;
            for (combo, action) in map {
                let act = action
                    .as_str()
                    .ok_or_else(|| format!("keybindings.{combo} must be a string"))?;
                settings.keybindings.insert(combo.clone(), act.to_owned());
            }
        }

        Ok(settings)
    }

    pub fn to_json5_string(&self) -> String {
        let mut out = String::new();
        out.push_str("// Vet configuration (JSON5 · hot-reloaded on save)\n{\n");
        out.push_str(&format!(
            "  theme: {},\n",
            json5::escape_string(&self.theme)
        ));
        out.push_str(&format!(
            "  fontFamily: {},\n",
            json5::escape_string(&self.font_family)
        ));
        out.push_str(&format!("  fontSize: {},\n", self.font_size));
        out.push_str(&format!("  opacity: {:.2},\n", self.opacity));
        out.push_str(&format!(
            "  renderer: {},\n",
            json5::escape_string(self.renderer.as_str())
        ));
        out.push_str(&format!(
            "  cursorStyle: {},\n",
            json5::escape_string(self.cursor_style.as_str())
        ));
        out.push_str(&format!("  cursorBlink: {},\n", self.cursor_blink));
        out.push_str(&format!(
            "  maxActiveTerminals: {},\n",
            self.max_active_terminals
        ));
        out.push_str(&format!(
            "  tabBarPosition: {},\n",
            json5::escape_string(self.tab_bar_position.as_str())
        ));
        out.push_str(&format!(
            "  editorMode: {},\n",
            json5::escape_string(self.editor_mode.as_str())
        ));
        out.push_str(&format!(
            "  previewMode: {},\n",
            json5::escape_string(self.preview_mode.as_str())
        ));
        out.push_str(&format!("  showStatusBar: {},\n", self.show_status_bar));
        out.push_str(&format!("  sidebarOpen: {},\n", self.sidebar_open));
        out.push_str(&format!(
            "  sidebarPlacement: {},\n",
            json5::escape_string(self.sidebar_placement.as_str())
        ));
        out.push_str(&format!("  sidebarWidth: {},\n", self.sidebar_width));
        let order_items: Vec<String> = self
            .sidebar_panels_order
            .iter()
            .map(|s| json5::escape_string(s))
            .collect();
        out.push_str(&format!(
            "  sidebarPanelsOrder: [{}],\n",
            order_items.join(", ")
        ));
        let disabled_items: Vec<String> = self
            .disabled_sidebar_panels
            .iter()
            .map(|s| json5::escape_string(s))
            .collect();
        out.push_str(&format!(
            "  disabledSidebarPanels: [{}],\n",
            disabled_items.join(", ")
        ));
        out.push_str(&format!(
            "  historyLoggingEnabled: {},\n",
            self.history_logging_enabled
        ));
        out.push_str(&format!(
            "  historyRetentionDays: {},\n",
            self.history_retention_days
        ));
        out.push_str(&format!(
            "  historyDatabaseLimitMb: {},\n",
            self.history_max_mb
        ));
        out.push_str(&format!(
            "  clipboardRetentionMax: {},\n",
            self.clipboard_retention_max
        ));
        out.push_str(&format!("  osc52Copy: {},\n", self.osc52_copy));
        out.push_str(&format!(
            "  terminalNotifications: {},\n",
            self.terminal_notifications
        ));
        out.push_str(&format!("  editorWordWrap: {},\n", self.editor_word_wrap));
        out.push_str(&format!(
            "  dockerDefaultShell: {},\n",
            json5::escape_string(&self.docker_default_shell)
        ));

        out.push_str("  customThemes: {");
        if !self.custom_themes.is_empty() {
            out.push('\n');
            for (name, palette) in &self.custom_themes {
                out.push_str(&format!("    {}: {{\n", json5::escape_string(name)));
                for key in REQUIRED_COLOR_KEYS {
                    if let Some(color) = palette.get_token(key) {
                        out.push_str(&format!(
                            "      {key}: {},\n",
                            json5::escape_string(&color.to_hex())
                        ));
                    }
                }
                out.push_str("    },\n");
            }
            out.push_str("  },\n");
        } else {
            out.push_str("},\n");
        }

        out.push_str("  keybindings: {");
        if !self.keybindings.is_empty() {
            out.push('\n');
            for (combo, action) in &self.keybindings {
                out.push_str(&format!(
                    "    {}: {},\n",
                    json5::escape_string(combo),
                    json5::escape_string(action)
                ));
            }
            out.push_str("  },\n");
        } else {
            out.push_str("},\n");
        }
        out.push_str("}\n");
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ReloadOutcome {
    Unchanged,
    Updated(AppSettings),
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileStamp {
    exists: bool,
    mtime: Option<SystemTime>,
    len: u64,
    content_hash: u64,
}

/// Manages `config.json5` with last-good-config hot reload and atomic saves.
#[derive(Clone, Debug)]
pub struct SettingsStore {
    path: PathBuf,
    current: AppSettings,
    last_error: Option<String>,
    stamp: FileStamp,
}

impl SettingsStore {
    pub fn load_or_default(path: PathBuf) -> Self {
        let mut store = Self {
            path,
            current: AppSettings::default(),
            last_error: None,
            stamp: FileStamp {
                exists: false,
                mtime: None,
                len: 0,
                content_hash: 0,
            },
        };
        let _ = store.reload_if_changed();
        store
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn current(&self) -> &AppSettings {
        &self.current
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Re-read `config.json5` if modified or replaced. Invalid JSON5 preserves the
    /// last good configuration and surfaces the parse error cleanly.
    pub fn reload_if_changed(&mut self) -> ReloadOutcome {
        let meta = match fs::metadata(&self.path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if !self.stamp.exists {
                    return ReloadOutcome::Unchanged;
                }
                self.stamp = FileStamp {
                    exists: false,
                    mtime: None,
                    len: 0,
                    content_hash: 0,
                };
                self.last_error = None;
                return ReloadOutcome::Unchanged;
            }
            Err(e) => {
                let msg = format!("Cannot read {}: {e}", self.path.display());
                self.last_error = Some(msg.clone());
                return ReloadOutcome::Failed(msg);
            }
        };

        if meta.len() > MAX_CONFIG_BYTES {
            let msg = format!(
                "{} exceeds {} byte config limit",
                self.path.display(),
                MAX_CONFIG_BYTES
            );
            self.last_error = Some(msg.clone());
            return ReloadOutcome::Failed(msg);
        }

        let mtime = meta.modified().ok();
        let len = meta.len();
        let bytes = match fs::read(&self.path) {
            Ok(b) => b,
            Err(e) => {
                let msg = format!("Cannot read {}: {e}", self.path.display());
                self.last_error = Some(msg.clone());
                return ReloadOutcome::Failed(msg);
            }
        };
        let hash = hash_bytes(&bytes);
        let next_stamp = FileStamp {
            exists: true,
            mtime,
            len,
            content_hash: hash,
        };
        if next_stamp == self.stamp {
            return ReloadOutcome::Unchanged;
        }
        self.stamp = next_stamp;

        let text = match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(_) => {
                let msg = format!("{} is not valid UTF-8", self.path.display());
                self.last_error = Some(msg.clone());
                return ReloadOutcome::Failed(msg);
            }
        };

        match AppSettings::from_json5_str(&text) {
            Ok(parsed) => {
                self.current = parsed.clone();
                self.last_error = None;
                ReloadOutcome::Updated(parsed)
            }
            Err(err) => {
                self.last_error = Some(err.clone());
                ReloadOutcome::Failed(err)
            }
        }
    }

    /// Persist settings atomically (`tmp` + `rename`) with private permissions on Unix.
    pub fn save(&mut self, settings: &AppSettings) -> Result<(), String> {
        let body = settings.to_json5_string();
        crate::atomic_write_private(&self.path, body.as_bytes(), "json5.tmp")?;

        let meta = fs::metadata(&self.path).ok();
        self.current = settings.clone();
        self.last_error = None;
        self.stamp = FileStamp {
            exists: true,
            mtime: meta.as_ref().and_then(|m| m.modified().ok()),
            len: body.len() as u64,
            content_hash: hash_bytes(body.as_bytes()),
        };
        Ok(())
    }
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}
