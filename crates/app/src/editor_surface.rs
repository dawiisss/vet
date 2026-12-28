use crate::{
    app::{EditorPane, Message},
    chrome_ui::ContextMenuKind,
    theme_ui::{to_iced, to_iced_alpha},
    ui_style::glyph,
};
use iced::{
    Color, Event, Font, Length, Point, Rectangle, Renderer, Size, Theme,
    advanced::{
        Clipboard, InputMethod, Layout, Renderer as _, Shell, Widget, input_method, layout,
        renderer,
        text::{self, Paragraph as _, Renderer as _},
        widget::Tree,
    },
    mouse, window,
};
use vet_core::{DocumentId, PaneId, ThemePalette, WindowId};
use vet_editor::{Position, TokenKind, highlight_line, visual_col_to_byte};

pub struct EditorSurface<'a> {
    pub window: WindowId,
    pub pane: PaneId,
    pub doc_id: DocumentId,
    pub editor: &'a EditorPane,
    pub focused: bool,
    pub word_wrap: bool,
    pub font_size: f32,
    pub palette: ThemePalette,
}

const PAD_X: f32 = 10.0;
const PAD_Y: f32 = 8.0;
const GUTTER_GAP: f32 = 12.0;

#[derive(Clone, Copy, Debug)]
struct VisualRow {
    line_idx: usize,
    /// Starting visual column (in expanded tab spaces) within `line_idx`.
    col_start: usize,
    /// Exclusive ending visual column within `line_idx` (`usize::MAX` when unwrapped).
    col_end: usize,
    is_first: bool,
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

fn build_visual_rows(
    doc: &vet_editor::Document,
    start_line: usize,
    visible_rows: usize,
    wrap_cols: usize,
    word_wrap: bool,
) -> Vec<VisualRow> {
    let line_count = doc.line_count();
    let mut rows = Vec::with_capacity(visible_rows);
    let wrap_w = wrap_cols.max(8);
    let mut line_idx = start_line.min(line_count.saturating_sub(1));
    while line_idx < line_count && rows.len() < visible_rows {
        if !word_wrap {
            rows.push(VisualRow {
                line_idx,
                col_start: 0,
                col_end: usize::MAX,
                is_first: true,
            });
        } else {
            let line = doc.line(line_idx).unwrap_or("");
            let total_cols = visual_cols(line);
            if total_cols <= wrap_w {
                rows.push(VisualRow {
                    line_idx,
                    col_start: 0,
                    col_end: wrap_w,
                    is_first: true,
                });
            } else {
                let mut col = 0usize;
                let mut first = true;
                while col < total_cols && rows.len() < visible_rows {
                    rows.push(VisualRow {
                        line_idx,
                        col_start: col,
                        col_end: col + wrap_w,
                        is_first: first,
                    });
                    col += wrap_w;
                    first = false;
                }
            }
        }
        line_idx += 1;
    }
    rows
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
        let max_cols = ((bounds.width - gutter_w - 4.0) / char_w).floor().max(8.0) as usize;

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
                            x: bounds.x + gutter_w + (col % max_cols.max(1)) as f32 * char_w,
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
                        let pos = self.point_to_pos(
                            local,
                            gutter_w,
                            char_w,
                            line_h,
                            visible_lines,
                            max_cols,
                        );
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
                        let pos = self.point_to_pos(
                            local,
                            gutter_w,
                            char_w,
                            line_h,
                            visible_lines,
                            max_cols,
                        );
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
        let bracket_bg = to_iced_alpha(palette.accent, 0.22);
        let bracket_border = to_iced_alpha(palette.accent, 0.75);

        fill_rect(renderer, bounds, bg);
        fill_rect(
            renderer,
            Rectangle {
                width: gutter_w - 4.0,
                ..bounds
            },
            gutter_bg,
        );

        let all_selections = doc.all_selections();
        let cursor = doc.cursor();
        let bracket_pair = doc.matching_bracket();
        let visible_rows = ((bounds.height - PAD_Y) / line_h).ceil().max(1.0) as usize;
        let max_cols = ((bounds.width - gutter_w - 4.0) / char_w).floor().max(1.0) as usize;
        let start_line = doc.scroll_line.min(line_count.saturating_sub(1));
        let visual_rows =
            build_visual_rows(doc, start_line, visible_rows, max_cols, self.word_wrap);
        let digits = line_count.max(1).to_string().len().max(3);

        renderer.with_layer(bounds, |renderer| {
            for (row_idx, vrow) in visual_rows.iter().enumerate() {
                let y = bounds.y + PAD_Y + row_idx as f32 * line_h;
                let line_idx = vrow.line_idx;
                let line = doc.line(line_idx).unwrap_or("");
                let row_end_limit = if self.word_wrap {
                    vrow.col_end
                } else {
                    vrow.col_start + max_cols
                };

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

                // Line number in gutter (only on the first visual row of a wrapped line).
                if vrow.is_first {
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
                }

                // Selection highlights for all active cursors on this visual row.
                for sel in &all_selections {
                    if sel.is_empty() {
                        continue;
                    }
                    let (sel_start, sel_end) = sel.ordered();
                    if line_idx < sel_start.line || line_idx > sel_end.line {
                        continue;
                    }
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
                    let clamped_s = s_col.max(vrow.col_start);
                    let clamped_e = e_col.min(row_end_limit);
                    if clamped_e > clamped_s {
                        fill_rect(
                            renderer,
                            Rectangle {
                                x: bounds.x
                                    + gutter_w
                                    + (clamped_s - vrow.col_start) as f32 * char_w,
                                y,
                                width: (clamped_e - clamped_s) as f32 * char_w,
                                height: line_h,
                            },
                            selection_bg,
                        );
                    }
                }

                // Matching bracket pair highlight.
                if let Some((b1, b2)) = bracket_pair {
                    for bpos in [b1, b2] {
                        if bpos.line == line_idx {
                            let b_col = visual_cols(&line[..bpos.col.min(line.len())]);
                            if b_col >= vrow.col_start && b_col < row_end_limit {
                                let bx =
                                    bounds.x + gutter_w + (b_col - vrow.col_start) as f32 * char_w;
                                renderer.fill_quad(
                                    renderer::Quad {
                                        bounds: Rectangle {
                                            x: bx,
                                            y: y + 1.0,
                                            width: char_w,
                                            height: (line_h - 2.0).max(2.0),
                                        },
                                        border: iced::Border::default()
                                            .color(bracket_border)
                                            .width(1),
                                        ..Default::default()
                                    },
                                    bracket_bg,
                                );
                            }
                        }
                    }
                }

                // Syntax-highlighted tokens sliced cleanly to [vrow.col_start..row_end_limit).
                let mut col_offset = 0usize;
                for token in highlight_line(doc.language(), line) {
                    if col_offset >= row_end_limit {
                        break;
                    }
                    let seg = &line[token.range];
                    let expanded = expand_tabs(seg);
                    let width_cols = expanded.chars().count();
                    let tok_end = col_offset + width_cols;
                    if tok_end > vrow.col_start && col_offset < row_end_limit {
                        let skip = vrow.col_start.saturating_sub(col_offset);
                        let draw_start = col_offset.max(vrow.col_start);
                        let take_n = row_end_limit.saturating_sub(draw_start);
                        let draw_str: String = expanded.chars().skip(skip).take(take_n).collect();
                        if !draw_str.trim().is_empty() {
                            renderer.fill_text(
                                glyph(draw_str, Font::MONOSPACE, self.font_size, line_h),
                                Point::new(
                                    bounds.x
                                        + gutter_w
                                        + (draw_start - vrow.col_start) as f32 * char_w,
                                    y,
                                ),
                                token_color(palette, token.kind),
                                bounds,
                            );
                        }
                    }
                    col_offset = tok_end;
                }

                // Carets for all active cursors on this visual row.
                for sel in &all_selections {
                    let cpos = sel.head;
                    if cpos.line != line_idx {
                        continue;
                    }
                    let c_col = visual_cols(&line[..cpos.col.min(line.len())]);
                    let in_row = if !self.word_wrap {
                        c_col < row_end_limit
                    } else {
                        c_col >= vrow.col_start
                            && (c_col < vrow.col_end
                                || (c_col == vrow.col_end
                                    && c_col == visual_cols(line)
                                    && row_idx + 1 >= visual_rows.len()
                                    || visual_rows
                                        .get(row_idx + 1)
                                        .is_none_or(|n| n.line_idx != line_idx)))
                    };
                    if !in_row {
                        continue;
                    }
                    let rel_col = c_col.saturating_sub(vrow.col_start);
                    let caret_x = bounds.x + gutter_w + rel_col as f32 * char_w;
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
                    } else if cpos == cursor {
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
    fn point_to_pos(
        &self,
        local: Point,
        gutter_w: f32,
        char_w: f32,
        line_h: f32,
        visible_rows: usize,
        max_cols: usize,
    ) -> Position {
        let rel_row = ((local.y - PAD_Y).max(0.0) / line_h).floor() as usize;
        if !self.word_wrap {
            let line_idx = (self.editor.doc.scroll_line + rel_row)
                .min(self.editor.doc.line_count().saturating_sub(1));
            let line = self.editor.doc.line(line_idx).unwrap_or("");
            let target_col = ((local.x - gutter_w).max(0.0) / char_w).round() as usize;
            let byte_col = visual_col_to_byte(line, target_col);
            return Position::new(line_idx, byte_col);
        }
        let rows = build_visual_rows(
            &self.editor.doc,
            self.editor.doc.scroll_line,
            visible_rows.max(rel_row + 1),
            max_cols,
            true,
        );
        let Some(vrow) = rows.get(rel_row).or_else(|| rows.last()) else {
            return Position::new(0, 0);
        };
        let line = self.editor.doc.line(vrow.line_idx).unwrap_or("");
        let local_col = ((local.x - gutter_w).max(0.0) / char_w).round() as usize;
        let target_col = vrow.col_start + local_col.min(max_cols);
        let byte_col = visual_col_to_byte(line, target_col);
        Position::new(vrow.line_idx, byte_col)
    }
}
