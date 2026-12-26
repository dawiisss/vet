use alacritty_terminal::index::Point;
use std::path::{Path, PathBuf};

const MAX_LINK_LEN: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    Url(String),
    FilePath {
        path: PathBuf,
        line: Option<usize>,
        col: Option<usize>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedSpan {
    pub target: LinkTarget,
    /// Inclusive start character index in `line_text`.
    pub start_char: usize,
    /// Exclusive end character index in `line_text`.
    pub end_char: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkMatch {
    pub target: LinkTarget,
    pub cells: Vec<Point>,
}

/// Validate an explicit `http://` or `https://` URL (rejecting `javascript:`, `file://`,
/// `data:`, whitespace, control characters, empty hosts, and overly long strings).
pub fn validate_safe_url(raw: &str) -> Option<String> {
    if raw.is_empty()
        || raw.len() > MAX_LINK_LEN
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let rest = strip_http_scheme(raw)?;
    if rest.is_empty() || rest.starts_with('/') {
        return None;
    }
    Some(raw.to_owned())
}

fn strip_http_scheme(s: &str) -> Option<&str> {
    if s.len() >= 8 && s.is_char_boundary(8) && s[..8].eq_ignore_ascii_case("https://") {
        Some(&s[8..])
    } else if s.len() >= 7 && s.is_char_boundary(7) && s[..7].eq_ignore_ascii_case("http://") {
        Some(&s[7..])
    } else {
        None
    }
}

/// Detect a safe clickable URL or existing file path at `char_col` on `line_text`.
///
/// Only explicit `http://` and `https://` URLs are allowed (rejecting `javascript:`,
/// `file://`, `data:`, and control characters). File paths support optional `:line[:col]`
/// suffixes and spaces (both quoted and unquoted when matching a real file under `cwd`).
pub fn detect_link_at(line_text: &str, char_col: usize, cwd: &Path) -> Option<LinkTarget> {
    detect_link_with_span(line_text, char_col, cwd).map(|span| span.target)
}

/// Detect a safe clickable URL or existing file path at `char_col` on `line_text`,
/// returning both the target and its character range `[start_char, end_char)`.
pub fn detect_link_with_span(line_text: &str, char_col: usize, cwd: &Path) -> Option<DetectedSpan> {
    let byte_pos = char_index_to_byte(line_text, char_col)?;

    // 1. Safe HTTP(S) URLs at cursor.
    if let Some((url, start_b, end_b)) = extract_safe_url(line_text, byte_pos) {
        return Some(make_span(line_text, LinkTarget::Url(url), start_b, end_b));
    }

    // 2. Quoted path (supports arbitrary spaces, e.g. "my notes.rs":12:4 or 'dir/my file.txt').
    if let Some((target, start_b, end_b)) = extract_quoted_path(line_text, byte_pos, cwd) {
        return Some(make_span(line_text, target, start_b, end_b));
    }

    // 3. Whitespace-delimited token (e.g. src/main.rs:42:5 or /etc/hosts).
    if let Some((target, start_b, end_b)) = extract_token_path(line_text, byte_pos, cwd) {
        return Some(make_span(line_text, target, start_b, end_b));
    }

    // 4. Unquoted path containing spaces that resolves to a real file in `cwd` (e.g. `my notes.rs`).
    let (target, start_b, end_b) = extract_spaced_existing_path(line_text, byte_pos, cwd)?;
    Some(make_span(line_text, target, start_b, end_b))
}

fn make_span(line: &str, target: LinkTarget, start_b: usize, end_b: usize) -> DetectedSpan {
    let start_char = line[..start_b].chars().count();
    let end_char = start_char + line[start_b..end_b].chars().count();
    DetectedSpan {
        target,
        start_char,
        end_char,
    }
}

fn char_index_to_byte(s: &str, char_col: usize) -> Option<usize> {
    if s.is_empty() {
        return None;
    }
    for (i, (byte_i, _)) in s.char_indices().enumerate() {
        if i == char_col {
            return Some(byte_i);
        }
    }
    None
}

fn is_box_drawing_or_block(c: char) -> bool {
    matches!(c, '\u{2500}'..='\u{259F}')
}

fn is_url_char(c: char) -> bool {
    !c.is_whitespace()
        && !c.is_control()
        && !is_box_drawing_or_block(c)
        && !matches!(c, '"' | '\'' | '<' | '>' | '`' | '[' | ']')
}

fn extract_safe_url(line: &str, byte_pos: usize) -> Option<(String, usize, usize)> {
    let mut start = byte_pos;
    for (idx, ch) in line[..byte_pos].char_indices().rev() {
        if is_url_char(ch) {
            start = idx;
        } else {
            break;
        }
    }
    let mut end = byte_pos;
    for (rel, ch) in line[byte_pos..].char_indices() {
        if is_url_char(ch) {
            end = byte_pos + rel + ch.len_utf8();
        } else {
            break;
        }
    }
    if start >= end {
        return None;
    }

    let token = &line[start..end];
    let rel_pos = byte_pos - start;
    // Locate `http://` or `https://` either at the start of the token or after a
    // non-alphanumeric wrapper like `(`, `=`, or `:` (e.g., Markdown `(https://...)` or `url=https://...`).
    let scheme_rel = if strip_http_scheme(token).is_some() {
        0
    } else {
        let mut found = None;
        for (idx, _) in token.char_indices() {
            if idx > rel_pos {
                break;
            }
            if strip_http_scheme(&token[idx..]).is_some() {
                let prev_ok = token[..idx]
                    .chars()
                    .next_back()
                    .is_some_and(|c| !c.is_ascii_alphanumeric());
                if prev_ok {
                    found = Some(idx);
                }
            }
        }
        found?
    };

    let cand_start = start + scheme_rel;
    let mut raw = &line[cand_start..end];
    // Trim trailing sentence punctuation and unmatched closing parentheses.
    loop {
        let trimmed = raw.trim_end_matches(['.', ',', ';', ':', '!', '?']);
        if trimmed.len() != raw.len() {
            raw = trimmed;
            continue;
        }
        if raw.ends_with(')') {
            let opens = raw.bytes().filter(|&b| b == b'(').count();
            let closes = raw.bytes().filter(|&b| b == b')').count();
            if closes > opens {
                raw = &raw[..raw.len() - 1];
                continue;
            }
        }
        break;
    }

    let cand_end = cand_start + raw.len();
    if byte_pos < cand_start || byte_pos >= cand_end {
        return None;
    }
    let validated = validate_safe_url(raw)?;
    Some((validated, cand_start, cand_end))
}

fn extract_quoted_path(
    line: &str,
    byte_pos: usize,
    cwd: &Path,
) -> Option<(LinkTarget, usize, usize)> {
    for quote in ['"', '\''] {
        let Some(open) = line[..byte_pos].rfind(quote) else {
            continue;
        };
        let after_open = open + 1;
        let Some(close_rel) = line[after_open..].find(quote) else {
            continue;
        };
        let close = after_open + close_rel;
        if byte_pos > close {
            continue;
        }
        let inner = &line[after_open..close];
        // Check optional :line[:col] right after the closing quote.
        let tail = line.get(close + 1..).unwrap_or("");
        let tail_token = tail.split_whitespace().next().unwrap_or("");
        let (line_no, col_no, suffix_len) = parse_line_col_suffix(tail_token);
        if let Some(resolved) = resolve_existing_file(inner, cwd) {
            let span_end = if suffix_len > 0 {
                close + 1 + suffix_len
            } else {
                close
            };
            return Some((
                LinkTarget::FilePath {
                    path: resolved,
                    line: line_no,
                    col: col_no,
                },
                after_open,
                span_end.max(after_open),
            ));
        }
    }
    None
}

fn extract_token_path(
    line: &str,
    byte_pos: usize,
    cwd: &Path,
) -> Option<(LinkTarget, usize, usize)> {
    let is_delim = |c: char| {
        c.is_whitespace()
            || is_box_drawing_or_block(c)
            || matches!(c, '"' | '\'' | '<' | '>' | '(' | ')' | '[' | ']')
    };
    let mut start = byte_pos;
    for (idx, ch) in line[..byte_pos].char_indices().rev() {
        if !is_delim(ch) {
            start = idx;
        } else {
            break;
        }
    }
    let mut end = byte_pos;
    for (rel, ch) in line[byte_pos..].char_indices() {
        if !is_delim(ch) {
            end = byte_pos + rel + ch.len_utf8();
        } else {
            break;
        }
    }
    if start >= end || end - start > MAX_LINK_LEN {
        return None;
    }
    let token = line[start..end].trim_end_matches([',', ';']);
    let trimmed_end = start + token.len();
    if byte_pos < start || byte_pos >= trimmed_end {
        return None;
    }
    let target = parse_path_with_location(token, cwd)?;
    Some((target, start, trimmed_end))
}

fn slice_byte_range(haystack: &str, needle: &str) -> (usize, usize) {
    let start = needle.as_ptr() as usize - haystack.as_ptr() as usize;
    (start, start + needle.len())
}

fn extract_spaced_existing_path(
    line: &str,
    byte_pos: usize,
    cwd: &Path,
) -> Option<(LinkTarget, usize, usize)> {
    // Try bounded sub-slices spanning `byte_pos` split by common shell boundaries.
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_LINK_LEN {
        return None;
    }
    let (t_start, t_end) = slice_byte_range(line, trimmed);
    // Check full trimmed line first (e.g. output of `ls` or `find`).
    if byte_pos >= t_start
        && byte_pos < t_end
        && let Some(target) = parse_path_with_location(trimmed, cwd)
    {
        return Some((target, t_start, t_end));
    }
    // Check suffix after prompt `$ ` or `: ` or `  ` containing `byte_pos`.
    let mut candidates = Vec::new();
    for sep in ["$ ", ": ", "  ", "\t"] {
        for part in line.split(sep) {
            let trimmed_part = part.trim();
            if trimmed_part.is_empty() {
                continue;
            }
            let (p_start, p_end) = slice_byte_range(line, trimmed_part);
            if byte_pos >= p_start && byte_pos < p_end {
                candidates.push((trimmed_part, p_start, p_end));
            }
        }
    }
    for (cand, c_start, c_end) in candidates {
        if let Some(target) = parse_path_with_location(cand, cwd) {
            return Some((target, c_start, c_end));
        }
    }
    None
}

fn parse_path_with_location(raw: &str, cwd: &Path) -> Option<LinkTarget> {
    if raw.is_empty() || raw.len() > MAX_LINK_LEN || raw.contains('\0') {
        return None;
    }
    if let Some(path) = resolve_existing_file(raw, cwd) {
        return Some(LinkTarget::FilePath {
            path,
            line: None,
            col: None,
        });
    }
    // Strip :line or :line:col from the end.
    let (base, line, col) = split_trailing_location(raw)?;
    let path = resolve_existing_file(base, cwd)?;
    Some(LinkTarget::FilePath { path, line, col })
}

fn parse_line_col_suffix(tail: &str) -> (Option<usize>, Option<usize>, usize) {
    let Some(rest) = tail.strip_prefix(':') else {
        return (None, None, 0);
    };
    let mut parts = rest.split(':');
    let Some(line_str) = parts.next() else {
        return (None, None, 0);
    };
    let Ok(line) = line_str.parse::<usize>() else {
        return (None, None, 0);
    };
    let mut consumed = 1 + line_str.len();
    let col = match parts.next() {
        Some(col_str) => match col_str.parse::<usize>() {
            Ok(c) => {
                consumed += 1 + col_str.len();
                Some(c)
            }
            Err(_) => None,
        },
        None => None,
    };
    (Some(line), col, consumed)
}

fn split_trailing_location(raw: &str) -> Option<(&str, Option<usize>, Option<usize>)> {
    let (left, last) = raw.rsplit_once(':')?;
    let n1 = last.parse::<usize>().ok()?;
    if let Some((base, prev)) = left.rsplit_once(':')
        && let Ok(n2) = prev.parse::<usize>()
    {
        return Some((base, Some(n2), Some(n1)));
    }
    Some((left, Some(n1), None))
}

fn resolve_existing_file(raw: &str, cwd: &Path) -> Option<PathBuf> {
    let resolved = if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        std::env::home_dir()?.join(rest)
    } else {
        let candidate = Path::new(raw);
        if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            cwd.join(candidate)
        }
    };
    resolved.is_file().then_some(resolved)
}
