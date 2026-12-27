//! Signed update manifest verification, staged digest checks,
//! package-managed install detection, and controlled restart gating.
//!
//! Uses OpenSSH Ed25519 signatures (`ssh-keygen -Y verify` under namespace
//! `com.vet.app.native.update`) and pure-Rust SHA-256 verification so zero
//! external crypto crates or `unsafe` code are required.

use std::{
    cmp::Ordering,
    fmt,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering as AtomicOrdering},
};

use vet_core::sha256::Sha256;

/// Update channel name for Vet releases.
pub const UPDATE_CHANNEL: &str = "stable";
/// OpenSSH `ssh-keygen -Y` signature namespace bound to Vet updates.
pub const UPDATE_SIGN_NAMESPACE: &str = "com.vet.app.update";
/// Current target platform string.
pub const CURRENT_PLATFORM: &str = std::env::consts::OS;
/// Current target architecture string.
pub const CURRENT_ARCH: &str = std::env::consts::ARCH;

const CHUNK_BYTES: usize = 64 * 1024;
const MAX_MANIFEST_BYTES: u64 = 128 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallMode {
    PackageManaged {
        manager: &'static str,
        instruction: String,
    },
    Standalone {
        binary_path: PathBuf,
    },
}

impl InstallMode {
    pub fn summary(&self) -> String {
        match self {
            Self::PackageManaged {
                manager,
                instruction,
            } => format!("Managed by {manager} · run `{instruction}`"),
            Self::Standalone { .. } => format!("Standalone ({UPDATE_CHANNEL} channel)"),
        }
    }
}

/// Detect whether the executable at `exe_path` belongs to a system package manager
/// (deb/rpm/pacman on Linux, winget/MSIX/Scoop on Windows) or is a standalone preview install.
pub fn detect_install_mode(exe_path: &Path) -> InstallMode {
    let s = exe_path.to_string_lossy();
    let lower = s.to_ascii_lowercase();
    if lower.contains("\\program files\\windowsapps\\") {
        return InstallMode::PackageManaged {
            manager: "winget",
            instruction: "winget upgrade Vet.Vet".to_owned(),
        };
    }
    if lower.contains("\\scoop\\apps\\") {
        return InstallMode::PackageManaged {
            manager: "scoop",
            instruction: "scoop update vet".to_owned(),
        };
    }
    if s.starts_with("/usr/bin/") || s.starts_with("/usr/lib/") {
        if Path::new("/var/lib/pacman").is_dir() {
            return InstallMode::PackageManaged {
                manager: "pacman",
                instruction: "sudo pacman -Syu vet".to_owned(),
            };
        }
        if Path::new("/var/lib/dpkg").is_dir() {
            return InstallMode::PackageManaged {
                manager: "apt",
                instruction: "sudo apt update && sudo apt upgrade vet".to_owned(),
            };
        }
        if Path::new("/var/lib/rpm").is_dir() {
            return InstallMode::PackageManaged {
                manager: "dnf",
                instruction: "sudo dnf upgrade vet".to_owned(),
            };
        }
        return InstallMode::PackageManaged {
            manager: "system package manager",
            instruction: "Upgrade vet through your OS package manager".to_owned(),
        };
    }
    InstallMode::Standalone {
        binary_path: exe_path.to_path_buf(),
    }
}

/// Signed preview update manifest bound to channel, platform, arch, version, and SHA-256 digest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateManifest {
    pub channel: String,
    pub platform: String,
    pub arch: String,
    pub version: String,
    pub artifact_name: String,
    pub sha256: String,
    pub release_notes: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateCheckOutcome {
    UpToDate {
        current_version: String,
    },
    UpdateAvailable {
        current_version: String,
        manifest: UpdateManifest,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StagedUpdate {
    pub version: String,
    pub staged_path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateError {
    MalformedManifest(String),
    BadSignature(String),
    TargetMismatch(String),
    DowngradeRejected { current: String, offered: String },
    DigestMismatch { expected: String, actual: String },
    Cancelled,
    DirtyEditorsBlockRestart,
    Io(String),
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedManifest(msg) => write!(f, "Malformed update manifest: {msg}"),
            Self::BadSignature(msg) => write!(f, "Update signature verification failed: {msg}"),
            Self::TargetMismatch(msg) => write!(f, "Update target mismatch: {msg}"),
            Self::DowngradeRejected { current, offered } => write!(
                f,
                "Refused update downgrade from {current} to older version {offered}"
            ),
            Self::DigestMismatch { expected, actual } => write!(
                f,
                "Staged update SHA-256 mismatch (expected {expected}, got {actual})"
            ),
            Self::Cancelled => write!(f, "Update download cancelled"),
            Self::DirtyEditorsBlockRestart => write!(
                f,
                "Save or close unsaved editors before restarting to apply update"
            ),
            Self::Io(msg) => write!(f, "Update I/O error: {msg}"),
        }
    }
}

impl std::error::Error for UpdateError {}

/// Parse a canonical `key=value` preview update manifest.
pub fn parse_update_manifest(text: &str) -> Result<UpdateManifest, UpdateError> {
    let mut channel = None;
    let mut platform = None;
    let mut arch = None;
    let mut version = None;
    let mut artifact_name = None;
    let mut sha256 = None;
    let mut notes = Vec::new();
    let mut in_notes = false;

    for raw in text.lines() {
        if in_notes {
            notes.push(raw);
            continue;
        }
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "---" {
            in_notes = true;
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(UpdateError::MalformedManifest(format!(
                "expected key=value, got '{line}'"
            )));
        };
        let val = v.trim().to_owned();
        match k.trim() {
            "channel" => channel = Some(val),
            "platform" => platform = Some(val),
            "arch" => arch = Some(val),
            "version" => version = Some(val),
            "artifact" => artifact_name = Some(val),
            "sha256" => sha256 = Some(val.to_ascii_lowercase()),
            "notes" => notes.push(v.trim()),
            other => {
                return Err(UpdateError::MalformedManifest(format!(
                    "unknown field '{other}'"
                )));
            }
        }
    }

    let channel =
        channel.ok_or_else(|| UpdateError::MalformedManifest("missing channel".into()))?;
    let platform =
        platform.ok_or_else(|| UpdateError::MalformedManifest("missing platform".into()))?;
    let arch = arch.ok_or_else(|| UpdateError::MalformedManifest("missing arch".into()))?;
    let version =
        version.ok_or_else(|| UpdateError::MalformedManifest("missing version".into()))?;
    let artifact_name =
        artifact_name.ok_or_else(|| UpdateError::MalformedManifest("missing artifact".into()))?;
    let sha256 = sha256.ok_or_else(|| UpdateError::MalformedManifest("missing sha256".into()))?;

    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(UpdateError::MalformedManifest(
            "sha256 must be 64 hex characters".to_owned(),
        ));
    }
    if artifact_name.is_empty()
        || artifact_name.contains('/')
        || artifact_name.contains('\\')
        || artifact_name.contains("..")
    {
        return Err(UpdateError::MalformedManifest(
            "artifact name must be a single safe filename".to_owned(),
        ));
    }
    parse_semver(&version)?;

    Ok(UpdateManifest {
        channel,
        platform,
        arch,
        version,
        artifact_name,
        sha256,
        release_notes: notes.join("\n").trim().to_owned(),
    })
}

/// Verify an OpenSSH Ed25519 detached signature (`ssh-keygen -Y verify`) over
/// `manifest_bytes`, then validate channel/platform/arch and semver ordering.
#[allow(clippy::too_many_arguments)]
pub fn verify_signed_manifest(
    manifest_bytes: &[u8],
    sig_path: &Path,
    allowed_signers_path: &Path,
    signer_identity: &str,
    current_version: &str,
    expected_channel: &str,
    expected_platform: &str,
    expected_arch: &str,
) -> Result<UpdateCheckOutcome, UpdateError> {
    if manifest_bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(UpdateError::MalformedManifest(
            "manifest exceeds 128 KiB limit".to_owned(),
        ));
    }
    verify_ssh_signature(
        manifest_bytes,
        sig_path,
        allowed_signers_path,
        signer_identity,
    )?;

    let text = std::str::from_utf8(manifest_bytes)
        .map_err(|_| UpdateError::MalformedManifest("manifest is not UTF-8".to_owned()))?;
    let manifest = parse_update_manifest(text)?;

    if manifest.channel != expected_channel {
        return Err(UpdateError::TargetMismatch(format!(
            "expected channel '{expected_channel}', got '{}'",
            manifest.channel
        )));
    }
    if manifest.platform != expected_platform || manifest.arch != expected_arch {
        return Err(UpdateError::TargetMismatch(format!(
            "expected {expected_platform}/{expected_arch}, got {}/{}",
            manifest.platform, manifest.arch
        )));
    }

    match compare_semver(current_version, &manifest.version)? {
        Ordering::Less => Ok(UpdateCheckOutcome::UpdateAvailable {
            current_version: current_version.to_owned(),
            manifest,
        }),
        Ordering::Equal => Ok(UpdateCheckOutcome::UpToDate {
            current_version: current_version.to_owned(),
        }),
        Ordering::Greater => Err(UpdateError::DowngradeRejected {
            current: current_version.to_owned(),
            offered: manifest.version,
        }),
    }
}

fn verify_ssh_signature(
    payload: &[u8],
    sig_path: &Path,
    allowed_signers_path: &Path,
    signer_identity: &str,
) -> Result<(), UpdateError> {
    if signer_identity.trim().is_empty() || signer_identity.starts_with('-') {
        return Err(UpdateError::BadSignature(
            "invalid signer identity".to_owned(),
        ));
    }
    let mut cmd = Command::new("ssh-keygen");
    crate::no_window(&mut cmd);
    let mut child = cmd
        .args([
            "-Y",
            "verify",
            "-f",
            &allowed_signers_path.display().to_string(),
            "-I",
            signer_identity,
            "-n",
            UPDATE_SIGN_NAMESPACE,
            "-s",
            &sig_path.display().to_string(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| UpdateError::BadSignature(format!("failed to spawn ssh-keygen: {e}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(payload);
    }
    let output = child
        .wait_with_output()
        .map_err(|e| UpdateError::BadSignature(e.to_string()))?;
    if output.status.success() {
        Ok(())
    } else {
        let msg = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(UpdateError::BadSignature(if msg.is_empty() {
            "signature did not verify".to_owned()
        } else {
            msg
        }))
    }
}

/// Stage an update artifact stream into `<stage_dir>/<artifact_name>` with progress,
/// mid-stream cancellation, and strict SHA-256 verification before atomic commit.
/// Any cancelled or corrupted partial artifact is deleted cleanly.
pub fn stage_update_artifact<R, F>(
    manifest: &UpdateManifest,
    mut source: R,
    stage_dir: &Path,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<StagedUpdate, UpdateError>
where
    R: Read,
    F: FnMut(u64),
{
    if cancel.load(AtomicOrdering::Acquire) {
        return Err(UpdateError::Cancelled);
    }
    fs::create_dir_all(stage_dir).map_err(|e| UpdateError::Io(e.to_string()))?;
    let final_path = stage_dir.join(&manifest.artifact_name);
    let tmp_path = stage_dir.join(format!(
        ".{}.part-{}",
        manifest.artifact_name,
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp_path);

    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp_path)
        .map_err(|e| UpdateError::Io(e.to_string()))?;

    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK_BYTES];
    let mut total = 0u64;

    let copy_res: Result<(), UpdateError> = (|| {
        loop {
            if cancel.load(AtomicOrdering::Acquire) {
                return Err(UpdateError::Cancelled);
            }
            let n = source
                .read(&mut buf)
                .map_err(|e| UpdateError::Io(e.to_string()))?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n])
                .map_err(|e| UpdateError::Io(e.to_string()))?;
            total += n as u64;
            on_progress(total);
        }
        out.sync_all().map_err(|e| UpdateError::Io(e.to_string()))
    })();
    drop(out);

    if let Err(err) = copy_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    let actual_sha = hasher.finalize_hex();
    if actual_sha != manifest.sha256 {
        let _ = fs::remove_file(&tmp_path);
        return Err(UpdateError::DigestMismatch {
            expected: manifest.sha256.clone(),
            actual: actual_sha,
        });
    }

    if let Err(e) = fs::rename(&tmp_path, &final_path) {
        // Windows `MoveFileEx` via `fs::rename` can fail if the destination already exists.
        if final_path.exists() {
            let _ = fs::remove_file(&final_path);
            if let Err(e2) = fs::rename(&tmp_path, &final_path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(UpdateError::Io(e2.to_string()));
            }
        } else {
            let _ = fs::remove_file(&tmp_path);
            return Err(UpdateError::Io(e.to_string()));
        }
    }

    Ok(StagedUpdate {
        version: manifest.version.clone(),
        staged_path: final_path,
        bytes: total,
        sha256: actual_sha,
    })
}

/// Gate controlled restart on unsaved editor state.
pub fn check_controlled_restart(has_dirty_editors: bool) -> Result<(), UpdateError> {
    if has_dirty_editors {
        Err(UpdateError::DirtyEditorsBlockRestart)
    } else {
        Ok(())
    }
}

/// Compute SHA-256 hex digest of a local file.
pub fn sha256_file_hex(path: &Path) -> Result<String, UpdateError> {
    let mut f = File::open(path).map_err(|e| UpdateError::Io(e.to_string()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK_BYTES];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| UpdateError::Io(e.to_string()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

/// Semver comparison supporting optional prerelease suffixes (`0.1.0-dev < 0.1.0-preview.1 < 0.1.0`).
pub fn compare_semver(a: &str, b: &str) -> Result<Ordering, UpdateError> {
    let pa = parse_semver(a)?;
    let pb = parse_semver(b)?;
    let core_ord = (pa.major, pa.minor, pa.patch).cmp(&(pb.major, pb.minor, pb.patch));
    if core_ord != Ordering::Equal {
        return Ok(core_ord);
    }
    Ok(match (&pa.pre, &pb.pre) {
        (None, None) => Ordering::Equal,
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (Some(sa), Some(sb)) => compare_prerelease(sa, sb),
    })
}

struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Option<String>,
}

fn parse_semver(raw: &str) -> Result<SemVer, UpdateError> {
    let trimmed = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    let no_build = trimmed.split('+').next().unwrap_or(trimmed);
    let (core, pre) = match no_build.split_once('-') {
        Some((c, p)) => (c, Some(p.to_owned())),
        None => (no_build, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return Err(UpdateError::MalformedManifest(format!(
            "invalid semver '{raw}'"
        )));
    }
    let major = parts[0]
        .parse::<u64>()
        .map_err(|_| UpdateError::MalformedManifest(format!("invalid semver '{raw}'")))?;
    let minor = parts[1]
        .parse::<u64>()
        .map_err(|_| UpdateError::MalformedManifest(format!("invalid semver '{raw}'")))?;
    let patch = parts[2]
        .parse::<u64>()
        .map_err(|_| UpdateError::MalformedManifest(format!("invalid semver '{raw}'")))?;
    Ok(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

fn compare_prerelease(a: &str, b: &str) -> Ordering {
    let pa: Vec<&str> = a.split('.').collect();
    let pb: Vec<&str> = b.split('.').collect();
    for (x, y) in pa.iter().zip(pb.iter()) {
        let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(nx), Ok(ny)) => nx.cmp(&ny),
            (Ok(_), Err(_)) => Ordering::Less,
            (Err(_), Ok(_)) => Ordering::Greater,
            (Err(_), Err(_)) => x.cmp(y),
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    pa.len().cmp(&pb.len())
}
