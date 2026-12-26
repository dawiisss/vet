//! Listening TCP port discovery and identity-verified process termination.
//!
//! - On Linux: reads `/proc/net/tcp` and `/proc/net/tcp6` alongside `/proc/<pid>/fd`
//!   socket inodes (with process boot-relative `start_time_ticks` identity from
//!   `/proc/<pid>/stat`) and terminates via `rustix` `SIGTERM`/`SIGKILL`.
//! - On Windows: inspects listening TCP sockets via `netstat -ano`, resolves process
//!   metadata via CIM/`tasklist`, and terminates via `taskkill /PID <pid> /F`.
//!
//! Immediately before terminating a process, both backends recheck process identity
//! AND live listening state so stale/reused PIDs, non-listening PIDs, denied PIDs,
//! and already-exited processes are handled safely.

#[cfg(unix)]
use rustix::process::{Pid, Signal, kill_process};
#[cfg(any(target_os = "linux", windows))]
use std::collections::BTreeMap;
#[cfg(target_os = "linux")]
use std::collections::{HashMap, HashSet};
use std::fmt;
#[cfg(target_os = "linux")]
use std::{
    fs,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListeningPort {
    pub port: u16,
    pub local_addr: String,
    pub protocol: &'static str,
    pub pid: Option<u32>,
    pub process: String,
    pub cmdline: String,
    /// Boot-relative kernel process start time (field 22 of `/proc/<pid>/stat`),
    /// uniquely identifying the process incarnation against PID reuse.
    pub start_time_ticks: Option<u64>,
    pub localhost_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortStopError {
    InvalidPid(String),
    AlreadyExited(u32),
    StalePid {
        pid: u32,
        expected_process: String,
        actual_process: String,
    },
    NotListening {
        pid: u32,
        port: u16,
    },
    PermissionDenied(u32),
    Failed(String),
}

impl fmt::Display for PortStopError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPid(msg) => write!(f, "Refused to stop PID: {msg}"),
            Self::AlreadyExited(pid) => write!(f, "Process {pid} has already exited"),
            Self::StalePid {
                pid,
                expected_process,
                actual_process,
            } => write!(
                f,
                "Refused stale PID {pid}: expected '{expected_process}', now '{actual_process}'"
            ),
            Self::NotListening { pid, port } => {
                write!(
                    f,
                    "Refused: PID {pid} is no longer listening on port {port}"
                )
            }
            Self::PermissionDenied(pid) => {
                write!(f, "Permission denied stopping PID {pid}")
            }
            Self::Failed(msg) => write!(f, "Failed to stop process: {msg}"),
        }
    }
}

impl std::error::Error for PortStopError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SocketEntry {
    pub port: u16,
    pub local_addr: String,
    pub protocol: &'static str,
    pub inode: u64,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Debug)]
struct ProcOwner {
    pid: u32,
    comm: String,
    cmdline: String,
    start_time_ticks: u64,
}

/// List all TCP IPv4/IPv6 sockets currently in `LISTEN` state, resolved
/// to their owning process PID, command name, and process start-time identity.
#[cfg(target_os = "linux")]
pub fn list_listening_ports() -> Vec<ListeningPort> {
    let mut sockets = Vec::new();
    if let Ok(v4) = fs::read_to_string("/proc/net/tcp") {
        sockets.extend(parse_proc_net_tcp(&v4, false));
    }
    if let Ok(v6) = fs::read_to_string("/proc/net/tcp6") {
        sockets.extend(parse_proc_net_tcp(&v6, true));
    }
    if sockets.is_empty() {
        return Vec::new();
    }

    let wanted_inodes: HashSet<u64> = sockets.iter().map(|s| s.inode).filter(|&i| i > 0).collect();
    let inode_owners = map_socket_inodes_to_procs(&wanted_inodes);

    // Deduplicate by (port, pid) preferring IPv4 or first entry, sorted by port asc then pid.
    let mut dedup: BTreeMap<(u16, Option<u32>), ListeningPort> = BTreeMap::new();
    for sock in sockets {
        let owner = inode_owners.get(&sock.inode);
        let key = (sock.port, owner.map(|o| o.pid));
        dedup.entry(key).or_insert_with(|| ListeningPort {
            port: sock.port,
            local_addr: sock.local_addr,
            protocol: sock.protocol,
            pid: owner.map(|o| o.pid),
            process: owner
                .map(|o| o.comm.clone())
                .unwrap_or_else(|| "restricted / other user".to_owned()),
            cmdline: owner.map(|o| o.cmdline.clone()).unwrap_or_default(),
            start_time_ticks: owner.map(|o| o.start_time_ticks),
            localhost_url: format!("http://127.0.0.1:{}", sock.port),
        });
    }
    dedup.into_values().collect()
}

/// List all TCP IPv4/IPv6 sockets currently in `LISTENING` state on Windows.
#[cfg(windows)]
pub fn list_listening_ports() -> Vec<ListeningPort> {
    use std::process::{Command, Stdio};

    let mut entries = Vec::new();
    for proto in ["TCP", "TCPv6"] {
        let mut cmd = Command::new("netstat");
        crate::no_window(&mut cmd);
        if let Ok(out) = cmd
            .args(["-ano", "-p", proto])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            && out.status.success()
        {
            entries.extend(parse_windows_netstat_listening(&String::from_utf8_lossy(
                &out.stdout,
            )));
        }
    }
    if entries.is_empty() {
        return Vec::new();
    }

    let procs = query_windows_processes();
    let mut dedup: BTreeMap<(u16, Option<u32>), ListeningPort> = BTreeMap::new();
    for (port, local_addr, protocol, pid) in entries {
        let pid_opt = if pid > 0 { Some(pid) } else { None };
        let key = (port, pid_opt);
        dedup.entry(key).or_insert_with(|| {
            let meta = pid_opt.and_then(|p| procs.get(&p));
            ListeningPort {
                port,
                local_addr,
                protocol,
                pid: pid_opt,
                process: meta
                    .map(|m| m.0.clone())
                    .unwrap_or_else(|| "restricted / other user".to_owned()),
                cmdline: meta.map(|m| m.1.clone()).unwrap_or_default(),
                start_time_ticks: meta.and_then(|m| m.2),
                localhost_url: format!("http://127.0.0.1:{port}"),
            }
        });
    }
    dedup.into_values().collect()
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn list_listening_ports() -> Vec<ListeningPort> {
    Vec::new()
}

/// Recheck process identity (`comm` + `start_time_ticks`) and active listening
/// state on `target.port` immediately before sending `SIGTERM` (escalating to
/// `SIGKILL` only if still alive with the same identity after 350 ms).
#[cfg(target_os = "linux")]
pub fn stop_listening_port(target: &ListeningPort) -> Result<(), PortStopError> {
    let Some(pid_raw) = target.pid else {
        return Err(PortStopError::PermissionDenied(0));
    };
    if pid_raw <= 1 || pid_raw == std::process::id() {
        return Err(PortStopError::InvalidPid(format!(
            "PID {pid_raw} cannot be terminated"
        )));
    }
    let Some(pid) = Pid::from_raw(pid_raw as i32) else {
        return Err(PortStopError::InvalidPid(format!("invalid PID {pid_raw}")));
    };

    // 1. Immediately verify the process still exists and matches expected identity.
    let (live_comm, live_start) =
        read_proc_identity(pid_raw).ok_or(PortStopError::AlreadyExited(pid_raw))?;
    if let Some(expected_start) = target.start_time_ticks
        && live_start != expected_start
    {
        return Err(PortStopError::StalePid {
            pid: pid_raw,
            expected_process: target.process.clone(),
            actual_process: live_comm,
        });
    }
    if !target.process.is_empty() && live_comm != target.process {
        return Err(PortStopError::StalePid {
            pid: pid_raw,
            expected_process: target.process.clone(),
            actual_process: live_comm,
        });
    }

    // 2. Immediately verify the process is STILL listening on `target.port`.
    let live_listeners = list_listening_ports();
    let still_listening = live_listeners
        .iter()
        .any(|p| p.pid == Some(pid_raw) && p.port == target.port);
    if !still_listening {
        return Err(PortStopError::NotListening {
            pid: pid_raw,
            port: target.port,
        });
    }

    // 3. Send SIGTERM cleanly via rustix (no shell, no unsafe).
    if let Err(err) = kill_process(pid, Signal::TERM) {
        return Err(map_kill_errno(pid_raw, err));
    }

    // Wait up to 350 ms for graceful exit; escalate to SIGKILL only if same incarnation survives.
    let deadline = Instant::now() + Duration::from_millis(350);
    while Instant::now() < deadline {
        match read_proc_identity(pid_raw) {
            None => return Ok(()),
            Some((_, ticks)) if ticks != live_start => return Ok(()),
            Some(_) => std::thread::sleep(Duration::from_millis(25)),
        }
    }

    if let Some((_, ticks)) = read_proc_identity(pid_raw)
        && ticks == live_start
        && let Err(err) = kill_process(pid, Signal::KILL)
    {
        let mapped = map_kill_errno(pid_raw, err);
        if !matches!(mapped, PortStopError::AlreadyExited(_)) {
            return Err(mapped);
        }
    }
    Ok(())
}

/// Recheck process identity and active listening state on Windows before calling `taskkill`.
#[cfg(windows)]
pub fn stop_listening_port(target: &ListeningPort) -> Result<(), PortStopError> {
    use std::process::{Command, Stdio};

    let Some(pid_raw) = target.pid else {
        return Err(PortStopError::PermissionDenied(0));
    };
    // PID 0 (System Idle) and PID 4 (System) must never be terminated.
    if pid_raw <= 4 || pid_raw == std::process::id() {
        return Err(PortStopError::InvalidPid(format!(
            "PID {pid_raw} cannot be terminated"
        )));
    }

    let procs = query_windows_processes();
    let (live_name, _, live_start) = procs
        .get(&pid_raw)
        .cloned()
        .ok_or(PortStopError::AlreadyExited(pid_raw))?;
    if let (Some(expected_start), Some(actual_start)) = (target.start_time_ticks, live_start)
        && actual_start != expected_start
    {
        return Err(PortStopError::StalePid {
            pid: pid_raw,
            expected_process: target.process.clone(),
            actual_process: live_name,
        });
    }
    if !target.process.is_empty()
        && target.process != "restricted / other user"
        && !live_name.eq_ignore_ascii_case(&target.process)
    {
        return Err(PortStopError::StalePid {
            pid: pid_raw,
            expected_process: target.process.clone(),
            actual_process: live_name,
        });
    }

    let live_listeners = list_listening_ports();
    let still_listening = live_listeners
        .iter()
        .any(|p| p.pid == Some(pid_raw) && p.port == target.port);
    if !still_listening {
        return Err(PortStopError::NotListening {
            pid: pid_raw,
            port: target.port,
        });
    }

    let mut cmd = Command::new("taskkill");
    crate::no_window(&mut cmd);
    let output = cmd
        .args(["/PID", &pid_raw.to_string(), "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| PortStopError::Failed(e.to_string()))?;

    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("not found") || lower.contains("no running instance") {
        Err(PortStopError::AlreadyExited(pid_raw))
    } else if lower.contains("access is denied") {
        Err(PortStopError::PermissionDenied(pid_raw))
    } else {
        Err(PortStopError::Failed(stderr.trim().to_owned()))
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn stop_listening_port(target: &ListeningPort) -> Result<(), PortStopError> {
    let pid = target.pid.unwrap_or(0);
    Err(PortStopError::Failed(format!(
        "Stopping listening PID {pid} is not supported on this platform"
    )))
}

#[cfg(unix)]
fn map_kill_errno(pid: u32, err: rustix::io::Errno) -> PortStopError {
    if err == rustix::io::Errno::PERM {
        PortStopError::PermissionDenied(pid)
    } else if err == rustix::io::Errno::SRCH {
        PortStopError::AlreadyExited(pid)
    } else {
        PortStopError::Failed(err.to_string())
    }
}

/// Parse Windows `netstat -ano` output lines and extract `LISTENING` TCP entries
/// as `(port, local_addr, protocol, pid)`.
pub fn parse_windows_netstat_listening(output: &str) -> Vec<(u16, String, &'static str, u32)> {
    let mut out = Vec::new();
    for line in output.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 5 {
            continue;
        }
        if !cols[0].eq_ignore_ascii_case("TCP") {
            continue;
        }
        if !cols[3].eq_ignore_ascii_case("LISTENING") {
            continue;
        }
        let Ok(pid) = cols[4].parse::<u32>() else {
            continue;
        };
        let local = cols[1];
        let (addr, port_str, protocol) = if let Some(rest) = local.strip_prefix('[') {
            let Some((v6, port_part)) = rest.split_once("]:") else {
                continue;
            };
            (v6.to_owned(), port_part, "tcp6")
        } else if let Some((v4, port_part)) = local.rsplit_once(':') {
            (v4.to_owned(), port_part, "tcp")
        } else {
            continue;
        };
        let Ok(port) = port_str.parse::<u16>() else {
            continue;
        };
        if port == 0 {
            continue;
        }
        out.push((port, addr, protocol, pid));
    }
    out
}

#[cfg(any(windows, test))]
fn parse_windows_process_lines(
    text: &str,
) -> std::collections::HashMap<u32, (String, String, Option<u64>)> {
    let mut map = std::collections::HashMap::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(4, '\t');
        let Some(pid_s) = parts.next() else { continue };
        let Ok(pid) = pid_s.trim().parse::<u32>() else {
            continue;
        };
        let name = parts.next().unwrap_or("").trim().to_owned();
        if name.is_empty() {
            continue;
        }
        let start_ticks = parts
            .next()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|&v| v > 0);
        let cmdline = parts.next().unwrap_or("").trim().to_owned();
        let cmdline = if cmdline.is_empty() {
            name.clone()
        } else {
            cmdline
        };
        map.insert(pid, (name, cmdline, start_ticks));
    }
    map
}

#[cfg(windows)]
fn query_windows_processes() -> std::collections::HashMap<u32, (String, String, Option<u64>)> {
    use std::process::{Command, Stdio};

    let script = concat!(
        "Get-CimInstance Win32_Process | ForEach-Object { ",
        "$t = if ($_.CreationDate) { $_.CreationDate.ToFileTimeUtc() } else { 0 }; ",
        "$c = if ($_.CommandLine) { $_.CommandLine -replace '[\\r\\n\\t]+',' ' } else { $_.Name }; ",
        "\"{0}`t{1}`t{2}`t{3}\" -f $_.ProcessId,$_.Name,$t,$c }"
    );
    let mut cmd = Command::new("powershell");
    crate::no_window(&mut cmd);
    if let Ok(out) = cmd
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        && out.status.success()
    {
        let parsed = parse_windows_process_lines(&String::from_utf8_lossy(&out.stdout));
        if !parsed.is_empty() {
            return parsed;
        }
    }

    // Fallback to `tasklist /FO CSV /NH` when PowerShell/CIM is restricted.
    let mut fallback = std::collections::HashMap::new();
    let mut tl = Command::new("tasklist");
    crate::no_window(&mut tl);
    if let Ok(out) = tl
        .args(["/FO", "CSV", "/NH"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        && out.status.success()
    {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let cols: Vec<&str> = line.split("\",\"").collect();
            if cols.len() >= 2 {
                let name = cols[0].trim_matches('"').to_owned();
                if let Ok(pid) = cols[1].trim_matches('"').parse::<u32>() {
                    fallback.insert(pid, (name.clone(), name, None));
                }
            }
        }
    }
    fallback
}

/// Parse `/proc/net/tcp` or `/proc/net/tcp6` lines and return only `LISTEN` (`0A`) entries.
pub fn parse_proc_net_tcp(content: &str, ipv6: bool) -> Vec<SocketEntry> {
    let mut out = Vec::new();
    for line in content.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 10 {
            continue;
        }
        // State `0A` = TCP_LISTEN.
        if !cols[3].eq_ignore_ascii_case("0A") {
            continue;
        }
        let Some((addr_hex, port_hex)) = cols[1].split_once(':') else {
            continue;
        };
        let Ok(port) = u16::from_str_radix(port_hex, 16) else {
            continue;
        };
        if port == 0 {
            continue;
        }
        let Ok(inode) = cols[9].parse::<u64>() else {
            continue;
        };
        let local_addr = if ipv6 {
            decode_ipv6_hex(addr_hex)
        } else {
            decode_ipv4_hex(addr_hex)
        };
        out.push(SocketEntry {
            port,
            local_addr,
            protocol: if ipv6 { "tcp6" } else { "tcp" },
            inode,
        });
    }
    out
}

fn decode_ipv4_hex(hex: &str) -> String {
    if hex.len() != 8 {
        return hex.to_owned();
    }
    if let Ok(raw) = u32::from_str_radix(hex, 16) {
        let b = raw.to_le_bytes();
        return format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]);
    }
    hex.to_owned()
}

fn decode_ipv6_hex(hex: &str) -> String {
    if hex.eq_ignore_ascii_case("00000000000000000000000000000000") {
        return "::".to_owned();
    }
    if hex.eq_ignore_ascii_case("00000000000000000000000001000000") {
        return "::1".to_owned();
    }
    if hex.len() == 32 && hex[..24].eq_ignore_ascii_case("0000000000000000ffff0000") {
        return format!("::ffff:{}", decode_ipv4_hex(&hex[24..]));
    }
    "::".to_owned()
}

#[cfg(target_os = "linux")]
fn map_socket_inodes_to_procs(wanted: &HashSet<u64>) -> HashMap<u64, ProcOwner> {
    let mut owners = HashMap::new();
    if wanted.is_empty() {
        return owners;
    }
    let Ok(proc_entries) = fs::read_dir("/proc") else {
        return owners;
    };
    for entry in proc_entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        let fd_dir = format!("/proc/{pid}/fd");
        let Ok(fds) = fs::read_dir(&fd_dir) else {
            continue;
        };
        let mut matched_inodes = Vec::new();
        for fd in fds.flatten() {
            let Ok(link) = fs::read_link(fd.path()) else {
                continue;
            };
            let Some(s) = link.to_str() else {
                continue;
            };
            if let Some(inner) = s.strip_prefix("socket:[").and_then(|r| r.strip_suffix(']'))
                && let Ok(inode) = inner.parse::<u64>()
                && wanted.contains(&inode)
            {
                matched_inodes.push(inode);
            }
        }
        if matched_inodes.is_empty() {
            continue;
        }
        let Some((comm, start_time_ticks)) = read_proc_identity(pid) else {
            continue;
        };
        let cmdline = read_proc_cmdline(pid).unwrap_or_else(|| comm.clone());
        let owner = ProcOwner {
            pid,
            comm,
            cmdline,
            start_time_ticks,
        };
        for inode in matched_inodes {
            owners.entry(inode).or_insert_with(|| owner.clone());
        }
    }
    owners
}

/// Read `(comm, start_time_ticks)` from `/proc/<pid>/stat` safely (handles
/// process names containing spaces or parentheses by locating the last `)`).
#[cfg(target_os = "linux")]
pub fn read_proc_identity(pid: u32) -> Option<(String, u64)> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_proc_stat_identity(&stat)
}

#[cfg(not(target_os = "linux"))]
pub fn read_proc_identity(_pid: u32) -> Option<(String, u64)> {
    None
}

pub fn parse_proc_stat_identity(stat: &str) -> Option<(String, u64)> {
    let lparen = stat.find('(')?;
    let rparen = stat.rfind(')')?;
    if rparen <= lparen {
        return None;
    }
    let comm = stat[lparen + 1..rparen].to_owned();
    let rest: Vec<&str> = stat[rparen + 1..].split_whitespace().collect();
    // After `(comm)`, field 3 (`state`) is index 0; field 22 (`starttime`) is index 19.
    let start_ticks = rest.get(19)?.parse::<u64>().ok()?;
    Some((comm, start_ticks))
}

#[cfg(target_os = "linux")]
fn read_proc_cmdline(pid: u32) -> Option<String> {
    let bytes = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let parts: Vec<String> = bytes
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_netstat_ipv4_and_ipv6_listening_rows() {
        let sample = "\
Active Connections

  Proto  Local Address          Foreign Address        State           PID
  TCP    0.0.0.0:135            0.0.0.0:0              LISTENING       1024
  TCP    127.0.0.1:5173         0.0.0.0:0              LISTENING       8844
  TCP    127.0.0.1:5173         127.0.0.1:50122        ESTABLISHED     8844
  TCP    [::]:8080              [::]:0                 LISTENING       4200
  TCP    [::1]:3000             [::]:0                 LISTENING       9001
";
        let rows = parse_windows_netstat_listening(sample);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0], (135, "0.0.0.0".to_owned(), "tcp", 1024));
        assert_eq!(rows[1], (5173, "127.0.0.1".to_owned(), "tcp", 8844));
        assert_eq!(rows[2], (8080, "::".to_owned(), "tcp6", 4200));
        assert_eq!(rows[3], (3000, "::1".to_owned(), "tcp6", 9001));
    }

    #[test]
    fn parses_windows_cim_process_table_lines() {
        let sample = "8844\tnode.exe\t133800000000000000\tnode.exe vite --port 5173\n4200\tpython.exe\t0\t\n";
        let map = parse_windows_process_lines(sample);
        assert_eq!(
            map.get(&8844),
            Some(&(
                "node.exe".to_owned(),
                "node.exe vite --port 5173".to_owned(),
                Some(133_800_000_000_000_000)
            ))
        );
        assert_eq!(
            map.get(&4200),
            Some(&("python.exe".to_owned(), "python.exe".to_owned(), None))
        );
    }
}
