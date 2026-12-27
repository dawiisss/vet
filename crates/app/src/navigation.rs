//! Context captured when a palette opens. Filtering and drawing never query processes.
#[cfg(target_os = "linux")]
use std::fs;
use std::path::{Path, PathBuf};
use vet_core::{PaneId, fuzzy_score};

#[derive(Clone, Debug)]
pub enum PaneStatus {
    Editor { dirty: bool },
    Terminal { running: bool, job: Option<String> },
}

#[derive(Clone, Debug)]
pub struct PaneEntry {
    pub id: PaneId,
    pub tab: usize,
    pub split: Option<usize>,
    pub title: String,
    pub path: String,
    pub status: PaneStatus,
    pub current: bool,
}

impl PaneEntry {
    pub fn score(&self, query: &str) -> Option<i32> {
        let q = query.trim();
        if q.is_empty() {
            return Some(0);
        }
        // Exact tab numbers take priority over incidental digits in paths.
        if self
            .split
            .is_some_and(|split| q == format!("{}.{split}", self.tab))
        {
            return Some(i32::MAX);
        }
        if q.parse::<usize>().ok() == Some(self.tab) {
            return Some(i32::MAX);
        }
        let mut score = fuzzy_score(q, &self.title).max(fuzzy_score(q, &self.path));
        if let PaneStatus::Terminal { job: Some(job), .. } = &self.status {
            score = score.max(fuzzy_score(q, job));
        }
        score
    }
}

/// Linux exposes the foreground job's process group on the controlling terminal.
/// Only show the executable name, never arguments or shell input.
#[cfg(target_os = "linux")]
pub fn foreground_job(pid: u32) -> Option<String> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // A process name in parentheses can itself contain spaces and parentheses.
    let mut fields = stat.rsplit_once(") ")?.1.split_whitespace();
    let group = fields.nth(2)?.parse::<u32>().ok()?;
    let foreground = fields.nth(2)?.parse::<u32>().ok()?;
    if foreground == 0 || foreground == group {
        return None;
    }
    let name = fs::read_to_string(format!("/proc/{foreground}/comm")).ok()?;
    let name = name.trim();
    (!name.is_empty() && !name.chars().any(char::is_control)).then(|| name.to_owned())
}

#[cfg(not(target_os = "linux"))]
pub fn foreground_job(_pid: u32) -> Option<String> {
    None
}

/// Prefer the enclosing repository (including worktrees) over a nested package.
/// Without one, use the nearest project marker or the starting folder itself.
pub fn project_root(start: &Path) -> PathBuf {
    const MARKERS: &[&str] = &[
        "Cargo.toml",
        "package.json",
        "pyproject.toml",
        "go.mod",
        "go.work",
        "CMakeLists.txt",
        "pom.xml",
        "build.gradle",
        "project.godot",
        "composer.json",
    ];
    let start = std::path::absolute(start).unwrap_or_else(|_| start.to_owned());
    let home = std::env::home_dir();
    let temp = std::env::temp_dir();
    let mut package = None;
    for dir in start.ancestors() {
        // Don't widen a search to a home, temporary or root directory just because it
        // contains a manifest or a dotfiles repository.
        if dir.parent().is_none() || dir == temp || home.as_deref() == Some(dir) {
            break;
        }
        if dir.join(".git").exists() {
            return dir.to_owned();
        }
        if package.is_none() && MARKERS.iter().any(|marker| dir.join(marker).is_file()) {
            package = Some(dir.to_owned());
        }
    }
    package.unwrap_or(start)
}
