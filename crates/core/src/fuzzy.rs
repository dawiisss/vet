/// Score `candidate` against `query` using case-insensitive fuzzy subsequence matching.
///
/// Higher scores rank first; returns `None` if `query` is not a subsequence of `candidate`.
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    let q = query.trim();
    if q.is_empty() {
        return Some(0);
    }
    let q_chars: Vec<char> = q.chars().flat_map(char::to_lowercase).collect();
    // Lowercase can expand one character into several. Keep the source character
    // with each folded character so matching a Unicode title cannot index past it.
    let folded = candidate
        .chars()
        .flat_map(|source| source.to_lowercase().map(move |lower| (source, lower)));
    let mut previous = None;
    let mut length = 0usize;

    let mut qi = 0usize;
    let mut score = 0i32;
    let mut prev_match: Option<usize> = None;

    for (ci, (source, ch)) in folded.enumerate() {
        length += 1;
        if qi < q_chars.len() && ch == q_chars[qi] {
            score += 10;
            if ci == 0 {
                score += 25;
            } else if matches!(previous, Some(' ' | '/' | '\\' | '-' | '_' | ':' | '.'))
                || source.is_uppercase()
            {
                score += 18;
            }
            if prev_match == Some(ci.saturating_sub(1)) {
                score += 14;
            } else if let Some(prev) = prev_match {
                score -= (ci - prev).min(12) as i32;
            }
            prev_match = Some(ci);
            qi += 1;
        }
        previous = Some(source);
    }

    if qi == q_chars.len() {
        // Slightly favour shorter, tighter matches.
        score -= (length.saturating_sub(q_chars.len())).min(40) as i32;
        Some(score)
    } else {
        None
    }
}

/// Compute the inline ghost completion suffix for right-arrow completion when
/// `candidate` begins with `query` (case-insensitively).
pub fn completion_suffix(query: &str, candidate: &str) -> Option<String> {
    let q = query;
    if q.is_empty() || candidate.len() <= q.len() {
        return None;
    }
    let q_chars: Vec<char> = q.to_lowercase().chars().collect();
    let mut byte_end = 0usize;
    let mut matched = 0usize;
    for (idx, ch) in candidate.char_indices() {
        if matched == q_chars.len() {
            byte_end = idx;
            break;
        }
        let lower: Vec<char> = ch.to_lowercase().collect();
        if lower.len() != 1 || lower[0] != q_chars[matched] {
            return None;
        }
        matched += 1;
        byte_end = idx + ch.len_utf8();
    }
    if matched == q_chars.len() && byte_end < candidate.len() {
        Some(candidate[byte_end..].to_owned())
    } else {
        None
    }
}

/// Bounded most-recently-used tracker for palette commands and opened files.
#[derive(Clone, Debug, Default)]
pub struct Recents {
    items: Vec<String>,
    cap: usize,
}

impl Recents {
    pub fn new(cap: usize) -> Self {
        Self {
            items: Vec::new(),
            cap: cap.max(1),
        }
    }

    pub fn record(&mut self, item: impl Into<String>) {
        let value = item.into();
        self.items.retain(|existing| existing != &value);
        self.items.insert(0, value);
        self.items.truncate(self.cap);
    }

    pub fn rank_bonus(&self, item: &str) -> i32 {
        self.items
            .iter()
            .position(|x| x == item)
            .map(|pos| (self.cap.saturating_sub(pos)) as i32 * 5)
            .unwrap_or(0)
    }

    pub fn items(&self) -> &[String] {
        &self.items
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_ranks_prefix_and_word_boundaries_higher() {
        let exact = fuzzy_score("nord", "Nord").unwrap();
        let word = fuzzy_score("gl", "GitHub Light").unwrap();
        let scattered = fuzzy_score("gl", "Gruvbox Dark Light").unwrap();
        assert!(exact > 0);
        assert!(fuzzy_score("iz", "İz").is_some());
        assert!(word > scattered);
        assert!(fuzzy_score("xyz", "Catppuccin Mocha").is_none());
    }

    #[test]
    fn right_arrow_completion_extracts_remaining_suffix() {
        assert_eq!(
            completion_suffix("git", "GitHub Light").as_deref(),
            Some("Hub Light")
        );
        assert_eq!(
            completion_suffix("src/ma", "src/main.rs").as_deref(),
            Some("in.rs")
        );
        assert_eq!(completion_suffix("exact", "exact"), None);
        assert_eq!(completion_suffix("hub", "GitHub Light"), None);
    }

    #[test]
    fn recents_boosts_latest_items_and_bounds_capacity() {
        let mut r = Recents::new(2);
        r.record("tab:new");
        r.record("split:horizontal");
        assert!(r.rank_bonus("split:horizontal") > r.rank_bonus("tab:new"));
        r.record("file:open");
        assert_eq!(r.items(), &["file:open", "split:horizontal"]);
        assert_eq!(r.rank_bonus("tab:new"), 0);
    }
}
