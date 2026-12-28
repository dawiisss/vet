use std::{
    fmt, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const MAX_DIFF_BYTES: usize = 512 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitError {
    NotARepo,
    GitUnavailable(String),
    CommandFailed(String),
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotARepo => write!(f, "not a Git repository"),
            Self::GitUnavailable(msg) => write!(f, "git unavailable: {msg}"),
            Self::CommandFailed(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for GitError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Modified,
    Added,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Unmerged,
    Untracked,
}

impl ChangeKind {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Modified => "M",
            Self::Added => "A",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Copied => "C",
            Self::TypeChanged => "T",
            Self::Unmerged => "U",
            Self::Untracked => "?",
        }
    }

    fn from_code(c: char) -> Option<Self> {
        match c {
            'M' => Some(Self::Modified),
            'A' => Some(Self::Added),
            'D' => Some(Self::Deleted),
            'R' => Some(Self::Renamed),
            'C' => Some(Self::Copied),
            'T' => Some(Self::TypeChanged),
            'U' => Some(Self::Unmerged),
            '?' => Some(Self::Untracked),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitFileChange {
    pub path: String,
    pub orig_path: Option<String>,
    pub kind: ChangeKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitStatus {
    pub repo_root: PathBuf,
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub staged: Vec<GitFileChange>,
    pub unstaged: Vec<GitFileChange>,
    pub untracked: Vec<GitFileChange>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitBranch {
    pub name: String,
    pub current: bool,
    pub upstream: Option<String>,
    pub track: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitCommit {
    pub hash: String,
    pub short_hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub relative_time: String,
    pub refs: String,
    pub subject: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLineKind {
    Header,
    Hunk,
    Added,
    Removed,
    Context,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitStash {
    pub index: usize,
    pub reference: String,
    pub branch: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffHunk {
    pub index: usize,
    pub header: String,
    pub start_line: usize,
    pub end_line: usize,
    /// Complete unified diff patch (`file headers + hunk lines + trailing newline`)
    /// suitable for `git apply [--cached] [--reverse] -`.
    pub patch: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitDiff {
    pub path: String,
    pub staged: bool,
    pub untracked: bool,
    pub lines: Vec<DiffLine>,
    pub hunks: Vec<DiffHunk>,
    pub added: usize,
    pub removed: usize,
    pub is_binary: bool,
    pub truncated: bool,
}

fn run_git(cwd: &Path, args: &[&str]) -> Result<Vec<u8>, GitError> {
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd
        .arg("--literal-pathspecs")
        .args(args)
        .current_dir(cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| GitError::GitUnavailable(e.to_string()))?;

    if output.status.success() {
        return Ok(output.stdout);
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    if stderr.contains("not a git repository") || stderr.contains("Not a git repository") {
        return Err(GitError::NotARepo);
    }
    let msg = if stderr.is_empty() {
        format!(
            "git {} failed ({})",
            args.first().copied().unwrap_or(""),
            output.status
        )
    } else {
        stderr
    };
    Err(GitError::CommandFailed(msg))
}

fn run_git_owned(cwd: &Path, args: &[String]) -> Result<Vec<u8>, GitError> {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run_git(cwd, &refs)
}

fn run_git_with_stdin(cwd: &Path, args: &[&str], stdin_bytes: &[u8]) -> Result<Vec<u8>, GitError> {
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd
        .arg("--literal-pathspecs")
        .args(args)
        .current_dir(cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| GitError::GitUnavailable(e.to_string()))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(stdin_bytes)
            .map_err(|e| GitError::CommandFailed(format!("git stdin write failed: {e}")))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|e| GitError::GitUnavailable(e.to_string()))?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let msg = if stderr.is_empty() {
        format!(
            "git {} failed ({})",
            args.first().copied().unwrap_or(""),
            output.status
        )
    } else {
        stderr
    };
    Err(GitError::CommandFailed(msg))
}

pub fn git_repo_root(dir: &Path) -> Result<PathBuf, GitError> {
    let out = run_git(dir, &["rev-parse", "--show-toplevel"])?;
    let trimmed = String::from_utf8_lossy(&out).trim().to_owned();
    if trimmed.is_empty() {
        return Err(GitError::NotARepo);
    }
    Ok(PathBuf::from(trimmed))
}

/// Inspect repository branch, ahead/behind counts, and NUL-delimited staged/unstaged/untracked changes.
pub fn git_status(dir: &Path) -> Result<GitStatus, GitError> {
    let repo_root = git_repo_root(dir)?;
    let raw = run_git(
        &repo_root,
        &["status", "--porcelain=v1", "-z", "-b", "-uall"],
    )?;

    let mut branch = "HEAD".to_owned();
    let mut upstream = None;
    let mut ahead = 0usize;
    let mut behind = 0usize;
    let mut staged = Vec::new();
    let mut unstaged = Vec::new();
    let mut untracked = Vec::new();

    let records: Vec<&[u8]> = raw.split(|&b| b == 0).collect();
    let mut i = 0usize;
    while i < records.len() {
        let rec = records[i];
        i += 1;
        if rec.is_empty() {
            continue;
        }
        if let Some(rest) = rec.strip_prefix(b"## ") {
            let hdr = String::from_utf8_lossy(rest);
            parse_branch_header(&hdr, &mut branch, &mut upstream, &mut ahead, &mut behind);
            continue;
        }
        if rec.len() < 4 || rec[2] != b' ' {
            continue;
        }
        let x = rec[0] as char;
        let y = rec[1] as char;
        let path = String::from_utf8_lossy(&rec[3..]).into_owned();

        // In porcelain v1 -z, R/C entries emit the original path as the next NUL-delimited record.
        let orig_path = if matches!(x, 'R' | 'C') || matches!(y, 'R' | 'C') {
            let orig = records
                .get(i)
                .map(|b| String::from_utf8_lossy(b).into_owned());
            i += 1;
            orig
        } else {
            None
        };

        if x == '?' && y == '?' {
            untracked.push(GitFileChange {
                path,
                orig_path: None,
                kind: ChangeKind::Untracked,
            });
            continue;
        }

        if let Some(kind) = ChangeKind::from_code(x) {
            staged.push(GitFileChange {
                path: path.clone(),
                orig_path: orig_path.clone(),
                kind,
            });
        }
        if let Some(kind) = ChangeKind::from_code(y) {
            unstaged.push(GitFileChange {
                path,
                orig_path,
                kind,
            });
        }
    }

    Ok(GitStatus {
        repo_root,
        branch,
        upstream,
        ahead,
        behind,
        staged,
        unstaged,
        untracked,
    })
}

fn parse_branch_header(
    hdr: &str,
    branch: &mut String,
    upstream: &mut Option<String>,
    ahead: &mut usize,
    behind: &mut usize,
) {
    if let Some(rest) = hdr.strip_prefix("No commits yet on ") {
        *branch = rest.trim().to_owned();
        return;
    }
    if let Some(rest) = hdr.strip_prefix("Initial commit on ") {
        *branch = rest.trim().to_owned();
        return;
    }
    let (main_part, track_part) = match hdr.find(" [") {
        Some(idx) => (&hdr[..idx], Some(&hdr[idx + 2..])),
        None => (hdr, None),
    };
    if let Some((local, remote)) = main_part.split_once("...") {
        *branch = local.trim().to_owned();
        *upstream = Some(remote.trim().to_owned());
    } else {
        *branch = main_part.trim().to_owned();
    }
    if let Some(track) = track_part {
        let clean = track.trim_end_matches(']');
        for part in clean.split(',') {
            let p = part.trim();
            if let Some(n) = p.strip_prefix("ahead ") {
                *ahead = n.trim().parse().unwrap_or(0);
            } else if let Some(n) = p.strip_prefix("behind ") {
                *behind = n.trim().parse().unwrap_or(0);
            }
        }
    }
}

/// Stage specific files using literal pathspecs so bracketed/glob names never touch unrelated files.
pub fn git_stage(repo_root: &Path, paths: &[String]) -> Result<(), GitError> {
    if paths.is_empty() {
        return Ok(());
    }
    let mut args = vec!["add".to_owned(), "--".to_owned()];
    args.extend(paths.iter().cloned());
    run_git_owned(repo_root, &args)?;
    Ok(())
}

pub fn git_stage_all(repo_root: &Path) -> Result<(), GitError> {
    run_git(repo_root, &["add", "-A"])?;
    Ok(())
}

/// Unstage specific files without altering working-tree contents, supporting unborn HEAD repos.
pub fn git_unstage(repo_root: &Path, paths: &[String]) -> Result<(), GitError> {
    if paths.is_empty() {
        return Ok(());
    }
    let has_head = run_git(repo_root, &["rev-parse", "--verify", "HEAD"]).is_ok();
    let mut args = if has_head {
        vec![
            "reset".to_owned(),
            "-q".to_owned(),
            "HEAD".to_owned(),
            "--".to_owned(),
        ]
    } else {
        vec![
            "rm".to_owned(),
            "--cached".to_owned(),
            "-q".to_owned(),
            "--".to_owned(),
        ]
    };
    args.extend(paths.iter().cloned());
    run_git_owned(repo_root, &args)?;
    Ok(())
}

pub fn git_unstage_all(repo_root: &Path) -> Result<(), GitError> {
    let has_head = run_git(repo_root, &["rev-parse", "--verify", "HEAD"]).is_ok();
    if has_head {
        run_git(repo_root, &["reset", "-q", "HEAD"])?;
    } else {
        run_git(repo_root, &["rm", "--cached", "-r", "-q", "."])?;
    }
    Ok(())
}

/// Discard working-tree edits for one tracked file using literal pathspecs.
pub fn git_discard_tracked(repo_root: &Path, path: &str) -> Result<(), GitError> {
    run_git(repo_root, &["checkout", "--", path])?;
    Ok(())
}

pub fn git_commit(repo_root: &Path, message: &str) -> Result<String, GitError> {
    let msg = message.trim();
    if msg.is_empty() {
        return Err(GitError::CommandFailed(
            "Commit message cannot be empty".to_owned(),
        ));
    }
    let out = run_git(repo_root, &["commit", "-m", msg])?;
    let first = String::from_utf8_lossy(&out)
        .lines()
        .next()
        .unwrap_or("Committed")
        .trim()
        .to_owned();
    Ok(first)
}

pub fn git_branches(repo_root: &Path) -> Result<Vec<GitBranch>, GitError> {
    let out = run_git(
        repo_root,
        &[
            "for-each-ref",
            "--format=%(HEAD)%00%(refname:short)%00%(upstream:short)%00%(upstream:track)",
            "refs/heads",
        ],
    )?;
    let mut branches = Vec::new();
    for line in out.split(|&b| b == b'\n') {
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&[u8]> = line.split(|&b| b == 0).collect();
        if parts.len() < 4 {
            continue;
        }
        let current = parts[0] == b"*";
        let name = String::from_utf8_lossy(parts[1]).into_owned();
        let up = String::from_utf8_lossy(parts[2]).into_owned();
        let track = String::from_utf8_lossy(parts[3]).into_owned();
        branches.push(GitBranch {
            name,
            current,
            upstream: (!up.is_empty()).then_some(up),
            track,
        });
    }
    Ok(branches)
}

pub fn git_checkout(repo_root: &Path, branch: &str) -> Result<(), GitError> {
    let name = branch.trim();
    if name.is_empty() || name.starts_with('-') {
        return Err(GitError::CommandFailed("Invalid branch name".to_owned()));
    }
    run_git(repo_root, &["checkout", name])?;
    Ok(())
}

fn validate_branch_name(branch: &str) -> Result<&str, GitError> {
    let name = branch.trim();
    if name.is_empty()
        || name.starts_with('-')
        || name.contains("..")
        || name.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(GitError::CommandFailed("Invalid branch name".to_owned()));
    }
    Ok(name)
}

pub fn git_create_branch(repo_root: &Path, branch: &str, checkout: bool) -> Result<(), GitError> {
    let name = validate_branch_name(branch)?;
    if checkout {
        run_git(repo_root, &["checkout", "-b", name])?;
    } else {
        run_git(repo_root, &["branch", name])?;
    }
    Ok(())
}

pub fn git_delete_branch(repo_root: &Path, branch: &str, force: bool) -> Result<(), GitError> {
    let name = validate_branch_name(branch)?;
    let flag = if force { "-D" } else { "-d" };
    run_git(repo_root, &["branch", flag, name])?;
    Ok(())
}

pub fn git_stash_list(repo_root: &Path) -> Result<Vec<GitStash>, GitError> {
    let out = run_git(repo_root, &["stash", "list", "--format=%gd%x1f%gs%x00"])?;
    let mut stashes = Vec::new();
    for (idx, rec) in out.split(|&b| b == 0).enumerate() {
        let trimmed = rec.strip_prefix(b"\n").unwrap_or(rec);
        if trimmed.is_empty() {
            continue;
        }
        let parts: Vec<String> = trimmed
            .split(|&b| b == 0x1f)
            .map(|f| String::from_utf8_lossy(f).into_owned())
            .collect();
        if parts.len() < 2 {
            continue;
        }
        let reference = parts[0].trim().to_owned();
        let raw_msg = parts[1].trim();
        let (branch, message) = if let Some((prefix, rest)) = raw_msg.split_once(": ") {
            let b = prefix
                .strip_prefix("WIP on ")
                .or_else(|| prefix.strip_prefix("On "))
                .unwrap_or(prefix)
                .trim()
                .to_owned();
            (b, rest.trim().to_owned())
        } else {
            (String::new(), raw_msg.to_owned())
        };
        stashes.push(GitStash {
            index: idx,
            reference,
            branch,
            message,
        });
    }
    Ok(stashes)
}

pub fn git_stash_push(
    repo_root: &Path,
    message: Option<&str>,
    include_untracked: bool,
) -> Result<String, GitError> {
    let mut args = vec!["stash".to_owned(), "push".to_owned()];
    if include_untracked {
        args.push("--include-untracked".to_owned());
    }
    if let Some(msg) = message.map(str::trim).filter(|m| !m.is_empty()) {
        args.push("-m".to_owned());
        args.push(msg.to_owned());
    }
    let out = run_git_owned(repo_root, &args)?;
    let summary = String::from_utf8_lossy(&out)
        .lines()
        .next()
        .unwrap_or("Stashed changes")
        .trim()
        .to_owned();
    Ok(if summary.is_empty() {
        "Stashed changes".to_owned()
    } else {
        summary
    })
}

pub fn git_stash_pop(repo_root: &Path, index: usize) -> Result<String, GitError> {
    let stash_ref = format!("stash@{{{index}}}");
    let out = run_git(repo_root, &["stash", "pop", &stash_ref])?;
    let summary = String::from_utf8_lossy(&out)
        .lines()
        .next()
        .unwrap_or("Popped stash")
        .trim()
        .to_owned();
    Ok(if summary.is_empty() {
        format!("Popped {stash_ref}")
    } else {
        summary
    })
}

pub fn git_stash_apply(repo_root: &Path, index: usize) -> Result<String, GitError> {
    let stash_ref = format!("stash@{{{index}}}");
    let out = run_git(repo_root, &["stash", "apply", &stash_ref])?;
    let summary = String::from_utf8_lossy(&out)
        .lines()
        .next()
        .unwrap_or("Applied stash")
        .trim()
        .to_owned();
    Ok(if summary.is_empty() {
        format!("Applied {stash_ref}")
    } else {
        summary
    })
}

pub fn git_stash_drop(repo_root: &Path, index: usize) -> Result<String, GitError> {
    let stash_ref = format!("stash@{{{index}}}");
    let out = run_git(repo_root, &["stash", "drop", &stash_ref])?;
    let summary = String::from_utf8_lossy(&out)
        .lines()
        .next()
        .unwrap_or("Dropped stash")
        .trim()
        .to_owned();
    Ok(if summary.is_empty() {
        format!("Dropped {stash_ref}")
    } else {
        summary
    })
}

/// Stage a single unified diff hunk patch into the Git index.
pub fn git_stage_hunk(repo_root: &Path, patch: &str) -> Result<(), GitError> {
    run_git_with_stdin(
        repo_root,
        &["apply", "--cached", "--whitespace=nowarn", "-"],
        patch.as_bytes(),
    )?;
    Ok(())
}

/// Unstage a single unified diff hunk patch from the Git index.
pub fn git_unstage_hunk(repo_root: &Path, patch: &str) -> Result<(), GitError> {
    run_git_with_stdin(
        repo_root,
        &["apply", "--cached", "--reverse", "--whitespace=nowarn", "-"],
        patch.as_bytes(),
    )?;
    Ok(())
}

/// Discard a single unified diff hunk patch from the working tree.
pub fn git_discard_hunk(repo_root: &Path, patch: &str) -> Result<(), GitError> {
    run_git_with_stdin(
        repo_root,
        &["apply", "--reverse", "--whitespace=nowarn", "-"],
        patch.as_bytes(),
    )?;
    Ok(())
}

pub fn git_pull(repo_root: &Path) -> Result<String, GitError> {
    let out = run_git(repo_root, &["pull", "--ff-only"])?;
    let summary = String::from_utf8_lossy(&out)
        .lines()
        .next()
        .unwrap_or("Pulled")
        .trim()
        .to_owned();
    Ok(if summary.is_empty() {
        "Pulled".to_owned()
    } else {
        summary
    })
}

pub fn git_push(repo_root: &Path) -> Result<String, GitError> {
    let out = run_git(repo_root, &["push"])?;
    let summary = String::from_utf8_lossy(&out)
        .lines()
        .next()
        .unwrap_or("Pushed")
        .trim()
        .to_owned();
    Ok(if summary.is_empty() {
        "Pushed".to_owned()
    } else {
        summary
    })
}

pub fn git_log(repo_root: &Path, limit: usize) -> Result<Vec<GitCommit>, GitError> {
    let limit_str = limit.clamp(1, 200).to_string();
    let out = match run_git(
        repo_root,
        &[
            "log",
            "--format=%H%x1f%h%x1f%P%x1f%an%x1f%ar%x1f%D%x1f%s%x00",
            "-n",
            &limit_str,
        ],
    ) {
        Ok(b) => b,
        Err(GitError::CommandFailed(msg)) if msg.contains("does not have any commits yet") => {
            return Ok(Vec::new());
        }
        Err(e) => return Err(e),
    };
    let mut commits = Vec::new();
    for rec in out.split(|&b| b == 0) {
        let trimmed = rec.strip_prefix(b"\n").unwrap_or(rec);
        if trimmed.is_empty() {
            continue;
        }
        let fields: Vec<String> = trimmed
            .split(|&b| b == 0x1f)
            .map(|f| String::from_utf8_lossy(f).into_owned())
            .collect();
        if fields.len() < 7 {
            continue;
        }
        let parents = fields[2].split_whitespace().map(str::to_owned).collect();
        commits.push(GitCommit {
            hash: fields[0].clone(),
            short_hash: fields[1].clone(),
            parents,
            author: fields[3].clone(),
            relative_time: fields[4].clone(),
            refs: fields[5].clone(),
            subject: fields[6].clone(),
        });
    }
    Ok(commits)
}

/// Compute a structured diff for a staged, unstaged tracked, or untracked text file.
pub fn git_diff(
    repo_root: &Path,
    path: &str,
    staged: bool,
    untracked: bool,
) -> Result<GitDiff, GitError> {
    if untracked {
        return diff_untracked_file(repo_root, path);
    }
    let raw = if staged {
        run_git(repo_root, &["diff", "--cached", "--no-color", "--", path])?
    } else {
        run_git(repo_root, &["diff", "--no-color", "--", path])?
    };

    let truncated = raw.len() > MAX_DIFF_BYTES;
    let slice = if truncated {
        &raw[..MAX_DIFF_BYTES]
    } else {
        &raw[..]
    };
    let text = String::from_utf8_lossy(slice);
    let mut lines = Vec::new();
    let mut added = 0usize;
    let mut removed = 0usize;
    let mut is_binary = false;

    let mut file_headers: Vec<&str> = Vec::new();
    let mut hunks: Vec<DiffHunk> = Vec::new();
    let mut current_hunk: Option<(usize, String, usize, Vec<&str>)> = None;

    for raw_line in text.lines() {
        if raw_line.starts_with("Binary files ") || raw_line == "GIT binary patch" {
            is_binary = true;
        }
        let kind = if raw_line.starts_with("diff --git")
            || raw_line.starts_with("index ")
            || raw_line.starts_with("--- ")
            || raw_line.starts_with("+++ ")
            || raw_line.starts_with("new file ")
            || raw_line.starts_with("deleted file ")
            || raw_line.starts_with("rename ")
        {
            if current_hunk.is_none() {
                file_headers.push(raw_line);
            }
            DiffLineKind::Header
        } else if raw_line.starts_with("@@") {
            let line_idx = lines.len();
            if let Some((idx, header, start_line, body)) = current_hunk.take() {
                let mut patch = String::new();
                for h in &file_headers {
                    patch.push_str(h);
                    patch.push('\n');
                }
                for b in body {
                    patch.push_str(b);
                    patch.push('\n');
                }
                hunks.push(DiffHunk {
                    index: idx,
                    header,
                    start_line,
                    end_line: line_idx.saturating_sub(1),
                    patch,
                });
            }
            current_hunk = Some((hunks.len(), raw_line.to_owned(), line_idx, vec![raw_line]));
            DiffLineKind::Hunk
        } else if raw_line.starts_with('+') {
            added += 1;
            if let Some((_, _, _, body)) = &mut current_hunk {
                body.push(raw_line);
            }
            DiffLineKind::Added
        } else if raw_line.starts_with('-') {
            removed += 1;
            if let Some((_, _, _, body)) = &mut current_hunk {
                body.push(raw_line);
            }
            DiffLineKind::Removed
        } else {
            if let Some((_, _, _, body)) = &mut current_hunk {
                body.push(raw_line);
            }
            DiffLineKind::Context
        };
        lines.push(DiffLine {
            kind,
            text: raw_line.to_owned(),
        });
    }
    if let Some((idx, header, start_line, body)) = current_hunk.take() {
        let mut patch = String::new();
        for h in &file_headers {
            patch.push_str(h);
            patch.push('\n');
        }
        for b in body {
            patch.push_str(b);
            patch.push('\n');
        }
        hunks.push(DiffHunk {
            index: idx,
            header,
            start_line,
            end_line: lines.len().saturating_sub(1),
            patch,
        });
    }

    Ok(GitDiff {
        path: path.to_owned(),
        staged,
        untracked: false,
        lines,
        hunks: if is_binary || truncated {
            Vec::new()
        } else {
            hunks
        },
        added,
        removed,
        is_binary,
        truncated,
    })
}

fn diff_untracked_file(repo_root: &Path, rel_path: &str) -> Result<GitDiff, GitError> {
    let full = repo_root.join(rel_path);
    let canon_root = fs::canonicalize(repo_root)
        .map_err(|e| GitError::CommandFailed(format!("canonicalize repo: {e}")))?;
    let canon_file = fs::canonicalize(&full)
        .map_err(|e| GitError::CommandFailed(format!("open {rel_path}: {e}")))?;
    if !canon_file.starts_with(&canon_root) {
        return Err(GitError::CommandFailed(
            "untracked file escapes repository root".to_owned(),
        ));
    }
    let meta = fs::metadata(&canon_file)
        .map_err(|e| GitError::CommandFailed(format!("stat {rel_path}: {e}")))?;
    let total = meta.len() as usize;
    let mut file = fs::File::open(&canon_file)
        .map_err(|e| GitError::CommandFailed(format!("open {rel_path}: {e}")))?;
    let cap = total.min(MAX_DIFF_BYTES);
    let mut buf = vec![0u8; cap];
    let mut read_n = 0usize;
    while read_n < buf.len() {
        let n = file
            .read(&mut buf[read_n..])
            .map_err(|e| GitError::CommandFailed(e.to_string()))?;
        if n == 0 {
            break;
        }
        read_n += n;
    }
    buf.truncate(read_n);
    if buf.iter().take(4096).any(|&b| b == 0) {
        return Ok(GitDiff {
            path: rel_path.to_owned(),
            staged: false,
            untracked: true,
            lines: vec![DiffLine {
                kind: DiffLineKind::Header,
                text: format!("Binary untracked file ({total} bytes)"),
            }],
            hunks: Vec::new(),
            added: 0,
            removed: 0,
            is_binary: true,
            truncated: false,
        });
    }
    let content = String::from_utf8_lossy(&buf);
    let mut lines = vec![
        DiffLine {
            kind: DiffLineKind::Header,
            text: format!("+++ b/{rel_path} (untracked)"),
        },
        DiffLine {
            kind: DiffLineKind::Hunk,
            text: format!("@@ -0,0 +1,{} @@", content.lines().count()),
        },
    ];
    let mut added = 0usize;
    for l in content.lines() {
        added += 1;
        lines.push(DiffLine {
            kind: DiffLineKind::Added,
            text: format!("+{l}"),
        });
    }
    Ok(GitDiff {
        path: rel_path.to_owned(),
        staged: false,
        untracked: true,
        lines,
        hunks: Vec::new(),
        added,
        removed: 0,
        is_binary: false,
        truncated: read_n < total,
    })
}
