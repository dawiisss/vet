//! Read-only `~/.ssh/config` alias discovery and live terminal SSH target detection.
//!
//! This module never modifies `~/.ssh/config` or invokes a shell. Parsed aliases
//! preserve OpenSSH first-match-wins semantics, exclude wildcard/negated host
//! patterns, and guard against circular or runaway `Include` directives.

use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
};

const MAX_CONFIG_BYTES: u64 = 512 * 1024;
const MAX_INCLUDE_DEPTH: usize = 4;

/// A concrete SSH host alias discovered read-only from `~/.ssh/config`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshConfigAlias {
    pub alias: String,
    pub hostname: String,
    pub username: Option<String>,
    pub port: u16,
    pub identity_file: Option<String>,
    pub proxy_jump: Option<String>,
    pub source_file: PathBuf,
}

impl SshConfigAlias {
    /// Target host to connect to (resolved `HostName` or the alias itself).
    pub fn effective_host(&self) -> &str {
        if self.hostname.is_empty() {
            &self.alias
        } else {
            &self.hostname
        }
    }
}

/// An SSH target detected from an active terminal's running `ssh` child process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedSshTarget {
    pub pid: u32,
    pub target: String,
    pub username: Option<String>,
    pub host: String,
    pub port: u16,
    pub identity_file: Option<String>,
}

/// Discover SSH config aliases from the current user's `~/.ssh/config` (read-only).
/// Returns an empty list if `~/.ssh/config` does not exist.
pub fn discover_ssh_config_aliases() -> Vec<SshConfigAlias> {
    let Some(home) = env::home_dir() else {
        return Vec::new();
    };
    discover_ssh_config_aliases_from(&home.join(".ssh/config"), &home)
}

/// Discover SSH config aliases starting from an explicit config file path (read-only).
pub fn discover_ssh_config_aliases_from(config_path: &Path, home: &Path) -> Vec<SshConfigAlias> {
    let mut visited = HashSet::new();
    let mut seen_aliases = HashSet::new();
    let mut out = Vec::new();
    parse_config_file(
        config_path,
        home,
        0,
        &mut visited,
        &mut seen_aliases,
        &mut out,
    );
    out
}

/// Parse an in-memory OpenSSH config snippet without touching disk.
pub fn parse_ssh_config_text(text: &str, source_file: &Path, home: &Path) -> Vec<SshConfigAlias> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    parse_lines(
        text,
        source_file,
        home,
        0,
        &mut HashSet::new(),
        &mut seen,
        &mut out,
        false,
    );
    out
}

fn parse_config_file(
    path: &Path,
    home: &Path,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
    seen_aliases: &mut HashSet<String>,
    out: &mut Vec<SshConfigAlias>,
) {
    if depth > MAX_INCLUDE_DEPTH {
        return;
    }
    let Ok(canonical) = fs::canonicalize(path) else {
        return;
    };
    if !visited.insert(canonical.clone()) {
        return;
    }
    let Ok(meta) = fs::metadata(&canonical) else {
        return;
    };
    if !meta.is_file() || meta.len() > MAX_CONFIG_BYTES {
        return;
    }
    let Ok(text) = fs::read_to_string(&canonical) else {
        return;
    };
    parse_lines(
        &text,
        &canonical,
        home,
        depth,
        visited,
        seen_aliases,
        out,
        true,
    );
}

#[allow(clippy::too_many_arguments)]
fn parse_lines(
    text: &str,
    source_file: &Path,
    home: &Path,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
    seen_aliases: &mut HashSet<String>,
    out: &mut Vec<SshConfigAlias>,
    follow_includes: bool,
) {
    // Track indices in `out` that belong to the currently active `Host` stanza.
    let mut active_indices: Vec<usize> = Vec::new();
    let mut in_match_block = false;

    for raw_line in text.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        let Some((keyword_raw, rest_raw)) = split_directive(line) else {
            continue;
        };
        let keyword = keyword_raw.to_ascii_lowercase();
        let rest = rest_raw.trim();
        if rest.is_empty() {
            continue;
        }

        match keyword.as_str() {
            "host" => {
                in_match_block = false;
                active_indices.clear();
                for token in split_tokens(rest) {
                    if !is_concrete_alias(&token) {
                        continue;
                    }
                    if let Some(existing_idx) = out.iter().position(|entry| entry.alias == token) {
                        // OpenSSH first-match-wins: a later Host block for the same alias can
                        // still fill in fields not already set earlier.
                        active_indices.push(existing_idx);
                    } else if seen_aliases.insert(token.clone()) {
                        let idx = out.len();
                        out.push(SshConfigAlias {
                            alias: token,
                            hostname: String::new(),
                            username: None,
                            port: 22,
                            identity_file: None,
                            proxy_jump: None,
                            source_file: source_file.to_path_buf(),
                        });
                        active_indices.push(idx);
                    }
                }
            }
            "match" => {
                // `Match` blocks are conditional; stop applying subsequent options to static Host entries.
                in_match_block = true;
                active_indices.clear();
            }
            "include" if follow_includes && !in_match_block => {
                for pat in split_tokens(rest) {
                    for inc_path in resolve_include_pattern(&pat, home) {
                        parse_config_file(&inc_path, home, depth + 1, visited, seen_aliases, out);
                    }
                }
            }
            "hostname" if !in_match_block => {
                let val = unquote_token(rest);
                if !val.is_empty() && !val.starts_with('-') && !val.chars().any(char::is_control) {
                    for &idx in &active_indices {
                        if out[idx].hostname.is_empty() {
                            out[idx].hostname = val.clone();
                        }
                    }
                }
            }
            "user" if !in_match_block => {
                let val = unquote_token(rest);
                if !val.is_empty() && !val.starts_with('-') && !val.chars().any(char::is_control) {
                    for &idx in &active_indices {
                        if out[idx].username.is_none() {
                            out[idx].username = Some(val.clone());
                        }
                    }
                }
            }
            "port" if !in_match_block => {
                if let Ok(port) = unquote_token(rest).parse::<u16>()
                    && port > 0
                {
                    for &idx in &active_indices {
                        if out[idx].port == 22 {
                            out[idx].port = port;
                        }
                    }
                }
            }
            "identityfile" if !in_match_block => {
                let val = expand_tilde(&unquote_token(rest), home);
                if !val.is_empty() && !val.chars().any(char::is_control) {
                    for &idx in &active_indices {
                        if out[idx].identity_file.is_none() {
                            out[idx].identity_file = Some(val.clone());
                        }
                    }
                }
            }
            "proxyjump" if !in_match_block => {
                let val = unquote_token(rest);
                if !val.is_empty() && !val.chars().any(char::is_control) {
                    for &idx in &active_indices {
                        if out[idx].proxy_jump.is_none() {
                            out[idx].proxy_jump = Some(val.clone());
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn split_directive(line: &str) -> Option<(&str, &str)> {
    let mut idx = None;
    for (i, ch) in line.char_indices() {
        if ch.is_whitespace() || ch == '=' {
            idx = Some(i);
            break;
        }
    }
    let i = idx?;
    let key = &line[..i];
    let rest = line[i..].trim_start_matches(|c: char| c.is_whitespace() || c == '=');
    if key.is_empty() || rest.is_empty() {
        return None;
    }
    Some((key, rest))
}

fn split_tokens(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in input.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn unquote_token(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        trimmed[1..trimmed.len() - 1].to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn is_concrete_alias(token: &str) -> bool {
    !token.is_empty()
        && !token.starts_with('-')
        && !token.starts_with('!')
        && !token.contains('*')
        && !token.contains('?')
        && !token.chars().any(char::is_control)
}

pub fn expand_tilde(path: &str, home: &Path) -> String {
    if path == "~" {
        return home.display().to_string();
    }
    if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        let mut out = home.to_path_buf();
        for seg in rest.split(['/', '\\']).filter(|s| !s.is_empty()) {
            out.push(seg);
        }
        return out.display().to_string();
    }
    path.to_owned()
}

fn resolve_include_pattern(pattern: &str, home: &Path) -> Vec<PathBuf> {
    let expanded = if pattern == "~" || pattern.starts_with("~/") {
        PathBuf::from(expand_tilde(pattern, home))
    } else {
        let p = PathBuf::from(pattern);
        if p.is_absolute() {
            p
        } else {
            home.join(".ssh").join(p)
        }
    };
    let s = expanded.to_string_lossy();
    if !s.contains('*') && !s.contains('?') {
        return vec![expanded];
    }
    // Simple single-level wildcard matching in the parent directory (e.g. `config.d/*`).
    let Some(parent) = expanded.parent() else {
        return Vec::new();
    };
    let Some(file_pat) = expanded.file_name().and_then(|n| n.to_str()) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut matches: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| simple_glob_match(file_pat, name))
        })
        .collect();
    matches.sort();
    matches
}

fn simple_glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, ti));
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Parse an `ssh` argv slice into a [`DetectedSshTarget`], skipping flags and
/// options with arguments cleanly.
pub fn parse_ssh_argv(pid: u32, argv: &[String]) -> Option<DetectedSshTarget> {
    let bin = argv.first()?;
    // Handle both POSIX `/` and Windows `\` separators regardless of host OS.
    let bin_name = bin.rsplit(['/', '\\']).next()?;
    if !bin_name.eq_ignore_ascii_case("ssh") && !bin_name.eq_ignore_ascii_case("ssh.exe") {
        return None;
    }
    // Single-letter OpenSSH flags that consume the next argument.
    const TAKES_ARG: &[char] = &[
        'B', 'b', 'c', 'D', 'E', 'e', 'F', 'I', 'i', 'J', 'L', 'l', 'm', 'O', 'o', 'P', 'p', 'Q',
        'R', 'S', 'W', 'w',
    ];
    let mut port: u16 = 22;
    let mut user_flag: Option<String> = None;
    let mut identity_file: Option<String> = None;
    let mut target: Option<String> = None;
    let mut i = 1;
    let mut after_double_dash = false;
    while i < argv.len() {
        let arg = &argv[i];
        if !after_double_dash && arg == "--" {
            after_double_dash = true;
            i += 1;
            continue;
        }
        if !after_double_dash && arg.starts_with('-') && arg.len() >= 2 {
            let mut chars = arg[1..].chars();
            let first = chars.next()?;
            let rest: String = chars.collect();
            if TAKES_ARG.contains(&first) {
                let val = if !rest.is_empty() {
                    rest
                } else {
                    i += 1;
                    argv.get(i)?.clone()
                };
                match first {
                    'p' => {
                        if let Ok(p) = val.parse::<u16>()
                            && p > 0
                        {
                            port = p;
                        }
                    }
                    'l' => user_flag = Some(val),
                    'i' => identity_file = Some(val),
                    _ => {}
                }
            } else if first == 's' {
                // Skip internal SFTP subsystem transport processes spawned by Vet itself.
                return None;
            }
            i += 1;
            continue;
        }
        // First positional argument is the SSH destination ([user@]host).
        target = Some(arg.clone());
        break;
    }

    let raw_target = target?;
    if raw_target.is_empty()
        || raw_target.starts_with('-')
        || raw_target.chars().any(char::is_control)
    {
        return None;
    }
    let (username, host) = if let Some(at) = raw_target.rfind('@') {
        let u = &raw_target[..at];
        let h = &raw_target[at + 1..];
        if h.is_empty() {
            return None;
        }
        (
            if u.is_empty() {
                user_flag
            } else {
                Some(u.to_owned())
            },
            h.to_owned(),
        )
    } else {
        (user_flag, raw_target.clone())
    };

    Some(DetectedSshTarget {
        pid,
        target: raw_target,
        username,
        host,
        port,
        identity_file,
    })
}

/// Detect active interactive `ssh` processes among the given root terminal PIDs
/// (direct PID or descendant processes via `/proc` on Linux or CIM on Windows).
#[cfg(target_os = "linux")]
pub fn detect_ssh_targets_for_pids(root_pids: &[u32]) -> Vec<DetectedSshTarget> {
    if root_pids.is_empty() {
        return Vec::new();
    }
    let mut parent_map: Vec<(u32, u32)> = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        if let Some(ppid) = read_proc_ppid(pid) {
            parent_map.push((pid, ppid));
        }
    }
    collect_ssh_targets(root_pids, &parent_map, read_proc_cmdline)
}

#[cfg(windows)]
pub fn detect_ssh_targets_for_pids(root_pids: &[u32]) -> Vec<DetectedSshTarget> {
    use std::collections::HashMap;
    use std::process::{Command, Stdio};

    if root_pids.is_empty() {
        return Vec::new();
    }
    let script = concat!(
        "Get-CimInstance Win32_Process | ForEach-Object { ",
        "$c = if ($_.CommandLine) { $_.CommandLine -replace '[\\r\\n\\t]+',' ' } else { '' }; ",
        "\"{0}`t{1}`t{2}\" -f $_.ProcessId,$_.ParentProcessId,$c }"
    );
    let mut cmd = Command::new("powershell");
    crate::no_window(&mut cmd);
    let Ok(out) = cmd
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }

    let mut parent_map: Vec<(u32, u32)> = Vec::new();
    let mut cmdlines: HashMap<u32, String> = HashMap::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let mut parts = line.splitn(3, '\t');
        let Some(pid) = parts.next().and_then(|s| s.trim().parse::<u32>().ok()) else {
            continue;
        };
        let Some(ppid) = parts.next().and_then(|s| s.trim().parse::<u32>().ok()) else {
            continue;
        };
        let cmdline = parts.next().unwrap_or("").trim();
        parent_map.push((pid, ppid));
        if !cmdline.is_empty() {
            cmdlines.insert(pid, cmdline.to_owned());
        }
    }

    collect_ssh_targets(root_pids, &parent_map, |pid| {
        cmdlines.get(&pid).map(|raw| split_windows_cmdline(raw))
    })
}

#[cfg(any(target_os = "linux", windows, test))]
fn collect_ssh_targets(
    root_pids: &[u32],
    parent_map: &[(u32, u32)],
    read_argv: impl Fn(u32) -> Option<Vec<String>>,
) -> Vec<DetectedSshTarget> {
    let mut allowed: HashSet<u32> = root_pids.iter().copied().collect();
    // Expand transitive descendants of active terminal shells.
    loop {
        let mut added = false;
        for &(pid, ppid) in parent_map {
            if allowed.contains(&ppid) && allowed.insert(pid) {
                added = true;
            }
        }
        if !added {
            break;
        }
    }

    let mut targets = Vec::new();
    let mut seen = HashSet::new();
    let mut sorted_pids: Vec<u32> = allowed.into_iter().collect();
    sorted_pids.sort_unstable();
    for pid in sorted_pids {
        let Some(argv) = read_argv(pid) else {
            continue;
        };
        if let Some(det) = parse_ssh_argv(pid, &argv)
            && seen.insert((det.username.clone(), det.host.clone(), det.port))
        {
            targets.push(det);
        }
    }
    targets
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn detect_ssh_targets_for_pids(_root_pids: &[u32]) -> Vec<DetectedSshTarget> {
    Vec::new()
}

/// Split a Windows command-line string into argv tokens respecting double quotes.
pub fn split_windows_cmdline(cmdline: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = cmdline.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = !in_quotes;
                }
            }
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    args.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        args.push(cur);
    }
    args
}

#[cfg(target_os = "linux")]
fn read_proc_ppid(pid: u32) -> Option<u32> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rparen = stat.rfind(')')?;
    let fields: Vec<&str> = stat[rparen + 1..].split_whitespace().collect();
    // fields[0] is state, fields[1] is ppid.
    fields.get(1)?.parse::<u32>().ok()
}

#[cfg(target_os = "linux")]
fn read_proc_cmdline(pid: u32) -> Option<Vec<String>> {
    let bytes = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let parts: Vec<String> = bytes
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    if parts.is_empty() { None } else { Some(parts) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_targets_include_descendants_and_keep_first_pid_per_user_host_and_port() {
        let parents = [(30, 20), (20, 10), (40, 10), (50, 1)];
        let targets = collect_ssh_targets(&[10], &parents, |pid| {
            let command = match pid {
                10 => "ssh dev@one",
                20 => return None,
                30 => "ssh -p 2222 dev@one",
                40 => "ssh dev@one",
                _ => panic!("unrelated PID {pid}"),
            };
            Some(command.split_whitespace().map(str::to_owned).collect())
        });
        assert_eq!(targets.iter().map(|t| t.pid).collect::<Vec<_>>(), [10, 30]);
    }

    #[test]
    fn parses_windows_ssh_exe_cmdline() {
        let argv = split_windows_cmdline(
            r#""C:\Windows\System32\OpenSSH\ssh.exe" -p 2222 -i "C:\Users\dev\.ssh\id_ed25519" deploy@prod.example.com"#,
        );
        let det = parse_ssh_argv(4242, &argv).expect("parsed ssh.exe target");
        assert_eq!(det.pid, 4242);
        assert_eq!(det.username.as_deref(), Some("deploy"));
        assert_eq!(det.host, "prod.example.com");
        assert_eq!(det.port, 2222);
        assert_eq!(
            det.identity_file.as_deref(),
            Some(r"C:\Users\dev\.ssh\id_ed25519")
        );
    }
}
