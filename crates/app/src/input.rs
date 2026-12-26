use crate::app::{Message, TerminalPane};
use iced::{
    Point, Task, clipboard,
    keyboard::{Key, Modifiers, key::Named::*},
    mouse::{Button, Event, ScrollDelta},
};
use std::path::Path;
use vet_core::WindowId;
use vet_terminal::{
    LinkTarget,
    grid::Scroll,
    index::{Column, Point as Cell, Side},
    selection::{Selection, SelectionType},
    term::{TermMode as Mode, viewport_to_point},
};

pub fn paste(data: &str, bracketed: bool) -> Vec<u8> {
    let clean = data.replace(['\x1b', '\0', '\x03', '\u{9b}'], "");
    if bracketed {
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        clean.replace("\r\n", "\n").replace('\n', "\r").into_bytes()
    }
}

pub fn encode(
    key: Key<&str>,
    modified: Key<&str>,
    m: Modifiers,
    text: Option<&str>,
    mode: Mode,
) -> Option<Vec<u8>> {
    let mods = 1 + u8::from(m.shift()) + 2 * u8::from(m.alt()) + 4 * u8::from(m.control());
    let special = |final_char: char, ss3: bool| {
        if mods > 1 {
            format!("\x1b[1;{mods}{final_char}")
        } else if ss3 {
            format!("\x1bO{final_char}")
        } else {
            format!("\x1b[{final_char}")
        }
    };
    let tilde = |n: u8| {
        if mods == 1 {
            format!("\x1b[{n}~")
        } else {
            format!("\x1b[{n};{mods}~")
        }
    };
    let mut bytes = match key {
        Key::Named(named) => {
            let app = mode.contains(Mode::APP_CURSOR);
            let sequence = match named {
                ArrowUp => special('A', app),
                ArrowDown => special('B', app),
                ArrowRight => special('C', app),
                ArrowLeft => special('D', app),
                Home => special('H', app),
                End => special('F', app),
                Insert => tilde(2),
                Delete => tilde(3),
                PageUp => tilde(5),
                PageDown => tilde(6),
                F1 => special('P', true),
                F2 => special('Q', true),
                F3 => special('R', true),
                F4 => special('S', true),
                F5 => tilde(15),
                F6 => tilde(17),
                F7 => tilde(18),
                F8 => tilde(19),
                F9 => tilde(20),
                F10 => tilde(21),
                F11 => tilde(23),
                F12 => tilde(24),
                Tab if m.shift() => "\x1b[Z".into(),
                _ => String::new(),
            };
            if !sequence.is_empty() {
                return Some(sequence.into_bytes());
            }
            match named {
                Enter => vec![b'\r'],
                Tab => vec![b'\t'],
                Backspace if m.control() => vec![23],
                Backspace => vec![127],
                Escape => vec![27],
                Space => vec![if m.control() { 0 } else { 32 }],
                _ => text?.as_bytes().to_vec(),
            }
        }
        Key::Character(s) if m.control() && !m.alt() && s.len() == 1 => {
            match s.as_bytes()[0].to_ascii_uppercase() {
                b'@'..=b'_' => vec![s.as_bytes()[0] & 31],
                b'2' | b' ' => vec![0],
                b'3'..=b'7' => vec![s.as_bytes()[0] - b'3' + 27],
                b'8' | b'?' => vec![127],
                _ => return None,
            }
        }
        _ => text
            .or({
                if let Key::Character(s) = modified {
                    Some(s)
                } else {
                    None
                }
            })?
            .as_bytes()
            .to_vec(),
    };
    // Ctrl+Alt can mean AltGr. Do not prefix composed text.
    if m.alt() && !m.control() && !bytes.starts_with(&[27]) {
        bytes.insert(0, 27)
    }
    (!bytes.is_empty()).then_some(bytes)
}

#[derive(Default)]
pub struct Pointer {
    pressed: Option<u8>,
    selecting: bool,
    pending_link: Option<(Cell, LinkTarget)>,
    last: Option<(u16, u16)>,
    pixels: f32,
}

/// Map a point relative to the terminal text grid origin (after removing padding)
/// to an exact grid `Cell`, returning `None` if the point lies outside the grid.
pub fn cell_at_position(pane: &TerminalPane, p: Point) -> Option<Cell> {
    let size = pane.screen.size;
    if p.x < 0.0 || p.y < 0.0 {
        return None;
    }
    let col = (p.x / f32::from(size.width)) as usize;
    let row = (p.y / f32::from(size.height)) as usize;
    if col >= usize::from(size.cols) || row >= usize::from(size.rows) {
        return None;
    }
    Some(viewport_to_point(
        pane.screen.term.grid().display_offset(),
        Cell::new(row, Column(col)),
    ))
}

fn report(mode: Mode, code: u8, x: u16, y: u16, release: bool) -> Vec<u8> {
    if mode.contains(Mode::SGR_MOUSE) {
        return format!("\x1b[<{code};{x};{y}{}", if release { 'm' } else { 'M' }).into_bytes();
    }
    let mut data = vec![27, 91, 77, 32 + if release { code | 3 } else { code }];
    for coord in [x, y] {
        if mode.contains(Mode::UTF8_MOUSE) {
            data.extend_from_slice(
                char::from_u32(u32::from(coord) + 32)
                    .unwrap()
                    .encode_utf8(&mut [0; 4])
                    .as_bytes(),
            );
        } else if coord <= 223 {
            data.push((coord + 32) as u8)
        } else {
            return vec![];
        }
    }
    data
}

pub fn handle_pointer(
    pane: &mut TerminalPane,
    window: WindowId,
    modifiers: Modifiers,
    cwd: &Path,
    event: Event,
    position: Option<Point>,
) -> Task<Message> {
    let mode = *pane.screen.term.mode();
    let reporting = mode.intersects(Mode::MOUSE_MODE) && !modifiers.shift();
    let size = pane.screen.size;
    let Some(p) = position else {
        if matches!(event, Event::ButtonReleased(_)) {
            pane.mouse = Pointer::default()
        }
        return Task::none();
    };
    let col = p.x / f32::from(size.width);
    let x = (col as u16).min(size.cols - 1) + 1;
    let y = ((p.y / f32::from(size.height)) as u16).min(size.rows - 1) + 1;
    let side = if col.fract() < 0.5 {
        Side::Left
    } else {
        Side::Right
    };
    let cell = viewport_to_point(
        pane.screen.term.grid().display_offset(),
        Cell::new(usize::from(y - 1), Column(usize::from(x - 1))),
    );
    let exact_cell = cell_at_position(pane, p);
    let mods = 8 * u8::from(modifiers.alt()) + 16 * u8::from(modifiers.control());
    match event {
        Event::WheelScrolled { delta } => {
            let lines = match delta {
                ScrollDelta::Lines { y, .. } => (y * 3.).round() as i32,
                ScrollDelta::Pixels { y, .. } => {
                    pane.mouse.pixels += y / f32::from(size.height);
                    let rows = pane.mouse.pixels.trunc();
                    pane.mouse.pixels -= rows;
                    rows as i32
                }
            }
            .clamp(-100, 100);
            if reporting {
                let code = if lines > 0 { 64 } else { 65 };
                pane.send(
                    report(mode, code + mods, x, y, false).repeat(lines.unsigned_abs() as usize),
                );
            } else if mode.contains(Mode::ALT_SCREEN | Mode::ALTERNATE_SCROLL) && !modifiers.shift()
            {
                let arrows = if lines > 0 { b"\x1bOA" } else { b"\x1bOB" };
                pane.send(arrows.repeat(lines.unsigned_abs() as usize));
            } else {
                pane.screen.term.scroll_display(Scroll::Delta(lines));
            }
        }
        // Ctrl+Click always attempts to open links, even when a TUI has mouse reporting enabled.
        Event::ButtonPressed(Button::Left) if modifiers.control() => {
            if let Some(link_cell) = exact_cell
                && let Some(matched) = pane.screen.detect_link_at(link_cell, cwd)
            {
                pane.mouse.pending_link = None;
                pane.mouse.selecting = false;
                return Task::done(Message::ActivateLink(window, matched.target));
            }
            if reporting {
                pane.mouse.pressed = Some(0);
                pane.send(report(mode, mods, x, y, false));
            } else {
                pane.mouse.pending_link = None;
                pane.mouse.selecting = true;
                pane.screen.term.selection =
                    Some(Selection::new(SelectionType::Simple, cell, side));
            }
        }
        Event::ButtonPressed(button) if reporting => {
            let code = match button {
                Button::Left => 0,
                Button::Middle => 1,
                Button::Right => 2,
                _ => return Task::none(),
            };
            pane.mouse.pressed = Some(code);
            pane.send(report(mode, code + mods, x, y, false));
        }
        Event::ButtonReleased(button) => {
            if let Some(code) = pane.mouse.pressed.take() {
                pane.send(report(mode, code + mods, x, y, true));
            }
            pane.mouse.selecting = false;
            if button == Button::Left
                && let Some((start_cell, target)) = pane.mouse.pending_link.take()
                && exact_cell == Some(start_cell)
            {
                pane.screen.term.selection = None;
                return Task::done(Message::ActivateLink(window, target));
            }
            pane.mouse.pending_link = None;
        }
        Event::ButtonPressed(Button::Left) => {
            pane.mouse.pending_link = exact_cell.and_then(|link_cell| {
                pane.screen
                    .detect_link_at(link_cell, cwd)
                    .map(|m| (link_cell, m.target))
            });
            pane.mouse.selecting = true;
            pane.screen.term.selection = Some(Selection::new(SelectionType::Simple, cell, side));
        }
        Event::ButtonPressed(Button::Middle) => {
            return clipboard::read_primary().map(move |data| Message::Paste(window, data));
        }
        Event::CursorMoved { .. } if pane.mouse.selecting => {
            if let Some((start_cell, _)) = &pane.mouse.pending_link
                && exact_cell != Some(*start_cell)
            {
                pane.mouse.pending_link = None;
            }
            if let Some(sel) = &mut pane.screen.term.selection {
                sel.update(cell, side);
            }
        }
        Event::CursorMoved { .. } if reporting && pane.mouse.last != Some((x, y)) => {
            pane.mouse.last = Some((x, y));
            if mode.contains(Mode::MOUSE_MOTION)
                || (mode.contains(Mode::MOUSE_DRAG) && pane.mouse.pressed.is_some())
            {
                pane.send(report(
                    mode,
                    32 + pane.mouse.pressed.unwrap_or(3) + mods,
                    x,
                    y,
                    false,
                ));
            }
        }
        _ => {}
    }
    Task::none()
}

impl Pointer {
    pub fn tracking(&self, mode: &Mode) -> bool {
        self.selecting || mode.intersects(Mode::MOUSE_MOTION | Mode::MOUSE_DRAG)
    }

    pub fn is_selecting(&self) -> bool {
        self.selecting
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modifiers_and_unicode() {
        for (key, m, text, expected) in [
            (Key::Named(Backspace), Modifiers::CTRL, None, "\x17"),
            (Key::Character("c"), Modifiers::CTRL, Some("c"), "\x03"),
            (Key::Character("b"), Modifiers::ALT, Some("b"), "\x1bb"),
            (
                Key::Character("q"),
                Modifiers::ALT | Modifiers::CTRL,
                Some("@"),
                "@",
            ),
            (Key::Character("é"), Modifiers::NONE, Some("é"), "é"),
            (Key::Named(ArrowRight), Modifiers::CTRL, None, "\x1b[1;5C"),
            (Key::Named(Tab), Modifiers::SHIFT, None, "\x1b[Z"),
        ] {
            assert_eq!(
                encode(key.clone(), key, m, text, Mode::empty()).unwrap(),
                expected.as_bytes()
            );
        }
    }

    #[test]
    fn cursor_mode_and_mouse_protocol() {
        let key = Key::Named(ArrowUp);
        assert_eq!(
            encode(key.clone(), key, Modifiers::NONE, None, Mode::APP_CURSOR).unwrap(),
            b"\x1bOA"
        );
        assert_eq!(report(Mode::SGR_MOUSE, 0, 12, 5, true), b"\x1b[<0;12;5m");
        assert_eq!(report(Mode::empty(), 0, 1, 1, false), b"\x1b[M !!");
    }

    #[test]
    fn paste_only_wraps_when_requested() {
        assert_eq!(paste("a\r\nb", false), b"a\rb");
        assert_eq!(paste("a\x1b[201~\nb", true), b"\x1b[200~a[201~\nb\x1b[201~");
    }

    #[test]
    fn plain_click_activates_link_while_drag_selects_text() {
        let launch = vet_terminal::Launch::local().unwrap();
        let mut pane = TerminalPane::new(launch);
        pane.screen.feed(b"Visit https://example.com/app now");
        let win = WindowId::new(1);
        let cwd = pane.launch.cwd.clone();
        // Column 10 is inside "https://example.com/app" (cell width 9, height 20).
        let on_url = Point::new(10.0 * 9.0 + 4.0, 10.0);

        // Plain press queues pending link; release on same cell clears selection and activates.
        let _ = handle_pointer(
            &mut pane,
            win,
            Modifiers::NONE,
            &cwd,
            Event::ButtonPressed(Button::Left),
            Some(on_url),
        );
        assert!(pane.mouse.pending_link.is_some());
        let _ = handle_pointer(
            &mut pane,
            win,
            Modifiers::NONE,
            &cwd,
            Event::ButtonReleased(Button::Left),
            Some(on_url),
        );
        assert!(pane.mouse.pending_link.is_none());
        assert!(pane.screen.term.selection.is_none());

        // Press then drag to another cell cancels link activation and keeps selection.
        let _ = handle_pointer(
            &mut pane,
            win,
            Modifiers::NONE,
            &cwd,
            Event::ButtonPressed(Button::Left),
            Some(on_url),
        );
        let dragged = Point::new(14.0 * 9.0 + 4.0, 10.0);
        let _ = handle_pointer(
            &mut pane,
            win,
            Modifiers::NONE,
            &cwd,
            Event::CursorMoved { position: dragged },
            Some(dragged),
        );
        assert!(pane.mouse.pending_link.is_none());
        let _ = handle_pointer(
            &mut pane,
            win,
            Modifiers::NONE,
            &cwd,
            Event::ButtonReleased(Button::Left),
            Some(dragged),
        );
        assert!(pane.screen.term.selection.is_some());

        // Clicking in negative padding margin does not hit column 0.
        assert_eq!(cell_at_position(&pane, Point::new(-2.0, 10.0)), None);
    }

    #[test]
    fn ctrl_click_bypasses_tui_mouse_reporting_for_links() {
        let launch = vet_terminal::Launch::local().unwrap();
        let mut pane = TerminalPane::new(launch);
        // Enable SGR mouse reporting (like tmux/vim/TUI apps) and print a URL.
        pane.screen
            .feed(b"\x1b[?1000h\x1b[?1006hhttps://example.com/tui");
        assert!(pane.screen.term.mode().intersects(Mode::MOUSE_MODE));
        let win = WindowId::new(1);
        let cwd = pane.launch.cwd.clone();
        let on_url = Point::new(5.0 * 9.0 + 4.0, 10.0);

        // Plain click goes to TUI mouse reporting (pressed = Some(0)), not pending_link.
        let _ = handle_pointer(
            &mut pane,
            win,
            Modifiers::NONE,
            &cwd,
            Event::ButtonPressed(Button::Left),
            Some(on_url),
        );
        assert_eq!(pane.mouse.pressed, Some(0));
        assert!(pane.mouse.pending_link.is_none());
        let _ = handle_pointer(
            &mut pane,
            win,
            Modifiers::NONE,
            &cwd,
            Event::ButtonReleased(Button::Left),
            Some(on_url),
        );

        // Ctrl+Click activates the link directly without pressing/reporting to TUI.
        let _ = handle_pointer(
            &mut pane,
            win,
            Modifiers::CTRL,
            &cwd,
            Event::ButtonPressed(Button::Left),
            Some(on_url),
        );
        assert_eq!(pane.mouse.pressed, None);
        assert!(!pane.mouse.selecting);
    }
}
