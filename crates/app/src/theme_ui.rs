use crate::{
    app::Message,
    chrome_ui::HelpOverlay,
    icons::app_icon,
    ui_style::{
        ghost_btn, kbd_badge, pill_badge, primary_btn, secondary_btn, section_card_style,
        segmented_btn, segmented_track, styled_input, styled_scroll, toggle_pill_btn,
    },
};
use iced::{
    Color, Element, Fill, Font, Length, Theme,
    widget::{button, column, container, row, space, text, text_input},
};
use std::collections::BTreeMap;
use vet_core::{BUILTIN_THEMES, KeyMap, REQUIRED_COLOR_KEYS, RgbColor, ThemePalette, WindowId};
use vet_storage::{
    AppSettings, CursorPreference, EditorOpenMode, PreviewOpenMode, RendererPreference,
    TabBarPosition,
};

pub fn to_iced(c: RgbColor) -> Color {
    Color::from_rgb8(c.r, c.g, c.b)
}

pub fn to_iced_alpha(c: RgbColor, alpha: f32) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, alpha.clamp(0.0, 1.0))
}

pub fn iced_theme(p: &ThemePalette) -> Theme {
    Theme::custom(
        "Vet".to_owned(),
        iced::theme::Palette {
            background: to_iced(p.background),
            text: to_iced(p.foreground),
            primary: to_iced(p.accent),
            success: to_iced(p.ansi[2]),
            warning: to_iced(p.ansi[3]),
            danger: to_iced(p.ansi[1]),
        },
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    Appearance,
    CustomTheme,
    Keybindings,
}

#[derive(Clone, Debug)]
pub struct CustomThemeDraft {
    pub name: String,
    pub tokens: BTreeMap<String, String>,
    pub error: Option<String>,
}

impl CustomThemeDraft {
    pub fn from_palette(name: impl Into<String>, palette: &ThemePalette) -> Self {
        Self {
            name: name.into(),
            tokens: palette.to_hex_map(),
            error: None,
        }
    }

    pub fn build_palette(&self) -> Result<(String, ThemePalette), String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Custom theme name cannot be empty".to_owned());
        }
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' '))
        {
            return Err("Name may only contain letters, digits, spaces, '-' and '_'".to_owned());
        }
        let palette = ThemePalette::from_hex_map(&self.tokens)?;
        Ok((name.to_owned(), palette))
    }
}

fn swatch_chip<'a>(c: RgbColor) -> Element<'a, Message> {
    container(space::horizontal())
        .width(14)
        .height(14)
        .style(move |_| container::Style {
            background: Some(to_iced(c).into()),
            border: iced::Border {
                radius: 4.0.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}

#[allow(clippy::too_many_arguments)]
pub fn view_settings<'a>(
    win: WindowId,
    settings: &'a AppSettings,
    palette: &'a ThemePalette,
    keymap: &'a KeyMap,
    tab: SettingsTab,
    draft: &'a CustomThemeDraft,
    window_width: f32,
    config_path: &str,
    config_error: Option<&'a str>,
) -> Element<'a, Message> {
    let p = *palette;
    let fg = to_iced(p.foreground);
    let muted = to_iced(p.muted());
    let bg = to_iced(p.background);
    let mantle = to_iced(p.mantle());
    let border = to_iced(p.border());

    let narrow = window_width < 560.0;
    let tab_btn = |label: &'static str, target| {
        button(text(label).size(12))
            .style(segmented_btn(p, tab == target))
            .padding([6, if narrow { 9 } else { 14 }])
            .on_press(Message::SettingsSelectTab(win, target))
    };
    let tabs_bar = container(
        row![
            tab_btn("Appearance", SettingsTab::Appearance),
            tab_btn("Custom theme", SettingsTab::CustomTheme),
            tab_btn("Keybindings", SettingsTab::Keybindings),
        ]
        .spacing(2),
    )
    .padding(3)
    .style(segmented_track(p));

    let title = row![app_icon(20.0), text("Settings").size(16).color(fg)]
        .spacing(8)
        .align_y(iced::Center);
    let actions = row![
        button(text("Welcome").size(12))
            .style(ghost_btn(p))
            .padding([5, 6])
            .on_press(Message::ShowHelpOverlay(win, HelpOverlay::Welcome)),
        button(text("About").size(12))
            .style(ghost_btn(p))
            .padding([5, 6])
            .on_press(Message::ShowHelpOverlay(win, HelpOverlay::About)),
        button(text("Reload").size(12))
            .style(secondary_btn(p))
            .padding([5, 9])
            .on_press(Message::ReloadConfigNow),
        button(
            row![
                text("Close").size(12),
                (!narrow).then(|| kbd_badge("Esc", p))
            ]
            .spacing(6)
            .align_y(iced::Center)
        )
        .style(primary_btn(p))
        .padding([5, 10])
        .on_press(Message::ToggleSettings(win)),
    ]
    .spacing(if narrow { 4 } else { 8 })
    .align_y(iced::Center);
    let header: Element<'_, Message> = if window_width >= 840.0 {
        row![title, tabs_bar, space::horizontal(), actions]
            .spacing(16)
            .align_y(iced::Center)
            .into()
    } else {
        column![
            row![title, space::horizontal(), actions].align_y(iced::Center),
            tabs_bar
        ]
        .spacing(8)
        .into()
    };
    let top_bar = container(header)
        .width(Fill)
        .padding([9, if narrow { 10 } else { 16 }])
        .style(move |_| container::Style {
            background: Some(mantle.into()),
            border: iced::Border {
                color: border,
                width: 1.0,
                ..Default::default()
            },
            ..Default::default()
        });

    let status_banner = if let Some(err) = config_error {
        container(
            row![
                pill_badge("Config Error", p.ansi[1]),
                text(format!("Last good settings remain active: {err}"))
                    .size(11)
                    .color(to_iced(p.ansi[1])),
            ]
            .spacing(8)
            .align_y(iced::Center),
        )
        .width(Fill)
        .padding([6, 16])
        .style(move |_| container::Style {
            background: Some(to_iced(p.crust()).into()),
            ..Default::default()
        })
    } else {
        container(
            row![
                pill_badge("Hot Reload", p.ansi[2]),
                text(config_path.to_owned())
                    .font(Font::MONOSPACE)
                    .size(11)
                    .color(muted),
            ]
            .spacing(8)
            .align_y(iced::Center),
        )
        .width(Fill)
        .padding([6, 16])
        .style(move |_| container::Style {
            background: Some(to_iced(p.crust()).into()),
            ..Default::default()
        })
    };

    let body: Element<'_, Message> = match tab {
        SettingsTab::Appearance => view_appearance_tab(win, settings, palette, window_width),
        SettingsTab::CustomTheme => {
            view_custom_theme_tab(win, draft, palette, fg, muted, window_width)
        }
        SettingsTab::Keybindings => view_keybindings_tab(keymap, palette, fg, muted, narrow),
    };

    container(column![
        top_bar,
        status_banner,
        styled_scroll(body, p).height(Fill)
    ])
    .width(Fill)
    .height(Fill)
    .style(move |_| container::Style {
        background: Some(bg.into()),
        ..Default::default()
    })
    .into()
}

fn view_appearance_tab<'a>(
    win: WindowId,
    settings: &'a AppSettings,
    palette: &'a ThemePalette,
    width: f32,
) -> Element<'a, Message> {
    let p = *palette;
    let fg = to_iced(p.foreground);
    let muted = to_iced(p.muted());
    let accent = to_iced(p.accent);
    let border = to_iced(p.border());
    let columns = (((width - 58.0) / 197.0) as usize).clamp(1, 4);
    let mut grid = column![
        row![
            text("Color themes").size(15).color(fg),
            pill_badge(format!("{} built in", BUILTIN_THEMES.len()), p.accent),
        ]
        .spacing(8)
        .align_y(iced::Center),
    ]
    .spacing(10);

    for chunk in BUILTIN_THEMES.chunks(columns) {
        let mut r = row![].spacing(10).width(Fill);
        for theme in chunk {
            let active = settings.theme == theme.id;
            let card_bg = to_iced(theme.palette.background);
            let card_fg = to_iced(theme.palette.foreground);
            let theme_accent = to_iced(theme.palette.accent);
            let id = theme.id.to_owned();
            let card = button(
                column![
                    row![
                        text(theme.label)
                            .size(12)
                            .color(card_fg)
                            .wrapping(iced::advanced::text::Wrapping::None),
                        space::horizontal(),
                        if active {
                            pill_badge("Active", theme.palette.accent)
                        } else {
                            text("").size(10).into()
                        },
                    ]
                    .align_y(iced::Center),
                    row![
                        swatch_chip(theme.palette.accent),
                        swatch_chip(theme.palette.ansi[1]),
                        swatch_chip(theme.palette.ansi[2]),
                        swatch_chip(theme.palette.ansi[3]),
                        swatch_chip(theme.palette.ansi[4]),
                        swatch_chip(theme.palette.ansi[5]),
                    ]
                    .spacing(5),
                ]
                .spacing(8),
            )
            .width(Length::FillPortion(1))
            .padding([10, 12])
            .style(move |_, status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(card_bg.into()),
                    text_color: card_fg,
                    border: iced::Border {
                        color: if active || hovered {
                            theme_accent
                        } else {
                            border
                        },
                        width: if active { 2.0 } else { 1.0 },
                        radius: 8.0.into(),
                    },
                    shadow: iced::Shadow::default(),
                    snap: true,
                }
            })
            .on_press(Message::SelectTheme(id));
            r = r.push(card);
        }
        for _ in chunk.len()..columns {
            r = r.push(space::horizontal().width(Length::FillPortion(1)));
        }
        grid = grid.push(r);
    }

    if !settings.custom_themes.is_empty() {
        grid = grid.push(text("Custom Themes").size(13).color(accent));
        let mut custom_row = row![].spacing(8);
        for (name, pal) in &settings.custom_themes {
            let active = settings.theme == *name;
            let bg_c = to_iced(pal.background);
            let fg_c = to_iced(pal.foreground);
            let brd_c = if active { to_iced(pal.accent) } else { border };
            custom_row = custom_row.push(
                container(
                    row![
                        button(
                            row![
                                swatch_chip(pal.accent),
                                swatch_chip(pal.ansi[2]),
                                text(name.as_str()).size(12).color(fg_c),
                            ]
                            .spacing(6)
                            .align_y(iced::Center)
                        )
                        .style(ghost_btn(p))
                        .padding([3, 6])
                        .on_press(Message::SelectTheme(name.clone())),
                        button(text("Edit").size(11))
                            .style(ghost_btn(p))
                            .padding([3, 6])
                            .on_press(Message::EditCustomTheme(win, name.clone())),
                        button(text("×").size(12))
                            .style(ghost_btn(p))
                            .padding([2, 6])
                            .on_press(Message::DeleteCustomTheme(name.clone())),
                    ]
                    .spacing(4)
                    .align_y(iced::Center),
                )
                .padding([4, 8])
                .style(move |_| container::Style {
                    background: Some(bg_c.into()),
                    border: iced::Border {
                        color: brd_c,
                        width: if active { 2.0 } else { 1.0 },
                        radius: 8.0.into(),
                    },
                    ..Default::default()
                }),
            );
        }
        grid = grid.push(custom_row.wrap());
    }

    let themes_card = container(grid)
        .width(Fill)
        .padding(16)
        .style(section_card_style(p));

    let seg_group = |items: iced::widget::Row<'a, Message>| {
        container(items.spacing(2))
            .padding(2)
            .style(segmented_track(p))
    };

    let prefs = column![
        text("Typography, Rendering & Workspace").size(14).color(fg),
        row![
            text("Font size").size(12).color(muted).width(170),
            container(
                text(format!("{:.0} px", settings.font_size))
                    .font(Font::MONOSPACE)
                    .size(12)
                    .color(fg)
            )
            .width(56),
            button(text("−").size(13))
                .style(secondary_btn(p))
                .padding([4, 12])
                .on_press(Message::SetFontSize(settings.font_size - 1.0)),
            button(text("+").size(13))
                .style(secondary_btn(p))
                .padding([4, 12])
                .on_press(Message::SetFontSize(settings.font_size + 1.0)),
            button(text("Reset").size(11))
                .style(ghost_btn(p))
                .padding([4, 10])
                .on_press(Message::SetFontSize(15.0)),
        ]
        .spacing(8)
        .align_y(iced::Center).wrap().vertical_spacing(6),
        row![
            text("Window opacity").size(12).color(muted).width(170),
            container(
                text(format!("{:.0}%", settings.opacity * 100.0))
                    .font(Font::MONOSPACE)
                    .size(12)
                    .color(fg)
            )
            .width(56),
            button(text("−5%").size(11))
                .style(secondary_btn(p))
                .padding([4, 10])
                .on_press(Message::SetOpacity(settings.opacity - 0.05)),
            button(text("+5%").size(11))
                .style(secondary_btn(p))
                .padding([4, 10])
                .on_press(Message::SetOpacity(settings.opacity + 0.05)),
            button(text("100%").size(11))
                .style(ghost_btn(p))
                .padding([4, 10])
                .on_press(Message::SetOpacity(1.0)),
        ]
        .spacing(8)
        .align_y(iced::Center).wrap().vertical_spacing(6),
        row![
            text("Cursor style").size(12).color(muted).width(170),
            seg_group(row![
                cursor_btn("Block", CursorPreference::Block, settings.cursor_style, p),
                cursor_btn("Beam", CursorPreference::Beam, settings.cursor_style, p),
                cursor_btn(
                    "Underline",
                    CursorPreference::Underline,
                    settings.cursor_style,
                    p
                ),
            ]),
            button(
                text(if settings.cursor_blink {
                    "Blink: On"
                } else {
                    "Blink: Off"
                })
                .size(11)
            )
            .style(toggle_pill_btn(p, settings.cursor_blink))
            .padding([5, 10])
            .on_press(Message::ToggleCursorBlink),
        ]
        .spacing(10)
        .align_y(iced::Center).wrap().vertical_spacing(6),
        row![
            text("Terminal & Editor").size(12).color(muted).width(170),
            button(
                text(if settings.osc52_copy {
                    "OSC 52 Copy: On"
                } else {
                    "OSC 52 Copy: Off"
                })
                .size(11)
            )
            .style(toggle_pill_btn(p, settings.osc52_copy))
            .padding([5, 10])
            .on_press(Message::ToggleOsc52Copy),
            button(
                text(if settings.terminal_notifications {
                    "Notifications: On"
                } else {
                    "Notifications: Off"
                })
                .size(11)
            )
            .style(toggle_pill_btn(p, settings.terminal_notifications))
            .padding([5, 10])
            .on_press(Message::ToggleTerminalNotifications),
            button(
                text(if settings.editor_word_wrap {
                    "Word Wrap: On"
                } else {
                    "Word Wrap: Off"
                })
                .size(11)
            )
            .style(toggle_pill_btn(p, settings.editor_word_wrap))
            .padding([5, 10])
            .on_press(Message::ToggleEditorWordWrap),
        ]
        .spacing(10)
        .align_y(iced::Center).wrap().vertical_spacing(6),
        row![
            text("Tab bar position").size(12).color(muted).width(170),
            seg_group(row![
                tab_pos_btn("Top", TabBarPosition::Top, settings.tab_bar_position, p),
                tab_pos_btn("Left", TabBarPosition::Left, settings.tab_bar_position, p),
                tab_pos_btn("Right", TabBarPosition::Right, settings.tab_bar_position, p),
            ]),
            button(
                text(if settings.sidebar_open {
                    "Sidebar: Open"
                } else {
                    "Sidebar: Hidden"
                })
                .size(11)
            )
            .style(toggle_pill_btn(p, settings.sidebar_open))
            .padding([5, 10])
            .on_press(Message::ToggleSidebar),
        ]
        .spacing(10)
        .align_y(iced::Center).wrap().vertical_spacing(6),
        row![
            text("Open previews in").size(12).color(muted).width(170),
            seg_group(row![
                preview_mode_btn("Inline", PreviewOpenMode::Inline, settings.preview_mode, p),
                preview_mode_btn("Modal", PreviewOpenMode::Modal, settings.preview_mode, p),
                preview_mode_btn("Split", PreviewOpenMode::Split, settings.preview_mode, p),
                preview_mode_btn("Tab", PreviewOpenMode::Tab, settings.preview_mode, p),
                preview_mode_btn("Window", PreviewOpenMode::Window, settings.preview_mode, p),
            ]),
        ]
        .spacing(10)
        .align_y(iced::Center).wrap().vertical_spacing(6),
        row![
            text("Open files & editor in").size(12).color(muted).width(170),
            seg_group(row![
                editor_mode_btn("Split", EditorOpenMode::Split, settings.editor_mode, p),
                editor_mode_btn("Tab", EditorOpenMode::Tab, settings.editor_mode, p),
                editor_mode_btn("Modal", EditorOpenMode::Modal, settings.editor_mode, p),
                editor_mode_btn("Window", EditorOpenMode::Window, settings.editor_mode, p),
            ]),
        ]
        .spacing(10)
        .align_y(iced::Center).wrap().vertical_spacing(6),
        row![
            text("Max active terminals").size(12).color(muted).width(170),
            container(
                text(format!("{}", settings.max_active_terminals))
                    .font(Font::MONOSPACE)
                    .size(12)
                    .color(fg)
            )
            .width(56),
            button(text("−").size(13))
                .style(secondary_btn(p))
                .padding([4, 12])
                .on_press(Message::SetMaxActiveTerminals(
                    settings.max_active_terminals.saturating_sub(1).max(1)
                )),
            button(text("+").size(13))
                .style(secondary_btn(p))
                .padding([4, 12])
                .on_press(Message::SetMaxActiveTerminals(
                    (settings.max_active_terminals + 1).min(32)
                )),
        ]
        .spacing(8)
        .align_y(iced::Center).wrap().vertical_spacing(6),
        row![
            text("Renderer (next launch)").size(12).color(muted).width(170),
            seg_group(row![
                renderer_btn("Auto", RendererPreference::Auto, settings.renderer, p),
                renderer_btn("wgpu (GPU)", RendererPreference::Wgpu, settings.renderer, p),
                renderer_btn(
                    "tiny-skia (CPU)",
                    RendererPreference::TinySkia,
                    settings.renderer,
                    p
                ),
            ]),
        ]
        .spacing(10)
        .align_y(iced::Center).wrap().vertical_spacing(6),
        text(
            "Window opacity depends on your desktop compositor. Renderer changes take effect after restart."
        )
        .size(11)
        .color(muted),
    ]
    .spacing(12);

    let prefs_card = container(prefs)
        .width(Fill)
        .padding(16)
        .style(section_card_style(p));

    column![themes_card, prefs_card]
        .spacing(16)
        .padding(18)
        .into()
}

fn cursor_btn<'a>(
    label: &'a str,
    target: CursorPreference,
    current: CursorPreference,
    palette: ThemePalette,
) -> Element<'a, Message> {
    button(text(label).size(11))
        .style(segmented_btn(palette, target == current))
        .padding([4, 10])
        .on_press(Message::SetCursorStyle(target))
        .into()
}

fn tab_pos_btn<'a>(
    label: &'a str,
    target: TabBarPosition,
    current: TabBarPosition,
    palette: ThemePalette,
) -> Element<'a, Message> {
    button(text(label).size(11))
        .style(segmented_btn(palette, target == current))
        .padding([4, 10])
        .on_press(Message::SetTabBarPosition(target))
        .into()
}

fn preview_mode_btn<'a>(
    label: &'a str,
    target: PreviewOpenMode,
    current: PreviewOpenMode,
    palette: ThemePalette,
) -> Element<'a, Message> {
    button(text(label).size(11))
        .style(segmented_btn(palette, target == current))
        .padding([4, 10])
        .on_press(Message::SetPreviewOpenMode(target))
        .into()
}

fn editor_mode_btn<'a>(
    label: &'a str,
    target: EditorOpenMode,
    current: EditorOpenMode,
    palette: ThemePalette,
) -> Element<'a, Message> {
    button(text(label).size(11))
        .style(segmented_btn(palette, target == current))
        .padding([4, 10])
        .on_press(Message::SetEditorOpenMode(target))
        .into()
}

fn renderer_btn<'a>(
    label: &'a str,
    target: RendererPreference,
    current: RendererPreference,
    palette: ThemePalette,
) -> Element<'a, Message> {
    button(text(label).size(11))
        .style(segmented_btn(palette, target == current))
        .padding([4, 10])
        .on_press(Message::SetRendererPref(target))
        .into()
}

fn view_custom_theme_tab<'a>(
    win: WindowId,
    draft: &'a CustomThemeDraft,
    palette: &'a ThemePalette,
    fg: Color,
    muted: Color,
    width: f32,
) -> Element<'a, Message> {
    let p = *palette;
    let mut content = column![
        text("Create or Edit Custom Theme").size(14).color(fg),
        row![
            text("Theme ID").size(12).color(muted).width(90),
            text_input("my-theme", &draft.name)
                .style(styled_input(p))
                .padding([6, 10])
                .on_input(move |s| Message::CustomThemeNameChanged(win, s))
                .width(if width < 460.0 { 184 } else { 240 }),
            button(text("Clone Active Palette").size(11))
                .style(secondary_btn(p))
                .padding([6, 12])
                .on_press(Message::CloneActiveToCustomTheme(win)),
            button(text("Save & Apply").size(11))
                .style(primary_btn(p))
                .padding([6, 12])
                .on_press(Message::SaveCustomTheme(win)),
        ]
        .spacing(10)
        .align_y(iced::Center)
        .wrap()
        .vertical_spacing(8),
    ]
    .spacing(12);

    if let Some(err) = &draft.error {
        content = content.push(text(err.as_str()).size(12).color(to_iced(p.ansi[1])));
    } else {
        content = content.push(
            text("Enter #RRGGBB hex values for all 22 Vet colour tokens.")
                .size(11)
                .color(muted),
        );
    }

    for pair in REQUIRED_COLOR_KEYS.chunks(if width < 650.0 { 1 } else { 2 }) {
        let mut r = row![].spacing(16).width(Fill);
        for &key in pair {
            let val = draft.tokens.get(key).map(String::as_str).unwrap_or("");
            let preview = RgbColor::from_hex(val).unwrap_or(p.background);
            let k_owned = key.to_owned();
            let field = row![
                swatch_chip(preview),
                text(key)
                    .font(Font::MONOSPACE)
                    .size(12)
                    .color(fg)
                    .width(120),
                text_input("#1e1e2e", val)
                    .style(styled_input(p))
                    .padding([5, 8])
                    .size(12)
                    .on_input(move |s| Message::CustomThemeTokenChanged(win, k_owned.clone(), s))
                    .width(115),
            ]
            .spacing(8)
            .align_y(iced::Center);
            r = r.push(container(field).width(Length::FillPortion(1)));
        }
        content = content.push(r);
    }

    container(
        container(content)
            .width(Fill)
            .padding(16)
            .style(section_card_style(p)),
    )
    .padding(18)
    .into()
}

fn view_keybindings_tab<'a>(
    keymap: &'a KeyMap,
    palette: &'a ThemePalette,
    fg: Color,
    muted: Color,
    narrow: bool,
) -> Element<'a, Message> {
    let p = *palette;
    let mut col = column![
        text("Active Keybindings").size(14).color(fg),
        text("Override in config.json5 under keybindings: { \"ctrl+shift+l\": \"tab:new\", \"editor:ctrl+g\": \"file:save\" }.")
            .size(11)
            .color(muted),
    ]
    .spacing(10);

    for warn in keymap.warnings() {
        col = col.push(text(warn.as_str()).size(12).color(to_iced(p.ansi[1])));
    }

    for (scope, shortcut, action) in keymap.entries() {
        let scope_tint = match scope.as_str() {
            "Terminal" => p.ansi[2],
            "Editor" => p.ansi[4],
            _ => p.accent,
        };
        col = col.push(
            row![
                container(pill_badge(scope, scope_tint)).width(84),
                container(kbd_badge(&shortcut, p)).width(if narrow { 152 } else { 185 }),
                text(action).font(Font::MONOSPACE).size(12).color(fg),
            ]
            .spacing(10)
            .align_y(iced::Center)
            .wrap()
            .vertical_spacing(4),
        );
    }

    container(
        container(col)
            .width(Fill)
            .padding(16)
            .style(section_card_style(p)),
    )
    .padding(18)
    .into()
}
