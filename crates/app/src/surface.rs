use crate::{
    app::{Message, TerminalPane},
    chrome_ui::ContextMenuKind,
    input,
    theme_ui::{to_iced, to_iced_alpha},
    ui_style::glyph,
};
use iced::{
    Color, Event, Font, Length, Point, Rectangle, Renderer, Size, Theme,
    advanced::{
        Clipboard, InputMethod, Layout, Renderer as _, Shell, Widget, input_method, layout,
        renderer,
        text::{self, Paragraph as _, Renderer as _},
        widget::{Tree, tree},
    },
    font, keyboard, mouse, window,
};
use std::path::PathBuf;
use vet_core::{PaneId, SessionId, ThemePalette, WindowId};
use vet_storage::CursorPreference;
use vet_terminal::{
    LinkMatch,
    ansi::{Color as Ink, CursorShape, Rgb},
    index::Point as GridPoint,
    term::{TermMode, cell::Flags, color::Colors, point_to_viewport},
};

pub struct Surface<'a> {
    pub window: WindowId,
    pub pane: PaneId,
    pub session_id: SessionId,
    pub terminal: &'a TerminalPane,
    pub focused: bool,
    pub font_size: f32,
    pub palette: ThemePalette,
    pub opacity: f32,
    pub cursor_style: CursorPreference,
    pub cursor_visible: bool,
    pub broadcasting: bool,
    pub modifiers: keyboard::Modifiers,
    pub cwd: PathBuf,
}

#[derive(Default)]
struct HoverState {
    cell: Option<GridPoint>,
    ctrl: bool,
    reporting: bool,
    revision: u64,
    hovered: Option<LinkMatch>,
}

impl Surface<'_> {
    fn refresh_hover(
        &self,
        state: &mut HoverState,
        bounds: Rectangle,
        cursor: mouse::Cursor,
        modifiers: keyboard::Modifiers,
    ) -> bool {
        let mode = *self.terminal.screen.term.mode();
        let reporting = mode.intersects(TermMode::MOUSE_MODE) && !modifiers.shift();
        let ctrl = modifiers.control();
        let revision = self.terminal.screen.revision;
        let can_hover = !self.terminal.mouse.is_selecting() && (!reporting || ctrl);
        let cell = if can_hover {
            cursor
                .position_in(bounds)
                .map(|p| Point::new(p.x - PAD, p.y - PAD))
                .and_then(|p| input::cell_at_position(self.terminal, p))
        } else {
            None
        };
        if state.cell == cell
            && state.ctrl == ctrl
            && state.reporting == reporting
            && state.revision == revision
        {
            return false;
        }
        state.cell = cell;
        state.ctrl = ctrl;
        state.reporting = reporting;
        state.revision = revision;
        let next = cell.and_then(|c| self.terminal.screen.detect_link_at(c, &self.cwd));
        let changed = state.hovered != next;
        state.hovered = next;
        changed
    }
}

const PAD: f32 = 10.;

fn color(palette: &ThemePalette, colors: &Colors, ink: Ink) -> Color {
    let index = match ink {
        Ink::Spec(Rgb { r, g, b }) => return Color::from_rgb8(r, g, b),
        Ink::Indexed(i) => i as usize,
        Ink::Named(i) => i as usize,
    };
    if let Some(Rgb { r, g, b }) = colors[index] {
        return Color::from_rgb8(r, g, b);
    }
    to_iced(palette.term_color(index))
}

fn rect(renderer: &mut Renderer, bounds: Rectangle, ink: Color) {
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            ..Default::default()
        },
        ink,
    );
}

impl Widget<Message, Theme, Renderer> for Surface<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<HoverState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(HoverState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let term = self.terminal;
        let s = &term.screen;
        match event {
            Event::Window(window::Event::RedrawRequested(now)) => {
                let hover = tree.state.downcast_mut::<HoverState>();
                if hover.revision != s.revision && cursor.is_over(bounds) {
                    let _ = self.refresh_hover(hover, bounds, cursor, self.modifiers);
                }
                if let Some(deadline) = s.sync_deadline() {
                    if deadline <= *now {
                        shell.publish(Message::FlushSync(self.session_id));
                    } else {
                        shell.request_redraw_at(deadline);
                    }
                }
                let height = (self.font_size * 1.35).ceil();
                let width = <Renderer as text::Renderer>::Paragraph::with_text(glyph(
                    "M",
                    Font::MONOSPACE,
                    self.font_size,
                    height,
                ))
                .min_width()
                .ceil()
                .max(1.);
                let size = vet_terminal::Size::new(
                    ((bounds.width - 2. * PAD) / width) as u16,
                    ((bounds.height - 2. * PAD) / height) as u16,
                    width as u16,
                    height as u16,
                );
                if term.needs_size(size) {
                    shell.publish(Message::Resize {
                        window: self.window,
                        session: self.session_id,
                        size,
                    });
                }
                if self.focused {
                    let point = s.term.grid().cursor.point;
                    shell.request_input_method(&InputMethod::Enabled {
                        cursor: Rectangle {
                            x: bounds.x + PAD + width * point.column.0 as f32,
                            y: bounds.y + PAD + height * point.line.0 as f32,
                            width,
                            height,
                        },
                        purpose: input_method::Purpose::Terminal,
                        preedit: term.preedit.as_ref().map(input_method::Preedit::as_ref),
                    });
                }
            }
            Event::Window(window::Event::Focused) => {
                shell.publish(Message::WindowFocus(self.window, true));
            }
            Event::Window(window::Event::Unfocused) => {
                let hover = tree.state.downcast_mut::<HoverState>();
                if hover.hovered.take().is_some() || hover.cell.take().is_some() {
                    shell.request_redraw();
                }
                shell.publish(Message::WindowFocus(self.window, false));
            }
            Event::Keyboard(key) => {
                if let keyboard::Event::ModifiersChanged(m) = key {
                    let hover = tree.state.downcast_mut::<HoverState>();
                    if self.refresh_hover(hover, bounds, cursor, *m) {
                        shell.request_redraw();
                    }
                }
                if self.focused {
                    shell.publish(Message::Key(self.window, key.clone()));
                    shell.capture_event();
                }
            }
            Event::InputMethod(ime) if self.focused => {
                shell.publish(Message::Ime(self.window, ime.clone()));
                shell.capture_event();
            }
            Event::Mouse(e) => {
                if matches!(e, mouse::Event::CursorLeft) {
                    let hover = tree.state.downcast_mut::<HoverState>();
                    if hover.hovered.take().is_some() || hover.cell.take().is_some() {
                        shell.request_redraw();
                    }
                    return;
                }
                if matches!(e, mouse::Event::CursorEntered) {
                    let hover = tree.state.downcast_mut::<HoverState>();
                    if self.refresh_hover(hover, bounds, cursor, self.modifiers) {
                        shell.request_redraw();
                    }
                    return;
                }
                if matches!(e, mouse::Event::CursorMoved { .. }) {
                    let hover = tree.state.downcast_mut::<HoverState>();
                    if self.refresh_hover(hover, bounds, cursor, self.modifiers) {
                        shell.request_redraw();
                    }
                }
                if matches!(
                    e,
                    mouse::Event::WheelScrolled { .. }
                        | mouse::Event::ButtonPressed(_)
                        | mouse::Event::ButtonReleased(_)
                ) {
                    // Invalidate cached hover cell so scrolling or selection changes refresh cleanly.
                    let hover = tree.state.downcast_mut::<HoverState>();
                    hover.cell = None;
                }
                if matches!(e, mouse::Event::ButtonPressed(mouse::Button::Right))
                    && let Some(abs_pos) = cursor.position_over(bounds)
                    && (!term.mouse.tracking(s.term.mode()) || self.modifiers.shift())
                {
                    shell.publish(Message::FocusPane(self.window, self.pane));
                    shell.publish(Message::OpenContextMenu(
                        self.window,
                        abs_pos,
                        ContextMenuKind::Terminal {
                            pane: self.pane,
                            session: self.session_id,
                        },
                    ));
                    shell.capture_event();
                    return;
                }
                let p = cursor
                    .position_in(bounds)
                    .map(|p| Point::new(p.x - PAD, p.y - PAD));
                if p.is_some() || matches!(e, mouse::Event::ButtonReleased(_)) {
                    if matches!(e, mouse::Event::ButtonPressed(_)) && p.is_some() {
                        shell.publish(Message::FocusPane(self.window, self.pane));
                    }
                    if matches!(e, mouse::Event::CursorMoved { .. })
                        && !term.mouse.tracking(s.term.mode())
                    {
                        return;
                    }
                    shell.publish(Message::TerminalMouse {
                        window: self.window,
                        session: self.session_id,
                        event: *e,
                        position: p,
                    });
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            let hover = tree.state.downcast_ref::<HoverState>();
            if hover.hovered.is_some() && !self.terminal.mouse.is_selecting() {
                mouse::Interaction::Pointer
            } else {
                mouse::Interaction::Text
            }
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let term = self.terminal;
        let hover = tree.state.downcast_ref::<HoverState>();
        let hovered_cells = (!term.mouse.is_selecting())
            .then(|| hover.hovered.as_ref().map(|m| m.cells.as_slice()))
            .flatten();
        let content = term.screen.term.renderable_content();
        let bounds = layout.bounds();
        let width = f32::from(term.screen.size.width);
        let height = f32::from(term.screen.size.height);
        let palette = &self.palette;
        let background = to_iced_alpha(palette.background, self.opacity);
        let solid_bg = to_iced(palette.background);
        rect(renderer, bounds, background);
        let cursor_color = color(
            palette,
            content.colors,
            Ink::Named(vet_terminal::ansi::NamedColor::Cursor),
        );
        let cursor_fg = to_iced(palette.cursor_accent);
        let selection_bg = to_iced(palette.selection);
        let find_bg = to_iced(palette.ansi[3]);
        let find_fg = solid_bg;
        renderer.with_layer(bounds, |renderer| {
            for item in content.display_iter {
                let cell = item.cell;
                let flags = cell.flags;
                if flags.contains(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                let Some(p) = point_to_viewport(content.display_offset, item.point) else {
                    continue;
                };
                let x = bounds.x + PAD + p.column.0 as f32 * width;
                let y = bounds.y + PAD + p.line as f32 * height;
                let area = Rectangle {
                    x,
                    y,
                    width: if flags.contains(Flags::WIDE_CHAR) {
                        width * 2.
                    } else {
                        width
                    },
                    height,
                };
                let mut fg = color(palette, content.colors, cell.fg);
                let mut bg = color(palette, content.colors, cell.bg);
                if flags.contains(Flags::INVERSE) {
                    std::mem::swap(&mut fg, &mut bg);
                }
                if flags.contains(Flags::DIM) {
                    fg.a = 0.65;
                }
                if content
                    .selection
                    .as_ref()
                    .is_some_and(|s| s.contains(item.point))
                {
                    bg = selection_bg;
                }
                if term
                    .screen
                    .found
                    .as_ref()
                    .is_some_and(|range| range.contains(&item.point))
                {
                    bg = find_bg;
                    fg = find_fg;
                }
                let cursor = if item.point == content.cursor.point {
                    if !self.focused && content.cursor.shape != CursorShape::Hidden {
                        CursorShape::HollowBlock
                    } else if !self.cursor_visible {
                        CursorShape::Hidden
                    } else if content.cursor.shape == CursorShape::Block {
                        match self.cursor_style {
                            CursorPreference::Block => CursorShape::Block,
                            CursorPreference::Beam => CursorShape::Beam,
                            CursorPreference::Underline => CursorShape::Underline,
                        }
                    } else {
                        content.cursor.shape
                    }
                } else {
                    CursorShape::Hidden
                };
                if cursor == CursorShape::Block {
                    bg = cursor_color;
                    fg = cursor_fg;
                }
                if bg != solid_bg {
                    rect(renderer, area, bg);
                }
                if !flags.contains(Flags::HIDDEN) && cell.c != ' ' && !cell.c.is_control() {
                    let mut chars = cell.c.to_string();
                    if let Some(extra) = cell.zerowidth() {
                        chars.extend(extra);
                    }
                    let mut font = Font::MONOSPACE;
                    if flags.contains(Flags::BOLD) {
                        font.weight = font::Weight::Bold;
                    }
                    if flags.contains(Flags::ITALIC) {
                        font.style = font::Style::Italic;
                    }
                    renderer.fill_text(
                        glyph(chars, font, self.font_size, height),
                        Point::new(x, y),
                        fg,
                        bounds,
                    );
                }
                let is_hovered_link =
                    hovered_cells.is_some_and(|cells| cells.contains(&item.point));
                if flags.intersects(Flags::ALL_UNDERLINES) || is_hovered_link {
                    rect(
                        renderer,
                        Rectangle {
                            y: y + height - 2.,
                            height: 1.,
                            ..area
                        },
                        fg,
                    );
                }
                if flags.contains(Flags::STRIKEOUT) {
                    rect(
                        renderer,
                        Rectangle {
                            y: y + height * 0.5,
                            height: 1.,
                            ..area
                        },
                        fg,
                    );
                }
                match cursor {
                    CursorShape::Beam => {
                        rect(renderer, Rectangle { width: 2., ..area }, cursor_color)
                    }
                    CursorShape::Underline => rect(
                        renderer,
                        Rectangle {
                            y: y + height - 2.,
                            height: 2.,
                            ..area
                        },
                        cursor_color,
                    ),
                    CursorShape::HollowBlock => renderer.fill_quad(
                        renderer::Quad {
                            bounds: area,
                            border: iced::Border::default().color(cursor_color).width(1),
                            ..Default::default()
                        },
                        Color::TRANSPARENT,
                    ),
                    _ => {}
                }
            }

            // Render decoded Sixel and Kitty graphics images anchored to their scrolling grid line.
            if !term
                .screen
                .term
                .mode()
                .contains(vet_terminal::term::TermMode::ALT_SCREEN)
            {
                let display_offset = content.display_offset as i32;
                let max_vis_y = bounds.y + bounds.height;
                // Subtle left-edge semantic prompt markers (OSC 133).
                let ok_color = to_iced(palette.ansi[2]);
                let err_color = to_iced(palette.ansi[1]);
                let pending_color = to_iced_alpha(palette.accent, 0.7);
                for mark in &term.screen.prompts {
                    let viewport_row = mark.prompt_line + display_offset;
                    if viewport_row < 0 || viewport_row >= i32::from(term.screen.size.rows) {
                        continue;
                    }
                    let py = bounds.y + PAD + viewport_row as f32 * height;
                    let marker_color = match mark.exit_code {
                        Some(0) => ok_color,
                        Some(_) => err_color,
                        None => pending_color,
                    };
                    rect(
                        renderer,
                        Rectangle {
                            x: bounds.x + 2.0,
                            y: py + 2.0,
                            width: 3.0,
                            height: (height - 4.0).max(3.0),
                        },
                        marker_color,
                    );
                }

                for img in &term.screen.images {
                    let viewport_row = img.anchor_line + display_offset;
                    let base_x = bounds.x + PAD + img.anchor_col as f32 * width;
                    let base_y = bounds.y + PAD + viewport_row as f32 * height;
                    if base_y + f32::from(img.height) < bounds.y || base_y > max_vis_y {
                        continue;
                    }
                    for span in &img.spans {
                        let rx = base_x + f32::from(span.x);
                        let ry = base_y + f32::from(span.y);
                        if ry + f32::from(span.h) < bounds.y || ry > max_vis_y {
                            continue;
                        }
                        rect(
                            renderer,
                            Rectangle {
                                x: rx,
                                y: ry,
                                width: f32::from(span.w),
                                height: f32::from(span.h),
                            },
                            Color::from_rgb8(span.r, span.g, span.b),
                        );
                    }
                }
            }

            // Distinct warning border when synchronized broadcast input is active on this tab.
            if self.broadcasting {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds,
                        border: iced::Border::default()
                            .color(to_iced_alpha(palette.ansi[3], 0.85))
                            .width(2),
                        ..Default::default()
                    },
                    Color::TRANSPARENT,
                );
            }
        });
    }
}
