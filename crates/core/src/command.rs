use std::{collections::BTreeMap, fmt};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FocusContext {
    Terminal,
    Editor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KeyScope {
    Global,
    Terminal,
    Editor,
}

/// Normalized keyboard shortcut representation (e.g. `ctrl+shift+p`, `alt+arrowright`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyStroke {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: String,
}

impl KeyStroke {
    pub fn new(ctrl: bool, shift: bool, alt: bool, key: impl Into<String>) -> Self {
        Self {
            ctrl,
            shift,
            alt,
            key: normalize_key_name(&key.into()),
        }
    }

    /// Parse a binding spec, optionally prefixed with `editor:` or `terminal:` for
    /// focus-scoped conflict resolution (e.g. `editor:ctrl+d`, `ctrl+shift+p`).
    pub fn parse_scoped(spec: &str) -> Result<(KeyScope, Self), String> {
        let trimmed = spec.trim();
        let (scope, rest) = if let Some(r) = trimmed.strip_prefix("editor:") {
            (KeyScope::Editor, r)
        } else if let Some(r) = trimmed.strip_prefix("terminal:") {
            (KeyScope::Terminal, r)
        } else {
            (KeyScope::Global, trimmed)
        };
        let stroke = Self::parse(rest)?;
        Ok((scope, stroke))
    }

    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut ctrl = false;
        let mut shift = false;
        let mut alt = false;
        let mut key: Option<String> = None;

        for raw in spec.split('+') {
            let part = raw.trim().to_ascii_lowercase();
            if part.is_empty() {
                // Handle trailing '+' like "ctrl++" -> key is "+"
                if key.is_none() && spec.ends_with("++") {
                    key = Some("+".to_owned());
                    continue;
                }
                return Err(format!("empty token in keybinding '{spec}'"));
            }
            match part.as_str() {
                "ctrl" | "control" => ctrl = true,
                "shift" => shift = true,
                "alt" | "meta" => alt = true,
                other => {
                    if key.is_some() {
                        return Err(format!("multiple keys in keybinding '{spec}'"));
                    }
                    key = Some(normalize_key_name(other));
                }
            }
        }
        let key = key.ok_or_else(|| format!("missing key in keybinding '{spec}'"))?;
        Ok(Self {
            ctrl,
            shift,
            alt,
            key,
        })
    }

    pub fn format_label(&self) -> String {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        let k = match self.key.as_str() {
            "pageup" => "PgUp".to_owned(),
            "pagedown" => "PgDn".to_owned(),
            "arrowleft" => "←".to_owned(),
            "arrowright" => "→".to_owned(),
            "arrowup" => "↑".to_owned(),
            "arrowdown" => "↓".to_owned(),
            "tab" => "Tab".to_owned(),
            "escape" => "Esc".to_owned(),
            "enter" => "Enter".to_owned(),
            other if other.len() == 1 => other.to_ascii_uppercase(),
            other => other.to_owned(),
        };
        let mut out = parts.join("+");
        if !out.is_empty() {
            out.push('+');
        }
        out.push_str(&k);
        out
    }
}

impl fmt::Display for KeyStroke {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ctrl {
            write!(f, "ctrl+")?;
        }
        if self.alt {
            write!(f, "alt+")?;
        }
        if self.shift {
            write!(f, "shift+")?;
        }
        write!(f, "{}", self.key)
    }
}

fn normalize_key_name(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "comma" => ",".to_owned(),
        "plus" => "+".to_owned(),
        "minus" => "-".to_owned(),
        "equal" | "equals" => "=".to_owned(),
        "return" => "enter".to_owned(),
        "esc" => "escape".to_owned(),
        "pgup" | "page_up" => "pageup".to_owned(),
        "pgdn" | "page_down" => "pagedown".to_owned(),
        "left" => "arrowleft".to_owned(),
        "right" => "arrowright".to_owned(),
        "up" => "arrowup".to_owned(),
        "down" => "arrowdown".to_owned(),
        other => other.to_owned(),
    }
}

/// Unified command surface shared by hotkeys, buttons, and the command palette.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    NewTab,
    NextTab,
    PrevTab,
    MoveTabLeft,
    MoveTabRight,
    CloseTab,
    SplitHorizontal,
    SplitVertical,
    ExtractPane,
    UnsplitTab,
    ClosePane,
    FocusNextPane,
    FocusPrevPane,
    DetachPane,
    DetachTab,
    ReattachTab,
    RenameTab,
    DetachWorkspace,
    StageTransfer,
    OpenFile,
    SaveDocument,
    Find,
    ToggleBroadcastInput,
    JumpPrevPrompt,
    JumpNextPrompt,
    CopyLastCommandOutput,
    GoToLine,
    ToggleWordWrap,
    AddNextOccurrence,
    ToggleSettings,
    TogglePaletteCommands,
    TogglePaletteFiles,
    TogglePaletteTabs,
    ToggleSidebar,
    ToggleFullscreen,
    CycleTabBarPosition,
    ShowWelcome,
    ShowAbout,
    ReloadConfig,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    CloseWindow,
    SaveSessionNow,
    SaveNamedWorkspace,
    RestoreNamedWorkspace(String),
    RetryRecovery,
    AdoptCurrentLayout,
    ToggleHistoryLogging,
    AddProfilePrompt,
    AddSnippetPrompt,
    SearchHistory,
    SearchWorkspace,
    GitCommitPrompt,
    GitRefresh,
    ReplaceInEditor,
    AddSshHostPrompt,
    DisconnectSftp,
    CheckUpdates,
    OpenSidebarPanel(String),
    LaunchProfile(String),
    InjectSnippet(String),
    SelectTheme(String),
}

#[derive(Clone, Copy, Debug)]
pub struct CommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
}

pub const COMMAND_SPECS: &[CommandSpec] = &[
    CommandSpec {
        id: "tab:new",
        label: "New Terminal Tab",
        category: "Tab",
    },
    CommandSpec {
        id: "tab:next",
        label: "Next Tab",
        category: "Tab",
    },
    CommandSpec {
        id: "tab:prev",
        label: "Previous Tab",
        category: "Tab",
    },
    CommandSpec {
        id: "tab:move-left",
        label: "Move Tab Left",
        category: "Tab",
    },
    CommandSpec {
        id: "tab:move-right",
        label: "Move Tab Right",
        category: "Tab",
    },
    CommandSpec {
        id: "tab:close",
        label: "Close Active Tab",
        category: "Tab",
    },
    CommandSpec {
        id: "tab:detach",
        label: "Detach Tab to New Window",
        category: "Window",
    },
    CommandSpec {
        id: "tab:reattach",
        label: "Reattach Tab to Another Window",
        category: "Window",
    },
    CommandSpec {
        id: "tab:rename",
        label: "Rename Active Tab",
        category: "Tab",
    },
    CommandSpec {
        id: "split:horizontal",
        label: "Split Pane Horizontally",
        category: "Split",
    },
    CommandSpec {
        id: "split:vertical",
        label: "Split Pane Vertically",
        category: "Split",
    },
    CommandSpec {
        id: "split:extract",
        label: "Extract Pane to New Tab",
        category: "Split",
    },
    CommandSpec {
        id: "split:unsplit",
        label: "Unsplit Tab (Keep Focused Pane)",
        category: "Split",
    },
    CommandSpec {
        id: "split:close",
        label: "Close Active Pane",
        category: "Split",
    },
    CommandSpec {
        id: "pane:focus-next",
        label: "Focus Next Pane",
        category: "Pane",
    },
    CommandSpec {
        id: "pane:focus-prev",
        label: "Focus Previous Pane",
        category: "Pane",
    },
    CommandSpec {
        id: "pane:detach",
        label: "Detach Active Pane to New Window",
        category: "Window",
    },
    CommandSpec {
        id: "workspace:detach",
        label: "Detach All Panes to New Window",
        category: "Window",
    },
    CommandSpec {
        id: "workspace:stage-transfer",
        label: "Stage Workspace Transfer (Confirm or Cancel)",
        category: "Window",
    },
    CommandSpec {
        id: "file:open",
        label: "Open File by Path",
        category: "File",
    },
    CommandSpec {
        id: "file:save",
        label: "Save Active Document",
        category: "File",
    },
    CommandSpec {
        id: "terminal:search",
        label: "Find in Active Pane",
        category: "Search",
    },
    CommandSpec {
        id: "terminal:toggle-broadcast",
        label: "Toggle Broadcast Input to All Split Panes",
        category: "Terminal",
    },
    CommandSpec {
        id: "terminal:prev-prompt",
        label: "Jump to Previous Shell Prompt (OSC 133)",
        category: "Terminal",
    },
    CommandSpec {
        id: "terminal:next-prompt",
        label: "Jump to Next Shell Prompt (OSC 133)",
        category: "Terminal",
    },
    CommandSpec {
        id: "terminal:copy-last-output",
        label: "Copy Last Command Output (OSC 133)",
        category: "Terminal",
    },
    CommandSpec {
        id: "editor:goto-line",
        label: "Go to Line in Editor...",
        category: "Editor",
    },
    CommandSpec {
        id: "editor:toggle-word-wrap",
        label: "Toggle Soft Word Wrap in Editor",
        category: "Editor",
    },
    CommandSpec {
        id: "editor:add-next-occurrence",
        label: "Add Cursor to Next Occurrence",
        category: "Editor",
    },
    CommandSpec {
        id: "settings:toggle",
        label: "Toggle Settings & Themes",
        category: "Settings",
    },
    CommandSpec {
        id: "command-palette:toggle",
        label: "Show Command Palette",
        category: "Palette",
    },
    CommandSpec {
        id: "command-palette:file-search",
        label: "Quick Open File (Fuzzy Search)",
        category: "Palette",
    },
    CommandSpec {
        id: "command-palette:tabs",
        label: "Switch Tabs and Panes",
        category: "Palette",
    },
    CommandSpec {
        id: "sidebar:toggle",
        label: "Toggle Sidebar",
        category: "View",
    },
    CommandSpec {
        id: "app:toggle-fullscreen",
        label: "Toggle Full Screen",
        category: "Window",
    },
    CommandSpec {
        id: "tabs:cycle-position",
        label: "Cycle Tab Bar Position (Top / Left / Right)",
        category: "View",
    },
    CommandSpec {
        id: "help:welcome",
        label: "Show Welcome Guide",
        category: "Help",
    },
    CommandSpec {
        id: "help:about",
        label: "About Vet",
        category: "Help",
    },
    CommandSpec {
        id: "updates:check",
        label: "Check for Preview Updates",
        category: "Help",
    },
    CommandSpec {
        id: "config:reload",
        label: "Reload config.json5 Now",
        category: "Settings",
    },
    CommandSpec {
        id: "zoom:in",
        label: "Increase Font Size",
        category: "View",
    },
    CommandSpec {
        id: "zoom:out",
        label: "Decrease Font Size",
        category: "View",
    },
    CommandSpec {
        id: "zoom:reset",
        label: "Reset Font Size",
        category: "View",
    },
    CommandSpec {
        id: "window:close",
        label: "Close Window",
        category: "Window",
    },
    CommandSpec {
        id: "session:save",
        label: "Save Session Snapshot Now",
        category: "Workspace",
    },
    CommandSpec {
        id: "workspace:save-named",
        label: "Save Named Workspace...",
        category: "Workspace",
    },
    CommandSpec {
        id: "session:retry-recovery",
        label: "Retry Session Recovery",
        category: "Workspace",
    },
    CommandSpec {
        id: "session:adopt-layout",
        label: "Adopt Current Layout (Resume Autosave)",
        category: "Workspace",
    },
    CommandSpec {
        id: "history:toggle-logging",
        label: "Toggle Terminal History Logging",
        category: "History",
    },
    CommandSpec {
        id: "history:search",
        label: "Search Terminal History (FTS5)",
        category: "History",
    },
    CommandSpec {
        id: "search:workspace",
        label: "Find in Workspace...",
        category: "Search",
    },
    CommandSpec {
        id: "sidebar:panel:workspace",
        label: "Show Workspace Files Panel",
        category: "Sidebar",
    },
    CommandSpec {
        id: "sidebar:panel:search",
        label: "Show Workspace Search Panel",
        category: "Sidebar",
    },
    CommandSpec {
        id: "sidebar:panel:git",
        label: "Show Source Control (Git) Panel",
        category: "Sidebar",
    },
    CommandSpec {
        id: "git:commit",
        label: "Git: Commit Staged Changes...",
        category: "Git",
    },
    CommandSpec {
        id: "git:refresh",
        label: "Git: Refresh Status",
        category: "Git",
    },
    CommandSpec {
        id: "sidebar:panel:scripts",
        label: "Show Project Scripts Panel",
        category: "Sidebar",
    },
    CommandSpec {
        id: "sidebar:panel:docker",
        label: "Show Docker Panel",
        category: "Sidebar",
    },
    CommandSpec {
        id: "sidebar:panel:ports",
        label: "Show Listening Ports Panel",
        category: "Sidebar",
    },
    CommandSpec {
        id: "sidebar:panel:system",
        label: "Show System Monitor Panel",
        category: "Sidebar",
    },
    CommandSpec {
        id: "editor:replace",
        label: "Find and Replace in Editor...",
        category: "Editor",
    },
    CommandSpec {
        id: "profile:new",
        label: "New Shell Profile...",
        category: "Profile",
    },
    CommandSpec {
        id: "snippet:new",
        label: "New Command Snippet...",
        category: "Snippet",
    },
    CommandSpec {
        id: "sidebar:panel:profiles",
        label: "Show Profiles & Workspaces Panel",
        category: "Sidebar",
    },
    CommandSpec {
        id: "sidebar:panel:snippets",
        label: "Show Snippets Panel",
        category: "Sidebar",
    },
    CommandSpec {
        id: "sidebar:panel:clipboard",
        label: "Show Clipboard History Panel",
        category: "Sidebar",
    },
    CommandSpec {
        id: "sidebar:panel:connections",
        label: "Show Connections Panel (SSH & SFTP)",
        category: "Sidebar",
    },
    CommandSpec {
        id: "remote:add-host",
        label: "Add SSH Host...",
        category: "Connections",
    },
    CommandSpec {
        id: "remote:disconnect",
        label: "Disconnect Active SFTP Session",
        category: "Connections",
    },
    CommandSpec {
        id: "sidebar:panel:history",
        label: "Show Terminal History Panel",
        category: "Sidebar",
    },
];

impl Command {
    pub fn from_action_id(id: &str) -> Option<Self> {
        let trimmed = id.trim();
        if let Some(theme) = trimmed.strip_prefix("theme:")
            && !theme.is_empty()
        {
            return Some(Self::SelectTheme(theme.to_owned()));
        }
        if let Some(name) = trimmed.strip_prefix("workspace:restore:")
            && !name.is_empty()
        {
            return Some(Self::RestoreNamedWorkspace(name.to_owned()));
        }
        if let Some(panel) = trimmed.strip_prefix("sidebar:panel:")
            && !panel.is_empty()
        {
            return Some(Self::OpenSidebarPanel(panel.to_owned()));
        }
        if let Some(name) = trimmed.strip_prefix("profile:launch:")
            && !name.is_empty()
        {
            return Some(Self::LaunchProfile(name.to_owned()));
        }
        if let Some(name) = trimmed.strip_prefix("snippet:inject:")
            && !name.is_empty()
        {
            return Some(Self::InjectSnippet(name.to_owned()));
        }
        Some(match trimmed {
            "tab:new" => Self::NewTab,
            "tab:next" => Self::NextTab,
            "tab:prev" => Self::PrevTab,
            "tab:move-left" => Self::MoveTabLeft,
            "tab:move-right" => Self::MoveTabRight,
            "tab:close" => Self::CloseTab,
            "tab:detach" => Self::DetachTab,
            "tab:reattach" => Self::ReattachTab,
            "tab:rename" => Self::RenameTab,
            "split:horizontal" => Self::SplitHorizontal,
            "split:vertical" => Self::SplitVertical,
            "split:extract" => Self::ExtractPane,
            "split:unsplit" => Self::UnsplitTab,
            "split:close" => Self::ClosePane,
            "pane:focus-next" => Self::FocusNextPane,
            "pane:focus-prev" => Self::FocusPrevPane,
            "pane:detach" => Self::DetachPane,
            "workspace:detach" => Self::DetachWorkspace,
            "workspace:stage-transfer" => Self::StageTransfer,
            "file:open" => Self::OpenFile,
            "file:save" => Self::SaveDocument,
            "terminal:search" => Self::Find,
            "terminal:toggle-broadcast" => Self::ToggleBroadcastInput,
            "terminal:prev-prompt" => Self::JumpPrevPrompt,
            "terminal:next-prompt" => Self::JumpNextPrompt,
            "terminal:copy-last-output" => Self::CopyLastCommandOutput,
            "editor:goto-line" => Self::GoToLine,
            "editor:toggle-word-wrap" => Self::ToggleWordWrap,
            "editor:add-next-occurrence" => Self::AddNextOccurrence,
            "settings:toggle" => Self::ToggleSettings,
            "command-palette:toggle" => Self::TogglePaletteCommands,
            "command-palette:file-search" => Self::TogglePaletteFiles,
            "command-palette:tabs" => Self::TogglePaletteTabs,
            "sidebar:toggle" => Self::ToggleSidebar,
            "app:toggle-fullscreen" => Self::ToggleFullscreen,
            "tabs:cycle-position" => Self::CycleTabBarPosition,
            "help:welcome" => Self::ShowWelcome,
            "help:about" => Self::ShowAbout,
            "config:reload" => Self::ReloadConfig,
            "zoom:in" => Self::ZoomIn,
            "zoom:out" => Self::ZoomOut,
            "zoom:reset" => Self::ZoomReset,
            "window:close" => Self::CloseWindow,
            "session:save" => Self::SaveSessionNow,
            "workspace:save-named" => Self::SaveNamedWorkspace,
            "session:retry-recovery" => Self::RetryRecovery,
            "session:adopt-layout" => Self::AdoptCurrentLayout,
            "history:toggle-logging" => Self::ToggleHistoryLogging,
            "history:search" => Self::SearchHistory,
            "search:workspace" => Self::SearchWorkspace,
            "git:commit" => Self::GitCommitPrompt,
            "git:refresh" => Self::GitRefresh,
            "editor:replace" => Self::ReplaceInEditor,
            "profile:new" => Self::AddProfilePrompt,
            "snippet:new" => Self::AddSnippetPrompt,
            "remote:add-host" => Self::AddSshHostPrompt,
            "remote:disconnect" => Self::DisconnectSftp,
            "updates:check" => Self::CheckUpdates,
            _ => return None,
        })
    }

    pub fn action_id(&self) -> String {
        match self {
            Self::NewTab => "tab:new".into(),
            Self::NextTab => "tab:next".into(),
            Self::PrevTab => "tab:prev".into(),
            Self::MoveTabLeft => "tab:move-left".into(),
            Self::MoveTabRight => "tab:move-right".into(),
            Self::CloseTab => "tab:close".into(),
            Self::DetachTab => "tab:detach".into(),
            Self::ReattachTab => "tab:reattach".into(),
            Self::RenameTab => "tab:rename".into(),
            Self::SplitHorizontal => "split:horizontal".into(),
            Self::SplitVertical => "split:vertical".into(),
            Self::ExtractPane => "split:extract".into(),
            Self::UnsplitTab => "split:unsplit".into(),
            Self::ClosePane => "split:close".into(),
            Self::FocusNextPane => "pane:focus-next".into(),
            Self::FocusPrevPane => "pane:focus-prev".into(),
            Self::DetachPane => "pane:detach".into(),
            Self::DetachWorkspace => "workspace:detach".into(),
            Self::StageTransfer => "workspace:stage-transfer".into(),
            Self::OpenFile => "file:open".into(),
            Self::SaveDocument => "file:save".into(),
            Self::Find => "terminal:search".into(),
            Self::ToggleBroadcastInput => "terminal:toggle-broadcast".into(),
            Self::JumpPrevPrompt => "terminal:prev-prompt".into(),
            Self::JumpNextPrompt => "terminal:next-prompt".into(),
            Self::CopyLastCommandOutput => "terminal:copy-last-output".into(),
            Self::GoToLine => "editor:goto-line".into(),
            Self::ToggleWordWrap => "editor:toggle-word-wrap".into(),
            Self::AddNextOccurrence => "editor:add-next-occurrence".into(),
            Self::ToggleSettings => "settings:toggle".into(),
            Self::TogglePaletteCommands => "command-palette:toggle".into(),
            Self::TogglePaletteFiles => "command-palette:file-search".into(),
            Self::TogglePaletteTabs => "command-palette:tabs".into(),
            Self::ToggleSidebar => "sidebar:toggle".into(),
            Self::ToggleFullscreen => "app:toggle-fullscreen".into(),
            Self::CycleTabBarPosition => "tabs:cycle-position".into(),
            Self::ShowWelcome => "help:welcome".into(),
            Self::ShowAbout => "help:about".into(),
            Self::ReloadConfig => "config:reload".into(),
            Self::ZoomIn => "zoom:in".into(),
            Self::ZoomOut => "zoom:out".into(),
            Self::ZoomReset => "zoom:reset".into(),
            Self::CloseWindow => "window:close".into(),
            Self::SaveSessionNow => "session:save".into(),
            Self::SaveNamedWorkspace => "workspace:save-named".into(),
            Self::RestoreNamedWorkspace(name) => format!("workspace:restore:{name}"),
            Self::RetryRecovery => "session:retry-recovery".into(),
            Self::AdoptCurrentLayout => "session:adopt-layout".into(),
            Self::ToggleHistoryLogging => "history:toggle-logging".into(),
            Self::SearchHistory => "history:search".into(),
            Self::SearchWorkspace => "search:workspace".into(),
            Self::GitCommitPrompt => "git:commit".into(),
            Self::GitRefresh => "git:refresh".into(),
            Self::ReplaceInEditor => "editor:replace".into(),
            Self::AddProfilePrompt => "profile:new".into(),
            Self::AddSnippetPrompt => "snippet:new".into(),
            Self::AddSshHostPrompt => "remote:add-host".into(),
            Self::DisconnectSftp => "remote:disconnect".into(),
            Self::CheckUpdates => "updates:check".into(),
            Self::OpenSidebarPanel(panel) => format!("sidebar:panel:{panel}"),
            Self::LaunchProfile(name) => format!("profile:launch:{name}"),
            Self::InjectSnippet(name) => format!("snippet:inject:{name}"),
            Self::SelectTheme(id) => format!("theme:{id}"),
        }
    }
}

/// Focus-aware keybinding registry built from defaults + `config.json5` overrides.
#[derive(Clone, Debug)]
pub struct KeyMap {
    bindings: BTreeMap<(KeyScope, KeyStroke), Command>,
    warnings: Vec<String>,
}

impl Default for KeyMap {
    fn default() -> Self {
        Self::with_overrides(&BTreeMap::new())
    }
}

impl KeyMap {
    pub fn with_overrides(overrides: &BTreeMap<String, String>) -> Self {
        let mut bindings = BTreeMap::new();
        for (spec, action) in DEFAULT_BINDINGS {
            if let Ok((scope, stroke)) = KeyStroke::parse_scoped(spec)
                && let Some(cmd) = Command::from_action_id(action)
            {
                bindings.insert((scope, stroke), cmd);
            }
        }
        let mut warnings = Vec::new();
        for (spec, action) in overrides {
            match KeyStroke::parse_scoped(spec) {
                Ok((scope, stroke)) => {
                    let act = action.trim();
                    if act.is_empty() || act.eq_ignore_ascii_case("none") {
                        bindings.remove(&(scope, stroke));
                    } else if let Some(cmd) = Command::from_action_id(act) {
                        bindings.insert((scope, stroke), cmd);
                    } else {
                        warnings.push(format!("Unknown action '{act}' for '{spec}'"));
                    }
                }
                Err(err) => warnings.push(err),
            }
        }
        Self { bindings, warnings }
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Resolve a keystroke with focus-aware conflict resolution:
    /// focus-specific (`Editor` or `Terminal`) bindings take precedence over `Global`.
    pub fn resolve(&self, stroke: &KeyStroke, focus: Option<FocusContext>) -> Option<Command> {
        if let Some(ctx) = focus {
            let scoped = match ctx {
                FocusContext::Terminal => KeyScope::Terminal,
                FocusContext::Editor => KeyScope::Editor,
            };
            if let Some(cmd) = self.bindings.get(&(scoped, stroke.clone())) {
                return Some(cmd.clone());
            }
        }
        self.bindings
            .get(&(KeyScope::Global, stroke.clone()))
            .cloned()
    }

    /// Find the primary shortcut label displayed for a command in the palette/settings.
    pub fn shortcut_for(&self, action_id: &str) -> Option<String> {
        let cmd = Command::from_action_id(action_id)?;
        // Prefer DEFAULT_BINDINGS ordering when a default global binding is still active,
        // so primary bindings like Ctrl+Tab / Ctrl+Shift+Tab display ahead of alternates.
        for (spec, _) in DEFAULT_BINDINGS {
            if let Ok((scope, stroke)) = KeyStroke::parse_scoped(spec)
                && scope == KeyScope::Global
                && self.bindings.get(&(scope, stroke.clone())) == Some(&cmd)
            {
                return Some(stroke.format_label());
            }
        }
        // Prefer Global bindings for display, then scoped bindings.
        for ((scope, stroke), target) in &self.bindings {
            if *target == cmd && *scope == KeyScope::Global {
                return Some(stroke.format_label());
            }
        }
        for ((scope, stroke), target) in &self.bindings {
            if *target == cmd {
                let prefix = match scope {
                    KeyScope::Editor => "Editor: ",
                    KeyScope::Terminal => "Term: ",
                    KeyScope::Global => "",
                };
                return Some(format!("{prefix}{}", stroke.format_label()));
            }
        }
        None
    }

    pub fn entries(&self) -> Vec<(String, String, String)> {
        self.bindings
            .iter()
            .map(|((scope, stroke), cmd)| {
                let scope_lbl = match scope {
                    KeyScope::Global => "Global",
                    KeyScope::Editor => "Editor",
                    KeyScope::Terminal => "Terminal",
                };
                (scope_lbl.to_owned(), stroke.format_label(), cmd.action_id())
            })
            .collect()
    }
}

const DEFAULT_BINDINGS: &[(&str, &str)] = &[
    ("ctrl+shift+p", "command-palette:toggle"),
    ("ctrl+p", "command-palette:file-search"),
    ("ctrl+shift+o", "command-palette:tabs"),
    ("ctrl+,", "settings:toggle"),
    ("ctrl+b", "sidebar:toggle"),
    ("ctrl+shift+f", "app:toggle-fullscreen"),
    ("ctrl+shift+w", "window:close"),
    ("ctrl+alt+w", "split:close"),
    ("ctrl+shift+t", "tab:new"),
    ("ctrl+alt+t", "tab:detach"),
    ("ctrl+alt+r", "tab:reattach"),
    ("ctrl+shift+r", "tab:rename"),
    ("ctrl+tab", "tab:next"),
    ("ctrl+shift+tab", "tab:prev"),
    ("ctrl+pagedown", "tab:next"),
    ("ctrl+pageup", "tab:prev"),
    ("ctrl+shift+pagedown", "tab:move-right"),
    ("ctrl+shift+pageup", "tab:move-left"),
    ("ctrl+shift+h", "split:horizontal"),
    ("ctrl+shift+k", "split:vertical"),
    ("ctrl+shift+x", "split:extract"),
    ("ctrl+shift+u", "split:unsplit"),
    ("ctrl+shift+d", "pane:detach"),
    ("ctrl+shift+m", "workspace:detach"),
    ("ctrl+alt+d", "workspace:stage-transfer"),
    ("ctrl+o", "file:open"),
    ("editor:ctrl+s", "file:save"),
    ("editor:ctrl+h", "editor:replace"),
    ("editor:ctrl+g", "editor:goto-line"),
    ("editor:alt+z", "editor:toggle-word-wrap"),
    ("editor:ctrl+d", "editor:add-next-occurrence"),
    ("ctrl+f", "terminal:search"),
    ("ctrl+shift+b", "terminal:toggle-broadcast"),
    ("terminal:ctrl+shift+arrowup", "terminal:prev-prompt"),
    ("terminal:ctrl+shift+arrowdown", "terminal:next-prompt"),
    ("terminal:ctrl+shift+y", "terminal:copy-last-output"),
    ("alt+arrowright", "pane:focus-next"),
    ("alt+arrowleft", "pane:focus-prev"),
    ("ctrl++", "zoom:in"),
    ("ctrl+=", "zoom:in"),
    ("ctrl+-", "zoom:out"),
    ("ctrl+0", "zoom:reset"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_and_custom_keybindings_resolve_with_focus_precedence() {
        let mut overrides = BTreeMap::new();
        // Custom global override
        overrides.insert("ctrl+shift+l".into(), "tab:new".into());
        // Focus-scoped conflict resolution on ctrl+g: Editor saves, Terminal splits horizontally.
        overrides.insert("editor:ctrl+g".into(), "file:save".into());
        overrides.insert("terminal:ctrl+g".into(), "split:horizontal".into());
        // Unbind a default
        overrides.insert("ctrl+o".into(), "none".into());

        let km = KeyMap::with_overrides(&overrides);
        assert!(km.warnings().is_empty());

        let ctrl_shift_l = KeyStroke::parse("ctrl+shift+l").unwrap();
        assert_eq!(
            km.resolve(&ctrl_shift_l, Some(FocusContext::Terminal)),
            Some(Command::NewTab)
        );

        let ctrl_g = KeyStroke::parse("ctrl+g").unwrap();
        assert_eq!(
            km.resolve(&ctrl_g, Some(FocusContext::Editor)),
            Some(Command::SaveDocument)
        );
        assert_eq!(
            km.resolve(&ctrl_g, Some(FocusContext::Terminal)),
            Some(Command::SplitHorizontal)
        );
        assert_eq!(km.resolve(&ctrl_g, None), None);

        // Editor-scoped ctrl+s does NOT hijack Ctrl+S (XOFF) in terminal!
        let ctrl_s = KeyStroke::parse("ctrl+s").unwrap();
        assert_eq!(
            km.resolve(&ctrl_s, Some(FocusContext::Editor)),
            Some(Command::SaveDocument)
        );
        assert_eq!(km.resolve(&ctrl_s, Some(FocusContext::Terminal)), None);

        // Unbound ctrl+o returns None
        let ctrl_o = KeyStroke::parse("ctrl+o").unwrap();
        assert_eq!(km.resolve(&ctrl_o, Some(FocusContext::Terminal)), None);
    }

    #[test]
    fn invalid_overrides_produce_warnings_without_breaking_valid_bindings() {
        let mut overrides = BTreeMap::new();
        overrides.insert("ctrl+shift+z".into(), "does:not-exist".into());
        let km = KeyMap::with_overrides(&overrides);
        assert_eq!(km.warnings().len(), 1);
        let palette = KeyStroke::parse("ctrl+shift+p").unwrap();
        assert_eq!(
            km.resolve(&palette, Some(FocusContext::Terminal)),
            Some(Command::TogglePaletteCommands)
        );
    }

    #[test]
    fn tab_switching_defaults_match_electron_ctrl_tab_and_page_keys() {
        let km = KeyMap::default();
        assert_eq!(
            km.resolve(
                &KeyStroke::parse("ctrl+tab").unwrap(),
                Some(FocusContext::Terminal)
            ),
            Some(Command::NextTab)
        );
        assert_eq!(
            km.resolve(
                &KeyStroke::parse("ctrl+shift+tab").unwrap(),
                Some(FocusContext::Terminal)
            ),
            Some(Command::PrevTab)
        );
        assert_eq!(
            km.resolve(
                &KeyStroke::parse("ctrl+pagedown").unwrap(),
                Some(FocusContext::Terminal)
            ),
            Some(Command::NextTab)
        );
        assert_eq!(
            km.resolve(
                &KeyStroke::parse("ctrl+pageup").unwrap(),
                Some(FocusContext::Terminal)
            ),
            Some(Command::PrevTab)
        );
        assert_eq!(
            km.resolve(
                &KeyStroke::parse("alt+arrowright").unwrap(),
                Some(FocusContext::Terminal)
            ),
            Some(Command::FocusNextPane)
        );
        assert_eq!(
            km.resolve(
                &KeyStroke::parse("alt+arrowleft").unwrap(),
                Some(FocusContext::Terminal)
            ),
            Some(Command::FocusPrevPane)
        );
        assert_eq!(km.shortcut_for("tab:next").as_deref(), Some("Ctrl+Tab"));
        assert_eq!(
            km.shortcut_for("tab:prev").as_deref(),
            Some("Ctrl+Shift+Tab")
        );
    }
}
