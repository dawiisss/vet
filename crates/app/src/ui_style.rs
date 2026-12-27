//! Cohesive Vet Native UI design system: theme-aware buttons, segmented controls,
//! cards, `<kbd>` badges, tooltips, progress bars, inputs, and minimalist scrollbars.

use crate::theme_ui::{to_iced, to_iced_alpha};
use iced::{
    Border, Color, Element, Fill, Font, Length, Shadow, Size,
    advanced::text as cell_text,
    alignment,
    widget::{
        button, container, row, scrollable, space, text, text_input,
        tooltip::Position as TooltipPosition,
    },
};
use vet_core::{RgbColor, ThemePalette};

/// Single-line cell text shared by terminal and editor surfaces.
pub(crate) fn glyph<T>(content: T, font: Font, size: f32, height: f32) -> cell_text::Text<T> {
    cell_text::Text {
        content,
        font,
        size: size.into(),
        bounds: Size::new(f32::INFINITY, height),
        align_x: cell_text::Alignment::Left,
        align_y: alignment::Vertical::Top,
        line_height: cell_text::LineHeight::Absolute(height.into()),
        shaping: cell_text::Shaping::Auto,
        wrapping: cell_text::Wrapping::None,
    }
}

pub(crate) fn tab_bar_btn(
    palette: ThemePalette,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    let surface = to_iced(palette.surface());
    let muted = to_iced(palette.muted());
    move |_, status| button::Style {
        background: matches!(status, button::Status::Hovered | button::Status::Pressed)
            .then_some(surface.into()),
        text_color: muted,
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

fn contrast_on(bg: RgbColor, palette: &ThemePalette) -> Color {
    if bg.is_light() {
        if palette.is_light() {
            to_iced(palette.foreground)
        } else {
            to_iced(palette.crust())
        }
    } else {
        Color::from_rgb8(248, 250, 252)
    }
}

/// Primary accent CTA button with soft hover shift and accessible contrast.
pub fn primary_btn(
    palette: ThemePalette,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    let base = palette.accent;
    let hover = if base.is_light() {
        base.blend(RgbColor::new(255, 255, 255), 0.14)
    } else {
        base.blend(RgbColor::new(255, 255, 255), 0.12)
    };
    let pressed = base.blend(RgbColor::new(0, 0, 0), 0.14);
    let fg = contrast_on(base, &palette);
    move |_, status| {
        let bg = match status {
            button::Status::Hovered => to_iced(hover),
            button::Status::Pressed => to_iced(pressed),
            button::Status::Disabled => to_iced_alpha(base, 0.45),
            button::Status::Active => to_iced(base),
        };
        button::Style {
            background: Some(bg.into()),
            text_color: fg,
            border: Border {
                radius: 6.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Refined secondary surface button with subtle border and hover accent tint.
pub fn secondary_btn(
    palette: ThemePalette,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    let surface = palette.surface();
    let hover_bg = surface.blend(palette.accent, 0.10);
    let pressed_bg = surface.blend(palette.accent, 0.18);
    let border = palette.border();
    let hover_border = border.blend(palette.accent, 0.45);
    let fg = to_iced(palette.foreground);
    let muted = to_iced(palette.muted());
    move |_, status| {
        let (bg, bcol, tcol) = match status {
            button::Status::Hovered => (to_iced(hover_bg), to_iced(hover_border), fg),
            button::Status::Pressed => (to_iced(pressed_bg), to_iced(palette.accent), fg),
            button::Status::Disabled => (
                to_iced_alpha(surface, 0.5),
                to_iced_alpha(border, 0.5),
                muted,
            ),
            button::Status::Active => (to_iced(surface), to_iced(border), fg),
        };
        button::Style {
            background: Some(bg.into()),
            text_color: tcol,
            border: Border {
                color: bcol,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Subtle ghost button (transparent at rest, rounded surface highlight on hover).
pub fn ghost_btn(palette: ThemePalette) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    let surface = palette.surface();
    let hover_bg = surface.blend(palette.foreground, 0.06);
    let fg = to_iced(palette.foreground);
    let muted = to_iced(palette.muted());
    move |_, status| {
        let (background, text_color) = match status {
            button::Status::Hovered => (Some(to_iced(hover_bg).into()), fg),
            button::Status::Pressed => (Some(to_iced(surface).into()), fg),
            _ => (None, muted),
        };
        button::Style {
            background,
            text_color,
            border: Border {
                radius: 5.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Soft translucent tinted accent pill button (for emphasized secondary actions).
pub fn accent_pill_btn(
    palette: ThemePalette,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    let accent = palette.accent;
    let fg = to_iced(accent);
    move |_, status| {
        let (alpha, border_alpha) = match status {
            button::Status::Hovered => (0.24, 0.55),
            button::Status::Pressed => (0.32, 0.75),
            _ => (0.14, 0.35),
        };
        button::Style {
            background: Some(to_iced_alpha(accent, alpha).into()),
            text_color: fg,
            border: Border {
                color: to_iced_alpha(accent, border_alpha),
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Soft translucent danger button (red tint, deepens on hover).
pub fn danger_btn(palette: ThemePalette) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    let red = palette.ansi[1];
    let fg = to_iced(red);
    move |_, status| {
        let (alpha, border_alpha) = match status {
            button::Status::Hovered => (0.26, 0.65),
            button::Status::Pressed => (0.34, 0.85),
            _ => (0.14, 0.38),
        };
        button::Style {
            background: Some(to_iced_alpha(red, alpha).into()),
            text_color: fg,
            border: Border {
                color: to_iced_alpha(red, border_alpha),
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Toggleable pill button: accent tinted when `active`, subtle secondary surface when inactive.
pub fn toggle_pill_btn(
    palette: ThemePalette,
    active: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    let accent = palette.accent;
    let surface = palette.surface();
    let border = palette.border();
    let hover_bg = surface.blend(accent, 0.10);
    let hover_border = border.blend(accent, 0.45);
    let fg = to_iced(palette.foreground);
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        if active {
            button::Style {
                background: Some(to_iced_alpha(accent, if hovered { 0.26 } else { 0.16 }).into()),
                text_color: to_iced(accent),
                border: Border {
                    color: to_iced_alpha(accent, if hovered { 0.65 } else { 0.40 }),
                    width: 1.0,
                    radius: 6.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        } else {
            button::Style {
                background: Some(to_iced(if hovered { hover_bg } else { surface }).into()),
                text_color: fg,
                border: Border {
                    color: to_iced(if hovered { hover_border } else { border }),
                    width: 1.0,
                    radius: 6.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        }
    }
}

/// Segmented control pill option inside a `segmented_track`.
pub fn segmented_btn(
    palette: ThemePalette,
    active: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    let accent = palette.accent;
    let surface = palette.surface();
    let fg = to_iced(palette.foreground);
    let muted = to_iced(palette.muted());
    move |_, status| {
        if active {
            button::Style {
                background: Some(to_iced_alpha(accent, 0.20).into()),
                text_color: to_iced(accent),
                border: Border {
                    color: to_iced_alpha(accent, 0.48),
                    width: 1.0,
                    radius: 5.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        } else {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if hovered {
                    Some(to_iced(surface).into())
                } else {
                    None
                },
                text_color: if hovered { fg } else { muted },
                border: Border {
                    radius: 5.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
                snap: true,
            }
        }
    }
}

/// Track container wrapping a row of `segmented_btn`s.
pub fn segmented_track(palette: ThemePalette) -> impl Fn(&iced::Theme) -> container::Style {
    let crust = to_iced(palette.crust());
    let border = to_iced_alpha(palette.border(), 0.75);
    move |_| container::Style {
        background: Some(crust.into()),
        border: Border {
            color: border,
            width: 1.0,
            radius: 7.0.into(),
        },
        ..Default::default()
    }
}

/// Compact pill chip button for inline sidebar actions (`Diff`, `Pre`, `DL`, `+`, `-`).
pub fn chip_btn(
    palette: ThemePalette,
    active: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    let surface = palette.surface();
    let border = palette.border();
    let accent = palette.accent;
    let fg = to_iced(palette.foreground);
    let muted = to_iced(palette.muted());
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        if active {
            button::Style {
                background: Some(to_iced_alpha(accent, if hovered { 0.28 } else { 0.18 }).into()),
                text_color: to_iced(accent),
                border: Border {
                    color: to_iced_alpha(accent, 0.5),
                    width: 1.0,
                    radius: 4.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        } else {
            button::Style {
                background: Some(
                    to_iced(if hovered {
                        surface.blend(accent, 0.12)
                    } else {
                        surface
                    })
                    .into(),
                ),
                text_color: if hovered { fg } else { muted },
                border: Border {
                    color: to_iced_alpha(if hovered { accent } else { border }, 0.65),
                    width: 1.0,
                    radius: 4.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        }
    }
}

/// Hoverable list row button (for workspace files, search results, branches, etc.).
pub fn list_row_btn(
    palette: ThemePalette,
    selected: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    let surface = palette.surface();
    let accent = palette.accent;
    let fg = to_iced(palette.foreground);
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let bg = if selected {
            Some(to_iced_alpha(accent, 0.15).into())
        } else if hovered {
            Some(to_iced(surface).into())
        } else {
            None
        };
        let border_col = if selected {
            to_iced_alpha(accent, 0.45)
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: bg,
            text_color: fg,
            border: Border {
                color: border_col,
                width: if selected { 1.0 } else { 0.0 },
                radius: 5.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Standard rounded card container inside sidebars and settings.
pub fn card_style(palette: ThemePalette) -> impl Fn(&iced::Theme) -> container::Style {
    let surface = to_iced(palette.surface());
    let border = to_iced_alpha(palette.border(), 0.65);
    move |_| container::Style {
        background: Some(surface.into()),
        border: Border {
            color: border,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

/// Elevated section card (used in Settings tabs).
pub fn section_card_style(palette: ThemePalette) -> impl Fn(&iced::Theme) -> container::Style {
    let mantle = to_iced(palette.mantle());
    let border = to_iced_alpha(palette.border(), 0.75);
    move |_| container::Style {
        background: Some(mantle.into()),
        border: Border {
            color: border,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

/// Floating modal card with crisp elevated border (clean on both wgpu and tiny-skia).
pub fn modal_card_style(palette: ThemePalette) -> impl Fn(&iced::Theme) -> container::Style {
    let mantle = to_iced(palette.mantle());
    let border = to_iced(palette.border().blend(palette.accent, 0.35));
    move |_| container::Style {
        background: Some(mantle.into()),
        border: Border {
            color: border,
            width: 1.0,
            radius: 12.0.into(),
        },
        shadow: Shadow::default(),
        ..Default::default()
    }
}

/// Translucent scrim layered behind floating modals over the live workspace.
pub fn backdrop_style(palette: ThemePalette) -> impl Fn(&iced::Theme) -> container::Style {
    let scrim = if palette.is_light() {
        Color::from_rgba(0.0, 0.0, 0.0, 0.32)
    } else {
        to_iced_alpha(palette.crust(), 0.72)
    };
    move |_| container::Style {
        background: Some(scrim.into()),
        ..Default::default()
    }
}

/// Refined rounded `text_input` style with crisp accent focus ring.
pub fn styled_input(
    palette: ThemePalette,
) -> impl Fn(&iced::Theme, text_input::Status) -> text_input::Style {
    let crust = to_iced(palette.crust());
    let border = to_iced(palette.border());
    let accent = to_iced(palette.accent);
    let fg = to_iced(palette.foreground);
    let muted = to_iced(palette.muted());
    let sel = to_iced_alpha(palette.accent, 0.32);
    move |_, status| {
        let bcol = match status {
            text_input::Status::Focused { .. } => accent,
            text_input::Status::Hovered => to_iced(palette.border().blend(palette.accent, 0.35)),
            _ => border,
        };
        text_input::Style {
            background: crust.into(),
            border: Border {
                color: bcol,
                width: 1.0,
                radius: 6.0.into(),
            },
            icon: muted,
            placeholder: muted,
            value: fg,
            selection: sel,
        }
    }
}

/// Minimalist thin rounded scrollbar matching the active palette.
pub fn thin_scrollbar(
    palette: ThemePalette,
) -> impl Fn(&iced::Theme, scrollable::Status) -> scrollable::Style {
    let border = palette.border();
    let accent = palette.accent;
    let rail_bg = Color::TRANSPARENT;
    move |theme, status| {
        let mut style = scrollable::default(theme, status);
        let scroller_color = match status {
            scrollable::Status::Hovered {
                is_vertical_scrollbar_hovered: true,
                ..
            }
            | scrollable::Status::Dragged {
                is_vertical_scrollbar_dragged: true,
                ..
            } => to_iced_alpha(accent, 0.72),
            scrollable::Status::Hovered { .. } => to_iced_alpha(border, 0.90),
            _ => to_iced_alpha(border, 0.55),
        };
        let rail = scrollable::Rail {
            background: Some(rail_bg.into()),
            border: Border::default(),
            scroller: scrollable::Scroller {
                background: scroller_color.into(),
                border: Border {
                    radius: 4.0.into(),
                    ..Default::default()
                },
            },
        };
        style.vertical_rail = rail;
        style.horizontal_rail = rail;
        style
    }
}

/// Configure a `scrollable` with thin rounded rails and themed thumb styling.
pub fn styled_scroll<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    palette: ThemePalette,
) -> scrollable::Scrollable<'a, Message> {
    let bar = scrollable::Scrollbar::new()
        .width(5)
        .margin(2)
        .scroller_width(5);
    scrollable(content)
        .direction(scrollable::Direction::Vertical(bar))
        .style(thin_scrollbar(palette))
}

/// Crisp `<kbd>` keyboard shortcut pill badge.
pub fn kbd_badge<'a, Message: 'a>(keys: &str, palette: ThemePalette) -> Element<'a, Message> {
    let surface = to_iced(palette.surface());
    let border = to_iced(palette.border());
    let fg = to_iced(palette.foreground);
    container(
        text(keys.to_owned())
            .font(Font::MONOSPACE)
            .size(10)
            .color(fg),
    )
    .padding([2, 6])
    .style(move |_| container::Style {
        background: Some(surface.into()),
        border: Border {
            color: border,
            width: 1.0,
            radius: 4.0.into(),
        },
        ..Default::default()
    })
    .into()
}

/// Soft tinted status/category pill badge.
pub fn pill_badge<'a, Message: 'a>(
    label: impl Into<String>,
    tint: RgbColor,
) -> Element<'a, Message> {
    let fg = to_iced(tint);
    let bg = to_iced_alpha(tint, 0.16);
    let bcol = to_iced_alpha(tint, 0.35);
    container(text(label.into()).size(10).color(fg))
        .padding([2, 7])
        .style(move |_| container::Style {
            background: Some(bg.into()),
            border: Border {
                color: bcol,
                width: 1.0,
                radius: 999.0.into(),
            },
            ..Default::default()
        })
        .into()
}

/// Sleek 5px horizontal progress bar for System Monitor metrics (CPU, RAM, GPU, Disks).
pub fn progress_bar<'a, Message: 'a>(
    ratio: f32,
    fill_color: RgbColor,
    palette: ThemePalette,
) -> Element<'a, Message> {
    let clamped = ratio.clamp(0.0, 1.0);
    let filled_parts = ((clamped * 1000.0).round() as u16).max(if clamped > 0.005 { 8 } else { 0 });
    let empty_parts = 1000u16.saturating_sub(filled_parts);
    let track_bg = to_iced(palette.crust());
    let bar_fg = to_iced(fill_color);

    let mut bar_row = row![].width(Fill).height(Length::Fixed(5.0));
    if filled_parts > 0 {
        bar_row = bar_row.push(
            container(space::horizontal())
                .width(Length::FillPortion(filled_parts))
                .height(Fill)
                .style(move |_| container::Style {
                    background: Some(bar_fg.into()),
                    border: Border {
                        radius: 3.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
        );
    }
    if empty_parts > 0 {
        bar_row = bar_row.push(space::horizontal().width(Length::FillPortion(empty_parts)));
    }

    container(bar_row)
        .width(Fill)
        .height(Length::Fixed(5.0))
        .style(move |_| container::Style {
            background: Some(track_bg.into()),
            border: Border {
                radius: 3.0.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}

/// Pick semantic metric color (green < 65%, yellow 65..85%, red >= 85%).
pub fn usage_color(percent: f32, palette: &ThemePalette) -> RgbColor {
    if percent >= 85.0 {
        palette.ansi[1]
    } else if percent >= 65.0 {
        palette.ansi[3]
    } else {
        palette.ansi[2]
    }
}

/// Themed floating tooltip for icon buttons and toolbar actions.
pub fn styled_tooltip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    label: impl Into<String>,
    position: TooltipPosition,
    palette: ThemePalette,
) -> Element<'a, Message> {
    let crust = to_iced(palette.crust());
    let border = to_iced(palette.border());
    let fg = to_iced(palette.foreground);
    let tip_card = container(text(label.into()).size(11).color(fg))
        .padding([4, 8])
        .style(move |_| container::Style {
            background: Some(crust.into()),
            border: Border {
                color: border,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            ..Default::default()
        });
    iced::widget::tooltip(content, tip_card, position)
        .gap(6.0)
        .delay(std::time::Duration::from_millis(320))
        .into()
}
