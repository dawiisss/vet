use crate::links::{LinkMatch, LinkTarget, detect_link_with_span, validate_safe_url};
use crate::sixel::{MAX_IMAGES_PER_SCREEN, OscEditRequest, SixelObserver, TerminalImage};
use alacritty_terminal::{
    Term,
    event::{Event, EventListener, WindowSize},
    grid::Dimensions,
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
};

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
            | Event::ColorRequest(_, _) => self.0.borrow_mut().push(event),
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
    pub revision: u64,
    parser: Processor,
    sixel_parser: VteParser,
    sixel: SixelObserver,
    responses: Responses,
}

impl Screen {
    pub fn new(size: Size) -> Self {
        let responses = Responses::default();
        let config = Config {
            osc52: Osc52::Disabled,
            ..Config::default()
        };
        Self {
            term: Term::new(config, &size, responses.clone()),
            size,
            title: String::new(),
            found: None,
            images: Vec::new(),
            revision: 0,
            parser: Processor::new(),
            sixel_parser: VteParser::new(),
            sixel: SixelObserver::default(),
            responses,
        }
    }

    pub fn resize(&mut self, size: Size) {
        self.term.resize(size);
        self.size = size;
        self.found = None;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        let was_alt = self.term.mode().contains(TermMode::ALT_SCREEN);
        let hist_before = self.term.grid().history_size() as i32;
        let cursor_before = self.term.grid().cursor.point;
        self.sixel_parser.advance(&mut self.sixel, bytes);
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
            }
        }
        if !self.sixel.completed.is_empty() {
            for decoded in self.sixel.completed.drain(..) {
                self.images.push(TerminalImage {
                    id: decoded.id,
                    anchor_line: cursor_before.line.0 - scrolled,
                    anchor_col: cursor_before.column.0,
                    width: decoded.width,
                    height: decoded.height,
                    spans: decoded.spans,
                });
            }
            if self.images.len() > MAX_IMAGES_PER_SCREEN {
                let excess = self.images.len() - MAX_IMAGES_PER_SCREEN;
                self.images.drain(..excess);
            }
        }
        self.replies()
    }

    pub fn take_edit_requests(&mut self) -> Vec<OscEditRequest> {
        std::mem::take(&mut self.sixel.edit_requests)
    }

    pub fn take_reported_cwd(&mut self) -> Option<PathBuf> {
        self.sixel.reported_cwd.take()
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
