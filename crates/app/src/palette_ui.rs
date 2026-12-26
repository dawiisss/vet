use crate::{
    app::Message,
    icons::{IconKind, icon},
    theme_ui::{to_iced, to_iced_alpha},
    ui_style::{
        backdrop_style, kbd_badge, list_row_btn, modal_card_style, pill_badge, segmented_btn,
        segmented_track, styled_scroll,
    },
};
use iced::{
    Element, Fill, Font, Length,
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
const MAX_VISIBLE_ROWS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteMode {
    Commands,
    Files,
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
    File {
        rel_path: String,
        recent: bool,
    },
}

impl PaletteItem {
    pub fn completion_target(&self) -> &str {
        match self {
            Self::Command { label, .. } => label,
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
    pub files: Vec<String>,
    pub scanning: bool,
}

impl PaletteState {
    pub fn new(mode: PaletteMode) -> Self {
        Self {
            mode,
            query: String::new(),
            selected: 0,
            files: Vec::new(),
            scanning: mode == PaletteMode::Files,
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
                scored
                    .into_iter()
                    .take(MAX_VISIBLE_ROWS)
                    .map(|(_, item)| item)
                    .collect()
            }
            PaletteMode::Files => {
                let mut scored: Vec<(i32, PaletteItem)> = Vec::new();
                for path in &self.files {
                    if let Some(base) = fuzzy_score(q, path) {
                        let bonus = recent_files.rank_bonus(path);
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
                scored
                    .into_iter()
                    .take(MAX_VISIBLE_ROWS)
                    .map(|(_, item)| item)
                    .collect()
            }
        }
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
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

pub fn view_palette<'a>(
    win: WindowId,
    state: &'a PaletteState,
    items: &[PaletteItem],
    palette: &'a ThemePalette,
) -> Element<'a, Message> {
    let p = *palette;
    let crust = to_iced(p.crust());
    let border = to_iced(p.border());
    let accent = to_iced(p.accent);
    let fg = to_iced(p.foreground);
    let muted = to_iced(p.muted());

    let (eff_mode, _) = state.effective_mode_and_query();
    let ghost = state.completion_ghost(items).unwrap_or_default();

    let mode_switcher = container(
        row![
            button(text("Commands").size(11))
                .style(segmented_btn(p, eff_mode == PaletteMode::Commands))
                .padding([3, 10])
                .on_press(Message::TogglePalette(win, PaletteMode::Commands)),
            button(text("Quick Open").size(11))
                .style(segmented_btn(p, eff_mode == PaletteMode::Files))
                .padding([3, 10])
                .on_press(Message::TogglePalette(win, PaletteMode::Files)),
        ]
        .spacing(2),
    )
    .padding(2)
    .style(segmented_track(p));

    let count_label = if state.scanning {
        "Scanning…".to_owned()
    } else if items.len() == 1 {
        "1 match".to_owned()
    } else {
        format!("{} matches", items.len())
    };

    let top_row = row![
        mode_switcher,
        space::horizontal(),
        text(count_label).size(11).color(muted),
    ]
    .align_y(iced::Center);

    let prompt_display = if state.query.is_empty() && ghost.is_empty() {
        let placeholder = match eff_mode {
            PaletteMode::Commands => "Type a command, theme, workspace, or snippet…",
            PaletteMode::Files => "Type a filename or path to open…",
        };
        row![
            icon(IconKind::Search, 14.0, accent),
            row![
                text("│").font(Font::MONOSPACE).size(14).color(accent),
                text(placeholder).size(13).color(muted),
            ]
            .spacing(4)
            .align_y(iced::Center),
            space::horizontal(),
        ]
        .spacing(8)
        .align_y(iced::Center)
    } else {
        row![
            icon(IconKind::Search, 14.0, accent),
            row![
                text(state.query.clone())
                    .font(Font::MONOSPACE)
                    .size(14)
                    .color(fg),
                text("│").font(Font::MONOSPACE).size(14).color(accent),
                text(ghost).font(Font::MONOSPACE).size(14).color(muted),
            ]
            .spacing(0)
            .align_y(iced::Center),
            space::horizontal(),
        ]
        .spacing(8)
        .align_y(iced::Center)
    };

    let prompt_row = container(prompt_display)
        .width(Fill)
        .padding([10, 14])
        .style(move |_| container::Style {
            background: Some(crust.into()),
            border: iced::Border {
                color: accent,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        });

    let mut list = column![].spacing(2).width(Fill);
    if state.scanning && items.is_empty() {
        list = list.push(
            container(text("Scanning workspace files…").size(12).color(muted))
                .width(Fill)
                .padding([16, 12]),
        );
    } else if items.is_empty() {
        list = list.push(
            container(text("No matching entries").size(12).color(muted))
                .width(Fill)
                .padding([16, 12]),
        );
    } else {
        for (idx, item) in items.iter().enumerate() {
            let selected = idx == state.selected;
            let bar_col = if selected {
                accent
            } else {
                iced::Color::TRANSPARENT
            };
            let indicator = container(space::horizontal())
                .width(Length::Fixed(3.0))
                .height(Length::Fixed(18.0))
                .style(move |_| container::Style {
                    background: Some(bar_col.into()),
                    border: iced::Border {
                        radius: 2.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                });
            let entry: Element<'_, Message> = match item {
                PaletteItem::Command {
                    category,
                    label,
                    shortcut,
                    recent,
                    ..
                } => {
                    let cat_tint = match category.as_str() {
                        "Theme" => p.ansi[5],
                        "Git" => p.ansi[3],
                        "Remote" => p.ansi[6],
                        "Tab" | "Split" | "Window" => p.ansi[4],
                        "Workspace" | "Profile" | "Snippet" => p.ansi[2],
                        _ => p.accent,
                    };
                    let mut r = row![
                        indicator,
                        pill_badge(category.clone(), cat_tint),
                        text(label.clone())
                            .size(13)
                            .color(fg)
                            .wrapping(iced::advanced::text::Wrapping::None),
                        space::horizontal(),
                    ]
                    .spacing(8)
                    .align_y(iced::Center);
                    if *recent {
                        r = r.push(pill_badge("recent", p.ansi[2]));
                    }
                    if let Some(sc) = shortcut {
                        r = r.push(kbd_badge(sc, p));
                    }
                    r.into()
                }
                PaletteItem::File { rel_path, recent } => {
                    let mut r = row![
                        indicator,
                        pill_badge("File", p.ansi[4]),
                        text(rel_path.clone())
                            .font(Font::MONOSPACE)
                            .size(12)
                            .color(fg)
                            .wrapping(iced::advanced::text::Wrapping::None),
                        space::horizontal(),
                    ]
                    .spacing(8)
                    .align_y(iced::Center);
                    if *recent {
                        r = r.push(pill_badge("recent", p.ansi[2]));
                    }
                    r.into()
                }
            };
            list = list.push(
                button(entry)
                    .width(Fill)
                    .padding([7, 10])
                    .style(list_row_btn(p, selected))
                    .on_press(Message::PaletteExecute(win, idx)),
            );
        }
    }

    let list_scroll = styled_scroll(list, p).width(Fill).height(Length::Shrink);

    let sep = container(space::horizontal())
        .width(Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(to_iced_alpha(p.border(), 0.65).into()),
            ..Default::default()
        });

    let footer = row![
        kbd_badge("↑↓", p),
        text("Navigate").size(10).color(muted),
        kbd_badge("→", p),
        text("Complete").size(10).color(muted),
        kbd_badge("↵", p),
        text("Run").size(10).color(muted),
        space::horizontal(),
        kbd_badge("Esc", p),
        text("Close").size(10).color(muted),
    ]
    .spacing(6)
    .align_y(iced::Center);

    let card = mouse_area(
        container(
            column![
                top_row,
                prompt_row,
                container(list_scroll).max_height(380.0).width(Fill),
                sep,
                footer,
            ]
            .spacing(10),
        )
        .width(680)
        .padding(16)
        .style(modal_card_style(p)),
    );

    let _ = border;
    mouse_area(
        container(card)
            .width(Fill)
            .height(Fill)
            .center_x(Fill)
            .padding([52, 24])
            .style(backdrop_style(p)),
    )
    .on_press(Message::PaletteClose(win))
    .into()
}
