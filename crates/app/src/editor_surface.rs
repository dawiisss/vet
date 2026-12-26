use crate::{
    app::{EditorPane, Message},
    chrome_ui::ContextMenuKind,
    theme_ui::to_iced,
};
use iced::{
    Color, Event, Font, Length, Point, Rectangle, Renderer, Size, Theme,
    advanced::{
        Clipboard, InputMethod, Layout, Renderer as _, Shell, Widget, input_method, layout,
        renderer,
        text::{self, Paragraph as _, Renderer as _},
        widget::Tree,
    },
    alignment, mouse, window,
};
use vet_core::{DocumentId, PaneId, ThemePalette, WindowId};
use vet_editor::{Position, TokenKind, highlight_line, visual_col_to_byte};

pub struct EditorSurface<'a> {
    pub window: WindowId,
    pub pane: PaneId,
    pub doc_id: DocumentId,
    pub editor: &'a EditorPane,
    pub focused: bool,
    pub font_size: f32,
    pub palette: ThemePalette,
}

const PAD_X: f32 = 10.0;
const PAD_Y: f32 = 8.0;
const GUTTER_GAP: f32 = 12.0;

fn glyph<T>(content: T, font: Font, size: f32, height: f32) -> text::Text<T> {
    text::Text {
        content,
        font,
        size: size.into(),
        bounds: Size::new(f32::INFINITY, height),
        align_x: text::Alignment::Left,
        align_y: alignment::Vertical::Top,
        line_height: text::LineHeight::Absolute(height.into()),
        shaping: text::Shaping::Auto,
        wrapping: text::Wrapping::None,
    }
}

fn token_color(palette: &ThemePalette, kind: TokenKind) -> Color {
    match kind {
        TokenKind::Plain => to_iced(palette.foreground),
        TokenKind::Keyword => to_iced(palette.accent),
        TokenKind::Type => to_iced(palette.ansi[3]),
        TokenKind::String => to_iced(palette.ansi[2]),
        TokenKind::Comment => to_iced(palette.muted()),
        TokenKind::Number => to_iced(palette.ansi[1]),
        TokenKind::Attribute => to_iced(palette.ansi[4]),
    }
}

fn fill_rect(renderer: &mut Renderer, bounds: Rectangle, color: Color) {
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            ..Default::default()
        },
        color,
    );
}

fn cell_metrics(font_size: f32) -> (f32, f32) {
    let height = (font_size * 1.4).ceil();
    let width = <Renderer as text::Renderer>::Paragraph::with_text(glyph(
        "M",
        Font::MONOSPACE,
        font_size,
        height,
    ))
    .min_width()
    .ceil()
    .max(1.0);
    (width, height)
}

fn gutter_width(line_count: usize, char_width: f32) -> f32 {
    let digits = line_count.max(1).to_string().len().max(3) as f32;
    PAD_X + digits * char_width + GUTTER_GAP
}

fn visual_cols(slice: &str) -> usize {
    let mut cols = 0usize;
    for ch in slice.chars() {
        if ch == '\t' {
            cols += 4;
        } else {
            cols += 1;
        }
    }
    cols
}

fn expand_tabs(s: &str) -> String {
    if !s.contains('\t') {
        return s.to_owned();
    }
    s.replace('\t', "    ")
}

impl Widget<Message, Theme, Renderer> for EditorSurface<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn update(
        &mut self,
        _: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let (char_w, line_h) = cell_metrics(self.font_size);
        let visible_lines = ((bounds.height - 2.0 * PAD_Y) / line_h).floor().max(1.0) as usize;
        let gutter_w = gutter_width(self.editor.doc.line_count(), char_w);

        match event {
            Event::Window(window::Event::RedrawRequested(_)) => {
                if self.editor.visible_lines != visible_lines {
                    shell.publish(Message::EditorViewport {
                        window: self.window,
                        doc: self.doc_id,
                        visible_lines,
                    });
                }
                if self.focused {
                    let cur = self.editor.doc.cursor();
                    let rel_line = cur.line.saturating_sub(self.editor.doc.scroll_line);
                    let line_str = self.editor.doc.line(cur.line).unwrap_or("");
                    let col = visual_cols(&line_str[..cur.col.min(line_str.len())]);
                    shell.request_input_method(&InputMethod::Enabled {
                        cursor: Rectangle {
                            x: bounds.x + gutter_w + col as f32 * char_w,
                            y: bounds.y + PAD_Y + rel_line as f32 * line_h,
                            width: char_w,
                            height: line_h,
                        },
                        purpose: input_method::Purpose::Normal,
                        preedit: self
                            .editor
                            .preedit
                            .as_ref()
                            .map(input_method::Preedit::as_ref),
                    });
                }
            }
            Event::Window(window::Event::Focused) => {
                shell.publish(Message::WindowFocus(self.window, true));
            }
            Event::Window(window::Event::Unfocused) => {
                shell.publish(Message::WindowFocus(self.window, false));
            }
            Event::Keyboard(key) if self.focused => {
                shell.publish(Message::Key(self.window, key.clone()));
                shell.capture_event();
            }
            Event::InputMethod(ime) if self.focused => {
                shell.publish(Message::Ime(self.window, ime.clone()));
                shell.capture_event();
            }
            Event::Mouse(e) => {
                let Some(local) = cursor.position_in(bounds) else {
                    if matches!(e, mouse::Event::ButtonReleased(_)) && self.editor.selecting {
                        shell.publish(Message::EditorMouseUp {
                            window: self.window,
                            doc: self.doc_id,
                        });
                    }
                    return;
                };
                match e {
                    mouse::Event::ButtonPressed(mouse::Button::Left) => {
                        let pos = self.point_to_pos(local, gutter_w, char_w, line_h);
                        shell.publish(Message::FocusPane(self.window, self.pane));
                        shell.publish(Message::EditorClick {
                            window: self.window,
                            doc: self.doc_id,
                            pos,
                        });
                        shell.capture_event();
                    }
                    mouse::Event::ButtonPressed(mouse::Button::Right) => {
                        let abs_pos = cursor.position().unwrap_or(bounds.position());
                        shell.publish(Message::FocusPane(self.window, self.pane));
                        shell.publish(Message::OpenContextMenu(
                            self.window,
                            abs_pos,
                            ContextMenuKind::Editor {
                                pane: self.pane,
                                doc: self.doc_id,
                            },
                        ));
                        shell.capture_event();
                    }
                    mouse::Event::CursorMoved { .. } if self.editor.selecting => {
                        let pos = self.point_to_pos(local, gutter_w, char_w, line_h);
                        shell.publish(Message::EditorDrag {
                            window: self.window,
                            doc: self.doc_id,
                            pos,
                        });
                    }
                    mouse::Event::ButtonReleased(mouse::Button::Left) if self.editor.selecting => {
                        shell.publish(Message::EditorMouseUp {
                            window: self.window,
                            doc: self.doc_id,
                        });
                    }
                    mouse::Event::WheelScrolled { delta } => {
                        let rows = match delta {
                            mouse::ScrollDelta::Lines { y, .. } => -(y * 3.0).round() as isize,
                            mouse::ScrollDelta::Pixels { y, .. } => -(y / line_h).round() as isize,
                        };
                        if rows != 0 {
                            shell.publish(Message::EditorScroll {
                                window: self.window,
                                doc: self.doc_id,
                                delta: rows,
                            });
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        _: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let (char_w, line_h) = cell_metrics(self.font_size);
        let doc = &self.editor.doc;
        let line_count = doc.line_count();
        let gutter_w = gutter_width(line_count, char_w);

        let palette = &self.palette;
        let bg = to_iced(palette.mantle());
        let gutter_bg = to_iced(palette.crust());
        let active_line_bg = to_iced(palette.surface());
        let selection_bg = to_iced(palette.selection);
        let caret_color = to_iced(palette.cursor);
        let gutter_fg = to_iced(palette.muted());
        let gutter_active_fg = to_iced(palette.accent);

        fill_rect(renderer, bounds, bg);
        fill_rect(
            renderer,
            Rectangle {
                width: gutter_w - 4.0,
                ..bounds
            },
            gutter_bg,
        );

        let (sel_start, sel_end) = doc.selection().ordered();
        let has_sel = !doc.selection().is_empty();
        let cursor = doc.cursor();
        let visible_rows = ((bounds.height - PAD_Y) / line_h).ceil().max(1.0) as usize;
        let start_line = doc.scroll_line.min(line_count.saturating_sub(1));
        let end_line = (start_line + visible_rows).min(line_count);
        let digits = line_count.max(1).to_string().len().max(3);

        renderer.with_layer(bounds, |renderer| {
            for (row_idx, line_idx) in (start_line..end_line).enumerate() {
                let y = bounds.y + PAD_Y + row_idx as f32 * line_h;
                let line = doc.line(line_idx).unwrap_or("");

                if line_idx == cursor.line {
                    fill_rect(
                        renderer,
                        Rectangle {
                            x: bounds.x + gutter_w - 4.0,
                            y,
                            width: (bounds.width - gutter_w + 4.0).max(0.0),
                            height: line_h,
                        },
                        active_line_bg,
                    );
                }

                // Line number in gutter
                let num = format!("{:>width$}", line_idx + 1, width = digits);
                renderer.fill_text(
                    glyph(num, Font::MONOSPACE, self.font_size * 0.9, line_h),
                    Point::new(bounds.x + PAD_X, y + 1.0),
                    if line_idx == cursor.line {
                        gutter_active_fg
                    } else {
                        gutter_fg
                    },
                    bounds,
                );

                // Selection highlight on this line
                if has_sel && line_idx >= sel_start.line && line_idx <= sel_end.line {
                    let s_col = if line_idx == sel_start.line {
                        visual_cols(&line[..sel_start.col.min(line.len())])
                    } else {
                        0
                    };
                    let e_col = if line_idx == sel_end.line {
                        visual_cols(&line[..sel_end.col.min(line.len())])
                    } else {
                        visual_cols(line) + 1
                    };
                    if e_col > s_col {
                        fill_rect(
                            renderer,
                            Rectangle {
                                x: bounds.x + gutter_w + s_col as f32 * char_w,
                                y,
                                width: (e_col - s_col) as f32 * char_w,
                                height: line_h,
                            },
                            selection_bg,
                        );
                    }
                }

                // Syntax-highlighted tokens (clipped to visible pane columns so narrow panes never bleed on tiny-skia)
                let max_cols = ((bounds.width - gutter_w - 4.0) / char_w).floor().max(0.0) as usize;
                let mut col_offset = 0usize;
                for token in highlight_line(doc.language(), line) {
                    if col_offset >= max_cols {
                        break;
                    }
                    let seg = &line[token.range];
                    let expanded = expand_tabs(seg);
                    let width_cols = expanded.chars().count();
                    let remaining = max_cols - col_offset;
                    let draw_str: String = if width_cols > remaining {
                        expanded.chars().take(remaining).collect()
                    } else {
                        expanded
                    };
                    if !draw_str.trim().is_empty() {
                        renderer.fill_text(
                            glyph(draw_str, Font::MONOSPACE, self.font_size, line_h),
                            Point::new(bounds.x + gutter_w + col_offset as f32 * char_w, y),
                            token_color(palette, token.kind),
                            bounds,
                        );
                    }
                    col_offset += width_cols;
                }

                // Caret on active line
                if line_idx == cursor.line {
                    let c_col = visual_cols(&line[..cursor.col.min(line.len())]);
                    let caret_x = bounds.x + gutter_w + c_col as f32 * char_w;
                    if self.focused {
                        fill_rect(
                            renderer,
                            Rectangle {
                                x: caret_x,
                                y: y + 1.0,
                                width: 2.0,
                                height: (line_h - 2.0).max(2.0),
                            },
                            caret_color,
                        );
                    } else {
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: Rectangle {
                                    x: caret_x,
                                    y: y + 1.0,
                                    width: char_w,
                                    height: (line_h - 2.0).max(2.0),
                                },
                                border: iced::Border::default().color(gutter_fg).width(1),
                                ..Default::default()
                            },
                            Color::TRANSPARENT,
                        );
                    }
                }
            }
        });
    }
}

impl EditorSurface<'_> {
    fn point_to_pos(&self, local: Point, gutter_w: f32, char_w: f32, line_h: f32) -> Position {
        let rel_row = ((local.y - PAD_Y).max(0.0) / line_h).floor() as usize;
        let line_idx = (self.editor.doc.scroll_line + rel_row)
            .min(self.editor.doc.line_count().saturating_sub(1));
        let line = self.editor.doc.line(line_idx).unwrap_or("");
        let target_col = ((local.x - gutter_w).max(0.0) / char_w).round() as usize;
        let byte_col = visual_col_to_byte(line, target_col);
        Position::new(line_idx, byte_col)
    }
}
