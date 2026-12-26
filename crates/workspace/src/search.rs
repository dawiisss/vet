use regex::RegexBuilder;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const MAX_SEARCH_DEPTH: usize = 12;
const MAX_LINE_PREVIEW_CHARS: usize = 160;
const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    ".cache",
    "dist",
    "out",
    ".venv",
    "__pycache__",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchOptions {
    pub query: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub is_regex: bool,
    pub max_results: usize,
    pub max_file_bytes: u64,
    pub timeout: Duration,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            query: String::new(),
            case_sensitive: false,
            whole_word: false,
            is_regex: false,
            max_results: 500,
            max_file_bytes: 2 * 1024 * 1024,
            timeout: Duration::from_secs(5),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchMatch {
    /// 1-based line number.
    pub line: usize,
    /// 1-based character column of the match start.
    pub col: usize,
    pub line_text: String,
    pub match_start_byte: usize,
    pub match_end_byte: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSearchGroup {
    pub rel_path: String,
    pub path: PathBuf,
    pub matches: Vec<SearchMatch>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchOutcome {
    Completed {
        groups: Vec<FileSearchGroup>,
        total_matches: usize,
        files_searched: usize,
        truncated: bool,
    },
    InvalidRegex(String),
    Cancelled,
    TimedOut {
        groups: Vec<FileSearchGroup>,
        total_matches: usize,
        files_searched: usize,
    },
}

/// Search workspace text files with literal/regex, case, and whole-word options,
/// supporting cancellation, timeout, truncation, and symlink/binary skipping.
pub fn search_workspace(root: &Path, opts: &SearchOptions, cancel: &AtomicBool) -> SearchOutcome {
    if opts.query.is_empty() {
        return SearchOutcome::Completed {
            groups: Vec::new(),
            total_matches: 0,
            files_searched: 0,
            truncated: false,
        };
    }

    let pattern = if opts.is_regex {
        if opts.whole_word {
            format!(r"\b(?:{})\b", opts.query)
        } else {
            opts.query.clone()
        }
    } else {
        let escaped = regex::escape(&opts.query);
        if opts.whole_word {
            format!(r"\b{escaped}\b")
        } else {
            escaped
        }
    };

    let regex = match RegexBuilder::new(&pattern)
        .case_insensitive(!opts.case_sensitive)
        .size_limit(2 * 1024 * 1024)
        .dfa_size_limit(2 * 1024 * 1024)
        .build()
    {
        Ok(r) => r,
        Err(e) => return SearchOutcome::InvalidRegex(e.to_string()),
    };

    let Ok(canon_root) = fs::canonicalize(root) else {
        return SearchOutcome::Completed {
            groups: Vec::new(),
            total_matches: 0,
            files_searched: 0,
            truncated: false,
        };
    };

    let started = Instant::now();
    let mut ctx = WalkCtx {
        root: &canon_root,
        regex: &regex,
        opts,
        cancel,
        started,
        groups: Vec::new(),
        total_matches: 0,
        files_searched: 0,
        truncated: false,
        cancelled: false,
        timed_out: false,
    };

    walk_search(&mut ctx, &canon_root, 0);

    if ctx.cancelled {
        SearchOutcome::Cancelled
    } else if ctx.timed_out {
        SearchOutcome::TimedOut {
            groups: ctx.groups,
            total_matches: ctx.total_matches,
            files_searched: ctx.files_searched,
        }
    } else {
        SearchOutcome::Completed {
            groups: ctx.groups,
            total_matches: ctx.total_matches,
            files_searched: ctx.files_searched,
            truncated: ctx.truncated,
        }
    }
}

struct WalkCtx<'a> {
    root: &'a Path,
    regex: &'a regex::Regex,
    opts: &'a SearchOptions,
    cancel: &'a AtomicBool,
    started: Instant,
    groups: Vec<FileSearchGroup>,
    total_matches: usize,
    files_searched: usize,
    truncated: bool,
    cancelled: bool,
    timed_out: bool,
}

impl WalkCtx<'_> {
    fn should_stop(&mut self) -> bool {
        if self.cancelled || self.timed_out || self.truncated {
            return true;
        }
        if self.cancel.load(Ordering::Relaxed) {
            self.cancelled = true;
            return true;
        }
        if self.started.elapsed() >= self.opts.timeout {
            self.timed_out = true;
            return true;
        }
        false
    }
}

fn walk_search(ctx: &mut WalkCtx<'_>, dir: &Path, depth: usize) {
    if depth > MAX_SEARCH_DEPTH || ctx.should_stop() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|d| d.path())).collect();
    children.sort();

    for path in children {
        if ctx.should_stop() {
            return;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if meta.is_dir() {
            if SKIP_DIRS.contains(&name) {
                continue;
            }
            walk_search(ctx, &path, depth + 1);
        } else if meta.is_file() {
            if meta.len() == 0 || meta.len() > ctx.opts.max_file_bytes {
                continue;
            }
            search_file(ctx, &path);
        }
    }
}

fn search_file(ctx: &mut WalkCtx<'_>, path: &Path) {
    let Ok(mut file) = fs::File::open(path) else {
        return;
    };
    // Quick binary probe on first 4 KiB.
    let mut probe = [0u8; 4096];
    let Ok(n) = file.read(&mut probe) else {
        return;
    };
    if n == 0 || probe[..n].contains(&0) {
        return;
    }

    let mut bytes = Vec::with_capacity(n + 1024);
    bytes.extend_from_slice(&probe[..n]);
    if file.read_to_end(&mut bytes).is_err() {
        return;
    }
    let Ok(content) = String::from_utf8(bytes) else {
        return;
    };

    ctx.files_searched += 1;
    let mut file_matches = Vec::new();
    for (idx, raw_line) in content.lines().enumerate() {
        if idx % 128 == 0 && ctx.should_stop() {
            break;
        }
        for m in ctx.regex.find_iter(raw_line) {
            let col = raw_line[..m.start()].chars().count() + 1;
            let preview = clip_line_preview(raw_line, MAX_LINE_PREVIEW_CHARS);
            file_matches.push(SearchMatch {
                line: idx + 1,
                col,
                line_text: preview,
                match_start_byte: m.start(),
                match_end_byte: m.end(),
            });
            ctx.total_matches += 1;
            if ctx.total_matches >= ctx.opts.max_results {
                ctx.truncated = true;
                break;
            }
        }
        if ctx.truncated {
            break;
        }
    }

    if !file_matches.is_empty() {
        let rel_path = path
            .strip_prefix(ctx.root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| path.display().to_string());
        ctx.groups.push(FileSearchGroup {
            rel_path,
            path: path.to_path_buf(),
            matches: file_matches,
        });
    }
}

fn clip_line_preview(line: &str, max_chars: usize) -> String {
    let trimmed = line.trim();
    if trimmed.chars().count() > max_chars {
        trimmed
            .chars()
            .take(max_chars.saturating_sub(1))
            .collect::<String>()
            + "…"
    } else {
        trimmed.to_owned()
    }
}
