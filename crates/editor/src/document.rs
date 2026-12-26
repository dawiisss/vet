use crate::{
    io::{EditorError, SavePayload, read_utf8_file},
    syntax::Language,
};
use std::path::{Path, PathBuf};
use unicode_segmentation::UnicodeSegmentation;
use vet_core::Revision;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    CrLf,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
        }
    }
}

/// Zero-based line index and UTF-8 byte column aligned to extended grapheme clusters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    pub line: usize,
    pub col: usize,
}

impl Position {
    pub const fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Position,
    pub head: Position,
}

impl Selection {
    pub const fn caret(pos: Position) -> Self {
        Self {
            anchor: pos,
            head: pos,
        }
    }

    pub fn is_empty(self) -> bool {
        self.anchor == self.head
    }

    pub fn ordered(self) -> (Position, Position) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }
}

#[derive(Clone, Debug)]
struct EditRecord {
    start: Position,
    old_end: Position,
    new_end: Position,
    old_text: String,
    new_text: String,
    before_selection: Selection,
    after_selection: Selection,
    before_rev: Revision,
    after_rev: Revision,
}

#[derive(Clone, Debug)]
pub struct Document {
    path: Option<PathBuf>,
    language: Language,
    line_ending: LineEnding,
    lines: Vec<String>,
    selection: Selection,
    preferred_grapheme_col: Option<usize>,
    revision: Revision,
    max_revision: Revision,
    saved_revision: Option<Revision>,
    save_seq: u64,
    last_completed_save_order: u64,
    undo_stack: Vec<EditRecord>,
    redo_stack: Vec<EditRecord>,
    pub scroll_line: usize,
}

impl Document {
    pub fn from_text(path: Option<PathBuf>, content: &str, saved: bool) -> Self {
        let line_ending = if content.contains("\r\n") {
            LineEnding::CrLf
        } else {
            LineEnding::Lf
        };
        let normalized = content.replace("\r\n", "\n");
        let lines: Vec<String> = normalized.split('\n').map(str::to_owned).collect();
        let language = path
            .as_deref()
            .map(Language::from_path)
            .unwrap_or(Language::Plain);
        let initial = Revision::new(1);
        Self {
            path,
            language,
            line_ending,
            lines,
            selection: Selection::caret(Position::new(0, 0)),
            preferred_grapheme_col: None,
            revision: initial,
            max_revision: initial,
            saved_revision: saved.then_some(initial),
            save_seq: 0,
            last_completed_save_order: 0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            scroll_line: 0,
        }
    }

    pub fn open(path: &Path) -> Result<Self, EditorError> {
        let content = read_utf8_file(path)?;
        Ok(Self::from_text(Some(path.to_path_buf()), &content, true))
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn set_path(&mut self, path: PathBuf) {
        self.language = Language::from_path(&path);
        self.path = Some(path);
    }

    pub fn title(&self) -> String {
        self.path
            .as_deref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_owned())
    }

    pub fn language(&self) -> Language {
        self.language
    }

    pub fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn saved_revision(&self) -> Option<Revision> {
        self.saved_revision
    }

    pub fn is_dirty(&self) -> bool {
        self.saved_revision != Some(self.revision)
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn line(&self, idx: usize) -> Option<&str> {
        self.lines.get(idx).map(String::as_str)
    }

    pub fn selection(&self) -> Selection {
        self.selection
    }

    pub fn cursor(&self) -> Position {
        self.selection.head
    }

    /// 1-based line and grapheme column for status display.
    pub fn cursor_line_col_1based(&self) -> (usize, usize) {
        let pos = self.cursor();
        let line = self.lines.get(pos.line).map(String::as_str).unwrap_or("");
        let gcol = line[..pos.col.min(line.len())].graphemes(true).count();
        (pos.line + 1, gcol + 1)
    }

    pub fn to_text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn to_disk_bytes(&self) -> Vec<u8> {
        self.lines.join(self.line_ending.as_str()).into_bytes()
    }

    pub fn prepare_save(&mut self) -> Result<SavePayload, EditorError> {
        let path = self.path.clone().ok_or(EditorError::NoPath)?;
        self.save_seq = self.save_seq.saturating_add(1);
        Ok(SavePayload {
            path,
            revision: self.revision,
            order: self.save_seq,
            bytes: self.to_disk_bytes(),
        })
    }

    /// Mark an ordered save complete. Older out-of-order completions are ignored,
    /// and newer edits keep the document dirty.
    pub fn complete_save(&mut self, saved_revision: Revision, order: u64) -> bool {
        if order <= self.last_completed_save_order {
            return false;
        }
        self.last_completed_save_order = order;
        self.saved_revision = Some(saved_revision);
        true
    }

    pub fn clamp_pos(&self, pos: Position) -> Position {
        let line_idx = pos.line.min(self.lines.len().saturating_sub(1));
        let line = &self.lines[line_idx];
        let col = snap_grapheme_floor(line, pos.col);
        Position::new(line_idx, col)
    }

    pub fn set_cursor(&mut self, pos: Position, extend_selection: bool) {
        let pos = self.clamp_pos(pos);
        self.preferred_grapheme_col = None;
        if extend_selection {
            self.selection.head = pos;
        } else {
            self.selection = Selection::caret(pos);
        }
    }

    pub fn select_all(&mut self) {
        let last_line = self.lines.len().saturating_sub(1);
        let last_col = self.lines[last_line].len();
        self.preferred_grapheme_col = None;
        self.selection = Selection {
            anchor: Position::new(0, 0),
            head: Position::new(last_line, last_col),
        };
    }

    pub fn selected_text(&self) -> Option<String> {
        if self.selection.is_empty() {
            return None;
        }
        let (start, end) = self.selection.ordered();
        Some(self.slice_range(start, end))
    }

    pub fn move_left(&mut self, extend: bool) {
        self.preferred_grapheme_col = None;
        if !extend && !self.selection.is_empty() {
            let (start, _) = self.selection.ordered();
            self.selection = Selection::caret(start);
            return;
        }
        let cur = self.selection.head;
        let next = if cur.col > 0 {
            Position::new(cur.line, prev_grapheme(&self.lines[cur.line], cur.col))
        } else if cur.line > 0 {
            Position::new(cur.line - 1, self.lines[cur.line - 1].len())
        } else {
            cur
        };
        self.apply_move(next, extend);
    }

    pub fn move_right(&mut self, extend: bool) {
        self.preferred_grapheme_col = None;
        if !extend && !self.selection.is_empty() {
            let (_, end) = self.selection.ordered();
            self.selection = Selection::caret(end);
            return;
        }
        let cur = self.selection.head;
        let line_len = self.lines[cur.line].len();
        let next = if cur.col < line_len {
            Position::new(cur.line, next_grapheme(&self.lines[cur.line], cur.col))
        } else if cur.line + 1 < self.lines.len() {
            Position::new(cur.line + 1, 0)
        } else {
            cur
        };
        self.apply_move(next, extend);
    }

    pub fn move_word_left(&mut self, extend: bool) {
        self.preferred_grapheme_col = None;
        let cur = self.selection.head;
        let next = if cur.col == 0 {
            if cur.line > 0 {
                Position::new(cur.line - 1, self.lines[cur.line - 1].len())
            } else {
                cur
            }
        } else {
            let prefix = &self.lines[cur.line][..cur.col];
            let mut idx = 0;
            let mut in_word = false;
            for (byte_i, ch) in prefix.char_indices().rev() {
                let word = is_word_char(ch);
                if word {
                    in_word = true;
                    idx = byte_i;
                } else if in_word {
                    break;
                }
            }
            Position::new(cur.line, idx)
        };
        self.apply_move(next, extend);
    }

    pub fn move_word_right(&mut self, extend: bool) {
        self.preferred_grapheme_col = None;
        let cur = self.selection.head;
        let line = &self.lines[cur.line];
        let next = if cur.col >= line.len() {
            if cur.line + 1 < self.lines.len() {
                Position::new(cur.line + 1, 0)
            } else {
                cur
            }
        } else {
            let suffix = &line[cur.col..];
            let mut seen_word = false;
            let mut rel = suffix.len();
            for (byte_i, ch) in suffix.char_indices() {
                let word = is_word_char(ch);
                if word {
                    seen_word = true;
                } else if seen_word {
                    rel = byte_i;
                    break;
                }
            }
            Position::new(cur.line, cur.col + rel)
        };
        self.apply_move(next, extend);
    }

    pub fn move_up(&mut self, extend: bool) {
        self.move_vertical(-1, extend);
    }

    pub fn move_down(&mut self, extend: bool) {
        self.move_vertical(1, extend);
    }

    pub fn move_page(&mut self, delta_lines: isize, extend: bool) {
        self.move_vertical(delta_lines, extend);
    }

    fn move_vertical(&mut self, delta: isize, extend: bool) {
        let cur = self.selection.head;
        let gcol = self
            .preferred_grapheme_col
            .unwrap_or_else(|| self.lines[cur.line][..cur.col].graphemes(true).count());
        let target_line = cur
            .line
            .saturating_add_signed(delta)
            .min(self.lines.len().saturating_sub(1));
        let target_col = grapheme_index_to_byte(&self.lines[target_line], gcol);
        self.preferred_grapheme_col = Some(gcol);
        self.apply_move(Position::new(target_line, target_col), extend);
    }

    pub fn move_line_start(&mut self, extend: bool) {
        self.preferred_grapheme_col = None;
        let line = self.selection.head.line;
        self.apply_move(Position::new(line, 0), extend);
    }

    pub fn move_line_end(&mut self, extend: bool) {
        self.preferred_grapheme_col = None;
        let line = self.selection.head.line;
        self.apply_move(Position::new(line, self.lines[line].len()), extend);
    }

    pub fn move_doc_start(&mut self, extend: bool) {
        self.preferred_grapheme_col = None;
        self.apply_move(Position::new(0, 0), extend);
    }

    pub fn move_doc_end(&mut self, extend: bool) {
        self.preferred_grapheme_col = None;
        let line = self.lines.len().saturating_sub(1);
        self.apply_move(Position::new(line, self.lines[line].len()), extend);
    }

    fn apply_move(&mut self, next: Position, extend: bool) {
        if extend {
            self.selection.head = next;
        } else {
            self.selection = Selection::caret(next);
        }
    }

    pub fn insert_text(&mut self, text: &str) {
        if text.is_empty() && self.selection.is_empty() {
            return;
        }
        let clean = text.replace("\r\n", "\n").replace('\r', "\n");
        let (start, end) = self.selection.ordered();
        self.commit_edit(start, end, &clean);
    }

    pub fn insert_newline(&mut self) {
        let (start, end) = self.selection.ordered();
        // Preserve leading whitespace indentation on Enter.
        let indent: String = self.lines[start.line][..start.col]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let mut insert = String::with_capacity(1 + indent.len());
        insert.push('\n');
        insert.push_str(&indent);
        self.commit_edit(start, end, &insert);
    }

    pub fn insert_tab(&mut self) {
        self.insert_text("    ");
    }

    pub fn backspace(&mut self) {
        let (start, end) = self.selection.ordered();
        if start != end {
            self.commit_edit(start, end, "");
            return;
        }
        if start.col > 0 {
            let prev = Position::new(
                start.line,
                prev_grapheme(&self.lines[start.line], start.col),
            );
            self.commit_edit(prev, start, "");
        } else if start.line > 0 {
            let prev = Position::new(start.line - 1, self.lines[start.line - 1].len());
            self.commit_edit(prev, start, "");
        }
    }

    pub fn delete(&mut self) {
        let (start, end) = self.selection.ordered();
        if start != end {
            self.commit_edit(start, end, "");
            return;
        }
        let line_len = self.lines[start.line].len();
        if start.col < line_len {
            let next = Position::new(
                start.line,
                next_grapheme(&self.lines[start.line], start.col),
            );
            self.commit_edit(start, next, "");
        } else if start.line + 1 < self.lines.len() {
            let next = Position::new(start.line + 1, 0);
            self.commit_edit(start, next, "");
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(record) = self.undo_stack.pop() else {
            return false;
        };
        let _ = self.replace_raw(record.start, record.new_end, &record.old_text);
        self.selection = record.before_selection;
        self.preferred_grapheme_col = None;
        self.revision = record.before_rev;
        self.redo_stack.push(record);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(record) = self.redo_stack.pop() else {
            return false;
        };
        let _ = self.replace_raw(record.start, record.old_end, &record.new_text);
        self.selection = record.after_selection;
        self.preferred_grapheme_col = None;
        self.revision = record.after_rev;
        self.undo_stack.push(record);
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Find the next occurrence of `query`, wrapping around the document.
    pub fn find(&mut self, query: &str, backwards: bool) -> bool {
        if query.is_empty() {
            return false;
        }
        let needle = query.to_lowercase();
        let line_count = self.lines.len();
        let (sel_start, sel_end) = self.selection.ordered();

        if !backwards {
            for offset in 0..=line_count {
                let idx = (sel_end.line + offset) % line_count;
                let line_lower = self.lines[idx].to_lowercase();
                let start_col = if offset == 0 {
                    sel_end.col.min(line_lower.len())
                } else {
                    0
                };
                if let Some(found) = line_lower[start_col..].find(&needle) {
                    let byte_start = snap_grapheme_floor(&self.lines[idx], start_col + found);
                    let byte_end = snap_grapheme_ceil(
                        &self.lines[idx],
                        (start_col + found + query.len()).min(self.lines[idx].len()),
                    );
                    self.selection = Selection {
                        anchor: Position::new(idx, byte_start),
                        head: Position::new(idx, byte_end),
                    };
                    self.preferred_grapheme_col = None;
                    return true;
                }
            }
        } else {
            for offset in 0..=line_count {
                let idx = (sel_start.line + line_count - (offset % line_count)) % line_count;
                let line_lower = self.lines[idx].to_lowercase();
                let limit = if offset == 0 {
                    sel_start.col.min(line_lower.len())
                } else {
                    line_lower.len()
                };
                if let Some(found) = line_lower[..limit].rfind(&needle) {
                    let byte_start = snap_grapheme_floor(&self.lines[idx], found);
                    let byte_end = snap_grapheme_ceil(
                        &self.lines[idx],
                        (found + query.len()).min(self.lines[idx].len()),
                    );
                    self.selection = Selection {
                        anchor: Position::new(idx, byte_start),
                        head: Position::new(idx, byte_end),
                    };
                    self.preferred_grapheme_col = None;
                    return true;
                }
            }
        }
        false
    }

    /// Replace the active selection if it matches `query` (case-insensitively), or find and
    /// replace the next match. Recorded as a single undoable edit.
    pub fn replace_next(&mut self, query: &str, replacement: &str) -> bool {
        if query.is_empty() {
            return false;
        }
        let matches_selected = self
            .selected_text()
            .is_some_and(|s| s.eq_ignore_ascii_case(query));
        if !matches_selected && !self.find(query, false) {
            return false;
        }
        let (start, end) = self.selection.ordered();
        self.commit_edit(start, end, replacement);
        let _ = self.find(query, false);
        true
    }

    /// Replace every occurrence of `query` (case-sensitive literal) across the document in one
    /// atomic undoable edit transaction.
    pub fn replace_all(&mut self, query: &str, replacement: &str) -> usize {
        if query.is_empty() {
            return 0;
        }
        let full = self.to_text();
        let count = full.matches(query).count();
        if count == 0 {
            return 0;
        }
        let replaced = full.replace(query, replacement);
        let last_line = self.lines.len().saturating_sub(1);
        let last_col = self.lines[last_line].len();
        self.commit_edit(
            Position::new(0, 0),
            Position::new(last_line, last_col),
            &replaced,
        );
        count
    }

    /// Suggest the best inline completion suffix for the identifier prefix before the caret,
    /// searching document identifiers first and active language keywords second.
    pub fn completion_suffix(&self) -> Option<String> {
        if !self.selection.is_empty() {
            return None;
        }
        let pos = self.cursor();
        let line = self.lines.get(pos.line)?;
        let before = &line[..pos.col.min(line.len())];
        let start = before
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .map(|idx| idx + 1)
            .unwrap_or(0);
        let prefix = &before[start..];
        if prefix.len() < 2
            || !prefix
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        {
            return None;
        }
        // Don't suggest in the middle of an existing identifier.
        if line[pos.col.min(line.len())..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return None;
        }

        // 1. Collect unique candidate identifiers from the document (bounded scan of up to 400 lines).
        let mut best: Option<String> = None;
        let scan_start = pos.line.saturating_sub(200);
        let scan_end = (pos.line + 200).min(self.lines.len());
        for (idx, l) in self.lines[scan_start..scan_end].iter().enumerate() {
            let line_num = scan_start + idx;
            let bytes = l.as_bytes();
            let mut i = 0usize;
            while i < bytes.len() {
                if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                    let s = i;
                    i += 1;
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_')
                    {
                        i += 1;
                    }
                    // Skip the exact token the caret is currently typing.
                    if line_num == pos.line && s == start && i == pos.col {
                        continue;
                    }
                    let word = &l[s..i];
                    if word.len() > prefix.len()
                        && word.starts_with(prefix)
                        && best.as_ref().is_none_or(|cur| word.len() < cur.len())
                    {
                        best = Some(word[prefix.len()..].to_owned());
                    }
                } else {
                    i += l[i..].chars().next().map_or(1, char::len_utf8);
                }
            }
        }
        if best.is_some() {
            return best;
        }

        // 2. Fallback to active language keywords.
        for &kw in self.language.keywords() {
            if kw.len() > prefix.len() && kw.starts_with(prefix) {
                return Some(kw[prefix.len()..].to_owned());
            }
        }
        None
    }

    /// Accept the current inline completion suffix (intended to run on `Tab` before indentation).
    pub fn accept_completion(&mut self) -> bool {
        let Some(suffix) = self.completion_suffix() else {
            return false;
        };
        self.insert_text(&suffix);
        true
    }

    pub fn ensure_cursor_visible(&mut self, visible_lines: usize) {
        let visible = visible_lines.max(1);
        let line = self.cursor().line;
        if line < self.scroll_line {
            self.scroll_line = line;
        } else if line >= self.scroll_line + visible {
            self.scroll_line = line + 1 - visible;
        }
        let max_scroll = self.lines.len().saturating_sub(1);
        if self.scroll_line > max_scroll {
            self.scroll_line = max_scroll;
        }
    }

    fn commit_edit(&mut self, start: Position, end: Position, new_text: &str) {
        let before_selection = self.selection;
        let before_rev = self.revision;
        let old_text = self.slice_range(start, end);
        let new_end = self.replace_raw(start, end, new_text);
        let after_selection = Selection::caret(new_end);
        let after_rev = self.max_revision.next();
        self.max_revision = after_rev;
        self.revision = after_rev;
        self.selection = after_selection;
        self.preferred_grapheme_col = None;
        self.redo_stack.clear();
        self.undo_stack.push(EditRecord {
            start,
            old_end: end,
            new_end,
            old_text,
            new_text: new_text.to_owned(),
            before_selection,
            after_selection,
            before_rev,
            after_rev,
        });
    }

    fn slice_range(&self, start: Position, end: Position) -> String {
        if start.line == end.line {
            return self.lines[start.line][start.col..end.col].to_owned();
        }
        let mut out = String::new();
        out.push_str(&self.lines[start.line][start.col..]);
        for line in &self.lines[start.line + 1..end.line] {
            out.push('\n');
            out.push_str(line);
        }
        out.push('\n');
        out.push_str(&self.lines[end.line][..end.col]);
        out
    }

    fn replace_raw(&mut self, start: Position, end: Position, replacement: &str) -> Position {
        let prefix = self.lines[start.line][..start.col].to_owned();
        let suffix = self.lines[end.line][end.col..].to_owned();
        let mut parts: Vec<String> = replacement.split('\n').map(str::to_owned).collect();
        let new_end = if parts.len() == 1 {
            let end_col = prefix.len() + parts[0].len();
            parts[0] = format!("{prefix}{}{suffix}", parts[0]);
            Position::new(start.line, end_col)
        } else {
            let last_idx = parts.len() - 1;
            let end_col = parts[last_idx].len();
            parts[0].insert_str(0, &prefix);
            parts[last_idx].push_str(&suffix);
            Position::new(start.line + last_idx, end_col)
        };
        self.lines.splice(start.line..=end.line, parts);
        new_end
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn snap_grapheme_floor(line: &str, col: usize) -> usize {
    let clamped = col.min(line.len());
    if clamped == line.len() {
        return line.len();
    }
    let mut best = 0;
    for (idx, _) in line.grapheme_indices(true) {
        if idx <= clamped {
            best = idx;
        } else {
            break;
        }
    }
    best
}

fn snap_grapheme_ceil(line: &str, col: usize) -> usize {
    let clamped = col.min(line.len());
    for (idx, g) in line.grapheme_indices(true) {
        if idx >= clamped {
            return idx;
        }
        if idx + g.len() >= clamped {
            return idx + g.len();
        }
    }
    line.len()
}

fn prev_grapheme(line: &str, col: usize) -> usize {
    let mut prev = 0;
    for (idx, _) in line.grapheme_indices(true) {
        if idx >= col {
            break;
        }
        prev = idx;
    }
    prev
}

fn next_grapheme(line: &str, col: usize) -> usize {
    for (idx, g) in line.grapheme_indices(true) {
        if idx >= col {
            return idx + g.len();
        }
    }
    line.len()
}

fn grapheme_index_to_byte(line: &str, target_grapheme: usize) -> usize {
    for (i, (idx, _)) in line.grapheme_indices(true).enumerate() {
        if i == target_grapheme {
            return idx;
        }
    }
    line.len()
}

/// Map a visual character column (e.g. from mouse click) to a grapheme-aligned byte offset.
pub fn visual_col_to_byte(line: &str, target_cols: usize) -> usize {
    let mut cols = 0usize;
    for (idx, g) in line.grapheme_indices(true) {
        let width = if g == "\t" { 4 } else { 1 };
        if cols + width > target_cols {
            return idx;
        }
        cols += width;
    }
    line.len()
}
