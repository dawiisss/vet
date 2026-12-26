//! OS keyring integration (`com.vet.app.native`), redacted in-memory secrets,
//! and one-shot temporary credential prompts bound to host profile fingerprints.
//!
//! Secrets are never serialized to disk, passed on command-line arguments, or
//! emitted in `Debug` / `Display` logs.

use std::{
    collections::HashMap,
    env, fmt, fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
};

/// Keyring service identifier for Vet.
pub const KEYRING_SERVICE: &str = "com.vet.app";

/// Kind of SSH secret stored in the OS keyring or prompted temporarily.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SecretKind {
    Password,
    Passphrase,
}

impl SecretKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::Passphrase => "passphrase",
        }
    }

    pub fn account_key(self, host_id: &str) -> String {
        format!("{host_id}:{}", self.as_str())
    }
}

/// Redacted secret buffer that wipes its bytes in safe Rust when dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(Vec<u8>);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into().into_bytes())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Drop for SecretString {
    fn drop(&mut self) {
        self.0.fill(0);
        self.0.clear();
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl fmt::Display for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyringError {
    Unavailable(String),
    Locked(String),
    NotFound,
    InvalidInput(String),
    Failed(String),
}

impl fmt::Display for KeyringError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(msg) => write!(f, "OS keyring unavailable: {msg}"),
            Self::Locked(msg) => write!(f, "OS keyring is locked: {msg}"),
            Self::NotFound => write!(f, "No secret stored in OS keyring"),
            Self::InvalidInput(msg) => write!(f, "Invalid keyring request: {msg}"),
            Self::Failed(msg) => write!(f, "OS keyring operation failed: {msg}"),
        }
    }
}

impl std::error::Error for KeyringError {}

pub trait KeyringBackend: Send + Sync {
    fn service_name(&self) -> &str {
        KEYRING_SERVICE
    }

    fn store(
        &self,
        host_id: &str,
        kind: SecretKind,
        secret: &SecretString,
    ) -> Result<(), KeyringError>;

    fn lookup(&self, host_id: &str, kind: SecretKind) -> Result<SecretString, KeyringError>;

    fn delete(&self, host_id: &str, kind: SecretKind) -> Result<(), KeyringError>;
}

/// Return the default OS keyring backend for the current platform:
/// - Windows: DPAPI-protected per-user secret store (`WindowsKeyring`)
/// - Unix/Linux: Freedesktop Secret Service (`SecretToolKeyring`)
pub fn default_keyring() -> Arc<dyn KeyringBackend> {
    #[cfg(windows)]
    {
        Arc::new(WindowsKeyring::new())
    }
    #[cfg(not(windows))]
    {
        Arc::new(SecretToolKeyring::new())
    }
}

/// Windows per-user DPAPI keyring adapter backed by PowerShell `ConvertFrom-SecureString`
/// / `ConvertTo-SecureString` (protected by the logged-in Windows user's DPAPI key).
/// Passes secrets strictly over `stdin`/`stdout` (never argv, env, or logs) and never
/// writes plaintext secrets to disk.
#[derive(Clone, Debug)]
pub struct WindowsKeyring {
    service: String,
    store_dir: Option<PathBuf>,
}

impl Default for WindowsKeyring {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowsKeyring {
    pub fn new() -> Self {
        let store_dir = env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::home_dir().map(|h| h.join("AppData").join("Local")))
            .map(|base| base.join("vet").join("keyring"));
        Self {
            service: KEYRING_SERVICE.to_owned(),
            store_dir,
        }
    }

    pub fn with_dir(dir: PathBuf) -> Self {
        Self {
            service: KEYRING_SERVICE.to_owned(),
            store_dir: Some(dir),
        }
    }

    fn blob_path(&self, host_id: &str, kind: SecretKind) -> Result<PathBuf, KeyringError> {
        SecretToolKeyring::validate_host_id(host_id)?;
        let dir = self.store_dir.as_ref().ok_or_else(|| {
            KeyringError::Unavailable("LOCALAPPDATA directory is unavailable".to_owned())
        })?;
        // Hash service+account into a deterministic safe filename so host_id chars never break Windows paths.
        let key_id = format!("{}:{}", self.service, kind.account_key(host_id));
        let digest = crate::crypto::sha256_hex(key_id.as_bytes());
        Ok(dir.join(format!("{digest}.dpapi")))
    }
}

impl KeyringBackend for WindowsKeyring {
    fn service_name(&self) -> &str {
        &self.service
    }

    fn store(
        &self,
        host_id: &str,
        kind: SecretKind,
        secret: &SecretString,
    ) -> Result<(), KeyringError> {
        if secret.is_empty() {
            return Err(KeyringError::InvalidInput(
                "cannot store an empty secret".to_owned(),
            ));
        }
        let path = self.blob_path(host_id, kind)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| KeyringError::Failed(e.to_string()))?;
        }
        #[cfg(not(windows))]
        {
            let _ = path;
            Err(KeyringError::Unavailable(
                "Windows DPAPI keyring is only available on Windows".to_owned(),
            ))
        }
        #[cfg(windows)]
        {
            let script = concat!(
                "$raw = [Console]::In.ReadToEnd(); ",
                "if ([string]::IsNullOrEmpty($raw)) { exit 2 }; ",
                "$sec = ConvertTo-SecureString -String $raw -AsPlainText -Force; ",
                "$enc = ConvertFrom-SecureString -SecureString $sec; ",
                "[Console]::Out.Write($enc)"
            );
            let mut cmd = Command::new("powershell");
            crate::no_window(&mut cmd);
            let mut child = cmd
                .args(["-NoProfile", "-NonInteractive", "-Command", script])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| KeyringError::Unavailable(format!("powershell unavailable: {e}")))?;
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(secret.as_bytes()).map_err(|e| {
                    KeyringError::Failed(format!("failed writing secret to stdin: {e}"))
                })?;
            }
            let output = child
                .wait_with_output()
                .map_err(|e| KeyringError::Failed(e.to_string()))?;
            if !output.status.success() {
                let err = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                return Err(KeyringError::Failed(if err.is_empty() {
                    "DPAPI encryption failed".to_owned()
                } else {
                    err
                }));
            }
            let enc = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if enc.is_empty() {
                return Err(KeyringError::Failed(
                    "DPAPI returned empty ciphertext".to_owned(),
                ));
            }
            fs::write(&path, enc.as_bytes()).map_err(|e| KeyringError::Failed(e.to_string()))?;
            Ok(())
        }
    }

    fn lookup(&self, host_id: &str, kind: SecretKind) -> Result<SecretString, KeyringError> {
        let path = self.blob_path(host_id, kind)?;
        let enc = match fs::read_to_string(&path) {
            Ok(s) if !s.trim().is_empty() => s,
            Ok(_) => return Err(KeyringError::NotFound),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(KeyringError::NotFound);
            }
            Err(e) => return Err(KeyringError::Failed(e.to_string())),
        };
        #[cfg(not(windows))]
        {
            let _ = enc;
            Err(KeyringError::Unavailable(
                "Windows DPAPI keyring is only available on Windows".to_owned(),
            ))
        }
        #[cfg(windows)]
        {
            let script = concat!(
                "$enc = [Console]::In.ReadToEnd().Trim(); ",
                "$sec = ConvertTo-SecureString -String $enc; ",
                "$ptr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($sec); ",
                "try { [Console]::Out.Write([Runtime.InteropServices.Marshal]::PtrToStringBSTR($ptr)) } ",
                "finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($ptr) }"
            );
            let mut cmd = Command::new("powershell");
            crate::no_window(&mut cmd);
            let mut child = cmd
                .args(["-NoProfile", "-NonInteractive", "-Command", script])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| KeyringError::Unavailable(format!("powershell unavailable: {e}")))?;
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(enc.as_bytes());
            }
            let output = child
                .wait_with_output()
                .map_err(|e| KeyringError::Failed(e.to_string()))?;
            if !output.status.success() {
                let err = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                return Err(KeyringError::Failed(if err.is_empty() {
                    "DPAPI decryption failed".to_owned()
                } else {
                    err
                }));
            }
            let raw = output.stdout;
            if raw.is_empty() {
                return Err(KeyringError::NotFound);
            }
            Ok(SecretString(raw))
        }
    }

    fn delete(&self, host_id: &str, kind: SecretKind) -> Result<(), KeyringError> {
        let path = self.blob_path(host_id, kind)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(KeyringError::Failed(e.to_string())),
        }
    }
}

/// Linux Freedesktop Secret Service adapter backed by `secret-tool`.
/// Passes secrets strictly over `stdin` (never argv, env, or logs) and never
/// falls back to plaintext disk storage when the keyring is unavailable or locked.
#[derive(Clone, Debug)]
pub struct SecretToolKeyring {
    service: String,
    binary: String,
}

impl Default for SecretToolKeyring {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretToolKeyring {
    pub fn new() -> Self {
        Self {
            service: KEYRING_SERVICE.to_owned(),
            binary: "secret-tool".to_owned(),
        }
    }

    pub fn with_binary(binary: impl Into<String>) -> Self {
        Self {
            service: KEYRING_SERVICE.to_owned(),
            binary: binary.into(),
        }
    }

    fn require_dbus(&self) -> Result<(), KeyringError> {
        if env::var_os("DBUS_SESSION_BUS_ADDRESS")
            .filter(|v| !v.is_empty())
            .is_none()
        {
            return Err(KeyringError::Unavailable(
                "DBUS_SESSION_BUS_ADDRESS is not set".to_owned(),
            ));
        }
        Ok(())
    }

    fn validate_host_id(host_id: &str) -> Result<(), KeyringError> {
        if host_id.trim().is_empty() || host_id.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(KeyringError::InvalidInput("invalid host id".to_owned()));
        }
        Ok(())
    }
}

impl KeyringBackend for SecretToolKeyring {
    fn service_name(&self) -> &str {
        &self.service
    }

    fn store(
        &self,
        host_id: &str,
        kind: SecretKind,
        secret: &SecretString,
    ) -> Result<(), KeyringError> {
        Self::validate_host_id(host_id)?;
        if secret.is_empty() {
            return Err(KeyringError::InvalidInput(
                "cannot store an empty secret".to_owned(),
            ));
        }
        self.require_dbus()?;
        let account = kind.account_key(host_id);
        let label = format!("Vet SSH {} ({host_id})", kind.as_str());
        let mut child = Command::new(&self.binary)
            .args([
                "store",
                "--label",
                &label,
                "service",
                &self.service,
                "account",
                &account,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(classify_spawn_error)?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(secret.as_bytes()).map_err(|e| {
                KeyringError::Failed(format!("failed writing secret to stdin: {e}"))
            })?;
        }
        let output = child
            .wait_with_output()
            .map_err(|e| KeyringError::Failed(e.to_string()))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(classify_stderr(&String::from_utf8_lossy(&output.stderr)))
        }
    }

    fn lookup(&self, host_id: &str, kind: SecretKind) -> Result<SecretString, KeyringError> {
        Self::validate_host_id(host_id)?;
        self.require_dbus()?;
        let account = kind.account_key(host_id);
        let output = Command::new(&self.binary)
            .args(["lookup", "service", &self.service, "account", &account])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(classify_spawn_error)?;
        if output.status.success() {
            let mut raw = output.stdout;
            while matches!(raw.last(), Some(b'\n' | b'\r')) {
                raw.pop();
            }
            if raw.is_empty() {
                return Err(KeyringError::NotFound);
            }
            return Ok(SecretString(raw));
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.trim().is_empty() {
            return Err(KeyringError::NotFound);
        }
        Err(classify_stderr(&stderr))
    }

    fn delete(&self, host_id: &str, kind: SecretKind) -> Result<(), KeyringError> {
        Self::validate_host_id(host_id)?;
        self.require_dbus()?;
        let account = kind.account_key(host_id);
        let output = Command::new(&self.binary)
            .args(["clear", "service", &self.service, "account", &account])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .map_err(classify_spawn_error)?;
        if output.status.success() {
            Ok(())
        } else {
            Err(classify_stderr(&String::from_utf8_lossy(&output.stderr)))
        }
    }
}

fn classify_spawn_error(err: std::io::Error) -> KeyringError {
    if err.kind() == std::io::ErrorKind::NotFound {
        KeyringError::Unavailable("secret-tool is not installed".to_owned())
    } else {
        KeyringError::Unavailable(err.to_string())
    }
}

fn classify_stderr(stderr: &str) -> KeyringError {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("locked") || lower.contains("unlock") || lower.contains("dismissed") {
        KeyringError::Locked(stderr.trim().to_owned())
    } else if lower.contains("dbus")
        || lower.contains("secret service")
        || lower.contains("cannot autolaunch")
        || lower.contains("no such interface")
        || lower.contains("serviceunknown")
    {
        KeyringError::Unavailable(stderr.trim().to_owned())
    } else {
        KeyringError::Failed(stderr.trim().to_owned())
    }
}

/// In-memory keyring backend for deterministic testing (including locked/unavailable modes).
#[derive(Default)]
pub struct MemoryKeyring {
    state: Mutex<MemoryKeyringState>,
}

#[derive(Default)]
struct MemoryKeyringState {
    items: HashMap<(String, SecretKind), SecretString>,
    locked: bool,
    unavailable: bool,
}

impl MemoryKeyring {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_locked(&self, locked: bool) {
        self.state.lock().expect("keyring lock").locked = locked;
    }

    pub fn set_unavailable(&self, unavailable: bool) {
        self.state.lock().expect("keyring lock").unavailable = unavailable;
    }
}

impl KeyringBackend for MemoryKeyring {
    fn store(
        &self,
        host_id: &str,
        kind: SecretKind,
        secret: &SecretString,
    ) -> Result<(), KeyringError> {
        let mut st = self.state.lock().expect("keyring lock");
        if st.unavailable {
            return Err(KeyringError::Unavailable("keyring unavailable".to_owned()));
        }
        if st.locked {
            return Err(KeyringError::Locked("keyring locked".to_owned()));
        }
        if secret.is_empty() {
            return Err(KeyringError::InvalidInput("empty secret".to_owned()));
        }
        st.items.insert((host_id.to_owned(), kind), secret.clone());
        Ok(())
    }

    fn lookup(&self, host_id: &str, kind: SecretKind) -> Result<SecretString, KeyringError> {
        let st = self.state.lock().expect("keyring lock");
        if st.unavailable {
            return Err(KeyringError::Unavailable("keyring unavailable".to_owned()));
        }
        if st.locked {
            return Err(KeyringError::Locked("keyring locked".to_owned()));
        }
        st.items
            .get(&(host_id.to_owned(), kind))
            .cloned()
            .ok_or(KeyringError::NotFound)
    }

    fn delete(&self, host_id: &str, kind: SecretKind) -> Result<(), KeyringError> {
        let mut st = self.state.lock().expect("keyring lock");
        if st.unavailable {
            return Err(KeyringError::Unavailable("keyring unavailable".to_owned()));
        }
        if st.locked {
            return Err(KeyringError::Locked("keyring locked".to_owned()));
        }
        st.items.remove(&(host_id.to_owned(), kind));
        Ok(())
    }
}

/// One-shot prompted password/passphrase store bound to a specific host profile
/// fingerprint. Each secret is consumed on a single connection attempt and
/// rejected if the profile changed before consumption.
#[derive(Default)]
pub struct TemporarySecretStore {
    entries: Mutex<HashMap<(String, SecretKind), StagedSecret>>,
}

struct StagedSecret {
    profile_fingerprint: String,
    secret: SecretString,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StalePromptError {
    pub host_id: String,
}

impl fmt::Display for StalePromptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Prompted credential for '{}' is stale because the host profile changed",
            self.host_id
        )
    }
}

impl std::error::Error for StalePromptError {}

impl TemporarySecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn stage(
        &self,
        host_id: &str,
        profile_fingerprint: &str,
        kind: SecretKind,
        secret: SecretString,
    ) {
        let mut map = self.entries.lock().expect("temp secret lock");
        map.insert(
            (host_id.to_owned(), kind),
            StagedSecret {
                profile_fingerprint: profile_fingerprint.to_owned(),
                secret,
            },
        );
    }

    /// Consume the one-shot secret for `(host_id, kind)`.
    /// Returns `Err(StalePromptError)` if the host profile changed after the prompt.
    pub fn take(
        &self,
        host_id: &str,
        current_profile_fingerprint: &str,
        kind: SecretKind,
    ) -> Result<Option<SecretString>, StalePromptError> {
        let mut map = self.entries.lock().expect("temp secret lock");
        let Some(staged) = map.remove(&(host_id.to_owned(), kind)) else {
            return Ok(None);
        };
        if staged.profile_fingerprint != current_profile_fingerprint {
            return Err(StalePromptError {
                host_id: host_id.to_owned(),
            });
        }
        Ok(Some(staged.secret))
    }

    pub fn clear_host(&self, host_id: &str) {
        let mut map = self.entries.lock().expect("temp secret lock");
        map.retain(|(id, _), _| id != host_id);
    }
}
