use crate::{
    app::{Message, display_home_path},
    icons::{IconKind, icon},
    navigation::{PaneEntry, PaneStatus},
    theme_ui::{to_iced, to_iced_alpha},
    ui_style::{
        backdrop_style, ghost_btn, kbd_badge, list_row_btn, modal_card_style, pill_badge,
        secondary_btn, segmented_btn, segmented_track, styled_tooltip,
    },
};
use iced::{
    Element, Fill, Font,
    widget::{button, column, container, mouse_area, row, space, text},
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use vet_core::{
    BUILTIN_THEMES, COMMAND_SPECS, Command, KeyMap, Recents, ThemePalette, WindowId,
    completion_suffix, fuzzy_score,
};

const MAX_SCAN_FILES: usize = 2000;
const MAX_SCAN_DEPTH: usize = 8;
const ROW_HEIGHT: f32 = 38.0;

// Leave room for the input, mode switcher, footer, and outer margins.
pub fn palette_page_size(height: f32, mode: PaletteMode) -> usize {
    let height = if mode == PaletteMode::Files {
        height - 25.0
    } else {
        height
    };
    ((height - 200.0) / ROW_HEIGHT).floor().clamp(2.0, 10.0) as usize
}

#[derive(Clone, Copy, Debug)]
pub enum PaletteMove {
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    Wheel(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteMode {
    Commands,
    Files,
    Tabs,
}

#[derive(Clone, Debug)]
pub enum PaletteItem {
    Command {
        command: Command,
        category: String,
        label: String,
        shortcut: Option<String>,
        recent: bool,
    },
    Pane(PaneEntry),
    File {
        rel_path: String,
        recent: bool,
    },
}

impl PaletteItem {
    pub fn completion_target(&self) -> &str {
        match self {
            Self::Command { label, .. } => label,
            Self::Pane(entry) => &entry.title,
            Self::File { rel_path, .. } => rel_path,
        }
    }
}

pub struct PaletteCatalog<'a> {
    pub keymap: &'a KeyMap,
    pub custom_themes: &'a BTreeMap<String, ThemePalette>,
    pub named_workspaces: &'a [String],
    pub shell_profiles: &'a [String],
    pub snippets: &'a [String],
    pub recent_cmds: &'a Recents,
    pub recent_files: &'a Recents,
}

#[derive(Clone, Debug)]
pub struct PaletteState {
    pub mode: PaletteMode,
    pub query: String,
    pub selected: usize,
    pub panes: Vec<PaneEntry>,
    pub root: Option<PathBuf>,
    pub files: Vec<String>,
    pub scanning: bool,
    wheel_remainder: f32,
}

impl PaletteState {
    pub fn new(mode: PaletteMode) -> Self {
        Self {
            mode,
            query: String::new(),
            selected: 0,
            panes: Vec::new(),
            root: None,
            files: Vec::new(),
            scanning: mode == PaletteMode::Files,
            wheel_remainder: 0.0,
        }
    }

    pub fn effective_mode_and_query(&self) -> (PaletteMode, &str) {
        if self.mode == PaletteMode::Files
            && let Some(rest) = self.query.strip_prefix('>')
        {
            return (PaletteMode::Commands, rest.trim_start());
        }
        (self.mode, self.query.as_str())
    }

    pub fn matching_panes(&self) -> Vec<&PaneEntry> {
        let mut matches = self
            .panes
            .iter()
            .filter_map(|pane| pane.score(&self.query).map(|score| (score, pane)))
            .collect::<Vec<_>>();
        // Stable ties preserve recent tab order and the last focus in each split.
        matches.sort_by_key(|a| std::cmp::Reverse(a.0));
        matches.into_iter().map(|(_, pane)| pane).collect()
    }

    pub fn filtered_items(&self, catalog: &PaletteCatalog<'_>) -> Vec<PaletteItem> {
        let keymap = catalog.keymap;
        let custom_themes = catalog.custom_themes;
        let named_workspaces = catalog.named_workspaces;
        let recent_cmds = catalog.recent_cmds;
        let recent_files = catalog.recent_files;
        let (mode, q) = self.effective_mode_and_query();
        match mode {
            PaletteMode::Commands => {
                let mut scored: Vec<(i32, PaletteItem)> = Vec::new();
                for spec in COMMAND_SPECS {
                    let Some(cmd) = Command::from_action_id(spec.id) else {
                        continue;
                    };
                    let search_text = format!("{} {}", spec.category, spec.label);
                    let score_label = fuzzy_score(q, spec.label);
                    let score_full = fuzzy_score(q, &search_text);
                    if let Some(base) = score_label.max(score_full) {
                        let bonus = recent_cmds.rank_bonus(spec.id);
                        scored.push((
                            base + bonus,
                            PaletteItem::Command {
                                command: cmd,
                                category: spec.category.to_owned(),
                                label: spec.label.to_owned(),
                                shortcut: keymap.shortcut_for(spec.id),
                                recent: bonus > 0,
                            },
                        ));
                    }
                }
                for builtin in BUILTIN_THEMES {
                    let label = format!("Theme: {}", builtin.label);
                    let action_id = format!("theme:{}", builtin.id);
                    if let Some(base) = fuzzy_score(q, &label).max(fuzzy_score(q, builtin.id)) {
                        let bonus = recent_cmds.rank_bonus(&action_id);
                        scored.push((
                            base + bonus,
                            PaletteItem::Command {
                                command: Command::SelectTheme(builtin.id.to_owned()),
                                category: "Theme".to_owned(),
                                label,
                                shortcut: keymap.shortcut_for(&action_id),
                                recent: bonus > 0,
                            },
                        ));
                    }
                }
                for name in custom_themes.keys() {
                    let label = format!("Theme: {name} (Custom)");
                    let action_id = format!("theme:{name}");
                    if let Some(base) = fuzzy_score(q, &label).max(fuzzy_score(q, name)) {
                        let bonus = recent_cmds.rank_bonus(&action_id);
                        scored.push((
                            base + bonus,
                            PaletteItem::Command {
                                command: Command::SelectTheme(name.clone()),
                                category: "Theme".to_owned(),
                                label,
                                shortcut: keymap.shortcut_for(&action_id),
                                recent: bonus > 0,
                            },
                        ));
                    }
                }
                for name in named_workspaces {
                    let label = format!("Workspace: {name}");
                    let action_id = format!("workspace:restore:{name}");
                    if let Some(base) = fuzzy_score(q, &label).max(fuzzy_score(q, name)) {
                        let bonus = recent_cmds.rank_bonus(&action_id);
                        scored.push((
                            base + bonus,
                            PaletteItem::Command {
                                command: Command::RestoreNamedWorkspace(name.clone()),
                                category: "Workspace".to_owned(),
                                label,
                                shortcut: keymap.shortcut_for(&action_id),
                                recent: bonus > 0,
                            },
                        ));
                    }
                }
                for name in catalog.shell_profiles {
                    let label = format!("Profile: {name}");
                    let action_id = format!("profile:launch:{name}");
                    if let Some(base) = fuzzy_score(q, &label).max(fuzzy_score(q, name)) {
                        let bonus = recent_cmds.rank_bonus(&action_id);
                        scored.push((
                            base + bonus,
                            PaletteItem::Command {
                                command: Command::LaunchProfile(name.clone()),
                                category: "Profile".to_owned(),
                                label,
                                shortcut: keymap.shortcut_for(&action_id),
                                recent: bonus > 0,
                            },
                        ));
                    }
                }
                for name in catalog.snippets {
                    let label = format!("Snippet: {name}");
                    let action_id = format!("snippet:inject:{name}");
                    if let Some(base) = fuzzy_score(q, &label).max(fuzzy_score(q, name)) {
                        let bonus = recent_cmds.rank_bonus(&action_id);
                        scored.push((
                            base + bonus,
                            PaletteItem::Command {
                                command: Command::InjectSnippet(name.clone()),
                                category: "Snippet".to_owned(),
                                label,
                                shortcut: keymap.shortcut_for(&action_id),
                                recent: bonus > 0,
                            },
                        ));
                    }
                }
                scored.sort_by_key(|a| std::cmp::Reverse(a.0));
                scored.into_iter().map(|(_, item)| item).collect()
            }
            PaletteMode::Tabs => self
                .matching_panes()
                .into_iter()
                .cloned()
                .map(PaletteItem::Pane)
                .collect(),
            PaletteMode::Files => {
                let mut scored: Vec<(i32, PaletteItem)> = Vec::new();
                let Some(root) = &self.root else {
                    return Vec::new();
                };
                let recent: BTreeMap<_, _> = recent_files
                    .items()
                    .iter()
                    .filter_map(|full| {
                        let rel = Path::new(full).strip_prefix(root).ok()?;
                        Some((relative_name(rel)?, recent_files.rank_bonus(full)))
                    })
                    .collect();
                for path in &self.files {
                    if let Some(base) = fuzzy_score(q, path) {
                        let bonus = recent.get(path).copied().unwrap_or(0);
                        scored.push((
                            base + bonus,
                            PaletteItem::File {
                                rel_path: path.clone(),
                                recent: bonus > 0,
                            },
                        ));
                    }
                }
                scored.sort_by_key(|a| std::cmp::Reverse(a.0));
                scored.into_iter().map(|(_, item)| item).collect()
            }
        }
    }

    pub fn navigate(&mut self, movement: PaletteMove, count: usize, page: usize) {
        let Some(last) = count.checked_sub(1) else {
            self.selected = 0;
            return;
        };
        let current = self.selected.min(last);
        self.selected = match movement {
            PaletteMove::Up if current == 0 => last,
            PaletteMove::Up => current - 1,
            PaletteMove::Down => (current + 1) % count,
            PaletteMove::PageUp => current.saturating_sub(page),
            PaletteMove::PageDown => (current + page).min(last),
            PaletteMove::First => 0,
            PaletteMove::Last => last,
            PaletteMove::Wheel(lines) => {
                let delta = self.wheel_remainder + lines;
                self.wheel_remainder = delta.fract();
                current
                    .saturating_add_signed(delta.trunc() as isize)
                    .min(last)
            }
        };
    }

    pub fn completion_ghost(&self, items: &[PaletteItem]) -> Option<String> {
        let (_, q) = self.effective_mode_and_query();
        let target = items
            .get(self.selected)
            .or_else(|| items.first())?
            .completion_target();
        completion_suffix(q, target)
    }

    pub fn apply_right_arrow_completion(&mut self, items: &[PaletteItem]) -> bool {
        let Some(target) = items
            .get(self.selected)
            .or_else(|| items.first())
            .map(|i| i.completion_target().to_owned())
        else {
            return false;
        };
        let prefix = if self.mode == PaletteMode::Files && self.query.starts_with('>') {
            ">"
        } else {
            ""
        };
        let completed = format!("{prefix}{target}");
        if self.query == completed {
            return false;
        }
        self.query = completed;
        self.selected = 0;
        true
    }
}

fn relative_name(path: &Path) -> Option<String> {
    let name = path.to_str()?;
    if cfg!(windows) {
        Some(name.replace('\\', "/"))
    } else {
        Some(name.to_owned())
    }
}

/// Bounded, symlink-safe workspace file scan intended to run on a background thread.
pub fn scan_workspace_files(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    walk_dir(root, root, 0, &mut files);
    files.sort();
    files
}

fn walk_dir(root: &Path, dir: &Path, depth: usize, out: &mut Vec<String>) {
    if depth > MAX_SCAN_DEPTH || out.len() >= MAX_SCAN_FILES {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|d| d.path())).collect();
    children.sort();
    for path in children {
        if out.len() >= MAX_SCAN_FILES {
            return;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if meta.is_dir() {
            if matches!(
                name,
                ".git"
                    | "node_modules"
                    | "target"
                    | ".cache"
                    | "dist"
                    | "out"
                    | ".venv"
                    | "__pycache__"
            ) {
                continue;
            }
            walk_dir(root, &path, depth + 1, out);
        } else if meta.is_file()
            && let Ok(rel) = path.strip_prefix(root)
            && let Some(name) = relative_name(rel)
        {
            out.push(name);
        }
    }
}

pub fn view_palette<'a>(
    win: WindowId,
    state: &'a PaletteState,
    items: &[PaletteItem],
    palette: &'a ThemePalette,
    size: iced::Size,
) -> Element<'a, Message> {
    let p = *palette;
    let accent = to_iced(p.accent);
    let fg = to_iced(p.foreground);
    let muted = to_iced(p.muted());
    let (mode, _) = state.effective_mode_and_query();
    let files = mode == PaletteMode::Files;
    let scanning = files && state.scanning;
    let compact = size.width < 620.0;
    let page = palette_page_size(size.height, mode);
    let count = items.len();
    let selected = state.selected.min(count.saturating_sub(1));
    let start = selected / page * page;
    let end = (start + page).min(count);
    let mode_button = |label: &'static str, target| {
        button(text(label).size(12))
            .style(segmented_btn(p, mode == target))
            .padding([5, if compact { 6 } else { 10 }])
            .on_press(Message::TogglePalette(win, target))
    };
    let modes = container(
        row![
            mode_button("Commands", PaletteMode::Commands),
            mode_button(
                if compact { "Files" } else { "Quick Open" },
                PaletteMode::Files
            ),
            mode_button(
                if compact { "Tabs" } else { "Tabs & panes" },
                PaletteMode::Tabs
            )
        ]
        .spacing(2),
    )
    .padding(2)
    .style(segmented_track(p));
    let count_label = if scanning {
        "Scanning…".to_owned()
    } else if count > page {
        format!("{}–{end} of {count}", start + 1)
    } else if count == 1 {
        "1 match".to_owned()
    } else {
        format!("{count} matches")
    };
    let top = row![
        modes,
        space::horizontal(),
        text(count_label).size(12).color(muted),
        styled_tooltip(
            button(icon(IconKind::Close, 13.0, muted))
                .padding(7)
                .style(ghost_btn(p))
                .on_press(Message::PaletteClose(win)),
            "Close (Esc)",
            iced::widget::tooltip::Position::Bottom,
            p
        ),
    ]
    .align_y(iced::Center)
    .spacing(8);

    let mut prompt = row![icon(IconKind::Search, 16.0, accent)]
        .spacing(10)
        .align_y(iced::Center);
    let caret = text("│").font(Font::MONOSPACE).size(15).color(accent);
    if state.query.is_empty() {
        let placeholder = match mode {
            PaletteMode::Commands if compact => "Search commands…",
            PaletteMode::Commands => "Search commands, themes and workspaces…",
            PaletteMode::Files => "Search files by name or path…",
            PaletteMode::Tabs if compact => "Find a tab, file or folder…",
            PaletteMode::Tabs => "Search by tab number, title, file, directory or shell…",
        };
        prompt =
            prompt.push(row![caret, text(placeholder).size(14).color(muted)].align_y(iced::Center));
    } else {
        let max_chars = ((size.width.min(740.0) - 160.0) / 9.5) as usize;
        let query = tail(&state.query, max_chars);
        let ghost = state.completion_ghost(items).unwrap_or_default();
        let remaining = max_chars.saturating_sub(query.chars().count());
        let input = row![
            text(query).font(Font::MONOSPACE).size(15).color(fg),
            caret,
            text(ghost.chars().take(remaining).collect::<String>())
                .font(Font::MONOSPACE)
                .size(15)
                .color(muted),
        ]
        .align_y(iced::Center)
        .clip(true)
        .width(Fill);
        prompt = prompt.push(input).push(
            button(text("Clear").size(12))
                .style(ghost_btn(p))
                .padding([4, 6])
                .on_press(Message::PaletteClear(win)),
        );
    }
    let prompt = container(prompt)
        .width(Fill)
        .height(42)
        .padding([0, 12])
        .align_y(iced::Center)
        .style(move |_| container::Style {
            background: Some(to_iced(p.crust()).into()),
            border: iced::Border {
                color: accent,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        });

    let mut list = column![].width(Fill);
    if items.is_empty() {
        let message = if scanning {
            "Scanning workspace files…"
        } else if mode == PaletteMode::Tabs {
            "No matching panes. Try a tab number or folder."
        } else if files {
            "No files found. Try a shorter name or part of the path."
        } else {
            "No commands found. Try fewer letters or switch to Quick Open."
        };
        list = list.push(
            container(text(message).size(13).color(muted))
                .width(Fill)
                .padding(12),
        );
    }
    for (index, item) in items.iter().enumerate().take(end).skip(start) {
        let active = index == selected;
        let bar = container(space::vertical())
            .width(3)
            .height(20)
            .style(move |_| container::Style {
                background: active.then_some(accent.into()),
                border: iced::Border {
                    radius: 2.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            });
        let mut entry = row![bar].spacing(10).align_y(iced::Center).width(Fill);
        let (recent, shortcut) = match item {
            PaletteItem::Command {
                category,
                label,
                shortcut,
                recent,
                ..
            } => {
                if !compact {
                    entry = entry.push(
                        text(category.clone())
                            .size(12)
                            .color(if active { accent } else { muted })
                            .width(90)
                            .wrapping(iced::advanced::text::Wrapping::None),
                    );
                }
                entry = entry.push(
                    container(
                        text(label.clone())
                            .size(14)
                            .color(fg)
                            .wrapping(iced::advanced::text::Wrapping::None),
                    )
                    .width(Fill)
                    .clip(true),
                );
                (*recent, shortcut.as_deref())
            }
            PaletteItem::Pane(pane) => {
                let number = match pane.split {
                    Some(n) => format!("Tab {}.{}", pane.tab, n),
                    None => format!("Tab {}", pane.tab),
                };
                let title = text(pane.title.clone())
                    .size(13)
                    .color(fg)
                    .wrapping(iced::advanced::text::Wrapping::None);
                let path = text(tail(&pane.path, if compact { 28 } else { 64 }))
                    .size(11)
                    .color(muted)
                    .wrapping(iced::advanced::text::Wrapping::None);
                entry = entry
                    .push(
                        text(number)
                            .size(12)
                            .color(if active { accent } else { muted })
                            .width(60),
                    )
                    .push(container(column![title, path]).width(Fill).clip(true));
                match &pane.status {
                    PaneStatus::Editor { dirty: true } => {
                        entry = entry.push(pill_badge("Unsaved", p.ansi[3]))
                    }
                    PaneStatus::Editor { dirty: false } => {}
                    PaneStatus::Terminal { running: false, .. } => {
                        entry = entry.push(pill_badge("Offline", p.muted()))
                    }
                    PaneStatus::Terminal {
                        job: Some(name), ..
                    } => {
                        entry = entry.push(pill_badge(
                            format!("Running · {}", tail(name, if compact { 7 } else { 18 })),
                            p.ansi[2],
                        ))
                    }
                    PaneStatus::Terminal { .. } => {
                        entry = entry.push(pill_badge("Live", p.ansi[2]))
                    }
                }
                if pane.current {
                    entry = entry.push(pill_badge(
                        if compact { "Here" } else { "Current" },
                        p.accent,
                    ));
                }
                (false, None)
            }
            PaletteItem::File { rel_path, recent } => {
                let (folder, name) = rel_path.rsplit_once('/').unwrap_or(("", rel_path));
                let details = row![
                    text(name.to_owned())
                        .font(Font::MONOSPACE)
                        .size(13)
                        .color(fg)
                        .wrapping(iced::advanced::text::Wrapping::None),
                    text(folder.to_owned())
                        .size(12)
                        .color(muted)
                        .wrapping(iced::advanced::text::Wrapping::None)
                ]
                .spacing(12)
                .align_y(iced::Center)
                .clip(true)
                .width(Fill);
                entry = entry.push(details);
                (*recent, None)
            }
        };
        if recent && !compact {
            entry = entry.push(pill_badge("Recent", p.ansi[2]));
        }
        if let Some(keys) = shortcut
            && (!compact || keys.len() <= 13)
        {
            entry = entry.push(kbd_badge(keys, p));
        }
        let action = button(container(entry).center_y(ROW_HEIGHT - 2.0))
            .width(Fill)
            .padding([0, 10])
            .style(list_row_btn(p, active))
            .on_press(Message::PaletteExecute(win, index));
        let row = if item.completion_target().chars().count() > (if compact { 23 } else { 42 }) {
            styled_tooltip(
                action,
                item.completion_target(),
                iced::widget::tooltip::Position::Bottom,
                p,
            )
        } else {
            action.into()
        };
        list = list.push(container(row).height(ROW_HEIGHT));
    }
    let list = mouse_area(list).on_scroll(move |delta| {
        let y = match delta {
            iced::mouse::ScrollDelta::Lines { y, .. } => y,
            iced::mouse::ScrollDelta::Pixels { y, .. } => y / ROW_HEIGHT,
        };
        Message::PaletteMove(win, PaletteMove::Wheel(-y))
    });
    let mut footer = row![
        kbd_badge("↑↓", p),
        text("Move").size(12).color(muted),
        kbd_badge("Enter", p),
        text(match mode {
            PaletteMode::Files => "Open",
            PaletteMode::Commands => "Run",
            PaletteMode::Tabs => "Switch",
        })
        .size(12)
        .color(muted),
    ]
    .spacing(7)
    .align_y(iced::Center);
    if !compact {
        footer = footer
            .push(kbd_badge("Tab", p))
            .push(text("Complete").size(12).color(muted))
            .push(kbd_badge("Esc", p))
            .push(text("Close").size(12).color(muted));
    }
    if count == 0 {
        footer = row![kbd_badge("Esc", p), text("Close").size(12).color(muted)]
            .spacing(7)
            .align_y(iced::Center);
    }
    if count > page {
        let page_btn = |label: &'static str, movement, enabled: bool| {
            button(text(label).size(12))
                .padding([5, 9])
                .style(secondary_btn(p))
                .on_press_maybe(enabled.then_some(Message::PaletteMove(win, movement)))
        };
        footer = footer
            .push(space::horizontal())
            .push(page_btn("Prev", PaletteMove::PageUp, start > 0))
            .push(page_btn("Next", PaletteMove::PageDown, end < count));
    }
    let sep = container(space::horizontal())
        .height(1)
        .width(Fill)
        .style(move |_| container::Style {
            background: Some(to_iced_alpha(p.border(), 0.85).into()),
            ..Default::default()
        });
    let mut content = column![top, prompt].spacing(9);
    if files && let Some(root) = &state.root {
        let path = display_home_path(root);
        let limit = ((size.width.min(700.0) - 128.0) / 7.0) as usize;
        content = content.push(styled_tooltip(
            row![
                icon(IconKind::Workspace, 13.0, accent),
                text(tail(&path, limit))
                    .size(12)
                    .color(muted)
                    .wrapping(iced::advanced::text::Wrapping::None),
            ]
            .spacing(7)
            .align_y(iced::Center)
            .height(16)
            .clip(true),
            path,
            iced::widget::tooltip::Position::Bottom,
            p,
        ));
    }
    let card = mouse_area(
        container(content.push(list).push(sep).push(footer))
            .width(700)
            .padding(14)
            .style(modal_card_style(p)),
    )
    .on_press(Message::Ignore);
    let inset = ((size.height - 560.0) / 3.0).clamp(10.0, 60.0);
    mouse_area(
        container(card)
            .width(Fill)
            .height(Fill)
            .center_x(Fill)
            .padding([inset, if compact { 10.0 } else { 20.0 }])
            .style(backdrop_style(p)),
    )
    .on_press(Message::PaletteClose(win))
    .into()
}

fn tail(query: &str, max: usize) -> String {
    match query.char_indices().rev().nth(max) {
        Some((index, c)) => format!("…{}", &query[index + c.len_utf8()..]),
        None => query.to_owned(),
    }
}
