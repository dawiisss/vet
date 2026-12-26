//! Pure-Rust SFTP v3 client over OpenSSH (`ssh -s -- <target> sftp`) with:
//! - Strict host-key enforcement (`StrictHostKeyChecking=yes` against Vet Native's managed store)
//! - Zero-disk-secret `SSH_ASKPASS` delivery over a `0o600` FIFO
//! - Connection-bound `connection_id` tracking and stale-write / late-callback rejection
//! - 10 MiB UTF-8 remote text editing limits
//! - Binary-safe streaming upload/download with progress, cancellation, conflict handling,
//!   and SHA-256 checksum verification

use crate::{
    crypto::Sha256,
    keyring::SecretString,
    store::{SshAuthType, SshHost, validate_ssh_host},
};
use std::{
    collections::HashMap,
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
};

/// Maximum UTF-8 remote text file size supported for preview/editing (10 MiB, matches Electron).
pub const MAX_REMOTE_FILE_BYTES: u64 = 10 * 1024 * 1024;
const PREVIEW_MAX_BYTES: usize = 64 * 1024;
const TRANSFER_CHUNK_BYTES: usize = 64 * 1024;
const MAX_SFTP_PACKET_BYTES: usize = 4 * 1024 * 1024;

// SFTP v3 packet types
const SSH_FXP_INIT: u8 = 1;
const SSH_FXP_VERSION: u8 = 2;
const SSH_FXP_OPEN: u8 = 3;
const SSH_FXP_CLOSE: u8 = 4;
const SSH_FXP_READ: u8 = 5;
const SSH_FXP_WRITE: u8 = 6;
const SSH_FXP_LSTAT: u8 = 7;
const SSH_FXP_OPENDIR: u8 = 11;
const SSH_FXP_READDIR: u8 = 12;
const SSH_FXP_REMOVE: u8 = 13;
const SSH_FXP_REALPATH: u8 = 16;
const SSH_FXP_STAT: u8 = 17;
const SSH_FXP_STATUS: u8 = 101;
const SSH_FXP_HANDLE: u8 = 102;
const SSH_FXP_DATA: u8 = 103;
const SSH_FXP_NAME: u8 = 104;
const SSH_FXP_ATTRS: u8 = 105;

// SFTP v3 open flags
const SSH_FXF_READ: u32 = 0x0000_0001;
const SSH_FXF_WRITE: u32 = 0x0000_0002;
const SSH_FXF_CREAT: u32 = 0x0000_0008;
const SSH_FXF_TRUNC: u32 = 0x0000_0010;
const SSH_FXF_EXCL: u32 = 0x0000_0020;

// SFTP v3 status codes
const SSH_FX_OK: u32 = 0;
const SSH_FX_EOF: u32 = 1;
const SSH_FX_NO_SUCH_FILE: u32 = 2;
const SSH_FX_PERMISSION_DENIED: u32 = 3;

// SFTP v3 attribute flags
const SSH_FILEXFER_ATTR_SIZE: u32 = 0x0000_0001;
const SSH_FILEXFER_ATTR_UIDGID: u32 = 0x0000_0002;
const SSH_FILEXFER_ATTR_PERMISSIONS: u32 = 0x0000_0004;
const SSH_FILEXFER_ATTR_ACMODTIME: u32 = 0x0000_0008;
const SSH_FILEXFER_ATTR_EXTENDED: u32 = 0x8000_0000;

static ASKPASS_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteError {
    InvalidInput(String),
    HostKeyRejected(String),
    AuthFailed(String),
    ConnectionFailed(String),
    Disconnected(String),
    StaleConnection { expected: u64, actual: Option<u64> },
    NotFound(String),
    PermissionDenied(String),
    Conflict(String),
    TooLarge { path: String, bytes: u64 },
    BinaryFile(String),
    IsDirectory(String),
    Cancelled,
    ChecksumMismatch { expected: String, actual: String },
    Protocol(String),
    Io(String),
}

impl fmt::Display for RemoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(msg) => write!(f, "Invalid remote request: {msg}"),
            Self::HostKeyRejected(msg) => write!(f, "SSH host key rejected: {msg}"),
            Self::AuthFailed(msg) => write!(f, "SSH authentication failed: {msg}"),
            Self::ConnectionFailed(msg) => write!(f, "SSH connection failed: {msg}"),
            Self::Disconnected(msg) => write!(f, "SFTP session disconnected: {msg}"),
            Self::StaleConnection { expected, actual } => write!(
                f,
                "Refused stale remote operation (expected connection #{expected}, active is {})",
                actual.map_or_else(|| "none".to_owned(), |id| format!("#{id}"))
            ),
            Self::NotFound(path) => write!(f, "{path}: not found"),
            Self::PermissionDenied(path) => write!(f, "{path}: permission denied"),
            Self::Conflict(path) => write!(f, "{path}: destination already exists"),
            Self::TooLarge { path, bytes } => write!(
                f,
                "{path}: file is {bytes} bytes (limit {MAX_REMOTE_FILE_BYTES} bytes)"
            ),
            Self::BinaryFile(path) => write!(f, "{path}: file is binary or not valid UTF-8"),
            Self::IsDirectory(path) => write!(f, "{path}: path is a directory"),
            Self::Cancelled => write!(f, "Remote operation cancelled"),
            Self::ChecksumMismatch { expected, actual } => write!(
                f,
                "Transfer checksum verification failed (expected {expected}, got {actual})"
            ),
            Self::Protocol(msg) => write!(f, "SFTP protocol error: {msg}"),
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
        }
    }
}

impl std::error::Error for RemoteError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteAttrs {
    pub size: u64,
    pub permissions: u32,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub mtime: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteDirEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: u64,
    pub permissions: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteFilePreview {
    pub connection_id: u64,
    pub path: String,
    pub text: String,
    pub total_bytes: u64,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteFileContent {
    pub connection_id: u64,
    pub path: String,
    pub content: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictPolicy {
    FailIfExists,
    Overwrite,
    AutoRename,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransferProgress {
    pub bytes_done: u64,
    pub total_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransferReceipt {
    pub connection_id: u64,
    pub local_path: PathBuf,
    pub remote_path: String,
    pub bytes: u64,
    pub sha256_hex: String,
    pub verified: bool,
}

/// Zero-disk-secret one-shot `SSH_ASKPASS` bridge:
/// - On Unix: backed by a `0o600` FIFO + `/bin/sh` helper.
/// - On Windows: backed by a one-shot loopback `127.0.0.1` listener authenticated
///   with a per-invocation random token + `askpass.cmd` helper.
///
/// The secret bytes live only in memory and are streamed at most once; dropping
/// this guard wakes and tears down the background writer cleanly.
struct AskpassGuard {
    dir: PathBuf,
    script: PathBuf,
    #[cfg(unix)]
    fifo: PathBuf,
    #[cfg(windows)]
    port: u16,
    #[cfg(windows)]
    token: String,
    cancelled: Arc<AtomicBool>,
    writer: Option<JoinHandle<()>>,
}

impl AskpassGuard {
    #[cfg(unix)]
    fn start(runtime_dir: &Path, secret: SecretString) -> Result<Self, RemoteError> {
        let seq = ASKPASS_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = runtime_dir.join(format!("vet-askpass-{}-{seq}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| RemoteError::Io(e.to_string()))?;
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))
                .map_err(|e| RemoteError::Io(e.to_string()))?;
        }
        let fifo = dir.join("secret.fifo");
        let status = Command::new("mkfifo")
            .args(["-m", "600"])
            .arg(&fifo)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| RemoteError::Io(format!("failed to create askpass fifo: {e}")))?;
        if !status.success() {
            let _ = fs::remove_dir_all(&dir);
            return Err(RemoteError::Io("mkfifo failed".to_owned()));
        }

        let script = dir.join("askpass.sh");
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o700);
        }
        let mut f = opts
            .open(&script)
            .map_err(|e| RemoteError::Io(format!("failed to create askpass helper: {e}")))?;
        // Ensure askpass can deliver the secret at most once; subsequent retries
        // (e.g. wrong passphrase) exit 1 immediately instead of blocking.
        f.write_all(
            b"#!/bin/sh\nmkdir \"${VET_ASKPASS_FIFO}.once\" 2>/dev/null || exit 1\nexec cat \"$VET_ASKPASS_FIFO\"\n",
        )
        .map_err(|e| RemoteError::Io(e.to_string()))?;
        drop(f);

        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel_clone = Arc::clone(&cancelled);
        let fifo_clone = fifo.clone();
        let writer = thread::spawn(move || {
            if let Ok(mut w) = OpenOptions::new().write(true).open(&fifo_clone)
                && !cancel_clone.load(Ordering::Acquire)
            {
                let _ = w.write_all(secret.as_bytes());
                let _ = w.write_all(b"\n");
                let _ = w.flush();
            }
            drop(secret);
        });

        Ok(Self {
            dir,
            script,
            fifo,
            cancelled,
            writer: Some(writer),
        })
    }

    #[cfg(windows)]
    fn start(runtime_dir: &Path, secret: SecretString) -> Result<Self, RemoteError> {
        use std::io::BufRead;
        use std::net::TcpListener;
        use std::time::{SystemTime, UNIX_EPOCH};

        let seq = ASKPASS_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = runtime_dir.join(format!("vet-askpass-{}-{seq}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| RemoteError::Io(e.to_string()))?;

        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| RemoteError::Io(format!("failed to bind askpass socket: {e}")))?;
        let port = listener
            .local_addr()
            .map_err(|e| RemoteError::Io(e.to_string()))?
            .port();

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let token_seed = format!("{}-{seq}-{nanos}-{port}", std::process::id());
        let token = crate::crypto::sha256_hex(token_seed.as_bytes());

        let script = dir.join("askpass.cmd");
        let cmd_body = concat!(
            "@echo off\r\n",
            "powershell -NoProfile -NonInteractive -Command ",
            "\"$c = New-Object System.Net.Sockets.TcpClient('127.0.0.1', [int]$env:VET_ASKPASS_PORT); ",
            "$s = $c.GetStream(); ",
            "$w = New-Object System.IO.StreamWriter($s); $w.AutoFlush = $true; $w.WriteLine($env:VET_ASKPASS_TOKEN); ",
            "$r = New-Object System.IO.StreamReader($s); $line = $r.ReadLine(); $c.Close(); ",
            "if ($null -eq $line) { exit 1 }; [Console]::Out.WriteLine($line)\"\r\n"
        );
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&script)
            .map_err(|e| RemoteError::Io(format!("failed to create askpass helper: {e}")))?;
        f.write_all(cmd_body.as_bytes())
            .map_err(|e| RemoteError::Io(e.to_string()))?;
        drop(f);

        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel_clone = Arc::clone(&cancelled);
        let expected_token = token.clone();
        let writer = thread::spawn(move || {
            for incoming in listener.incoming() {
                if cancel_clone.load(Ordering::Acquire) {
                    break;
                }
                let Ok(mut stream) = incoming else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                let mut reader = io::BufReader::new(match stream.try_clone() {
                    Ok(s) => s,
                    Err(_) => continue,
                });
                let mut line = String::new();
                if reader.read_line(&mut line).is_ok() && line.trim() == expected_token {
                    let _ = stream.write_all(secret.as_bytes());
                    let _ = stream.write_all(b"\n");
                    let _ = stream.flush();
                    break;
                }
            }
            drop(secret);
        });

        Ok(Self {
            dir,
            script,
            port,
            token,
            cancelled,
            writer: Some(writer),
        })
    }

    fn apply_env(&self, cmd: &mut Command) {
        cmd.env("SSH_ASKPASS", &self.script);
        cmd.env("SSH_ASKPASS_REQUIRE", "force");
        cmd.env("DISPLAY", "vet-askpass");
        #[cfg(unix)]
        {
            cmd.env("VET_ASKPASS_FIFO", &self.fifo);
        }
        #[cfg(windows)]
        {
            cmd.env("VET_ASKPASS_PORT", self.port.to_string());
            cmd.env("VET_ASKPASS_TOKEN", &self.token);
        }
    }
}

impl Drop for AskpassGuard {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        #[cfg(unix)]
        let _wake = OpenOptions::new().read(true).write(true).open(&self.fifo);
        #[cfg(windows)]
        let _wake = std::net::TcpStream::connect(("127.0.0.1", self.port));
        if let Some(handle) = self.writer.take() {
            let _ = handle.join();
        }
        drop(_wake);
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Low-level SFTP v3 client attached to a single `ssh -s -- ... sftp` child process.
pub struct SftpClient {
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
    stderr_buf: Arc<Mutex<String>>,
    next_req_id: u32,
    _askpass: Option<AskpassGuard>,
}

impl SftpClient {
    /// Connect to `host` over OpenSSH's SFTP subsystem with strict host-key verification.
    pub fn connect(
        host: &SshHost,
        known_hosts_path: &Path,
        secret: Option<SecretString>,
        runtime_dir: &Path,
        home: Option<&Path>,
    ) -> Result<Self, RemoteError> {
        validate_ssh_host(host).map_err(RemoteError::InvalidInput)?;
        let mut cmd = Command::new("ssh");
        crate::no_window(&mut cmd);
        cmd.args([
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            &format!("UserKnownHostsFile={}", known_hosts_path.display()),
            "-o",
            crate::global_known_hosts_null_arg(),
            "-o",
            "ConnectTimeout=10",
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=3",
            "-p",
            &host.port.to_string(),
        ]);

        let askpass = if let Some(sec) = secret {
            let guard = AskpassGuard::start(runtime_dir, sec)?;
            cmd.args(["-o", "BatchMode=no", "-o", "NumberOfPasswordPrompts=1"]);
            guard.apply_env(&mut cmd);
            Some(guard)
        } else {
            cmd.args(["-o", "BatchMode=yes"]);
            None
        };

        match host.auth_type {
            SshAuthType::Key => {
                if let Some(key) = host.private_key_path.as_deref().map(str::trim)
                    && !key.is_empty()
                {
                    let expanded = match home {
                        Some(h) => crate::config::expand_tilde(key, h),
                        None => key.to_owned(),
                    };
                    cmd.args(["-o", "IdentitiesOnly=yes", "-i", &expanded]);
                }
            }
            SshAuthType::Agent => {
                cmd.args(["-o", "PasswordAuthentication=no"]);
            }
            SshAuthType::Password => {
                cmd.args(["-o", "PubkeyAuthentication=no"]);
            }
        }

        cmd.args([
            "-s",
            "--",
            &format!("{}@{}", host.username.trim(), host.host.trim()),
            "sftp",
        ]);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| RemoteError::ConnectionFailed(format!("failed to spawn ssh: {e}")))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| RemoteError::ConnectionFailed("missing ssh stdin".to_owned()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| RemoteError::ConnectionFailed("missing ssh stdout".to_owned()))?;
        let stderr = child.stderr.take();
        let stderr_buf = Arc::new(Mutex::new(String::new()));
        if let Some(mut err_pipe) = stderr {
            let buf_clone = Arc::clone(&stderr_buf);
            thread::spawn(move || {
                let mut chunk = [0u8; 1024];
                while let Ok(n) = err_pipe.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    let mut guard = buf_clone.lock().expect("stderr lock");
                    if guard.len() < 8192 {
                        guard.push_str(&String::from_utf8_lossy(&chunk[..n]));
                    }
                }
            });
        }

        let mut client = Self {
            child,
            stdin,
            stdout,
            stderr_buf,
            next_req_id: 1,
            _askpass: askpass,
        };
        client.handshake()?;
        // Secret was consumed during handshake; drop askpass guard immediately.
        client._askpass = None;
        Ok(client)
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn close(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn handshake(&mut self) -> Result<(), RemoteError> {
        let mut body = Vec::with_capacity(5);
        body.push(SSH_FXP_INIT);
        body.extend_from_slice(&3u32.to_be_bytes());
        self.write_packet(&body)
            .map_err(|e| self.classify_io_err(e))?;
        let (pkt_type, payload) = self.read_packet().map_err(|e| self.classify_io_err(e))?;
        if pkt_type != SSH_FXP_VERSION || payload.len() < 4 {
            return Err(RemoteError::Protocol(format!(
                "expected SSH_FXP_VERSION, got packet type {pkt_type}"
            )));
        }
        Ok(())
    }

    fn classify_io_err(&mut self, err: io::Error) -> RemoteError {
        // Give stderr thread a tiny window to finish draining ssh's exit message.
        let _ = self.child.try_wait();
        thread::sleep(std::time::Duration::from_millis(30));
        let stderr = self
            .stderr_buf
            .lock()
            .expect("stderr lock")
            .trim()
            .to_owned();
        let lower = stderr.to_ascii_lowercase();
        if lower.contains("host key verification failed")
            || lower.contains("remote host identification has changed")
        {
            return RemoteError::HostKeyRejected(stderr);
        }
        if lower.contains("permission denied")
            || lower.contains("authentication failed")
            || lower.contains("too many authentication failures")
        {
            return RemoteError::AuthFailed(stderr);
        }
        if !stderr.is_empty() {
            return RemoteError::ConnectionFailed(stderr);
        }
        RemoteError::Disconnected(err.to_string())
    }

    fn alloc_id(&mut self) -> u32 {
        let id = self.next_req_id;
        self.next_req_id = self.next_req_id.wrapping_add(1);
        if self.next_req_id == 0 {
            self.next_req_id = 1;
        }
        id
    }

    fn write_packet(&mut self, body: &[u8]) -> io::Result<()> {
        let len = body.len() as u32;
        self.stdin.write_all(&len.to_be_bytes())?;
        self.stdin.write_all(body)?;
        self.stdin.flush()
    }

    fn read_packet(&mut self) -> io::Result<(u8, Vec<u8>)> {
        let mut len_buf = [0u8; 4];
        self.stdout.read_exact(&mut len_buf)?;
        let len = u32::from_be_bytes(len_buf) as usize;
        if len == 0 || len > MAX_SFTP_PACKET_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid SFTP packet size {len}"),
            ));
        }
        let mut raw = vec![0u8; len];
        self.stdout.read_exact(&mut raw)?;
        let pkt_type = raw[0];
        let payload = raw.split_off(1);
        Ok((pkt_type, payload))
    }

    fn request(&mut self, pkt_type: u8, payload: &[u8]) -> Result<(u8, Vec<u8>), RemoteError> {
        let req_id = self.alloc_id();
        let mut body = Vec::with_capacity(5 + payload.len());
        body.push(pkt_type);
        body.extend_from_slice(&req_id.to_be_bytes());
        body.extend_from_slice(payload);
        self.write_packet(&body)
            .map_err(|e| self.classify_io_err(e))?;
        let (reply_type, reply) = self.read_packet().map_err(|e| self.classify_io_err(e))?;
        if reply.len() < 4 {
            return Err(RemoteError::Protocol("short SFTP reply packet".to_owned()));
        }
        let got_id = u32::from_be_bytes([reply[0], reply[1], reply[2], reply[3]]);
        if got_id != req_id {
            return Err(RemoteError::Protocol(format!(
                "SFTP request id mismatch (expected {req_id}, got {got_id})"
            )));
        }
        Ok((reply_type, reply[4..].to_vec()))
    }

    pub fn realpath(&mut self, path: &str) -> Result<String, RemoteError> {
        let mut p = Vec::new();
        put_str(&mut p, path);
        let (ty, reply) = self.request(SSH_FXP_REALPATH, &p)?;
        match ty {
            SSH_FXP_NAME => {
                let mut r = Reader::new(&reply);
                let count = r.read_u32()?;
                if count == 0 {
                    return Err(RemoteError::NotFound(path.to_owned()));
                }
                r.read_str()
            }
            SSH_FXP_STATUS => Err(parse_status_err(&reply, path)),
            other => Err(RemoteError::Protocol(format!(
                "unexpected realpath reply type {other}"
            ))),
        }
    }

    pub fn stat(&mut self, path: &str) -> Result<RemoteAttrs, RemoteError> {
        self.stat_with(SSH_FXP_STAT, path)
    }

    pub fn lstat(&mut self, path: &str) -> Result<RemoteAttrs, RemoteError> {
        self.stat_with(SSH_FXP_LSTAT, path)
    }

    fn stat_with(&mut self, pkt_type: u8, path: &str) -> Result<RemoteAttrs, RemoteError> {
        let mut p = Vec::new();
        put_str(&mut p, path);
        let (ty, reply) = self.request(pkt_type, &p)?;
        match ty {
            SSH_FXP_ATTRS => {
                let mut r = Reader::new(&reply);
                parse_attrs(&mut r)
            }
            SSH_FXP_STATUS => Err(parse_status_err(&reply, path)),
            other => Err(RemoteError::Protocol(format!(
                "unexpected stat reply type {other}"
            ))),
        }
    }

    pub fn list_dir(
        &mut self,
        dir_path: &str,
        show_hidden: bool,
    ) -> Result<(String, Vec<RemoteDirEntry>), RemoteError> {
        let canonical = self.realpath(dir_path)?;
        let mut p = Vec::new();
        put_str(&mut p, &canonical);
        let (ty, reply) = self.request(SSH_FXP_OPENDIR, &p)?;
        let handle = match ty {
            SSH_FXP_HANDLE => Reader::new(&reply).read_bytes()?,
            SSH_FXP_STATUS => return Err(parse_status_err(&reply, &canonical)),
            other => {
                return Err(RemoteError::Protocol(format!(
                    "unexpected opendir reply type {other}"
                )));
            }
        };

        let mut raw_entries: Vec<(String, RemoteAttrs)> = Vec::new();
        let read_result: Result<(), RemoteError> = (|| {
            loop {
                let mut rp = Vec::new();
                put_bytes(&mut rp, &handle);
                let (rty, rreply) = self.request(SSH_FXP_READDIR, &rp)?;
                match rty {
                    SSH_FXP_NAME => {
                        let mut r = Reader::new(&rreply);
                        let count = r.read_u32()?;
                        for _ in 0..count {
                            let filename = r.read_str()?;
                            let _longname = r.read_str()?;
                            let attrs = parse_attrs(&mut r)?;
                            if filename == "." || filename == ".." {
                                continue;
                            }
                            if !show_hidden && filename.starts_with('.') {
                                continue;
                            }
                            raw_entries.push((filename, attrs));
                        }
                    }
                    SSH_FXP_STATUS => {
                        let code = parse_status_code(&rreply)?;
                        if code == SSH_FX_EOF {
                            break;
                        }
                        return Err(parse_status_err(&rreply, &canonical));
                    }
                    other => {
                        return Err(RemoteError::Protocol(format!(
                            "unexpected readdir reply type {other}"
                        )));
                    }
                }
            }
            Ok(())
        })();
        let _ = self.close_handle(&handle);
        read_result?;

        let mut entries = Vec::with_capacity(raw_entries.len());
        for (name, attrs) in raw_entries {
            let full_path = join_remote_path(&canonical, &name);
            let mut is_dir = attrs.is_dir;
            let mut size = attrs.size;
            if attrs.is_symlink
                && let Ok(target_attrs) = self.stat(&full_path)
            {
                is_dir = target_attrs.is_dir;
                size = target_attrs.size;
            }
            entries.push(RemoteDirEntry {
                name,
                path: full_path,
                is_dir,
                is_symlink: attrs.is_symlink,
                size,
                permissions: attrs.permissions,
            });
        }
        // Directories first, then case-insensitive alphabetical (matches local Workspace P01).
        entries.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| {
                    a.name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase())
                })
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok((canonical, entries))
    }

    pub fn preview_file(
        &mut self,
        remote_path: &str,
        connection_id: u64,
    ) -> Result<RemoteFilePreview, RemoteError> {
        let attrs = self.stat(remote_path)?;
        if attrs.is_dir {
            return Err(RemoteError::IsDirectory(remote_path.to_owned()));
        }
        if attrs.size > MAX_REMOTE_FILE_BYTES {
            return Err(RemoteError::TooLarge {
                path: remote_path.to_owned(),
                bytes: attrs.size,
            });
        }
        let handle = self.open_handle(remote_path, SSH_FXF_READ)?;
        let mut buf = Vec::with_capacity((attrs.size as usize).min(PREVIEW_MAX_BYTES));
        let mut offset = 0u64;
        let read_res: Result<(), RemoteError> = (|| {
            while buf.len() < PREVIEW_MAX_BYTES {
                let want = (PREVIEW_MAX_BYTES - buf.len()).min(TRANSFER_CHUNK_BYTES) as u32;
                match self.read_chunk(&handle, offset, want)? {
                    Some(chunk) if !chunk.is_empty() => {
                        offset += chunk.len() as u64;
                        buf.extend_from_slice(&chunk);
                    }
                    _ => break,
                }
            }
            Ok(())
        })();
        let _ = self.close_handle(&handle);
        read_res?;

        if buf.contains(&0) {
            return Err(RemoteError::BinaryFile(remote_path.to_owned()));
        }
        let truncated = attrs.size > buf.len() as u64;
        let text = match String::from_utf8(buf) {
            Ok(s) => s,
            Err(e) if truncated => {
                // Trim an incomplete trailing UTF-8 sequence when truncated on byte boundary.
                let valid_up_to = e.utf8_error().valid_up_to();
                let bytes = e.into_bytes();
                String::from_utf8(bytes[..valid_up_to].to_vec())
                    .map_err(|_| RemoteError::BinaryFile(remote_path.to_owned()))?
            }
            Err(_) => return Err(RemoteError::BinaryFile(remote_path.to_owned())),
        };
        Ok(RemoteFilePreview {
            connection_id,
            path: remote_path.to_owned(),
            text,
            total_bytes: attrs.size,
            truncated,
        })
    }

    pub fn read_text_file(
        &mut self,
        remote_path: &str,
        connection_id: u64,
    ) -> Result<RemoteFileContent, RemoteError> {
        let attrs = self.stat(remote_path)?;
        if attrs.is_dir {
            return Err(RemoteError::IsDirectory(remote_path.to_owned()));
        }
        if attrs.size > MAX_REMOTE_FILE_BYTES {
            return Err(RemoteError::TooLarge {
                path: remote_path.to_owned(),
                bytes: attrs.size,
            });
        }
        let handle = self.open_handle(remote_path, SSH_FXF_READ)?;
        let mut buf = Vec::with_capacity(attrs.size.min(MAX_REMOTE_FILE_BYTES) as usize);
        let mut offset = 0u64;
        let read_res: Result<(), RemoteError> = (|| {
            loop {
                match self.read_chunk(&handle, offset, TRANSFER_CHUNK_BYTES as u32)? {
                    Some(chunk) if !chunk.is_empty() => {
                        if buf.len() as u64 + chunk.len() as u64 > MAX_REMOTE_FILE_BYTES {
                            return Err(RemoteError::TooLarge {
                                path: remote_path.to_owned(),
                                bytes: buf.len() as u64 + chunk.len() as u64,
                            });
                        }
                        offset += chunk.len() as u64;
                        buf.extend_from_slice(&chunk);
                    }
                    _ => break,
                }
            }
            Ok(())
        })();
        let _ = self.close_handle(&handle);
        read_res?;

        if buf.contains(&0) {
            return Err(RemoteError::BinaryFile(remote_path.to_owned()));
        }
        let content =
            String::from_utf8(buf).map_err(|_| RemoteError::BinaryFile(remote_path.to_owned()))?;
        Ok(RemoteFileContent {
            connection_id,
            path: remote_path.to_owned(),
            content,
        })
    }

    pub fn write_text_file(&mut self, remote_path: &str, bytes: &[u8]) -> Result<(), RemoteError> {
        if bytes.len() as u64 > MAX_REMOTE_FILE_BYTES {
            return Err(RemoteError::TooLarge {
                path: remote_path.to_owned(),
                bytes: bytes.len() as u64,
            });
        }
        let handle =
            self.open_handle(remote_path, SSH_FXF_WRITE | SSH_FXF_CREAT | SSH_FXF_TRUNC)?;
        let write_res: Result<(), RemoteError> = (|| {
            let mut offset = 0usize;
            while offset < bytes.len() {
                let end = (offset + TRANSFER_CHUNK_BYTES).min(bytes.len());
                self.write_chunk(&handle, offset as u64, &bytes[offset..end])?;
                offset = end;
            }
            Ok(())
        })();
        let close_res = self.close_handle(&handle);
        write_res?;
        close_res
    }

    /// Binary-safe chunked upload with progress, cancellation, conflict policy,
    /// and post-transfer SHA-256 read-back verification.
    pub fn upload_file<F>(
        &mut self,
        connection_id: u64,
        local_path: &Path,
        remote_path: &str,
        conflict: ConflictPolicy,
        cancel: &AtomicBool,
        mut on_progress: F,
    ) -> Result<TransferReceipt, RemoteError>
    where
        F: FnMut(TransferProgress),
    {
        if cancel.load(Ordering::Acquire) {
            return Err(RemoteError::Cancelled);
        }
        let meta = fs::metadata(local_path).map_err(|e| RemoteError::Io(e.to_string()))?;
        if meta.is_dir() {
            return Err(RemoteError::IsDirectory(local_path.display().to_string()));
        }
        let total_bytes = meta.len();

        let (target_remote, open_flags, created_fresh) =
            self.resolve_remote_conflict(remote_path, conflict)?;
        let handle = self.open_handle(&target_remote, open_flags)?;

        let mut local_file = File::open(local_path).map_err(|e| RemoteError::Io(e.to_string()))?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; TRANSFER_CHUNK_BYTES];
        let mut bytes_done = 0u64;
        on_progress(TransferProgress {
            bytes_done: 0,
            total_bytes,
        });

        let transfer_res: Result<(), RemoteError> = (|| {
            loop {
                if cancel.load(Ordering::Acquire) {
                    return Err(RemoteError::Cancelled);
                }
                let n = local_file
                    .read(&mut buf)
                    .map_err(|e| RemoteError::Io(e.to_string()))?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                self.write_chunk(&handle, bytes_done, &buf[..n])?;
                bytes_done += n as u64;
                on_progress(TransferProgress {
                    bytes_done,
                    total_bytes,
                });
            }
            Ok(())
        })();
        let close_res = self.close_handle(&handle);
        if let Err(err) = transfer_res {
            if matches!(err, RemoteError::Cancelled) && created_fresh {
                let _ = self.remove(&target_remote);
            }
            return Err(err);
        }
        close_res?;

        let local_sha = hasher.finalize_hex();
        let remote_sha = self.hash_remote_file(&target_remote, cancel)?;
        if local_sha != remote_sha {
            return Err(RemoteError::ChecksumMismatch {
                expected: local_sha,
                actual: remote_sha,
            });
        }
        Ok(TransferReceipt {
            connection_id,
            local_path: local_path.to_path_buf(),
            remote_path: target_remote,
            bytes: bytes_done,
            sha256_hex: local_sha,
            verified: true,
        })
    }

    /// Binary-safe chunked download with progress, cancellation, conflict policy,
    /// and SHA-256 verification before atomic commit.
    pub fn download_file<F>(
        &mut self,
        connection_id: u64,
        remote_path: &str,
        local_path: &Path,
        conflict: ConflictPolicy,
        cancel: &AtomicBool,
        mut on_progress: F,
    ) -> Result<TransferReceipt, RemoteError>
    where
        F: FnMut(TransferProgress),
    {
        if cancel.load(Ordering::Acquire) {
            return Err(RemoteError::Cancelled);
        }
        let attrs = self.stat(remote_path)?;
        if attrs.is_dir {
            return Err(RemoteError::IsDirectory(remote_path.to_owned()));
        }
        let total_bytes = attrs.size;
        let target_local = resolve_local_conflict(local_path, conflict)?;
        let parent = target_local
            .parent()
            .ok_or_else(|| RemoteError::InvalidInput("local path has no parent".to_owned()))?;
        fs::create_dir_all(parent).map_err(|e| RemoteError::Io(e.to_string()))?;

        let tmp_name = format!(
            ".{}.vet-dl-{}-{}.tmp",
            target_local
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file"),
            std::process::id(),
            ASKPASS_SEQ.fetch_add(1, Ordering::Relaxed)
        );
        let tmp_path = parent.join(tmp_name);
        let mut tmp_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .map_err(|e| RemoteError::Io(e.to_string()))?;

        let handle = match self.open_handle(remote_path, SSH_FXF_READ) {
            Ok(h) => h,
            Err(e) => {
                drop(tmp_file);
                let _ = fs::remove_file(&tmp_path);
                return Err(e);
            }
        };

        let mut stream_hasher = Sha256::new();
        let mut bytes_done = 0u64;
        on_progress(TransferProgress {
            bytes_done: 0,
            total_bytes,
        });

        let dl_res: Result<(), RemoteError> = (|| {
            loop {
                if cancel.load(Ordering::Acquire) {
                    return Err(RemoteError::Cancelled);
                }
                match self.read_chunk(&handle, bytes_done, TRANSFER_CHUNK_BYTES as u32)? {
                    Some(chunk) if !chunk.is_empty() => {
                        stream_hasher.update(&chunk);
                        tmp_file
                            .write_all(&chunk)
                            .map_err(|e| RemoteError::Io(e.to_string()))?;
                        bytes_done += chunk.len() as u64;
                        on_progress(TransferProgress {
                            bytes_done,
                            total_bytes,
                        });
                    }
                    _ => break,
                }
            }
            tmp_file
                .sync_all()
                .map_err(|e| RemoteError::Io(e.to_string()))?;
            Ok(())
        })();
        let _ = self.close_handle(&handle);
        drop(tmp_file);

        if let Err(e) = dl_res {
            let _ = fs::remove_file(&tmp_path);
            return Err(e);
        }

        let stream_sha = stream_hasher.finalize_hex();
        // Re-read the committed temporary file and verify against the remote file hash.
        let disk_sha = match hash_local_file(&tmp_path) {
            Ok(h) => h,
            Err(e) => {
                let _ = fs::remove_file(&tmp_path);
                return Err(e);
            }
        };
        let remote_sha = match self.hash_remote_file(remote_path, cancel) {
            Ok(h) => h,
            Err(e) => {
                let _ = fs::remove_file(&tmp_path);
                return Err(e);
            }
        };
        if stream_sha != disk_sha || disk_sha != remote_sha {
            let _ = fs::remove_file(&tmp_path);
            return Err(RemoteError::ChecksumMismatch {
                expected: remote_sha,
                actual: disk_sha,
            });
        }
        if let Err(e) = fs::rename(&tmp_path, &target_local) {
            let _ = fs::remove_file(&tmp_path);
            return Err(RemoteError::Io(e.to_string()));
        }
        Ok(TransferReceipt {
            connection_id,
            local_path: target_local,
            remote_path: remote_path.to_owned(),
            bytes: bytes_done,
            sha256_hex: disk_sha,
            verified: true,
        })
    }

    pub fn remove(&mut self, remote_path: &str) -> Result<(), RemoteError> {
        let mut p = Vec::new();
        put_str(&mut p, remote_path);
        let (ty, reply) = self.request(SSH_FXP_REMOVE, &p)?;
        if ty == SSH_FXP_STATUS && parse_status_code(&reply)? == SSH_FX_OK {
            Ok(())
        } else if ty == SSH_FXP_STATUS {
            Err(parse_status_err(&reply, remote_path))
        } else {
            Err(RemoteError::Protocol(format!(
                "unexpected remove reply type {ty}"
            )))
        }
    }

    fn hash_remote_file(
        &mut self,
        remote_path: &str,
        cancel: &AtomicBool,
    ) -> Result<String, RemoteError> {
        let handle = self.open_handle(remote_path, SSH_FXF_READ)?;
        let mut hasher = Sha256::new();
        let mut offset = 0u64;
        let res: Result<(), RemoteError> = (|| {
            loop {
                if cancel.load(Ordering::Acquire) {
                    return Err(RemoteError::Cancelled);
                }
                match self.read_chunk(&handle, offset, TRANSFER_CHUNK_BYTES as u32)? {
                    Some(chunk) if !chunk.is_empty() => {
                        hasher.update(&chunk);
                        offset += chunk.len() as u64;
                    }
                    _ => break,
                }
            }
            Ok(())
        })();
        let _ = self.close_handle(&handle);
        res?;
        Ok(hasher.finalize_hex())
    }

    fn resolve_remote_conflict(
        &mut self,
        remote_path: &str,
        conflict: ConflictPolicy,
    ) -> Result<(String, u32, bool), RemoteError> {
        let exists = match self.stat(remote_path) {
            Ok(_) => true,
            Err(RemoteError::NotFound(_)) => false,
            Err(e) => return Err(e),
        };
        match conflict {
            ConflictPolicy::FailIfExists => {
                if exists {
                    return Err(RemoteError::Conflict(remote_path.to_owned()));
                }
                Ok((
                    remote_path.to_owned(),
                    SSH_FXF_WRITE | SSH_FXF_CREAT | SSH_FXF_EXCL,
                    true,
                ))
            }
            ConflictPolicy::Overwrite => Ok((
                remote_path.to_owned(),
                SSH_FXF_WRITE | SSH_FXF_CREAT | SSH_FXF_TRUNC,
                !exists,
            )),
            ConflictPolicy::AutoRename => {
                if !exists {
                    return Ok((
                        remote_path.to_owned(),
                        SSH_FXF_WRITE | SSH_FXF_CREAT | SSH_FXF_EXCL,
                        true,
                    ));
                }
                for n in 1..=999 {
                    let candidate = append_copy_suffix(remote_path, n);
                    match self.stat(&candidate) {
                        Ok(_) => continue,
                        Err(RemoteError::NotFound(_)) => {
                            return Ok((
                                candidate,
                                SSH_FXF_WRITE | SSH_FXF_CREAT | SSH_FXF_EXCL,
                                true,
                            ));
                        }
                        Err(e) => return Err(e),
                    }
                }
                Err(RemoteError::Conflict(remote_path.to_owned()))
            }
        }
    }

    fn open_handle(&mut self, remote_path: &str, flags: u32) -> Result<Vec<u8>, RemoteError> {
        let mut p = Vec::new();
        put_str(&mut p, remote_path);
        p.extend_from_slice(&flags.to_be_bytes());
        // Empty attrs (flags = 0)
        p.extend_from_slice(&0u32.to_be_bytes());
        let (ty, reply) = self.request(SSH_FXP_OPEN, &p)?;
        match ty {
            SSH_FXP_HANDLE => Reader::new(&reply).read_bytes(),
            SSH_FXP_STATUS => Err(parse_status_err(&reply, remote_path)),
            other => Err(RemoteError::Protocol(format!(
                "unexpected open reply type {other}"
            ))),
        }
    }

    fn read_chunk(
        &mut self,
        handle: &[u8],
        offset: u64,
        len: u32,
    ) -> Result<Option<Vec<u8>>, RemoteError> {
        let mut p = Vec::new();
        put_bytes(&mut p, handle);
        p.extend_from_slice(&offset.to_be_bytes());
        p.extend_from_slice(&len.to_be_bytes());
        let (ty, reply) = self.request(SSH_FXP_READ, &p)?;
        match ty {
            SSH_FXP_DATA => Ok(Some(Reader::new(&reply).read_bytes()?)),
            SSH_FXP_STATUS => {
                let code = parse_status_code(&reply)?;
                if code == SSH_FX_EOF {
                    Ok(None)
                } else {
                    Err(parse_status_err(&reply, "read"))
                }
            }
            other => Err(RemoteError::Protocol(format!(
                "unexpected read reply type {other}"
            ))),
        }
    }

    fn write_chunk(&mut self, handle: &[u8], offset: u64, data: &[u8]) -> Result<(), RemoteError> {
        let mut p = Vec::with_capacity(handle.len() + data.len() + 16);
        put_bytes(&mut p, handle);
        p.extend_from_slice(&offset.to_be_bytes());
        put_bytes(&mut p, data);
        let (ty, reply) = self.request(SSH_FXP_WRITE, &p)?;
        if ty == SSH_FXP_STATUS && parse_status_code(&reply)? == SSH_FX_OK {
            Ok(())
        } else if ty == SSH_FXP_STATUS {
            Err(parse_status_err(&reply, "write"))
        } else {
            Err(RemoteError::Protocol(format!(
                "unexpected write reply type {ty}"
            )))
        }
    }

    fn close_handle(&mut self, handle: &[u8]) -> Result<(), RemoteError> {
        let mut p = Vec::new();
        put_bytes(&mut p, handle);
        let (ty, reply) = self.request(SSH_FXP_CLOSE, &p)?;
        if ty == SSH_FXP_STATUS && parse_status_code(&reply)? == SSH_FX_OK {
            Ok(())
        } else if ty == SSH_FXP_STATUS {
            Err(parse_status_err(&reply, "close"))
        } else {
            Err(RemoteError::Protocol(format!(
                "unexpected close reply type {ty}"
            )))
        }
    }
}

impl Drop for SftpClient {
    fn drop(&mut self) {
        self.close();
    }
}

/// Manages active SFTP sessions by host ID with monotonic `connection_id`
/// identities, profile-change eviction, and in-flight disconnect cancellation.
pub struct SftpManager {
    next_conn_id: AtomicU64,
    inner: Mutex<SftpManagerState>,
}

#[derive(Default)]
struct SftpManagerState {
    active: HashMap<String, ActiveSession>,
    in_flight: HashMap<String, Vec<Arc<AtomicBool>>>,
}

#[derive(Clone)]
struct ActiveSession {
    connection_id: u64,
    profile_fingerprint: String,
    cancel: Arc<AtomicBool>,
    client: Arc<Mutex<SftpClient>>,
}

impl Default for SftpManager {
    fn default() -> Self {
        Self::new()
    }
}

impl SftpManager {
    pub fn new() -> Self {
        Self {
            next_conn_id: AtomicU64::new(1),
            inner: Mutex::new(SftpManagerState::default()),
        }
    }

    /// Return the current active `connection_id` for `host_id`, if any.
    pub fn active_connection_id(&self, host_id: &str) -> Option<u64> {
        let guard = self.inner.lock().expect("sftp manager lock");
        guard.active.get(host_id).map(|s| s.connection_id)
    }

    /// Ensure an active SFTP connection exists for `host`.
    /// - Reuses the existing connection if `profile_fingerprint` matches and the session is alive.
    /// - Evicts the old connection and allocates a new `connection_id` if the profile changed.
    /// - Cancels and drops the newly connected session if `disconnect`/`evict` occurred while
    ///   connection setup was in flight.
    pub fn ensure_connected(
        &self,
        host: &SshHost,
        known_hosts_path: &Path,
        secret: Option<SecretString>,
        runtime_dir: &Path,
        home: Option<&Path>,
    ) -> Result<u64, RemoteError> {
        let fp = host.profile_fingerprint();
        let existing = {
            let mut guard = self.inner.lock().expect("sftp manager lock");
            if let Some(sess) = guard.active.get(&host.id) {
                if sess.profile_fingerprint == fp {
                    Some(sess.clone())
                } else {
                    if let Some(old) = guard.active.remove(&host.id) {
                        old.cancel.store(true, Ordering::Release);
                    }
                    None
                }
            } else {
                None
            }
        };

        if let Some(sess) = existing {
            let alive = sess
                .client
                .lock()
                .map(|mut c| c.is_alive())
                .unwrap_or(false);
            if alive {
                return Ok(sess.connection_id);
            }
            let mut guard = self.inner.lock().expect("sftp manager lock");
            if guard
                .active
                .get(&host.id)
                .is_some_and(|s| s.connection_id == sess.connection_id)
            {
                guard.active.remove(&host.id);
            }
        }

        let in_flight_cancel = Arc::new(AtomicBool::new(false));
        {
            let mut guard = self.inner.lock().expect("sftp manager lock");
            guard
                .in_flight
                .entry(host.id.clone())
                .or_default()
                .push(Arc::clone(&in_flight_cancel));
        }

        let connected = SftpClient::connect(host, known_hosts_path, secret, runtime_dir, home);

        let mut guard = self.inner.lock().expect("sftp manager lock");
        if let Some(list) = guard.in_flight.get_mut(&host.id) {
            list.retain(|t| !Arc::ptr_eq(t, &in_flight_cancel));
            if list.is_empty() {
                guard.in_flight.remove(&host.id);
            }
        }

        if in_flight_cancel.load(Ordering::Acquire) {
            // Host was disconnected or deleted while connecting; drop late connection cleanly!
            drop(connected);
            return Err(RemoteError::Cancelled);
        }

        let client = connected?;
        let conn_id = self.next_conn_id.fetch_add(1, Ordering::Relaxed);
        if let Some(old) = guard.active.remove(&host.id) {
            old.cancel.store(true, Ordering::Release);
        }
        guard.active.insert(
            host.id.clone(),
            ActiveSession {
                connection_id: conn_id,
                profile_fingerprint: fp,
                cancel: Arc::new(AtomicBool::new(false)),
                client: Arc::new(Mutex::new(client)),
            },
        );
        Ok(conn_id)
    }

    /// Disconnect and evict both active and in-flight connections for `host_id`.
    pub fn disconnect(&self, host_id: &str) {
        let removed = {
            let mut guard = self.inner.lock().expect("sftp manager lock");
            if let Some(tokens) = guard.in_flight.remove(host_id) {
                for tok in tokens {
                    tok.store(true, Ordering::Release);
                }
            }
            guard.active.remove(host_id)
        };
        if let Some(sess) = removed {
            sess.cancel.store(true, Ordering::Release);
            if let Ok(mut client) = sess.client.try_lock() {
                client.close();
            }
        }
    }

    /// Disconnect all active and in-flight SFTP sessions (e.g. on app exit).
    pub fn disconnect_all(&self) {
        let host_ids: Vec<String> = {
            let guard = self.inner.lock().expect("sftp manager lock");
            guard
                .active
                .keys()
                .chain(guard.in_flight.keys())
                .cloned()
                .collect()
        };
        for id in host_ids {
            self.disconnect(&id);
        }
    }

    /// Register an external in-flight cancellation token (used when an async task
    /// begins connecting before calling `ensure_connected`).
    pub fn begin_in_flight(&self, host_id: &str) -> Arc<AtomicBool> {
        let tok = Arc::new(AtomicBool::new(false));
        let mut guard = self.inner.lock().expect("sftp manager lock");
        guard
            .in_flight
            .entry(host_id.to_owned())
            .or_default()
            .push(Arc::clone(&tok));
        tok
    }

    pub fn finish_in_flight(&self, host_id: &str, tok: &Arc<AtomicBool>) {
        let mut guard = self.inner.lock().expect("sftp manager lock");
        if let Some(list) = guard.in_flight.get_mut(host_id) {
            list.retain(|t| !Arc::ptr_eq(t, tok));
            if list.is_empty() {
                guard.in_flight.remove(host_id);
            }
        }
    }

    fn get_checked(
        &self,
        host_id: &str,
        expected_connection_id: Option<u64>,
    ) -> Result<ActiveSession, RemoteError> {
        let guard = self.inner.lock().expect("sftp manager lock");
        let sess = guard.active.get(host_id).cloned();
        match (sess, expected_connection_id) {
            (Some(s), None) => Ok(s),
            (Some(s), Some(expected)) if s.connection_id == expected => Ok(s),
            (Some(s), Some(expected)) => Err(RemoteError::StaleConnection {
                expected,
                actual: Some(s.connection_id),
            }),
            (None, Some(expected)) => Err(RemoteError::StaleConnection {
                expected,
                actual: None,
            }),
            (None, None) => Err(RemoteError::Disconnected(format!(
                "no active SFTP session for '{host_id}'"
            ))),
        }
    }

    pub fn remote_home(&self, host_id: &str) -> Result<(u64, String), RemoteError> {
        let sess = self.get_checked(host_id, None)?;
        let mut client = sess.client.lock().expect("sftp client lock");
        let home = client.realpath(".")?;
        Ok((sess.connection_id, home))
    }

    pub fn list_directory(
        &self,
        host_id: &str,
        expected_connection_id: Option<u64>,
        remote_path: &str,
        show_hidden: bool,
    ) -> Result<(u64, String, Vec<RemoteDirEntry>), RemoteError> {
        let sess = self.get_checked(host_id, expected_connection_id)?;
        let mut client = sess.client.lock().expect("sftp client lock");
        let (canonical, entries) = client.list_dir(remote_path, show_hidden)?;
        if sess.cancel.load(Ordering::Acquire) {
            return Err(RemoteError::Cancelled);
        }
        Ok((sess.connection_id, canonical, entries))
    }

    pub fn preview_file(
        &self,
        host_id: &str,
        expected_connection_id: Option<u64>,
        remote_path: &str,
    ) -> Result<RemoteFilePreview, RemoteError> {
        let sess = self.get_checked(host_id, expected_connection_id)?;
        let mut client = sess.client.lock().expect("sftp client lock");
        let preview = client.preview_file(remote_path, sess.connection_id)?;
        if sess.cancel.load(Ordering::Acquire) {
            return Err(RemoteError::Cancelled);
        }
        Ok(preview)
    }

    pub fn read_file(
        &self,
        host_id: &str,
        expected_connection_id: Option<u64>,
        remote_path: &str,
    ) -> Result<RemoteFileContent, RemoteError> {
        let sess = self.get_checked(host_id, expected_connection_id)?;
        let mut client = sess.client.lock().expect("sftp client lock");
        let content = client.read_text_file(remote_path, sess.connection_id)?;
        if sess.cancel.load(Ordering::Acquire) {
            return Err(RemoteError::Cancelled);
        }
        Ok(content)
    }

    /// Write a remote text file, strictly requiring `expected_connection_id` to
    /// match the currently active session for `host_id`.
    pub fn write_file(
        &self,
        host_id: &str,
        expected_connection_id: u64,
        remote_path: &str,
        bytes: &[u8],
    ) -> Result<(), RemoteError> {
        if bytes.len() as u64 > MAX_REMOTE_FILE_BYTES {
            return Err(RemoteError::TooLarge {
                path: remote_path.to_owned(),
                bytes: bytes.len() as u64,
            });
        }
        let sess = self.get_checked(host_id, Some(expected_connection_id))?;
        let mut client = sess.client.lock().expect("sftp client lock");
        // Re-check immediately before issuing the remote write.
        if sess.cancel.load(Ordering::Acquire)
            || self.active_connection_id(host_id) != Some(expected_connection_id)
        {
            return Err(RemoteError::StaleConnection {
                expected: expected_connection_id,
                actual: self.active_connection_id(host_id),
            });
        }
        client.write_text_file(remote_path, bytes)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upload_file<F>(
        &self,
        host_id: &str,
        expected_connection_id: u64,
        local_path: &Path,
        remote_path: &str,
        conflict: ConflictPolicy,
        cancel: &AtomicBool,
        mut on_progress: F,
    ) -> Result<TransferReceipt, RemoteError>
    where
        F: FnMut(TransferProgress),
    {
        let sess = self.get_checked(host_id, Some(expected_connection_id))?;
        let combined = CombinedCancel::new(cancel, &sess.cancel);
        let mut client = sess.client.lock().expect("sftp client lock");
        if combined.is_cancelled() {
            return Err(RemoteError::Cancelled);
        }
        client.upload_file(
            sess.connection_id,
            local_path,
            remote_path,
            conflict,
            combined.flag(),
            |p| {
                combined.sync();
                on_progress(p);
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn download_file<F>(
        &self,
        host_id: &str,
        expected_connection_id: u64,
        remote_path: &str,
        local_path: &Path,
        conflict: ConflictPolicy,
        cancel: &AtomicBool,
        mut on_progress: F,
    ) -> Result<TransferReceipt, RemoteError>
    where
        F: FnMut(TransferProgress),
    {
        let sess = self.get_checked(host_id, Some(expected_connection_id))?;
        let combined = CombinedCancel::new(cancel, &sess.cancel);
        let mut client = sess.client.lock().expect("sftp client lock");
        if combined.is_cancelled() {
            return Err(RemoteError::Cancelled);
        }
        client.download_file(
            sess.connection_id,
            remote_path,
            local_path,
            conflict,
            combined.flag(),
            |p| {
                combined.sync();
                on_progress(p);
            },
        )
    }
}

struct CombinedCancel<'a> {
    user: &'a AtomicBool,
    session: &'a AtomicBool,
    merged: AtomicBool,
}

impl<'a> CombinedCancel<'a> {
    fn new(user: &'a AtomicBool, session: &'a AtomicBool) -> Self {
        let merged =
            AtomicBool::new(user.load(Ordering::Acquire) || session.load(Ordering::Acquire));
        Self {
            user,
            session,
            merged,
        }
    }

    fn sync(&self) {
        if self.user.load(Ordering::Acquire) || self.session.load(Ordering::Acquire) {
            self.merged.store(true, Ordering::Release);
        }
    }

    fn is_cancelled(&self) -> bool {
        self.sync();
        self.merged.load(Ordering::Acquire)
    }

    fn flag(&self) -> &AtomicBool {
        &self.merged
    }
}

// ---------------------------------------------------------------------------
// Wire helpers & path helpers
// ---------------------------------------------------------------------------

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn read_u32(&mut self) -> Result<u32, RemoteError> {
        if self.pos + 4 > self.buf.len() {
            return Err(RemoteError::Protocol(
                "truncated u32 in SFTP packet".to_owned(),
            ));
        }
        let v = u32::from_be_bytes([
            self.buf[self.pos],
            self.buf[self.pos + 1],
            self.buf[self.pos + 2],
            self.buf[self.pos + 3],
        ]);
        self.pos += 4;
        Ok(v)
    }

    fn read_u64(&mut self) -> Result<u64, RemoteError> {
        if self.pos + 8 > self.buf.len() {
            return Err(RemoteError::Protocol(
                "truncated u64 in SFTP packet".to_owned(),
            ));
        }
        let v = u64::from_be_bytes([
            self.buf[self.pos],
            self.buf[self.pos + 1],
            self.buf[self.pos + 2],
            self.buf[self.pos + 3],
            self.buf[self.pos + 4],
            self.buf[self.pos + 5],
            self.buf[self.pos + 6],
            self.buf[self.pos + 7],
        ]);
        self.pos += 8;
        Ok(v)
    }

    fn read_bytes(&mut self) -> Result<Vec<u8>, RemoteError> {
        let len = self.read_u32()? as usize;
        if self.pos + len > self.buf.len() {
            return Err(RemoteError::Protocol(
                "truncated byte string in SFTP packet".to_owned(),
            ));
        }
        let out = self.buf[self.pos..self.pos + len].to_vec();
        self.pos += len;
        Ok(out)
    }

    fn read_str(&mut self) -> Result<String, RemoteError> {
        let bytes = self.read_bytes()?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

fn put_bytes(out: &mut Vec<u8>, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(data);
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    put_bytes(out, s.as_bytes());
}

fn parse_attrs(r: &mut Reader<'_>) -> Result<RemoteAttrs, RemoteError> {
    let flags = r.read_u32()?;
    let size = if flags & SSH_FILEXFER_ATTR_SIZE != 0 {
        r.read_u64()?
    } else {
        0
    };
    if flags & SSH_FILEXFER_ATTR_UIDGID != 0 {
        let _uid = r.read_u32()?;
        let _gid = r.read_u32()?;
    }
    let permissions = if flags & SSH_FILEXFER_ATTR_PERMISSIONS != 0 {
        r.read_u32()?
    } else {
        0
    };
    let mtime = if flags & SSH_FILEXFER_ATTR_ACMODTIME != 0 {
        let _atime = r.read_u32()?;
        r.read_u32()?
    } else {
        0
    };
    if flags & SSH_FILEXFER_ATTR_EXTENDED != 0 {
        let count = r.read_u32()?;
        for _ in 0..count {
            let _k = r.read_bytes()?;
            let _v = r.read_bytes()?;
        }
    }
    let file_type = permissions & 0o170_000;
    Ok(RemoteAttrs {
        size,
        permissions,
        is_dir: file_type == 0o040_000,
        is_symlink: file_type == 0o120_000,
        mtime,
    })
}

fn parse_status_code(reply: &[u8]) -> Result<u32, RemoteError> {
    let mut r = Reader::new(reply);
    r.read_u32()
}

fn parse_status_err(reply: &[u8], context: &str) -> RemoteError {
    let mut r = Reader::new(reply);
    let code = r.read_u32().unwrap_or(4);
    let msg = r.read_str().unwrap_or_default();
    match code {
        SSH_FX_NO_SUCH_FILE => RemoteError::NotFound(context.to_owned()),
        SSH_FX_PERMISSION_DENIED => RemoteError::PermissionDenied(context.to_owned()),
        _ => RemoteError::Protocol(if msg.is_empty() {
            format!("{context}: SFTP status {code}")
        } else {
            format!("{context}: {msg} (status {code})")
        }),
    }
}

pub fn join_remote_path(dir: &str, name: &str) -> String {
    if dir == "/" {
        format!("/{name}")
    } else {
        format!("{}/{}", dir.trim_end_matches('/'), name)
    }
}

pub fn parent_remote_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "/" {
        return "/".to_owned();
    }
    match trimmed.rfind('/') {
        Some(0) | None => "/".to_owned(),
        Some(idx) => trimmed[..idx].to_owned(),
    }
}

fn append_copy_suffix(path: &str, index: u32) -> String {
    let (dir, name) = match path.rfind('/') {
        Some(idx) => (&path[..=idx], &path[idx + 1..]),
        None => ("", path),
    };
    if let Some(dot) = name.rfind('.')
        && dot > 0
    {
        return format!("{dir}{} ({index}){}", &name[..dot], &name[dot..]);
    }
    format!("{dir}{name} ({index})")
}

fn resolve_local_conflict(path: &Path, conflict: ConflictPolicy) -> Result<PathBuf, RemoteError> {
    if !path.exists() {
        return Ok(path.to_path_buf());
    }
    match conflict {
        ConflictPolicy::FailIfExists => Err(RemoteError::Conflict(path.display().to_string())),
        ConflictPolicy::Overwrite => Ok(path.to_path_buf()),
        ConflictPolicy::AutoRename => {
            let parent = path.parent().unwrap_or_else(|| Path::new("."));
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("download");
            for n in 1..=999 {
                let candidate_name = append_copy_suffix(name, n);
                let candidate = parent.join(candidate_name);
                if !candidate.exists() {
                    return Ok(candidate);
                }
            }
            Err(RemoteError::Conflict(path.display().to_string()))
        }
    }
}

fn hash_local_file(path: &Path) -> Result<String, RemoteError> {
    let mut f = File::open(path).map_err(|e| RemoteError::Io(e.to_string()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; TRANSFER_CHUNK_BYTES];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| RemoteError::Io(e.to_string()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}
