//! Saved SSH host profile persistence (`0o600`, no plaintext secrets on disk)
//! and literal-argv OpenSSH launch command builder.

use crate::crypto::sha256_hex;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
use vet_storage::json5::{self, Json5Value};

const MAX_STORE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SshAuthType {
    Key,
    Agent,
    Password,
}

impl SshAuthType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Key => "key",
            Self::Agent => "agent",
            Self::Password => "password",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "key" => Ok(Self::Key),
            "agent" => Ok(Self::Agent),
            "password" => Ok(Self::Password),
            other => Err(format!("Unsupported SSH auth type '{other}'")),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Key => "Key",
            Self::Agent => "Agent",
            Self::Password => "Password",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SshTunnelKind {
    /// Local port forwarding (`-L bind:bind_port:target_host:target_port`).
    Local,
    /// Remote port forwarding (`-R bind:bind_port:target_host:target_port`).
    Remote,
    /// Dynamic SOCKS5 proxy (`-D bind:bind_port`).
    Dynamic,
}

impl SshTunnelKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Remote => "remote",
            Self::Dynamic => "dynamic",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "local" | "l" | "-l" => Ok(Self::Local),
            "remote" | "r" | "-r" => Ok(Self::Remote),
            "dynamic" | "d" | "-d" | "socks" | "socks5" => Ok(Self::Dynamic),
            other => Err(format!("Unsupported SSH tunnel kind '{other}'")),
        }
    }

    pub fn flag(self) -> &'static str {
        match self {
            Self::Local => "-L",
            Self::Remote => "-R",
            Self::Dynamic => "-D",
        }
    }

    pub fn short_badge(self) -> &'static str {
        match self {
            Self::Local => "L",
            Self::Remote => "R",
            Self::Dynamic => "D",
        }
    }
}

/// Port-forwarding tunnel attached to a saved SSH host profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshTunnel {
    pub id: String,
    pub kind: SshTunnelKind,
    pub bind_address: String,
    pub bind_port: u16,
    pub target_host: Option<String>,
    pub target_port: Option<u16>,
}

impl SshTunnel {
    pub fn ssh_spec(&self) -> Result<String, String> {
        validate_ssh_tunnel(self)?;
        let bind = self.bind_address.trim();
        let bind_prefix = if bind.is_empty() { "127.0.0.1" } else { bind };
        match self.kind {
            SshTunnelKind::Dynamic => Ok(format!("{bind_prefix}:{}", self.bind_port)),
            SshTunnelKind::Local | SshTunnelKind::Remote => {
                let target_host = self
                    .target_host
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "Tunnel target host is required".to_owned())?;
                let target_port = self
                    .target_port
                    .filter(|&p| p > 0)
                    .ok_or_else(|| "Tunnel target port must be between 1 and 65535".to_owned())?;
                Ok(format!(
                    "{bind_prefix}:{}:{target_host}:{target_port}",
                    self.bind_port
                ))
            }
        }
    }

    pub fn display_summary(&self) -> String {
        let bind = if self.bind_address.trim().is_empty() {
            "127.0.0.1"
        } else {
            self.bind_address.trim()
        };
        match self.kind {
            SshTunnelKind::Dynamic => format!("D {bind}:{} (SOCKS)", self.bind_port),
            SshTunnelKind::Local | SshTunnelKind::Remote => format!(
                "{} {bind}:{} -> {}:{}",
                self.kind.short_badge(),
                self.bind_port,
                self.target_host.as_deref().unwrap_or("127.0.0.1"),
                self.target_port.unwrap_or(0)
            ),
        }
    }

    /// Parse a concise user spec string such as:
    /// - `L 5432:127.0.0.1:5432` or `L 127.0.0.1:5432:db:5432`
    /// - `R 8080:127.0.0.1:3000`
    /// - `D 1080` or `D 127.0.0.1:1080`
    pub fn parse_spec(id: String, spec: &str) -> Result<Self, String> {
        let trimmed = spec.trim();
        let (kind_raw, rest) = trimmed.split_once(char::is_whitespace).ok_or_else(|| {
            "Expected '<L|R|D> <spec>' (e.g. 'L 5432:127.0.0.1:5432' or 'D 1080')".to_owned()
        })?;
        let kind = SshTunnelKind::parse(kind_raw)?;
        let rest = rest.trim();
        let parts: Vec<&str> = rest.split(':').collect();
        let tunnel = match kind {
            SshTunnelKind::Dynamic => match parts.as_slice() {
                [port] => SshTunnel {
                    id,
                    kind,
                    bind_address: "127.0.0.1".to_owned(),
                    bind_port: port
                        .parse::<u16>()
                        .map_err(|_| format!("Invalid SOCKS port '{port}'"))?,
                    target_host: None,
                    target_port: None,
                },
                [bind, port] => SshTunnel {
                    id,
                    kind,
                    bind_address: (*bind).to_owned(),
                    bind_port: port
                        .parse::<u16>()
                        .map_err(|_| format!("Invalid SOCKS port '{port}'"))?,
                    target_host: None,
                    target_port: None,
                },
                _ => {
                    return Err("Dynamic tunnel format: 'D [bind:]port' (e.g. 'D 1080')".to_owned());
                }
            },
            SshTunnelKind::Local | SshTunnelKind::Remote => match parts.as_slice() {
                [bind_port, target_host, target_port] => SshTunnel {
                    id,
                    kind,
                    bind_address: "127.0.0.1".to_owned(),
                    bind_port: bind_port
                        .parse::<u16>()
                        .map_err(|_| format!("Invalid bind port '{bind_port}'"))?,
                    target_host: Some((*target_host).to_owned()),
                    target_port: Some(
                        target_port
                            .parse::<u16>()
                            .map_err(|_| format!("Invalid target port '{target_port}'"))?,
                    ),
                },
                [bind, bind_port, target_host, target_port] => SshTunnel {
                    id,
                    kind,
                    bind_address: (*bind).to_owned(),
                    bind_port: bind_port
                        .parse::<u16>()
                        .map_err(|_| format!("Invalid bind port '{bind_port}'"))?,
                    target_host: Some((*target_host).to_owned()),
                    target_port: Some(
                        target_port
                            .parse::<u16>()
                            .map_err(|_| format!("Invalid target port '{target_port}'"))?,
                    ),
                },
                _ => {
                    return Err(
                        "Forward format: 'L [bind:]port:target_host:target_port' (e.g. 'L 5432:127.0.0.1:5432')"
                            .to_owned(),
                    );
                }
            },
        };
        validate_ssh_tunnel(&tunnel)?;
        Ok(tunnel)
    }
}

pub fn validate_ssh_tunnel(tunnel: &SshTunnel) -> Result<(), String> {
    if tunnel.id.trim().is_empty() || tunnel.id.chars().any(char::is_control) {
        return Err("Tunnel id is invalid".to_owned());
    }
    if tunnel.bind_port == 0 {
        return Err("Tunnel bind port must be between 1 and 65535".to_owned());
    }
    let bind = tunnel.bind_address.trim();
    if bind.starts_with('-') || bind.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Tunnel bind address contains invalid characters".to_owned());
    }
    match tunnel.kind {
        SshTunnelKind::Dynamic => Ok(()),
        SshTunnelKind::Local | SshTunnelKind::Remote => {
            let host = tunnel
                .target_host
                .as_deref()
                .map(str::trim)
                .unwrap_or_default();
            validate_hostname(host)?;
            let port = tunnel.target_port.unwrap_or(0);
            if port == 0 {
                return Err("Tunnel target port must be between 1 and 65535".to_owned());
            }
            Ok(())
        }
    }
}

/// Persisted SSH host metadata. Secrets (passwords and key passphrases) are
/// NEVER stored in this struct or written to disk; they live only in the OS
/// keyring (`com.vet.app.native`) or a one-shot in-memory prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshHost {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_type: SshAuthType,
    pub private_key_path: Option<String>,
    /// Indicates whether a password/passphrase reference was stored in the OS keyring.
    pub has_keyring_secret: bool,
    /// Optional port-forwarding tunnels configured for this profile (`-L`, `-R`, `-D`).
    pub tunnels: Vec<SshTunnel>,
}

impl SshHost {
    /// Deterministic fingerprint of connection-relevant profile fields.
    /// Used to invalidate stale SFTP sessions and stale one-shot credential prompts
    /// whenever the user edits a host profile.
    pub fn profile_fingerprint(&self) -> String {
        let key = self.private_key_path.as_deref().unwrap_or("");
        let tunnels_part: Vec<String> = self
            .tunnels
            .iter()
            .map(|t| {
                format!(
                    "{}:{}:{}:{}:{}",
                    t.kind.as_str(),
                    t.bind_address,
                    t.bind_port,
                    t.target_host.as_deref().unwrap_or(""),
                    t.target_port.unwrap_or(0)
                )
            })
            .collect();
        let canonical = format!(
            "{}\0{}\0{}\0{}\0{}\0{}\0{}",
            self.id,
            self.host,
            self.port,
            self.username,
            self.auth_type.as_str(),
            key,
            tunnels_part.join(",")
        );
        sha256_hex(canonical.as_bytes())
    }

    /// Format `user@host` (or `user@host:port` when non-22) for UI display.
    pub fn display_target(&self) -> String {
        if self.port == 22 {
            format!("{}@{}", self.username, self.host)
        } else {
            format!("{}@{}:{}", self.username, self.host, self.port)
        }
    }
}

/// Validate host metadata before persistence or connection launch.
/// Rejects empty fields, port 0, control characters, and flag-like (`-`) targets.
pub fn validate_ssh_host(host: &SshHost) -> Result<(), String> {
    let name = host.name.trim();
    if name.is_empty() || name.len() > 80 {
        return Err("SSH host name must be between 1 and 80 characters".to_owned());
    }
    if name.chars().any(char::is_control) {
        return Err("SSH host name contains control characters".to_owned());
    }
    validate_hostname(&host.host)?;
    validate_username(&host.username)?;
    if host.port == 0 {
        return Err("SSH port must be between 1 and 65535".to_owned());
    }
    if let Some(key) = &host.private_key_path {
        if key.chars().any(char::is_control) {
            return Err("Private key path contains control characters".to_owned());
        }
        if key.trim().starts_with('-') {
            return Err("Private key path cannot start with '-'".to_owned());
        }
    }
    if host.id.trim().is_empty() || host.id.chars().any(char::is_control) {
        return Err("SSH host id is invalid".to_owned());
    }
    for tunnel in &host.tunnels {
        validate_ssh_tunnel(tunnel)?;
    }
    Ok(())
}

pub fn validate_hostname(host: &str) -> Result<(), String> {
    let h = host.trim();
    if h.is_empty() || h.len() > 255 {
        return Err("SSH hostname cannot be empty or exceed 255 characters".to_owned());
    }
    if h.starts_with('-') {
        return Err("SSH hostname cannot start with '-'".to_owned());
    }
    if h.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("SSH hostname contains whitespace or control characters".to_owned());
    }
    Ok(())
}

pub fn validate_username(user: &str) -> Result<(), String> {
    let u = user.trim();
    if u.is_empty() || u.len() > 128 {
        return Err("SSH username cannot be empty or exceed 128 characters".to_owned());
    }
    if u.starts_with('-') {
        return Err("SSH username cannot start with '-'".to_owned());
    }
    if u.chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '@')
    {
        return Err("SSH username contains invalid characters".to_owned());
    }
    Ok(())
}

/// Build literal argv for an interactive OpenSSH terminal session (`ssh -- ...`)
/// enforcing strict host-key verification against Vet Native's managed `known_hosts` file.
pub fn build_interactive_ssh_args(
    host: &SshHost,
    known_hosts_path: &Path,
    home: Option<&Path>,
) -> Result<Vec<String>, String> {
    validate_ssh_host(host)?;
    let mut args = vec![
        "-o".to_owned(),
        "StrictHostKeyChecking=yes".to_owned(),
        "-o".to_owned(),
        format!("UserKnownHostsFile={}", known_hosts_path.display()),
        "-o".to_owned(),
        crate::global_known_hosts_null_arg().to_owned(),
        "-p".to_owned(),
        host.port.to_string(),
    ];
    match host.auth_type {
        SshAuthType::Key => {
            if let Some(key) = host.private_key_path.as_deref().map(str::trim)
                && !key.is_empty()
            {
                let expanded = match home {
                    Some(h) => crate::config::expand_tilde(key, h),
                    None => key.to_owned(),
                };
                args.push("-o".to_owned());
                args.push("IdentitiesOnly=yes".to_owned());
                args.push("-i".to_owned());
                args.push(expanded);
            }
        }
        SshAuthType::Agent => {
            args.push("-o".to_owned());
            args.push("PasswordAuthentication=no".to_owned());
        }
        SshAuthType::Password => {
            args.push("-o".to_owned());
            args.push("PubkeyAuthentication=no".to_owned());
        }
    }
    args.push("--".to_owned());
    args.push(format!("{}@{}", host.username.trim(), host.host.trim()));
    Ok(args)
}

/// Build literal argv for a standalone background OpenSSH tunnel (`ssh -N ...`)
/// enforcing strict host-key verification and `ExitOnForwardFailure=yes`.
pub fn build_tunnel_ssh_args(
    host: &SshHost,
    tunnel: &SshTunnel,
    known_hosts_path: &Path,
    home: Option<&Path>,
) -> Result<Vec<String>, String> {
    validate_ssh_host(host)?;
    let spec = tunnel.ssh_spec()?;
    let mut args = vec![
        "-N".to_owned(),
        "-o".to_owned(),
        "BatchMode=yes".to_owned(),
        "-o".to_owned(),
        "ExitOnForwardFailure=yes".to_owned(),
        "-o".to_owned(),
        "ServerAliveInterval=30".to_owned(),
        "-o".to_owned(),
        "ServerAliveCountMax=3".to_owned(),
        "-o".to_owned(),
        "StrictHostKeyChecking=yes".to_owned(),
        "-o".to_owned(),
        format!("UserKnownHostsFile={}", known_hosts_path.display()),
        "-o".to_owned(),
        crate::global_known_hosts_null_arg().to_owned(),
        "-p".to_owned(),
        host.port.to_string(),
        tunnel.kind.flag().to_owned(),
        spec,
    ];
    match host.auth_type {
        SshAuthType::Key => {
            if let Some(key) = host.private_key_path.as_deref().map(str::trim)
                && !key.is_empty()
            {
                let expanded = match home {
                    Some(h) => crate::config::expand_tilde(key, h),
                    None => key.to_owned(),
                };
                args.push("-o".to_owned());
                args.push("IdentitiesOnly=yes".to_owned());
                args.push("-i".to_owned());
                args.push(expanded);
            }
        }
        SshAuthType::Agent => {
            args.push("-o".to_owned());
            args.push("PasswordAuthentication=no".to_owned());
        }
        SshAuthType::Password => {
            args.push("-o".to_owned());
            args.push("PubkeyAuthentication=no".to_owned());
        }
    }
    args.push("--".to_owned());
    args.push(format!("{}@{}", host.username.trim(), host.host.trim()));
    Ok(args)
}

/// Build literal argv for an interactive OpenSSH terminal session targeting a
/// read-only `~/.ssh/config` alias with strict host-key verification.
pub fn build_alias_ssh_args(alias: &str, known_hosts_path: &Path) -> Result<Vec<String>, String> {
    let trimmed = alias.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("Invalid SSH config alias".to_owned());
    }
    Ok(vec![
        "-o".to_owned(),
        "StrictHostKeyChecking=yes".to_owned(),
        "-o".to_owned(),
        format!("UserKnownHostsFile={}", known_hosts_path.display()),
        "-o".to_owned(),
        crate::global_known_hosts_null_arg().to_owned(),
        "--".to_owned(),
        trimmed.to_owned(),
    ])
}

/// Persistent store for saved SSH host metadata (`<data_dir>/ssh_hosts.json`, `0o600`).
pub struct SshHostStore {
    path: PathBuf,
    hosts: Vec<SshHost>,
    last_error: Option<String>,
    corrupt_on_disk: bool,
}

impl SshHostStore {
    pub fn open(data_dir: &Path) -> Self {
        Self::open_file(data_dir.join("ssh_hosts.json"))
    }

    pub fn open_file(path: PathBuf) -> Self {
        match load_hosts(&path) {
            Ok(hosts) => Self {
                path,
                hosts,
                last_error: None,
                corrupt_on_disk: false,
            },
            Err(err) => Self {
                path,
                hosts: Vec::new(),
                last_error: Some(err),
                corrupt_on_disk: true,
            },
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn hosts(&self) -> &[SshHost] {
        &self.hosts
    }

    pub fn get(&self, id: &str) -> Option<&SshHost> {
        self.hosts.iter().find(|h| h.id == id)
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn upsert(&mut self, mut host: SshHost) -> Result<SshHost, String> {
        if self.corrupt_on_disk {
            return Err(self
                .last_error
                .clone()
                .unwrap_or_else(|| "SSH host store on disk is unreadable".to_owned()));
        }
        host.name = host.name.trim().to_owned();
        host.host = host.host.trim().to_owned();
        host.username = host.username.trim().to_owned();
        host.private_key_path = host
            .private_key_path
            .map(|p| p.trim().to_owned())
            .filter(|p| !p.is_empty());
        validate_ssh_host(&host)?;

        if self.hosts.iter().any(|existing| {
            existing.id != host.id && existing.name.eq_ignore_ascii_case(&host.name)
        }) {
            return Err(format!("SSH host '{}' already exists", host.name));
        }
        let mut next = self.hosts.clone();
        if let Some(pos) = next.iter().position(|h| h.id == host.id) {
            next[pos] = host.clone();
        } else {
            next.push(host.clone());
        }
        save_hosts(&self.path, &next)?;
        self.hosts = next;
        self.last_error = None;
        Ok(host)
    }

    pub fn delete(&mut self, id: &str) -> Result<bool, String> {
        if self.corrupt_on_disk {
            return Err(self
                .last_error
                .clone()
                .unwrap_or_else(|| "SSH host store on disk is unreadable".to_owned()));
        }
        let mut next = self.hosts.clone();
        let before = next.len();
        next.retain(|h| h.id != id);
        if next.len() == before {
            return Ok(false);
        }
        save_hosts(&self.path, &next)?;
        self.hosts = next;
        self.last_error = None;
        Ok(true)
    }
}

pub fn parse_hosts_json(text: &str) -> Result<Vec<SshHost>, String> {
    let val = json5::parse(text).map_err(|e| format!("Malformed SSH hosts JSON: {e}"))?;
    let root = val
        .as_object()
        .ok_or_else(|| "SSH hosts file must be a JSON object".to_owned())?;
    let arr = match root.get("hosts") {
        Some(Json5Value::Array(items)) => items,
        _ => return Err("SSH hosts file missing 'hosts' array".to_owned()),
    };
    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| format!("SSH host entry #{idx} must be an object"))?;
        // Explicitly refuse plaintext credentials if tampered onto disk.
        if obj.contains_key("password") || obj.contains_key("passphrase") {
            return Err(format!(
                "SSH host entry #{idx} contains forbidden plaintext secret fields"
            ));
        }
        let id = obj
            .get("id")
            .and_then(Json5Value::as_str)
            .ok_or_else(|| format!("SSH host entry #{idx} missing 'id'"))?
            .to_owned();
        let name = obj
            .get("name")
            .and_then(Json5Value::as_str)
            .ok_or_else(|| format!("SSH host entry #{idx} missing 'name'"))?
            .to_owned();
        let host = obj
            .get("host")
            .and_then(Json5Value::as_str)
            .ok_or_else(|| format!("SSH host entry #{idx} missing 'host'"))?
            .to_owned();
        let port_num = obj.get("port").and_then(Json5Value::as_f64).unwrap_or(22.0);
        if !port_num.is_finite() || port_num < 1.0 || port_num > 65535.0 {
            return Err(format!("SSH host entry #{idx} has invalid port"));
        }
        let port = port_num as u16;
        let username = obj
            .get("username")
            .and_then(Json5Value::as_str)
            .ok_or_else(|| format!("SSH host entry #{idx} missing 'username'"))?
            .to_owned();
        let auth_raw = obj
            .get("authType")
            .and_then(Json5Value::as_str)
            .unwrap_or("key");
        let auth_type = SshAuthType::parse(auth_raw)?;
        let private_key_path = obj
            .get("privateKeyPath")
            .and_then(Json5Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let has_keyring_secret = obj
            .get("hasKeyringSecret")
            .and_then(Json5Value::as_bool)
            .unwrap_or(false);
        let mut tunnels = Vec::new();
        if let Some(Json5Value::Array(t_items)) = obj.get("tunnels") {
            for (t_idx, t_item) in t_items.iter().enumerate() {
                let t_obj = t_item
                    .as_object()
                    .ok_or_else(|| format!("SSH host #{idx} tunnel #{t_idx} must be an object"))?;
                let tid = t_obj
                    .get("id")
                    .and_then(Json5Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("{id}-tunnel-{t_idx}"));
                let kind_raw = t_obj
                    .get("kind")
                    .and_then(Json5Value::as_str)
                    .unwrap_or("local");
                let kind = SshTunnelKind::parse(kind_raw)?;
                let bind_address = t_obj
                    .get("bindAddress")
                    .and_then(Json5Value::as_str)
                    .unwrap_or("127.0.0.1")
                    .trim()
                    .to_owned();
                let bp = t_obj
                    .get("bindPort")
                    .and_then(Json5Value::as_f64)
                    .unwrap_or(0.0);
                if !bp.is_finite() || bp < 1.0 || bp > 65535.0 {
                    return Err(format!(
                        "SSH host #{idx} tunnel #{t_idx} has invalid bindPort"
                    ));
                }
                let target_host = t_obj
                    .get("targetHost")
                    .and_then(Json5Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let target_port = match t_obj.get("targetPort").and_then(Json5Value::as_f64) {
                    Some(tp) if tp.is_finite() && (1.0..=65535.0).contains(&tp) => Some(tp as u16),
                    Some(_) => {
                        return Err(format!(
                            "SSH host #{idx} tunnel #{t_idx} has invalid targetPort"
                        ));
                    }
                    None => None,
                };
                let tunnel = SshTunnel {
                    id: tid,
                    kind,
                    bind_address,
                    bind_port: bp as u16,
                    target_host,
                    target_port,
                };
                validate_ssh_tunnel(&tunnel)?;
                tunnels.push(tunnel);
            }
        }
        let entry = SshHost {
            id,
            name,
            host,
            port,
            username,
            auth_type,
            private_key_path,
            has_keyring_secret,
            tunnels,
        };
        validate_ssh_host(&entry)?;
        out.push(entry);
    }
    Ok(out)
}

fn load_hosts(path: &Path) -> Result<Vec<SshHost>, String> {
    match fs::metadata(path) {
        Ok(meta) => {
            if meta.len() > MAX_STORE_BYTES {
                return Err(format!(
                    "{}: SSH hosts file exceeds size limit",
                    path.display()
                ));
            }
            let text = fs::read_to_string(path)
                .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
            parse_hosts_json(&text)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("Failed to access {}: {e}", path.display())),
    }
}

fn save_hosts(path: &Path, hosts: &[SshHost]) -> Result<(), String> {
    let mut out = String::from("{\n  \"schemaVersion\": 1,\n  \"hosts\": [");
    if !hosts.is_empty() {
        out.push('\n');
    }
    for (idx, h) in hosts.iter().enumerate() {
        out.push_str("    {\n");
        out.push_str(&format!("      \"id\": {},\n", json5::escape_string(&h.id)));
        out.push_str(&format!(
            "      \"name\": {},\n",
            json5::escape_string(&h.name)
        ));
        out.push_str(&format!(
            "      \"host\": {},\n",
            json5::escape_string(&h.host)
        ));
        out.push_str(&format!("      \"port\": {},\n", h.port));
        out.push_str(&format!(
            "      \"username\": {},\n",
            json5::escape_string(&h.username)
        ));
        out.push_str(&format!(
            "      \"authType\": {},\n",
            json5::escape_string(h.auth_type.as_str())
        ));
        if let Some(key) = &h.private_key_path {
            out.push_str(&format!(
                "      \"privateKeyPath\": {},\n",
                json5::escape_string(key)
            ));
        }
        out.push_str(&format!(
            "      \"hasKeyringSecret\": {}",
            if h.has_keyring_secret {
                "true"
            } else {
                "false"
            }
        ));
        if h.tunnels.is_empty() {
            out.push('\n');
        } else {
            out.push_str(",\n      \"tunnels\": [\n");
            for (t_idx, t) in h.tunnels.iter().enumerate() {
                out.push_str("        {\n");
                out.push_str(&format!(
                    "          \"id\": {},\n",
                    json5::escape_string(&t.id)
                ));
                out.push_str(&format!(
                    "          \"kind\": {},\n",
                    json5::escape_string(t.kind.as_str())
                ));
                out.push_str(&format!(
                    "          \"bindAddress\": {},\n",
                    json5::escape_string(&t.bind_address)
                ));
                out.push_str(&format!("          \"bindPort\": {}", t.bind_port));
                if let Some(th) = &t.target_host {
                    out.push_str(&format!(
                        ",\n          \"targetHost\": {}",
                        json5::escape_string(th)
                    ));
                }
                if let Some(tp) = t.target_port {
                    out.push_str(&format!(",\n          \"targetPort\": {tp}"));
                }
                out.push_str(if t_idx + 1 < h.tunnels.len() {
                    "\n        },\n"
                } else {
                    "\n        }\n"
                });
            }
            out.push_str("      ]\n");
        }
        out.push_str(if idx + 1 < hosts.len() {
            "    },\n"
        } else {
            "    }\n"
        });
    }
    if hosts.is_empty() {
        out.push_str("]\n}\n");
    } else {
        out.push_str("  ]\n}\n");
    }
    atomic_write_0600(path, out.as_bytes())
}

/// Write a file atomically via a temporary sibling with `0o600` permissions on Unix.
pub(crate) fn atomic_write_0600(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("{}: missing parent directory", path.display()))?;
    fs::create_dir_all(parent)
        .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;

    let stem = path.file_name().and_then(|n| n.to_str()).unwrap_or("store");
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = parent.join(format!(".{stem}.{pid}.{nanos}.tmp"));

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(&tmp)
        .map_err(|e| format!("Failed to create temp file {}: {e}", tmp.display()))?;
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Failed to write {}: {e}", tmp.display()));
    }
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "Failed to commit {} to {}: {e}",
            tmp.display(),
            path.display()
        ));
    }
    Ok(())
}
