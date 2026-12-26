//! Strict SSH host-key trust store (`ssh_known_hosts`, `0o600`) with SHA-256
//! fingerprint computation, explicit changed-key rejection, and refusal of
//! damaged or inaccessible trust stores.

use crate::{
    crypto::{base64_decode, base64_encode_no_pad, sha256_bytes},
    store::atomic_write_0600,
};
use std::{
    fmt, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const MAX_KNOWN_HOSTS_BYTES: u64 = 2 * 1024 * 1024;
const KEYSCAN_TIMEOUT: Duration = Duration::from_secs(5);

/// A parsed OpenSSH host public key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostPublicKey {
    pub key_type: String,
    pub key_base64: String,
    pub fingerprint: String,
}

impl HostPublicKey {
    pub fn from_parts(key_type: &str, key_base64: &str) -> Result<Self, TrustError> {
        let kt = key_type.trim();
        let kb = key_base64.trim();
        if kt.is_empty() || kt.chars().any(|c| c.is_whitespace() || c.is_control()) || kb.is_empty()
        {
            return Err(TrustError::InvalidKey(
                "empty or malformed host key".to_owned(),
            ));
        }
        let raw = base64_decode(kb).map_err(TrustError::InvalidKey)?;
        if raw.len() < 8 {
            return Err(TrustError::InvalidKey("host key blob too short".to_owned()));
        }
        let digest = sha256_bytes(&raw);
        let fingerprint = format!("SHA256:{}", base64_encode_no_pad(&digest));
        Ok(Self {
            key_type: kt.to_owned(),
            key_base64: kb.to_owned(),
            fingerprint,
        })
    }
}

/// One pinned entry in Vet Native's managed `ssh_known_hosts` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownHostEntry {
    pub host_pattern: String,
    pub key: HostPublicKey,
}

impl KnownHostEntry {
    pub fn to_known_hosts_line(&self) -> String {
        format!(
            "{} {} {}",
            self.host_pattern, self.key.key_type, self.key.key_base64
        )
    }
}

/// Outcome of verifying a presented host key against the managed trust store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrustDecision {
    Trusted {
        host_pattern: String,
        key: HostPublicKey,
    },
    Unknown {
        host_pattern: String,
        presented: HostPublicKey,
    },
    Changed {
        host_pattern: String,
        expected: HostPublicKey,
        presented: HostPublicKey,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrustError {
    StoreDamaged { path: PathBuf, reason: String },
    StoreInaccessible { path: PathBuf, reason: String },
    InvalidKey(String),
    ProbeFailed(String),
}

impl fmt::Display for TrustError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StoreDamaged { path, reason } => write!(
                f,
                "Host trust store {} is damaged ({reason}); refusing to connect",
                path.display()
            ),
            Self::StoreInaccessible { path, reason } => write!(
                f,
                "Host trust store {} is inaccessible ({reason}); refusing to connect",
                path.display()
            ),
            Self::InvalidKey(reason) => write!(f, "Invalid SSH host key: {reason}"),
            Self::ProbeFailed(reason) => write!(f, "Failed to probe SSH host key: {reason}"),
        }
    }
}

impl std::error::Error for TrustError {}

/// Format an OpenSSH canonical host pattern (`hostname` for port 22, `[hostname]:port` otherwise).
pub fn canonical_host_pattern(host: &str, port: u16) -> String {
    let h = host.trim().to_ascii_lowercase();
    if port == 22 {
        h
    } else {
        format!("[{h}]:{port}")
    }
}

/// Managed `ssh_known_hosts` trust store under `<data_dir>/ssh_known_hosts`.
#[derive(Clone, Debug)]
pub struct HostKeyStore {
    path: PathBuf,
}

impl HostKeyStore {
    pub fn new(data_dir: &Path) -> Self {
        Self::from_file(data_dir.join("ssh_known_hosts"))
    }

    pub fn from_file(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Load and strictly validate all entries in the managed trust store.
    /// Any unreadable or corrupt line fails hard rather than silently ignoring entries.
    pub fn load_entries(&self) -> Result<Vec<KnownHostEntry>, TrustError> {
        let meta = match fs::metadata(&self.path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(TrustError::StoreInaccessible {
                    path: self.path.clone(),
                    reason: e.to_string(),
                });
            }
        };
        if !meta.is_file() {
            return Err(TrustError::StoreInaccessible {
                path: self.path.clone(),
                reason: "trust store path is not a regular file".to_owned(),
            });
        }
        if meta.len() > MAX_KNOWN_HOSTS_BYTES {
            return Err(TrustError::StoreDamaged {
                path: self.path.clone(),
                reason: "trust store exceeds 2 MiB size limit".to_owned(),
            });
        }
        let text = fs::read_to_string(&self.path).map_err(|e| TrustError::StoreInaccessible {
            path: self.path.clone(),
            reason: e.to_string(),
        })?;
        parse_known_hosts(&text, &self.path)
    }

    /// Verify a presented host key against the managed trust store.
    pub fn verify(
        &self,
        host: &str,
        port: u16,
        presented: &HostPublicKey,
    ) -> Result<TrustDecision, TrustError> {
        let entries = self.load_entries()?;
        let pattern = canonical_host_pattern(host, port);
        let matching_host: Vec<&KnownHostEntry> = entries
            .iter()
            .filter(|e| host_pattern_matches(&e.host_pattern, &pattern))
            .collect();
        if matching_host.is_empty() {
            return Ok(TrustDecision::Unknown {
                host_pattern: pattern,
                presented: presented.clone(),
            });
        }
        if let Some(exact) = matching_host.iter().find(|e| {
            e.key.key_type == presented.key_type && e.key.key_base64 == presented.key_base64
        }) {
            return Ok(TrustDecision::Trusted {
                host_pattern: pattern,
                key: exact.key.clone(),
            });
        }
        // Prefer reporting a mismatch of the same key algorithm if pinned, otherwise the first pinned key.
        let expected = matching_host
            .iter()
            .find(|e| e.key.key_type == presented.key_type)
            .unwrap_or(&matching_host[0])
            .key
            .clone();
        Ok(TrustDecision::Changed {
            host_pattern: pattern,
            expected,
            presented: presented.clone(),
        })
    }

    /// Verify a set of keys presented by the server (e.g. from `probe_host_keys`).
    /// If any pinned key matches one of the presented keys, returns `Trusted`.
    /// If the host is pinned but none of the presented keys match, returns `Changed`.
    /// Otherwise returns `Unknown` with the preferred (Ed25519-first) key.
    pub fn verify_any(
        &self,
        host: &str,
        port: u16,
        presented: &[HostPublicKey],
    ) -> Result<TrustDecision, TrustError> {
        if presented.is_empty() {
            return Err(TrustError::ProbeFailed(
                "server presented no host public keys".to_owned(),
            ));
        }
        let entries = self.load_entries()?;
        let pattern = canonical_host_pattern(host, port);
        let matching_host: Vec<&KnownHostEntry> = entries
            .iter()
            .filter(|e| host_pattern_matches(&e.host_pattern, &pattern))
            .collect();
        if matching_host.is_empty() {
            return Ok(TrustDecision::Unknown {
                host_pattern: pattern,
                presented: preferred_key(presented).clone(),
            });
        }
        for key in presented {
            if matching_host
                .iter()
                .any(|e| e.key.key_type == key.key_type && e.key.key_base64 == key.key_base64)
            {
                return Ok(TrustDecision::Trusted {
                    host_pattern: pattern,
                    key: key.clone(),
                });
            }
        }
        let chosen = preferred_key(presented);
        let expected = matching_host
            .iter()
            .find(|e| e.key.key_type == chosen.key_type)
            .unwrap_or(&matching_host[0])
            .key
            .clone();
        Ok(TrustDecision::Changed {
            host_pattern: pattern,
            expected,
            presented: chosen.clone(),
        })
    }

    /// Pin an unknown host key atomically into `ssh_known_hosts` (`0o600`).
    /// Refuses if a conflicting key is already pinned (caller must explicitly call `replace_key`).
    pub fn pin_key(
        &self,
        host: &str,
        port: u16,
        key: &HostPublicKey,
    ) -> Result<KnownHostEntry, TrustError> {
        let mut entries = self.load_entries()?;
        let pattern = canonical_host_pattern(host, port);
        if let Some(existing) = entries
            .iter()
            .find(|e| host_pattern_matches(&e.host_pattern, &pattern))
        {
            if existing.key.key_type == key.key_type && existing.key.key_base64 == key.key_base64 {
                return Ok(existing.clone());
            }
            return Err(TrustError::InvalidKey(format!(
                "refusing to overwrite existing pinned key {} for {pattern} without explicit replacement",
                existing.key.fingerprint
            )));
        }
        let entry = KnownHostEntry {
            host_pattern: pattern,
            key: key.clone(),
        };
        entries.push(entry.clone());
        self.write_entries(&entries)?;
        Ok(entry)
    }

    /// Explicitly replace all pinned keys for `(host, port)` with `key`.
    pub fn replace_key(
        &self,
        host: &str,
        port: u16,
        key: &HostPublicKey,
    ) -> Result<KnownHostEntry, TrustError> {
        let mut entries = self.load_entries()?;
        let pattern = canonical_host_pattern(host, port);
        entries.retain(|e| !host_pattern_matches(&e.host_pattern, &pattern));
        let entry = KnownHostEntry {
            host_pattern: pattern,
            key: key.clone(),
        };
        entries.push(entry.clone());
        self.write_entries(&entries)?;
        Ok(entry)
    }

    /// Remove all pinned keys for `(host, port)`.
    pub fn remove_host(&self, host: &str, port: u16) -> Result<bool, TrustError> {
        let mut entries = self.load_entries()?;
        let pattern = canonical_host_pattern(host, port);
        let before = entries.len();
        entries.retain(|e| !host_pattern_matches(&e.host_pattern, &pattern));
        if entries.len() == before {
            return Ok(false);
        }
        self.write_entries(&entries)?;
        Ok(true)
    }

    fn write_entries(&self, entries: &[KnownHostEntry]) -> Result<(), TrustError> {
        let mut out = String::new();
        for entry in entries {
            out.push_str(&entry.to_known_hosts_line());
            out.push('\n');
        }
        atomic_write_0600(&self.path, out.as_bytes()).map_err(|reason| {
            TrustError::StoreInaccessible {
                path: self.path.clone(),
                reason,
            }
        })
    }
}

/// Probe a remote SSH server's public host keys using literal-argv `ssh-keyscan`
/// with a strict timeout. Never modifies any file on disk.
pub fn probe_host_keys(host: &str, port: u16) -> Result<Vec<HostPublicKey>, TrustError> {
    crate::store::validate_hostname(host).map_err(TrustError::ProbeFailed)?;
    if port == 0 {
        return Err(TrustError::ProbeFailed("port must be non-zero".to_owned()));
    }
    let mut cmd = Command::new("ssh-keyscan");
    crate::no_window(&mut cmd);
    let mut child = cmd
        .args(["-T", "4", "-p", &port.to_string(), "--", host.trim()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| TrustError::ProbeFailed(format!("failed to start ssh-keyscan: {e}")))?;

    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if start.elapsed() > KEYSCAN_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(TrustError::ProbeFailed(format!(
                        "timed out probing host key for {}:{}",
                        host.trim(),
                        port
                    )));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(TrustError::ProbeFailed(e.to_string()));
            }
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|e| TrustError::ProbeFailed(e.to_string()))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut keys = Vec::new();
    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let _host_field = parts.next();
        let Some(key_type) = parts.next() else {
            continue;
        };
        let Some(key_b64) = parts.next() else {
            continue;
        };
        if let Ok(key) = HostPublicKey::from_parts(key_type, key_b64)
            && !keys.iter().any(|k: &HostPublicKey| {
                k.key_type == key.key_type && k.key_base64 == key.key_base64
            })
        {
            keys.push(key);
        }
    }
    if keys.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(TrustError::ProbeFailed(if stderr.is_empty() {
            format!("no SSH host keys returned by {}:{}", host.trim(), port)
        } else {
            stderr
        }));
    }
    Ok(keys)
}

fn parse_known_hosts(text: &str, path: &Path) -> Result<Vec<KnownHostEntry>, TrustError> {
    let mut out = Vec::new();
    for (idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 3 {
            return Err(TrustError::StoreDamaged {
                path: path.to_path_buf(),
                reason: format!("malformed entry on line {}", idx + 1),
            });
        }
        // Reject unsupported marker lines like @cert-authority / @revoked in managed store?
        // Actually validate standard 3-field format cleanly.
        let host_pattern = parts[0];
        if host_pattern.is_empty() || host_pattern.starts_with('@') {
            return Err(TrustError::StoreDamaged {
                path: path.to_path_buf(),
                reason: format!("unsupported entry syntax on line {}", idx + 1),
            });
        }
        let key = HostPublicKey::from_parts(parts[1], parts[2]).map_err(|e| {
            TrustError::StoreDamaged {
                path: path.to_path_buf(),
                reason: format!("invalid key on line {}: {e}", idx + 1),
            }
        })?;
        out.push(KnownHostEntry {
            host_pattern: host_pattern.to_owned(),
            key,
        });
    }
    Ok(out)
}

fn host_pattern_matches(entry_pattern: &str, canonical_target: &str) -> bool {
    entry_pattern
        .split(',')
        .any(|part| part.trim().eq_ignore_ascii_case(canonical_target))
}

fn preferred_key(keys: &[HostPublicKey]) -> &HostPublicKey {
    keys.iter()
        .find(|k| k.key_type == "ssh-ed25519")
        .or_else(|| keys.iter().find(|k| k.key_type.starts_with("ecdsa-sha2-")))
        .unwrap_or(&keys[0])
}
