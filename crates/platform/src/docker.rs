//! Docker containers, images, logs, published localhost ports, and literal-argv exec.

use std::{
    ffi::OsString,
    fmt,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const DOCKER_TIMEOUT: Duration = Duration::from_secs(6);
const MAX_LOGS_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerState {
    Running,
    Exited,
    Paused,
    Created,
    Restarting,
    Dead,
    Unknown,
}

impl ContainerState {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "running" => Self::Running,
            "exited" => Self::Exited,
            "paused" => Self::Paused,
            "created" => Self::Created,
            "restarting" => Self::Restarting,
            "dead" => Self::Dead,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Exited => "exited",
            Self::Paused => "paused",
            Self::Created => "created",
            Self::Restarting => "restarting",
            Self::Dead => "dead",
            Self::Unknown => "unknown",
        }
    }

    pub fn is_running(self) -> bool {
        matches!(self, Self::Running | Self::Restarting)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublishedPort {
    pub host_port: u16,
    pub container_port: String,
    pub localhost_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockerContainer {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: ContainerState,
    pub status: String,
    pub ports_raw: String,
    pub published_ports: Vec<PublishedPort>,
    pub created: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockerImage {
    pub id: String,
    pub repository: String,
    pub tag: String,
    pub size: String,
    pub created: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockerAction {
    Start,
    Stop,
    Restart,
    Remove,
}

impl DockerAction {
    pub fn subcommand(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Remove => "rm",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DockerError {
    Unavailable(String),
    InvalidTarget(String),
    CommandFailed(String),
    TimedOut,
}

impl fmt::Display for DockerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(msg) => write!(f, "Docker daemon unavailable: {msg}"),
            Self::InvalidTarget(msg) => write!(f, "Invalid Docker target: {msg}"),
            Self::CommandFailed(msg) => write!(f, "Docker command failed: {msg}"),
            Self::TimedOut => write!(f, "Docker command timed out"),
        }
    }
}

impl std::error::Error for DockerError {}

/// Validate a Docker container name/ID before passing it after `--`.
/// Strictly rejects empty values, whitespace, control characters, and leading `-` flags.
pub fn validate_docker_target(target: &str) -> Result<&str, DockerError> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err(DockerError::InvalidTarget(
            "container target cannot be empty".to_owned(),
        ));
    }
    if trimmed.starts_with('-') {
        return Err(DockerError::InvalidTarget(format!(
            "container target '{trimmed}' cannot start with '-'"
        )));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(DockerError::InvalidTarget(
            "container target contains invalid characters".to_owned(),
        ));
    }
    Ok(trimmed)
}

/// Validate a configured container exec shell (defaults to `/bin/bash`).
pub fn sanitize_docker_shell(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.len() > 128
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return "/bin/bash".to_owned();
    }
    trimmed.to_owned()
}

/// Build literal argv for `docker exec -it -- <target> <shell>` (no shell wrapper).
pub fn build_docker_exec_args(target: &str, shell: &str) -> Result<Vec<String>, DockerError> {
    let clean = validate_docker_target(target)?;
    let safe_shell = sanitize_docker_shell(shell);
    Ok(vec![
        "exec".to_owned(),
        "-it".to_owned(),
        "--".to_owned(),
        clean.to_owned(),
        safe_shell,
    ])
}

/// Parse Docker `{{.Ports}}` strings (e.g. `0.0.0.0:8080->80/tcp, [::]:8080->80/tcp, 443/tcp`)
/// into deduplicated published host ports with safe `http://127.0.0.1:<port>` URLs.
pub fn parse_published_ports(ports_raw: &str) -> Vec<PublishedPort> {
    let mut out = Vec::new();
    for segment in ports_raw.split(',') {
        let seg = segment.trim();
        let Some((host_side, container_side)) = seg.split_once("->") else {
            continue;
        };
        let host_side = host_side.trim();
        let port_str = host_side.rsplit(':').next().unwrap_or("");
        // Handle single port or port range start (e.g. `8080-8081` -> `8080`).
        let first_port = port_str.split('-').next().unwrap_or("");
        let Ok(host_port) = first_port.parse::<u16>() else {
            continue;
        };
        if host_port == 0 {
            continue;
        }
        if out.iter().any(|p: &PublishedPort| p.host_port == host_port) {
            continue;
        }
        out.push(PublishedPort {
            host_port,
            container_port: container_side.trim().to_owned(),
            localhost_url: format!("http://127.0.0.1:{host_port}"),
        });
    }
    out
}

/// Docker CLI adapter (defaults to `docker`, configurable for deterministic tests).
#[derive(Clone, Debug)]
pub struct DockerClient {
    binary: OsString,
}

impl Default for DockerClient {
    fn default() -> Self {
        Self::new()
    }
}

impl DockerClient {
    pub fn new() -> Self {
        Self {
            binary: OsString::from("docker"),
        }
    }

    pub fn with_binary(binary: impl Into<OsString>) -> Self {
        Self {
            binary: binary.into(),
        }
    }

    pub fn binary(&self) -> &OsString {
        &self.binary
    }

    pub fn list_containers(&self) -> Result<Vec<DockerContainer>, DockerError> {
        let out = self.run(&[
            "ps",
            "-a",
            "--format",
            "{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.State}}\t{{.Status}}\t{{.Ports}}\t{{.CreatedAt}}",
        ])?;
        let mut containers = Vec::new();
        for line in out.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let parts: Vec<&str> = line.split('\t').collect();
            let id = parts.first().copied().unwrap_or("").trim().to_owned();
            let name = parts.get(1).copied().unwrap_or("").trim().to_owned();
            if id.is_empty() && name.is_empty() {
                continue;
            }
            let image = parts.get(2).copied().unwrap_or("").trim().to_owned();
            let state = ContainerState::parse(parts.get(3).copied().unwrap_or(""));
            let status = parts.get(4).copied().unwrap_or("").trim().to_owned();
            let ports_raw = parts.get(5).copied().unwrap_or("").trim().to_owned();
            let created = parts.get(6).copied().unwrap_or("").trim().to_owned();
            let published_ports = parse_published_ports(&ports_raw);
            containers.push(DockerContainer {
                id,
                name,
                image,
                state,
                status,
                ports_raw,
                published_ports,
                created,
            });
        }
        Ok(containers)
    }

    pub fn list_images(&self) -> Result<Vec<DockerImage>, DockerError> {
        let out = self.run(&[
            "images",
            "--format",
            "{{.ID}}\t{{.Repository}}\t{{.Tag}}\t{{.Size}}\t{{.CreatedAt}}",
        ])?;
        let mut images = Vec::new();
        for line in out.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let parts: Vec<&str> = line.split('\t').collect();
            let id = parts.first().copied().unwrap_or("").trim().to_owned();
            if id.is_empty() {
                continue;
            }
            images.push(DockerImage {
                id,
                repository: parts.get(1).copied().unwrap_or("").trim().to_owned(),
                tag: parts.get(2).copied().unwrap_or("").trim().to_owned(),
                size: parts.get(3).copied().unwrap_or("").trim().to_owned(),
                created: parts.get(4).copied().unwrap_or("").trim().to_owned(),
            });
        }
        Ok(images)
    }

    pub fn container_action(&self, target: &str, action: DockerAction) -> Result<(), DockerError> {
        let clean = validate_docker_target(target)?;
        let _ = self.run(&[action.subcommand(), "--", clean])?;
        Ok(())
    }

    pub fn container_logs(&self, target: &str, tail: u32) -> Result<String, DockerError> {
        let clean = validate_docker_target(target)?;
        let clamped = tail.clamp(10, 1000).to_string();
        let mut combined = self.run_combined(&["logs", "--tail", &clamped, "--", clean])?;
        if combined.len() > MAX_LOGS_BYTES {
            let mut cut = combined.len() - MAX_LOGS_BYTES;
            while !combined.is_char_boundary(cut) && cut < combined.len() {
                cut += 1;
            }
            combined = format!("… (truncated)\n{}", &combined[cut..]);
        }
        Ok(combined)
    }

    fn run(&self, args: &[&str]) -> Result<String, DockerError> {
        let output = self.exec_with_timeout(args)?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            Err(classify_docker_stderr(&stderr))
        }
    }

    fn run_combined(&self, args: &[&str]) -> Result<String, DockerError> {
        let output = self.exec_with_timeout(args)?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if output.status.success() {
            let mut text = String::new();
            if !stdout.is_empty() {
                text.push_str(&stdout);
            }
            if !stderr.is_empty() {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(&stderr);
            }
            Ok(text)
        } else {
            Err(classify_docker_stderr(stderr.trim()))
        }
    }

    fn exec_with_timeout(&self, args: &[&str]) -> Result<std::process::Output, DockerError> {
        let mut cmd = Command::new(&self.binary);
        crate::no_window(&mut cmd);
        let mut child = cmd
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    DockerError::Unavailable("docker CLI not found in PATH".to_owned())
                } else {
                    DockerError::Unavailable(e.to_string())
                }
            })?;

        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => {
                    if start.elapsed() > DOCKER_TIMEOUT {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(DockerError::TimedOut);
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(DockerError::CommandFailed(e.to_string()));
                }
            }
        }
        child
            .wait_with_output()
            .map_err(|e| DockerError::CommandFailed(e.to_string()))
    }
}

fn classify_docker_stderr(stderr: &str) -> DockerError {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("cannot connect to the docker daemon")
        || lower.contains("failed to connect to the docker api")
        || lower.contains("is the docker daemon running")
        || lower.contains("connect: no such file or directory")
        || lower.contains("docker.sock")
        || lower.contains("docker_engine")
        || lower.contains("the system cannot find the file specified")
        || lower.contains("permission denied while trying to connect")
    {
        DockerError::Unavailable(stderr.to_owned())
    } else if stderr.is_empty() {
        DockerError::CommandFailed("docker exited with non-zero status".to_owned())
    } else {
        DockerError::CommandFailed(stderr.to_owned())
    }
}
