use alacritty_terminal::vte::{Params, Perform};
use std::path::PathBuf;

pub const MAX_SIXEL_WIDTH: usize = 512;
pub const MAX_SIXEL_HEIGHT: usize = 512;
pub const MAX_SIXEL_INPUT_BYTES: usize = 1024 * 1024;
pub const MAX_IMAGES_PER_SCREEN: usize = 8;
pub const MAX_SPANS_PER_IMAGE: usize = 16_384;
const MAX_OSC_EDIT_PATH_BYTES: usize = 1000;
const MAX_OSC_CWD_BYTES: usize = 4096;
const MAX_PENDING_EDIT_REQUESTS: usize = 16;
const MAX_PENDING_NOTIFICATIONS: usize = 16;
const MAX_PENDING_PROMPT_EVENTS: usize = 128;
const MAX_NOTIFICATION_TITLE_BYTES: usize = 128;
const MAX_NOTIFICATION_BODY_BYTES: usize = 512;

/// Notification emitted via `OSC 9;<msg>` or `OSC 777;notify;<title>;<body>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalNotification {
    pub title: Option<String>,
    pub body: String,
}

/// Semantic prompt event emitted via `OSC 133` shell integration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptEvent {
    /// `OSC 133;A` — prompt start.
    PromptStart,
    /// `OSC 133;B` — command input start (end of prompt).
    CommandStart,
    /// `OSC 133;C` — command execution / output start.
    OutputStart,
    /// `OSC 133;D[;exit_code]` — command finished.
    CommandFinished(Option<i32>),
}

/// Recorded prompt / command span anchored to scrolling terminal grid lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptMark {
    pub prompt_line: i32,
    pub command_line: Option<i32>,
    pub output_start_line: Option<i32>,
    pub output_end_line: Option<i32>,
    pub exit_code: Option<i32>,
    pub duration_ms: Option<u64>,
}

/// Summary of a command completed via `OSC 133;D`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompletedCommand {
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
}

/// Validated edit request received via Vet's `OSC 999` terminal integration (`e` helper).
/// Pure data — callers must still validate origin, workspace boundaries, and sensitive paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OscEditRequest {
    pub raw_path: String,
    pub line: Option<usize>,
    pub col: Option<usize>,
}

/// Coalesced horizontal coloured pixel run for backend-agnostic rendering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageSpan {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalImage {
    pub id: u64,
    /// Optional Kitty Graphics Protocol image id (`i=<id>`) for targeted deletion (`a=d,d=i`).
    pub kitty_id: Option<u32>,
    /// Grid line index (0 = top of current viewport, negative = scrollback history).
    pub anchor_line: i32,
    pub anchor_col: usize,
    pub width: u16,
    pub height: u16,
    pub spans: Vec<ImageSpan>,
}

/// Secondary VTE observer that decodes bounded Sixel DCS graphics without
/// granting output permission to touch files or allocate unbounded memory.
pub struct SixelObserver {
    active: bool,
    bytes_seen: usize,
    aborted: bool,
    palette: [(u8, u8, u8); 256],
    color_idx: u8,
    cursor_x: usize,
    band_y: usize,
    max_x: usize,
    max_y: usize,
    pixels: Vec<Option<(u8, u8, u8)>>,
    width_stride: usize,
    cmd: Option<CmdState>,
    next_id: u64,
    pub completed: Vec<DecodedSixel>,
    pub edit_requests: Vec<OscEditRequest>,
    pub reported_cwd: Option<PathBuf>,
    pub notifications: Vec<TerminalNotification>,
    pub prompt_events: Vec<PromptEvent>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedSixel {
    pub id: u64,
    pub width: u16,
    pub height: u16,
    pub spans: Vec<ImageSpan>,
}

#[derive(Clone, Debug)]
enum CmdState {
    Repeat(usize),
    Color(Vec<u16>, u16),
    Raster(Vec<u16>, u16),
}

impl Default for SixelObserver {
    fn default() -> Self {
        Self {
            active: false,
            bytes_seen: 0,
            aborted: false,
            palette: default_sixel_palette(),
            color_idx: 7,
            cursor_x: 0,
            band_y: 0,
            max_x: 0,
            max_y: 0,
            pixels: Vec::new(),
            width_stride: 0,
            cmd: None,
            next_id: 1,
            completed: Vec::new(),
            edit_requests: Vec::new(),
            reported_cwd: None,
            notifications: Vec::new(),
            prompt_events: Vec::new(),
        }
    }
}

impl SixelObserver {
    fn reset_frame(&mut self) {
        self.bytes_seen = 0;
        self.aborted = false;
        self.palette = default_sixel_palette();
        self.color_idx = 7;
        self.cursor_x = 0;
        self.band_y = 0;
        self.max_x = 0;
        self.max_y = 0;
        self.pixels.clear();
        self.width_stride = MAX_SIXEL_WIDTH;
        self.cmd = None;
    }

    fn flush_cmd(&mut self) {
        let Some(cmd) = self.cmd.take() else {
            return;
        };
        match cmd {
            CmdState::Color(mut params, cur) => {
                params.push(cur);
                let idx = (params[0] as usize) % 256;
                self.color_idx = idx as u8;
                if params.len() >= 5 && params[1] == 2 {
                    // RGB percentages 0..=100
                    let r = ((params[2].min(100) as u32 * 255) / 100) as u8;
                    let g = ((params[3].min(100) as u32 * 255) / 100) as u8;
                    let b = ((params[4].min(100) as u32 * 255) / 100) as u8;
                    self.palette[idx] = (r, g, b);
                }
            }
            CmdState::Raster(mut params, cur) => {
                params.push(cur);
                // Optional raster hint ("Pan;Pad;Ph;Pv); strictly clamped.
                if params.len() >= 4 {
                    let _ = (params[2], params[3]);
                }
            }
            CmdState::Repeat(_) => {}
        }
    }

    fn paint_sixel(&mut self, bits: u8, repeat: usize) {
        let count = repeat.clamp(1, MAX_SIXEL_WIDTH);
        if self.band_y >= MAX_SIXEL_HEIGHT {
            return;
        }
        let color = self.palette[self.color_idx as usize];
        let needed_rows = (self.band_y + 6).min(MAX_SIXEL_HEIGHT);
        let needed_len = needed_rows * self.width_stride;
        if self.pixels.len() < needed_len {
            self.pixels.resize(needed_len, None);
        }
        for _ in 0..count {
            if self.cursor_x >= MAX_SIXEL_WIDTH {
                break;
            }
            let x = self.cursor_x;
            for bit in 0..6usize {
                if (bits & (1 << bit)) != 0 {
                    let y = self.band_y + bit;
                    if y < MAX_SIXEL_HEIGHT {
                        self.pixels[y * self.width_stride + x] = Some(color);
                        self.max_x = self.max_x.max(x + 1);
                        self.max_y = self.max_y.max(y + 1);
                    }
                }
            }
            self.cursor_x += 1;
        }
    }

    fn build_spans(&self) -> Vec<ImageSpan> {
        spans_from_rgb_grid(self.max_x, self.max_y, self.width_stride, &self.pixels)
    }
}

pub(crate) fn spans_from_rgb_grid(
    width: usize,
    height: usize,
    stride: usize,
    pixels: &[Option<(u8, u8, u8)>],
) -> Vec<ImageSpan> {
    let mut row_spans: Vec<ImageSpan> = Vec::new();
    for y in 0..height {
        let row_offset = y * stride;
        let mut x = 0usize;
        while x < width {
            let Some((r, g, b)) = pixels.get(row_offset + x).copied().flatten() else {
                x += 1;
                continue;
            };
            let start_x = x;
            x += 1;
            while x < width && pixels.get(row_offset + x).copied().flatten() == Some((r, g, b)) {
                x += 1;
            }
            row_spans.push(ImageSpan {
                x: start_x as u16,
                y: y as u16,
                w: (x - start_x) as u16,
                h: 1,
                r,
                g,
                b,
            });
            if row_spans.len() >= MAX_SPANS_PER_IMAGE {
                return row_spans;
            }
        }
    }
    // Vertically merge identical-x/w/color spans on adjacent rows for compact rendering.
    let mut merged: Vec<ImageSpan> = Vec::with_capacity(row_spans.len());
    for span in row_spans {
        if let Some(prev) = merged.iter_mut().rev().take(64).find(|p| {
            p.x == span.x
                && p.w == span.w
                && p.r == span.r
                && p.g == span.g
                && p.b == span.b
                && p.y + p.h == span.y
        }) {
            prev.h = prev.h.saturating_add(1);
        } else {
            merged.push(span);
        }
    }
    merged
}

impl Perform for SixelObserver {
    fn hook(&mut self, _: &Params, intermediates: &[u8], ignore: bool, action: char) {
        if !ignore && intermediates.is_empty() && action == 'q' {
            self.active = true;
            self.reset_frame();
        }
    }

    fn put(&mut self, byte: u8) {
        if !self.active || self.aborted {
            return;
        }
        self.bytes_seen += 1;
        if self.bytes_seen > MAX_SIXEL_INPUT_BYTES {
            self.aborted = true;
            self.pixels.clear();
            return;
        }

        if let Some(cmd) = self.cmd.take() {
            match cmd {
                CmdState::Repeat(mut n) => {
                    if byte.is_ascii_digit() {
                        n = n
                            .saturating_mul(10)
                            .saturating_add((byte - b'0') as usize)
                            .min(MAX_SIXEL_WIDTH);
                        self.cmd = Some(CmdState::Repeat(n));
                        return;
                    } else if (63..=126).contains(&byte) {
                        self.paint_sixel(byte - 63, n.max(1));
                        return;
                    }
                    // Fall through to handle non-digit control byte.
                }
                CmdState::Color(mut params, mut cur) => {
                    if byte.is_ascii_digit() {
                        cur = cur.saturating_mul(10).saturating_add((byte - b'0') as u16);
                        self.cmd = Some(CmdState::Color(params, cur));
                        return;
                    } else if byte == b';' {
                        if params.len() < 8 {
                            params.push(cur);
                        }
                        self.cmd = Some(CmdState::Color(params, 0));
                        return;
                    } else {
                        self.cmd = Some(CmdState::Color(params, cur));
                        self.flush_cmd();
                    }
                }
                CmdState::Raster(mut params, mut cur) => {
                    if byte.is_ascii_digit() {
                        cur = cur.saturating_mul(10).saturating_add((byte - b'0') as u16);
                        self.cmd = Some(CmdState::Raster(params, cur));
                        return;
                    } else if byte == b';' {
                        if params.len() < 8 {
                            params.push(cur);
                        }
                        self.cmd = Some(CmdState::Raster(params, 0));
                        return;
                    } else {
                        self.cmd = Some(CmdState::Raster(params, cur));
                        self.flush_cmd();
                    }
                }
            }
        }

        match byte {
            b'!' => self.cmd = Some(CmdState::Repeat(0)),
            b'#' => self.cmd = Some(CmdState::Color(Vec::new(), 0)),
            b'"' => self.cmd = Some(CmdState::Raster(Vec::new(), 0)),
            b'$' => self.cursor_x = 0,
            b'-' => {
                self.cursor_x = 0;
                self.band_y = self.band_y.saturating_add(6);
            }
            63..=126 => self.paint_sixel(byte - 63, 1),
            _ => {}
        }
    }

    fn unhook(&mut self) {
        if !self.active {
            return;
        }
        self.flush_cmd();
        self.active = false;
        if !self.aborted && self.max_x > 0 && self.max_y > 0 {
            let spans = self.build_spans();
            if !spans.is_empty() {
                let id = self.next_id;
                self.next_id = self.next_id.saturating_add(1);
                self.completed.push(DecodedSixel {
                    id,
                    width: self.max_x as u16,
                    height: self.max_y as u16,
                    spans,
                });
            }
        }
        self.pixels.clear();
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        match params {
            [b"7", uri] => {
                if let Some(path) = parse_osc7_cwd(uri) {
                    self.reported_cwd = Some(path);
                }
                return;
            }
            [b"9", b"9", raw] => {
                if let Some(path) = parse_osc9_9_cwd(raw) {
                    self.reported_cwd = Some(path);
                }
                return;
            }
            [b"9", msg] => {
                // Plain desktop notification `OSC 9;<message>` (distinct from `9;9;<cwd>` and `9;4;<progress>`).
                if self.notifications.len() < MAX_PENDING_NOTIFICATIONS
                    && let Some(body) = sanitize_notification_text(msg, MAX_NOTIFICATION_BODY_BYTES)
                {
                    self.notifications
                        .push(TerminalNotification { title: None, body });
                }
                return;
            }
            [b"777", b"notify", title, body @ ..] => {
                if self.notifications.len() < MAX_PENDING_NOTIFICATIONS {
                    let joined_body = body.join(&b';');
                    if joined_body.is_empty() {
                        if let Some(text) =
                            sanitize_notification_text(title, MAX_NOTIFICATION_BODY_BYTES)
                        {
                            self.notifications.push(TerminalNotification {
                                title: None,
                                body: text,
                            });
                        }
                    } else if let Some(body_text) =
                        sanitize_notification_text(&joined_body, MAX_NOTIFICATION_BODY_BYTES)
                    {
                        let title_text =
                            sanitize_notification_text(title, MAX_NOTIFICATION_TITLE_BYTES);
                        self.notifications.push(TerminalNotification {
                            title: title_text,
                            body: body_text,
                        });
                    }
                }
                return;
            }
            [b"133", kind, rest @ ..] => {
                if self.prompt_events.len() < MAX_PENDING_PROMPT_EVENTS {
                    let event = match *kind {
                        b"A" => Some(PromptEvent::PromptStart),
                        b"B" => Some(PromptEvent::CommandStart),
                        b"C" => Some(PromptEvent::OutputStart),
                        b"D" => {
                            let exit_code = rest
                                .first()
                                .and_then(|raw| std::str::from_utf8(raw).ok())
                                .and_then(|s| s.split(';').next())
                                .and_then(|s| s.trim().parse::<i32>().ok());
                            Some(PromptEvent::CommandFinished(exit_code))
                        }
                        _ => None,
                    };
                    if let Some(ev) = event {
                        self.prompt_events.push(ev);
                    }
                }
                return;
            }
            _ => {}
        }
        if params.first().copied() != Some(b"999") {
            return;
        }
        if self.edit_requests.len() >= MAX_PENDING_EDIT_REQUESTS {
            return;
        }
        let payload_bytes = match params {
            [b"999", b"edit", rest @ ..] if !rest.is_empty() => rest.join(&b';'),
            [b"999", single] => single.to_vec(),
            _ => return,
        };
        if payload_bytes.is_empty() || payload_bytes.len() > MAX_OSC_EDIT_PATH_BYTES {
            return;
        }
        let Ok(payload) = std::str::from_utf8(&payload_bytes) else {
            return;
        };
        if payload.chars().any(|c| c.is_control() || c == '\0') {
            return;
        }
        if let Some(req) = parse_osc_edit_target(payload.trim()) {
            self.edit_requests.push(req);
        }
    }
}

fn sanitize_notification_text(raw: &[u8], max_bytes: usize) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    let slice = &raw[..raw.len().min(max_bytes)];
    let text = String::from_utf8_lossy(slice);
    let cleaned: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn parse_osc_edit_target(raw: &str) -> Option<OscEditRequest> {
    if raw.is_empty() {
        return None;
    }
    // Parse optional trailing :line or :line:col without splitting spaces or literal `#`.
    if let Some((before_last, last)) = raw.rsplit_once(':')
        && !last.is_empty()
        && last.chars().all(|c| c.is_ascii_digit())
        && let Ok(last_num) = last.parse::<usize>()
        && last_num >= 1
    {
        if let Some((path_part, mid)) = before_last.rsplit_once(':')
            && !mid.is_empty()
            && mid.chars().all(|c| c.is_ascii_digit())
            && let Ok(line_num) = mid.parse::<usize>()
            && line_num >= 1
            && !path_part.is_empty()
        {
            return Some(OscEditRequest {
                raw_path: path_part.to_owned(),
                line: Some(line_num),
                col: Some(last_num),
            });
        }
        if !before_last.is_empty() {
            return Some(OscEditRequest {
                raw_path: before_last.to_owned(),
                line: Some(last_num),
                col: None,
            });
        }
    }
    Some(OscEditRequest {
        raw_path: raw.to_owned(),
        line: None,
        col: None,
    })
}

fn parse_osc7_cwd(raw: &[u8]) -> Option<PathBuf> {
    if raw.is_empty() || raw.len() > MAX_OSC_CWD_BYTES {
        return None;
    }
    let uri = std::str::from_utf8(raw).ok()?.trim();
    let rest = uri
        .strip_prefix("file://")
        .or_else(|| uri.strip_prefix("FILE://"))?;
    let slash = rest.find('/')?;
    let host = &rest[..slash];
    if !is_local_osc7_host(host) {
        return None;
    }
    let decoded = percent_decode_path(&rest[slash..])?;
    let path_str = strip_windows_uri_leading_slash(&decoded);
    if path_str.is_empty() {
        return None;
    }
    Some(PathBuf::from(path_str))
}

fn parse_osc9_9_cwd(raw: &[u8]) -> Option<PathBuf> {
    if raw.is_empty() || raw.len() > MAX_OSC_CWD_BYTES {
        return None;
    }
    let path = std::str::from_utf8(raw).ok()?.trim();
    if path.is_empty() || path.chars().any(|c| c.is_control() || c == '\0') {
        return None;
    }
    Some(PathBuf::from(path))
}

fn is_local_osc7_host(host: &str) -> bool {
    if host.is_empty() || host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if let Ok(env_host) = std::env::var("HOSTNAME").or_else(|_| std::env::var("COMPUTERNAME")) {
        let env_host = env_host.trim();
        if !env_host.is_empty()
            && (host.eq_ignore_ascii_case(env_host)
                || host
                    .split('.')
                    .next()
                    .is_some_and(|short| short.eq_ignore_ascii_case(env_host)))
        {
            return true;
        }
    }
    #[cfg(target_os = "linux")]
    if let Ok(etc_host) = std::fs::read_to_string("/etc/hostname") {
        let etc_host = etc_host.trim();
        if !etc_host.is_empty()
            && (host.eq_ignore_ascii_case(etc_host)
                || host
                    .split('.')
                    .next()
                    .is_some_and(|short| short.eq_ignore_ascii_case(etc_host)))
        {
            return true;
        }
    }
    false
}

fn percent_decode_path(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let decoded = String::from_utf8(out).ok()?;
    if decoded.chars().any(|c| c.is_control() || c == '\0') {
        return None;
    }
    Some(decoded)
}

fn strip_windows_uri_leading_slash(path: &str) -> &str {
    let bytes = path.as_bytes();
    if cfg!(windows)
        && bytes.len() >= 3
        && bytes[0] == b'/'
        && bytes[1].is_ascii_alphabetic()
        && bytes[2] == b':'
    {
        &path[1..]
    } else {
        path
    }
}

fn default_sixel_palette() -> [(u8, u8, u8); 256] {
    let mut pal = [(205, 214, 244); 256];
    let base: [(u8, u8, u8); 16] = [
        (30, 30, 46),
        (243, 139, 168),
        (166, 227, 161),
        (249, 226, 175),
        (137, 180, 250),
        (245, 194, 231),
        (148, 226, 213),
        (205, 214, 244),
        (88, 91, 112),
        (243, 139, 168),
        (166, 227, 161),
        (249, 226, 175),
        (137, 180, 250),
        (245, 194, 231),
        (148, 226, 213),
        (255, 255, 255),
    ];
    for (i, c) in base.iter().enumerate() {
        pal[i] = *c;
    }
    pal
}
