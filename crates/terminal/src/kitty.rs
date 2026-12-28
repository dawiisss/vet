use crate::sixel::{
    DecodedSixel, ImageSpan, MAX_SIXEL_HEIGHT, MAX_SIXEL_WIDTH, spans_from_rgb_grid,
};
use std::collections::VecDeque;

const MAX_KITTY_PAYLOAD_BYTES: usize = 2 * 1024 * 1024;
const MAX_KITTY_DECODED_BYTES: usize = 16 * 1024 * 1024;
const MAX_KITTY_SOURCE_DIM: usize = 4096;
const MAX_STORED_KITTY_IMAGES: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KittyAction {
    Display {
        kitty_id: Option<u32>,
        image: DecodedSixel,
    },
    DeleteAll,
    DeleteById(u32),
}

#[derive(Clone, Debug)]
struct StoredImage {
    id: u32,
    width: u16,
    height: u16,
    spans: Vec<ImageSpan>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScanState {
    Ground,
    Esc,
    ApcStart,
    KittyHeader,
    KittyPayload,
    KittyEsc,
    IgnoreApc,
    IgnoreApcEsc,
}

#[derive(Clone, Debug, Default)]
struct PendingTransmit {
    action: char,
    format: u32,
    width: usize,
    height: usize,
    id: Option<u32>,
    quiet: u8,
    delete_spec: char,
    payload: Vec<u8>,
    aborted: bool,
}

/// Bounded streaming parser for the Kitty Graphics Protocol (`ESC _ G ... ESC \`).
/// Supports direct/chunked RGB (`f=24`), RGBA (`f=32`), and PNG (`f=100`) transmission,
/// placement (`a=p`), deletion (`a=d`), and capability queries (`a=q`).
pub struct KittyObserver {
    state: ScanState,
    header_buf: Vec<u8>,
    payload_buf: Vec<u8>,
    chunk_overflow: bool,
    pending: Option<PendingTransmit>,
    stored: VecDeque<StoredImage>,
    next_id: u64,
    pub actions: Vec<KittyAction>,
    pub replies: Vec<u8>,
}

impl Default for KittyObserver {
    fn default() -> Self {
        Self {
            state: ScanState::Ground,
            header_buf: Vec::new(),
            payload_buf: Vec::new(),
            chunk_overflow: false,
            pending: None,
            stored: VecDeque::new(),
            next_id: 100_000,
            actions: Vec::new(),
            replies: Vec::new(),
        }
    }
}

impl KittyObserver {
    pub fn advance(&mut self, bytes: &[u8]) {
        for &b in bytes {
            match self.state {
                ScanState::Ground => {
                    if b == 0x1b {
                        self.state = ScanState::Esc;
                    }
                }
                ScanState::Esc => {
                    if b == b'_' {
                        self.state = ScanState::ApcStart;
                    } else if b == 0x1b {
                        self.state = ScanState::Esc;
                    } else {
                        self.state = ScanState::Ground;
                    }
                }
                ScanState::ApcStart => {
                    if b == b'G' {
                        self.header_buf.clear();
                        self.payload_buf.clear();
                        self.chunk_overflow = false;
                        self.state = ScanState::KittyHeader;
                    } else if b == 0x1b {
                        self.state = ScanState::IgnoreApcEsc;
                    } else if b == 0x07 {
                        self.state = ScanState::Ground;
                    } else {
                        self.state = ScanState::IgnoreApc;
                    }
                }
                ScanState::IgnoreApc => {
                    if b == 0x1b {
                        self.state = ScanState::IgnoreApcEsc;
                    } else if b == 0x07 {
                        self.state = ScanState::Ground;
                    }
                }
                ScanState::IgnoreApcEsc => {
                    if b == b'\\' {
                        self.state = ScanState::Ground;
                    } else if b != 0x1b {
                        self.state = ScanState::IgnoreApc;
                    }
                }
                ScanState::KittyHeader => match b {
                    b';' => self.state = ScanState::KittyPayload,
                    0x1b => self.state = ScanState::KittyEsc,
                    0x07 => {
                        self.finish_packet();
                        self.state = ScanState::Ground;
                    }
                    _ => {
                        if self.header_buf.len() < 1024 {
                            self.header_buf.push(b);
                        } else {
                            self.chunk_overflow = true;
                        }
                    }
                },
                ScanState::KittyPayload => match b {
                    0x1b => self.state = ScanState::KittyEsc,
                    0x07 => {
                        self.finish_packet();
                        self.state = ScanState::Ground;
                    }
                    _ => {
                        if !b.is_ascii_whitespace() {
                            if self.payload_buf.len() < MAX_KITTY_PAYLOAD_BYTES {
                                self.payload_buf.push(b);
                            } else {
                                self.chunk_overflow = true;
                            }
                        }
                    }
                },
                ScanState::KittyEsc => {
                    if b == b'\\' {
                        self.finish_packet();
                        self.state = ScanState::Ground;
                    } else if b == 0x1b {
                        self.state = ScanState::KittyEsc;
                    } else {
                        self.state = ScanState::KittyPayload;
                    }
                }
            }
        }
    }

    fn finish_packet(&mut self) {
        let header = std::str::from_utf8(&self.header_buf).unwrap_or("");
        let mut action: Option<char> = None;
        let mut format: Option<u32> = None;
        let mut width: Option<usize> = None;
        let mut height: Option<usize> = None;
        let mut id: Option<u32> = None;
        let mut more: Option<u8> = None;
        let mut quiet: Option<u8> = None;
        let mut delete_spec: Option<char> = None;
        let mut transmission: char = 'd';

        for part in header.split(',').filter(|p| !p.is_empty()) {
            let Some((k, v)) = part.split_once('=') else {
                continue;
            };
            match k {
                "a" => action = v.chars().next(),
                "f" => format = v.parse::<u32>().ok(),
                "s" => width = v.parse::<usize>().ok(),
                "v" => height = v.parse::<usize>().ok(),
                "i" => id = v.parse::<u32>().ok(),
                "m" => more = v.parse::<u8>().ok(),
                "q" => quiet = v.parse::<u8>().ok(),
                "d" => delete_spec = v.chars().next(),
                "t" => {
                    if let Some(ch) = v.chars().next() {
                        transmission = ch;
                    }
                }
                _ => {}
            }
        }

        // Only direct (`d`) transmission is allowed — never read local files (`f`/`t`/`s`)
        // from untrusted terminal output.
        if transmission != 'd' {
            self.pending = None;
            self.header_buf.clear();
            self.payload_buf.clear();
            return;
        }

        let is_more = more == Some(1);
        let is_continuation = self.pending.is_some();

        let mut tx = if let Some(mut existing) = self.pending.take() {
            if let Some(q) = quiet {
                existing.quiet = q;
            }
            existing
        } else {
            PendingTransmit {
                action: action.unwrap_or('T'),
                format: format.unwrap_or(32),
                width: width.unwrap_or(0),
                height: height.unwrap_or(0),
                id,
                quiet: quiet.unwrap_or(0),
                delete_spec: delete_spec.unwrap_or('a'),
                payload: Vec::new(),
                aborted: false,
            }
        };

        if self.chunk_overflow {
            tx.aborted = true;
            tx.payload.clear();
        } else if !tx.aborted && !self.payload_buf.is_empty() {
            if tx.payload.len().saturating_add(self.payload_buf.len()) > MAX_KITTY_PAYLOAD_BYTES {
                tx.aborted = true;
                tx.payload.clear();
            } else {
                tx.payload.extend_from_slice(&self.payload_buf);
            }
        }

        self.header_buf.clear();
        self.payload_buf.clear();

        if is_more {
            self.pending = Some(tx);
            return;
        }

        if tx.aborted {
            if !is_continuation || tx.quiet < 2 {
                self.push_reply(tx.id, tx.quiet, "EINVAL:payload too large");
            }
            return;
        }

        match tx.action {
            'q' => {
                // Capability query: validate we can decode if a payload is present, reply OK.
                self.push_reply(tx.id, tx.quiet, "OK");
            }
            'd' => match tx.delete_spec {
                'a' | 'A' => {
                    self.actions.push(KittyAction::DeleteAll);
                    if tx.delete_spec == 'A' {
                        self.stored.clear();
                    }
                }
                'i' | 'I' => {
                    if let Some(img_id) = tx.id {
                        self.actions.push(KittyAction::DeleteById(img_id));
                        if tx.delete_spec == 'I' {
                            self.stored.retain(|img| img.id != img_id);
                        }
                    }
                }
                _ => {}
            },
            'p' => {
                if let Some(img_id) = tx.id
                    && let Some(found) = self.stored.iter().find(|img| img.id == img_id).cloned()
                {
                    let unique = self.alloc_id();
                    self.actions.push(KittyAction::Display {
                        kitty_id: Some(img_id),
                        image: DecodedSixel {
                            id: unique,
                            width: found.width,
                            height: found.height,
                            spans: found.spans,
                        },
                    });
                    self.push_reply(Some(img_id), tx.quiet, "OK");
                } else {
                    self.push_reply(tx.id, tx.quiet, "ENOENT:image not found");
                }
            }
            't' | 'T' => {
                let Some(raw) = decode_base64(&tx.payload) else {
                    self.push_reply(tx.id, tx.quiet, "EINVAL:bad base64");
                    return;
                };
                match decode_kitty_image(tx.format, tx.width, tx.height, &raw) {
                    Ok((w, h, spans)) => {
                        if let Some(img_id) = tx.id {
                            self.store_image(StoredImage {
                                id: img_id,
                                width: w,
                                height: h,
                                spans: spans.clone(),
                            });
                        }
                        if tx.action == 'T' && !spans.is_empty() {
                            let unique = self.alloc_id();
                            self.actions.push(KittyAction::Display {
                                kitty_id: tx.id,
                                image: DecodedSixel {
                                    id: unique,
                                    width: w,
                                    height: h,
                                    spans,
                                },
                            });
                        }
                        self.push_reply(tx.id, tx.quiet, "OK");
                    }
                    Err(msg) => {
                        self.push_reply(tx.id, tx.quiet, msg);
                    }
                }
            }
            _ => {}
        }
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    fn store_image(&mut self, img: StoredImage) {
        self.stored.retain(|existing| existing.id != img.id);
        self.stored.push_back(img);
        while self.stored.len() > MAX_STORED_KITTY_IMAGES {
            self.stored.pop_front();
        }
    }

    fn push_reply(&mut self, id: Option<u32>, quiet: u8, status: &str) {
        if status == "OK" && quiet >= 1 {
            return;
        }
        if status != "OK" && quiet >= 2 {
            return;
        }
        let reply = if let Some(id) = id {
            format!("\x1b_Gi={id};{status}\x1b\\")
        } else {
            format!("\x1b_G;{status}\x1b\\")
        };
        self.replies.extend_from_slice(reply.as_bytes());
    }
}

type RgbPixel = Option<(u8, u8, u8)>;
type DecodedGrid = (usize, usize, Vec<RgbPixel>);

fn decode_kitty_image(
    format: u32,
    width: usize,
    height: usize,
    raw: &[u8],
) -> Result<(u16, u16, Vec<ImageSpan>), &'static str> {
    let (src_w, src_h, rgba): DecodedGrid = match format {
        24 => {
            if width == 0
                || height == 0
                || width > MAX_KITTY_SOURCE_DIM
                || height > MAX_KITTY_SOURCE_DIM
            {
                return Err("EINVAL:invalid dimensions");
            }
            let expected = width
                .checked_mul(height)
                .and_then(|n| n.checked_mul(3))
                .ok_or("EINVAL:overflow")?;
            if expected > MAX_KITTY_DECODED_BYTES || raw.len() < expected {
                return Err("EINVAL:truncated rgb");
            }
            let mut pixels = Vec::with_capacity(width * height);
            for &[r, g, b] in raw[..expected].as_chunks::<3>().0 {
                pixels.push(Some((r, g, b)));
            }
            (width, height, pixels)
        }
        32 => {
            if width == 0
                || height == 0
                || width > MAX_KITTY_SOURCE_DIM
                || height > MAX_KITTY_SOURCE_DIM
            {
                return Err("EINVAL:invalid dimensions");
            }
            let expected = width
                .checked_mul(height)
                .and_then(|n| n.checked_mul(4))
                .ok_or("EINVAL:overflow")?;
            if expected > MAX_KITTY_DECODED_BYTES || raw.len() < expected {
                return Err("EINVAL:truncated rgba");
            }
            let mut pixels = Vec::with_capacity(width * height);
            for &[r, g, b, a] in raw[..expected].as_chunks::<4>().0 {
                if a >= 128 {
                    pixels.push(Some((r, g, b)));
                } else {
                    pixels.push(None);
                }
            }
            (width, height, pixels)
        }
        100 => decode_png_pixels(raw)?,
        _ => return Err("EINVAL:unsupported format"),
    };

    // Scale down proportionally if source exceeds our render bounds.
    let (dst_w, dst_h, grid) = if src_w <= MAX_SIXEL_WIDTH && src_h <= MAX_SIXEL_HEIGHT {
        (src_w, src_h, rgba)
    } else {
        let scale_x = MAX_SIXEL_WIDTH as f64 / src_w as f64;
        let scale_y = MAX_SIXEL_HEIGHT as f64 / src_h as f64;
        let scale = scale_x.min(scale_y);
        let dst_w = ((src_w as f64 * scale).round() as usize).clamp(1, MAX_SIXEL_WIDTH);
        let dst_h = ((src_h as f64 * scale).round() as usize).clamp(1, MAX_SIXEL_HEIGHT);
        let mut down = Vec::with_capacity(dst_w * dst_h);
        for dy in 0..dst_h {
            let sy = (dy * src_h) / dst_h;
            for dx in 0..dst_w {
                let sx = (dx * src_w) / dst_w;
                down.push(rgba[sy * src_w + sx]);
            }
        }
        (dst_w, dst_h, down)
    };

    let spans = spans_from_rgb_grid(dst_w, dst_h, dst_w, &grid);
    Ok((dst_w as u16, dst_h as u16, spans))
}

fn decode_png_pixels(raw: &[u8]) -> Result<DecodedGrid, &'static str> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(raw));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|_| "EINVAL:bad png")?;
    let info = reader.info();
    let w = info.width as usize;
    let h = info.height as usize;
    if w == 0 || h == 0 || w > MAX_KITTY_SOURCE_DIM || h > MAX_KITTY_SOURCE_DIM {
        return Err("EINVAL:invalid png dimensions");
    }
    let buf_size = reader.output_buffer_size().ok_or("EINVAL:png too large")?;
    if buf_size > MAX_KITTY_DECODED_BYTES {
        return Err("EINVAL:png too large");
    }
    let mut buf = vec![0u8; buf_size];
    let frame = reader
        .next_frame(&mut buf)
        .map_err(|_| "EINVAL:bad png frame")?;
    let data = &buf[..frame.buffer_size()];
    let mut pixels = Vec::with_capacity(w * h);
    match frame.color_type {
        png::ColorType::Rgb => {
            for &[r, g, b] in data.as_chunks::<3>().0.iter().take(w * h) {
                pixels.push(Some((r, g, b)));
            }
        }
        png::ColorType::Rgba => {
            for &[r, g, b, a] in data.as_chunks::<4>().0.iter().take(w * h) {
                pixels.push((a >= 128).then_some((r, g, b)));
            }
        }
        png::ColorType::Grayscale => {
            for &g in data.iter().take(w * h) {
                pixels.push(Some((g, g, g)));
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for &[g, a] in data.as_chunks::<2>().0.iter().take(w * h) {
                pixels.push((a >= 128).then_some((g, g, g)));
            }
        }
        _ => return Err("EINVAL:unsupported png color"),
    }
    if pixels.len() < w * h {
        pixels.resize(w * h, None);
    }
    Ok((w, h, pixels))
}

fn decode_base64(input: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((input.len() / 4) * 3);
    let mut quad = [0u8; 4];
    let mut qlen = 0usize;
    let mut pad = 0usize;

    for &b in input {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            pad += 1;
            quad[qlen] = 0;
            qlen += 1;
        } else {
            if pad > 0 {
                return None;
            }
            let val = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' | b'-' => 62,
                b'/' | b'_' => 63,
                _ => return None,
            };
            quad[qlen] = val;
            qlen += 1;
        }
        if qlen == 4 {
            out.push((quad[0] << 2) | (quad[1] >> 4));
            if pad < 2 {
                out.push((quad[1] << 4) | (quad[2] >> 2));
            }
            if pad < 1 {
                out.push((quad[2] << 6) | quad[3]);
            }
            qlen = 0;
            pad = 0;
        }
    }
    if qlen == 1 {
        return None;
    } else if qlen == 2 {
        out.push((quad[0] << 2) | (quad[1] >> 4));
    } else if qlen == 3 {
        out.push((quad[0] << 2) | (quad[1] >> 4));
        out.push((quad[1] << 4) | (quad[2] >> 2));
    }
    Some(out)
}
