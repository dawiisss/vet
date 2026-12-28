use crate::kitty::{KittyAction, KittyObserver};
use crate::links::{LinkMatch, LinkTarget, detect_link_with_span, validate_safe_url};
use crate::sixel::{
    CompletedCommand, MAX_IMAGES_PER_SCREEN, OscEditRequest, PromptEvent, PromptMark,
    SixelObserver, TerminalImage, TerminalNotification,
};
use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    grid::{Dimensions, Scroll},
    index::{Boundary, Column, Direction, Line, Point},
    term::{
        Config, Osc52, TermMode,
        cell::Flags,
        search::{Match, RegexSearch},
    },
    vte::{
        Parser as VteParser,
        ansi::{Processor, Rgb},
    },
};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    time::Instant,
};

const MAX_PROMPTS_PER_SCREEN: usize = 256;
const MAX_OSC52_CLIPBOARD_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
    pub width: u16,
    pub height: u16,
}

impl Size {
    pub fn new(cols: u16, rows: u16, width: u16, height: u16) -> Self {
        Self {
            cols: cols.clamp(2, 1024),
            rows: rows.clamp(1, 512),
            width: width.max(1),
            height: height.max(1),
        }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows.into()
    }
    fn screen_lines(&self) -> usize {
        self.rows.into()
    }
    fn columns(&self) -> usize {
        self.cols.into()
    }
}

#[derive(Default, Clone)]
pub struct Responses(Rc<RefCell<Vec<Event>>>);

impl EventListener for Responses {
    fn send_event(&self, event: Event) {
        match event {
            Event::Title(_)
            | Event::ResetTitle
            | Event::PtyWrite(_)
            | Event::TextAreaSizeRequest(_)
            | Event::ColorRequest(_, _)
            | Event::Bell
            | Event::ClipboardStore(_, _) => self.0.borrow_mut().push(event),
            _ => {}
        }
    }
}

pub struct Screen {
    pub term: Term<Responses>,
    pub size: Size,
    pub title: String,
    pub found: Option<Match>,
    pub images: Vec<TerminalImage>,
    pub prompts: Vec<PromptMark>,
    pub revision: u64,
    osc52_copy: bool,
    bell_triggered: bool,
    clipboard_writes: Vec<String>,
    notifications: Vec<TerminalNotification>,
    completed_commands: Vec<CompletedCommand>,
    active_cmd_started: Option<Instant>,
    parser: Processor,
    sixel_parser: VteParser,
    sixel: SixelObserver,
    kitty: KittyObserver,
    responses: Responses,
}

impl Screen {
    pub fn new(size: Size) -> Self {
        let responses = Responses::default();
        let config = Config {
            osc52: Osc52::OnlyCopy,
            ..Config::default()
        };
        Self {
            term: Term::new(config, &size, responses.clone()),
            size,
            title: String::new(),
            found: None,
            images: Vec::new(),
            prompts: Vec::new(),
            revision: 0,
            osc52_copy: true,
            bell_triggered: false,
            clipboard_writes: Vec::new(),
            notifications: Vec::new(),
            completed_commands: Vec::new(),
            active_cmd_started: None,
            parser: Processor::new(),
            sixel_parser: VteParser::new(),
            sixel: SixelObserver::default(),
            kitty: KittyObserver::default(),
            responses,
        }
    }

    /// Enable or disable safe copy-only `OSC 52` clipboard writes.
    /// Clipboard reads (`OnlyPaste`/`CopyPaste`) are always forbidden.
    pub fn set_osc52_copy(&mut self, enabled: bool) {
        if self.osc52_copy == enabled {
            return;
        }
        self.osc52_copy = enabled;
        self.term.set_options(Config {
            osc52: if enabled {
                Osc52::OnlyCopy
            } else {
                Osc52::Disabled
            },
            ..Config::default()
        });
    }

    pub fn osc52_copy_enabled(&self) -> bool {
        self.osc52_copy
    }

    pub fn resize(&mut self, size: Size) {
        self.term.resize(size);
        self.size = size;
        self.found = None;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        // When a single read chunk contains one or more `OSC 133` prompt markers,
        // advance at each marker boundary so cursor/scroll positions are exact.
        if let Some(first) = find_osc133_end(bytes, 0)
            && first < bytes.len()
        {
            let mut replies = Vec::new();
            let mut offset = 0;
            while offset < bytes.len() {
                let end = find_osc133_end(bytes, offset).unwrap_or(bytes.len());
                replies.extend(self.feed_chunk(&bytes[offset..end]));
                offset = end;
            }
            return replies;
        }
        self.feed_chunk(bytes)
    }

    fn feed_chunk(&mut self, bytes: &[u8]) -> Vec<u8> {
        let was_alt = self.term.mode().contains(TermMode::ALT_SCREEN);
        let hist_before = self.term.grid().history_size() as i32;
        let cursor_before = self.term.grid().cursor.point;
        self.sixel_parser.advance(&mut self.sixel, bytes);
        self.kitty.advance(bytes);
        self.parser.advance(&mut self.term, bytes);
        self.revision = self.revision.wrapping_add(1);
        let is_alt = self.term.mode().contains(TermMode::ALT_SCREEN);
        let mut scrolled = 0;
        if !was_alt && !is_alt {
            let hist_after = self.term.grid().history_size() as i32;
            scrolled = (hist_after - hist_before).max(0);
            if scrolled > 0 {
                for img in &mut self.images {
                    img.anchor_line -= scrolled;
                }
                let oldest = -hist_after - 64;
                self.images.retain(|img| img.anchor_line >= oldest);
                for mark in &mut self.prompts {
                    mark.prompt_line -= scrolled;
                    if let Some(l) = &mut mark.command_line {
                        *l -= scrolled;
                    }
                    if let Some(l) = &mut mark.output_start_line {
                        *l -= scrolled;
                    }
                    if let Some(l) = &mut mark.output_end_line {
                        *l -= scrolled;
                    }
                }
                self.prompts.retain(|m| m.prompt_line >= oldest);
            }
        }
        let cursor_after = self.term.grid().cursor.point;
        if !self.sixel.completed.is_empty() {
            for decoded in self.sixel.completed.drain(..) {
                self.images.push(TerminalImage {
                    id: decoded.id,
                    kitty_id: None,
                    anchor_line: cursor_before.line.0 - scrolled,
                    anchor_col: cursor_before.column.0,
                    width: decoded.width,
                    height: decoded.height,
                    spans: decoded.spans,
                });
            }
        }
        if !self.kitty.actions.is_empty() {
            for action in self.kitty.actions.drain(..) {
                match action {
                    KittyAction::DeleteAll => {
                        self.images.retain(|img| img.kitty_id.is_none());
                    }
                    KittyAction::DeleteById(id) => {
                        self.images.retain(|img| img.kitty_id != Some(id));
                    }
                    KittyAction::Display { kitty_id, image } => {
                        self.images.push(TerminalImage {
                            id: image.id,
                            kitty_id,
                            anchor_line: cursor_after.line.0,
                            anchor_col: cursor_after.column.0,
                            width: image.width,
                            height: image.height,
                            spans: image.spans,
                        });
                    }
                }
            }
        }
        if self.images.len() > MAX_IMAGES_PER_SCREEN {
            let excess = self.images.len() - MAX_IMAGES_PER_SCREEN;
            self.images.drain(..excess);
        }
        if !self.sixel.notifications.is_empty() {
            self.notifications.append(&mut self.sixel.notifications);
        }
        if !self.sixel.prompt_events.is_empty() {
            let cur_line = cursor_after.line.0;
            for ev in self.sixel.prompt_events.drain(..) {
                match ev {
                    PromptEvent::PromptStart => {
                        self.prompts.push(PromptMark {
                            prompt_line: cur_line,
                            command_line: None,
                            output_start_line: None,
                            output_end_line: None,
                            exit_code: None,
                            duration_ms: None,
                        });
                        if self.prompts.len() > MAX_PROMPTS_PER_SCREEN {
                            let excess = self.prompts.len() - MAX_PROMPTS_PER_SCREEN;
                            self.prompts.drain(..excess);
                        }
                    }
                    PromptEvent::CommandStart => {
                        if let Some(last) = self.prompts.last_mut() {
                            last.command_line = Some(cur_line);
                        }
                    }
                    PromptEvent::OutputStart => {
                        self.active_cmd_started = Some(Instant::now());
                        if let Some(last) = self.prompts.last_mut() {
                            last.output_start_line = Some(cur_line);
                        }
                    }
                    PromptEvent::CommandFinished(exit_code) => {
                        let duration_ms = self
                            .active_cmd_started
                            .take()
                            .map(|t| t.elapsed().as_millis() as u64)
                            .unwrap_or(0);
                        if let Some(last) = self.prompts.last_mut() {
                            let start = last.output_start_line.unwrap_or(last.prompt_line);
                            let end = (cur_line - 1).max(start);
                            last.output_end_line = Some(end);
                            last.exit_code = exit_code;
                            last.duration_ms = Some(duration_ms);
                        }
                        self.completed_commands.push(CompletedCommand {
                            exit_code,
                            duration_ms,
                        });
                    }
                }
            }
        }
        let mut reply = self.replies();
        if !self.kitty.replies.is_empty() {
            reply.append(&mut self.kitty.replies);
        }
        reply
    }

    pub fn take_edit_requests(&mut self) -> Vec<OscEditRequest> {
        std::mem::take(&mut self.sixel.edit_requests)
    }

    pub fn take_reported_cwd(&mut self) -> Option<PathBuf> {
        self.sixel.reported_cwd.take()
    }

    pub fn take_clipboard_writes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.clipboard_writes)
    }

    pub fn take_bell(&mut self) -> bool {
        std::mem::take(&mut self.bell_triggered)
    }

    pub fn take_notifications(&mut self) -> Vec<TerminalNotification> {
        std::mem::take(&mut self.notifications)
    }

    pub fn take_completed_commands(&mut self) -> Vec<CompletedCommand> {
        std::mem::take(&mut self.completed_commands)
    }

    /// Scroll the terminal viewport to the previous or next `OSC 133` prompt mark.
    pub fn jump_prompt(&mut self, previous: bool) -> Option<i32> {
        if self.prompts.is_empty() {
            return None;
        }
        let current_top = -(self.term.grid().display_offset() as i32);
        let target = if previous {
            self.prompts
                .iter()
                .rev()
                .map(|m| m.prompt_line)
                .find(|&line| line < current_top)
        } else {
            self.prompts
                .iter()
                .map(|m| m.prompt_line)
                .find(|&line| line > current_top)
        }?;
        let desired_offset = (-target).max(0) as usize;
        let max_offset = self.term.grid().history_size();
        let clamped = desired_offset.min(max_offset);
        let cur_offset = self.term.grid().display_offset();
        let delta = clamped as i32 - cur_offset as i32;
        if delta != 0 {
            self.term.scroll_display(Scroll::Delta(delta));
            self.revision = self.revision.wrapping_add(1);
        }
        Some(target)
    }

    /// Extract the output text of the most recent command marked via `OSC 133;C..D`.
    pub fn last_command_output(&self) -> Option<String> {
        let mark = self
            .prompts
            .iter()
            .rev()
            .find(|m| m.output_start_line.is_some())?;
        let start = mark.output_start_line?;
        let end = mark
            .output_end_line
            .unwrap_or_else(|| self.term.grid().cursor.point.line.0);
        if end < start {
            return None;
        }
        let mut lines = Vec::new();
        for ln in start..=end {
            lines.push(self.line_text(Line(ln)).trim_end().to_owned());
        }
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    pub fn line_text(&self, line: Line) -> String {
        let grid = self.term.grid();
        let top = self.term.topmost_line().0;
        let bottom = self.term.bottommost_line().0;
        if line.0 < top || line.0 > bottom {
            return String::new();
        }
        let row = &grid[line];
        let mut out = String::with_capacity(self.size.cols as usize);
        for col in 0..usize::from(self.size.cols) {
            let cell = &row[Column(col)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            out.push(cell.c);
        }
        out
    }

    /// Detect a clickable OSC 8 hyperlink, HTTP(S) URL, or existing file path at `point`,
    /// handling wide characters and soft-wrapped lines (`WRAPLINE`), and returning the exact
    /// grid cells covered by the link for hover underlining.
    pub fn detect_link_at(&self, point: Point, cwd: &Path) -> Option<LinkMatch> {
        const MAX_WRAP_LINES: i32 = 16;

        let cols = usize::from(self.size.cols);
        if cols == 0 || point.column.0 >= cols {
            return None;
        }
        let top = self.term.topmost_line().0;
        let bottom = self.term.bottommost_line().0;
        if point.line.0 < top || point.line.0 > bottom {
            return None;
        }

        let grid = self.term.grid();
        let mut click_point = point;
        if grid[click_point].flags.contains(Flags::WIDE_CHAR_SPACER) && click_point.column.0 > 0 {
            click_point.column.0 -= 1;
        }

        // 1. Check explicit OSC 8 hyperlink on this cell first.
        if let Some(hl) = grid[click_point].hyperlink()
            && let Some(url) = validate_safe_url(hl.uri())
        {
            let hl_id = hl.id().to_owned();
            let min_line = (click_point.line.0 - MAX_WRAP_LINES).max(top);
            let max_line = (click_point.line.0 + MAX_WRAP_LINES).min(bottom);
            let mut cells = Vec::new();

            // Walk backward from click_point across contiguous cells sharing the same hyperlink id.
            let mut cur_line = click_point.line.0;
            let mut cur_col = click_point.column.0;
            loop {
                let p = Point::new(Line(cur_line), Column(cur_col));
                let cell = &grid[p];
                let matches = cell.hyperlink().is_some_and(|other| other.id() == hl_id);
                if !matches {
                    break;
                }
                if !cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    cells.push(p);
                }
                if cur_col > 0 {
                    cur_col -= 1;
                } else if cur_line > min_line {
                    cur_line -= 1;
                    cur_col = cols - 1;
                } else {
                    break;
                }
            }
            cells.reverse();

            // Walk forward after click_point.
            cur_line = click_point.line.0;
            cur_col = click_point.column.0 + 1;
            if cur_col >= cols {
                cur_line += 1;
                cur_col = 0;
            }
            while cur_line <= max_line {
                let p = Point::new(Line(cur_line), Column(cur_col));
                let cell = &grid[p];
                let matches = cell.hyperlink().is_some_and(|other| other.id() == hl_id);
                if !matches {
                    break;
                }
                if !cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    cells.push(p);
                }
                cur_col += 1;
                if cur_col >= cols {
                    cur_line += 1;
                    cur_col = 0;
                }
            }

            return Some(LinkMatch {
                target: LinkTarget::Url(url),
                cells,
            });
        }

        // 2. Assemble the full logical (soft-wrapped) line containing `click_point`,
        // keeping an exact mapping from character index to grid `Point`.
        let mut start_line = click_point.line.0;
        let min_line = (click_point.line.0 - MAX_WRAP_LINES).max(top);
        while start_line > min_line {
            let prev = Line(start_line - 1);
            if grid[prev][Column(cols - 1)].flags.contains(Flags::WRAPLINE) {
                start_line -= 1;
            } else {
                break;
            }
        }
        let mut end_line = click_point.line.0;
        let max_line = (click_point.line.0 + MAX_WRAP_LINES).min(bottom);
        while end_line < max_line {
            let cur = Line(end_line);
            if grid[cur][Column(cols - 1)].flags.contains(Flags::WRAPLINE) {
                end_line += 1;
            } else {
                break;
            }
        }

        let num_lines = usize::try_from(end_line - start_line + 1).unwrap_or(1);
        let mut logical_text = String::with_capacity(num_lines * cols);
        let mut char_points = Vec::with_capacity(num_lines * cols);
        let mut click_char_idx = None;

        for ln in start_line..=end_line {
            let row = &grid[Line(ln)];
            for col in 0..cols {
                let pt = Point::new(Line(ln), Column(col));
                let cell = &row[Column(col)];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                if pt == click_point {
                    click_char_idx = Some(char_points.len());
                }
                logical_text.push(cell.c);
                char_points.push(pt);
            }
        }

        let char_col = click_char_idx?;
        let span = detect_link_with_span(&logical_text, char_col, cwd)?;
        let end = span.end_char.min(char_points.len());
        let start = span.start_char.min(end);
        if start >= end {
            return None;
        }
        Some(LinkMatch {
            target: span.target,
            cells: char_points[start..end].to_vec(),
        })
    }

    pub fn sync_deadline(&self) -> Option<std::time::Instant> {
        self.parser.sync_timeout().sync_timeout()
    }

    // A TUI may exit without sending the end of a synchronized update.
    pub fn flush_sync(&mut self) -> Vec<u8> {
        if self.sync_deadline().is_some() {
            self.parser.stop_sync(&mut self.term);
        }
        self.replies()
    }

    fn replies(&mut self) -> Vec<u8> {
        let mut reply = String::new();
        for event in self.responses.0.borrow_mut().drain(..) {
            let s = self.size;
            match event {
                Event::Title(t) => {
                    self.title = t.chars().filter(|c| !c.is_control()).take(120).collect()
                }
                Event::ResetTitle => self.title.clear(),
                Event::PtyWrite(data) => reply.push_str(&data),
                Event::TextAreaSizeRequest(f) => reply.push_str(&f(WindowSize {
                    num_lines: s.rows,
                    num_cols: s.cols,
                    cell_width: s.width,
                    cell_height: s.height,
                })),
                Event::ColorRequest(i, f) if i < 269 => {
                    reply.push_str(&f(self.term.colors()[i].unwrap_or_else(|| palette(i))))
                }
                Event::Bell => {
                    self.bell_triggered = true;
                }
                Event::ClipboardStore(_, text)
                    if self.osc52_copy
                        && !text.is_empty()
                        && text.len() <= MAX_OSC52_CLIPBOARD_BYTES =>
                {
                    self.clipboard_writes.push(text);
                }
                _ => {}
            }
        }
        reply.into_bytes()
    }

    pub fn find(&mut self, query: &str, backwards: bool) -> Result<(), String> {
        let previous = self.found.take();
        if query.is_empty() {
            return Ok(());
        }
        let mut regex =
            RegexSearch::new(query).map_err(|_| "Invalid or complex regex".to_owned())?;
        let term = &mut self.term;
        let offset = term.grid().display_offset() as i32;
        let (dir, origin) = if backwards {
            (
                Direction::Left,
                previous
                    .map(|m| m.start().sub(term, Boundary::None, 1))
                    .unwrap_or_else(|| {
                        Point::new(term.bottommost_line() - offset as usize, term.last_column())
                    }),
            )
        } else {
            (
                Direction::Right,
                previous
                    .map(|m| m.end().add(term, Boundary::None, 1))
                    .unwrap_or_else(|| Point::new(Line(-offset), Column(0))),
            )
        };
        self.found = term.search_next(&mut regex, origin, dir, dir.opposite(), None);
        if let Some(m) = &self.found {
            term.scroll_to_point(*m.start());
            Ok(())
        } else {
            Err("No matches".to_owned())
        }
    }
}

// Locate the byte index immediately after the next `OSC 133;...` sequence (`BEL` or `ST`)
// starting at or after `from`.
fn find_osc133_end(bytes: &[u8], from: usize) -> Option<usize> {
    const PREFIX: &[u8] = b"\x1b]133;";
    let mut i = from;
    while i + PREFIX.len() <= bytes.len() {
        if &bytes[i..i + PREFIX.len()] == PREFIX {
            let mut j = i + PREFIX.len();
            while j < bytes.len() {
                if bytes[j] == 0x07 {
                    return Some(j + 1);
                }
                if bytes[j] == 0x1b && j + 1 < bytes.len() && bytes[j + 1] == b'\\' {
                    return Some(j + 2);
                }
                j += 1;
            }
            return None;
        }
        i += 1;
    }
    None
}

// Vet's Catppuccin Mocha ANSI palette plus the xterm colour cube.
pub fn palette(index: usize) -> Rgb {
    const ANSI: [u32; 16] = [
        0x45475a, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xbac2de, 0x585b70,
        0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xa6adc8,
    ];
    let hex = match index {
        0..=15 => ANSI[index],
        16..=231 => {
            let i = index - 16;
            let c = |value: usize| [0, 95, 135, 175, 215, 255][value % 6];
            return Rgb {
                r: c(i / 36),
                g: c(i / 6),
                b: c(i),
            };
        }
        232..=255 => ((index - 232) as u32 * 10 + 8) * 0x010101,
        257 | 268 => 0x1e1e2e,
        258 => 0xf5e0dc,
        259..=266 => ANSI[index - 259],
        _ => 0xcdd6f4,
    };
    Rgb {
        r: (hex >> 16) as u8,
        g: (hex >> 8) as u8,
        b: hex as u8,
    }
}
