use std::{
    cmp::Ordering,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_DIR_ENTRIES: usize = 2000;
const MAX_PREVIEW_BYTES: usize = 64 * 1024;
const MAX_EDITOR_FILE_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceEntry {
    pub name: String,
    pub path: PathBuf,
    pub rel_path: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: u64,
    pub sensitive: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryListing {
    pub root: PathBuf,
    pub current: PathBuf,
    pub rel_dir: String,
    pub entries: Vec<WorkspaceEntry>,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilePreview {
    pub path: PathBuf,
    pub rel_path: String,
    pub text: String,
    pub total_bytes: u64,
    pub truncated: bool,
    pub is_binary: bool,
    pub sensitive: bool,
}

/// Check whether `path` targets a sensitive location (shell startup files, SSH keys,
/// or either Vet profile directory) that should be protected from accidental writes.
pub fn is_sensitive_path(path: &Path) -> bool {
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if matches!(
        file_name,
        ".bashrc"
            | ".bash_profile"
            | ".bash_login"
            | ".profile"
            | ".zshrc"
            | ".zprofile"
            | ".zshenv"
            | ".zlogin"
            | "config.fish"
            | "authorized_keys"
            | "known_hosts"
    ) {
        return true;
    }

    let comps: Vec<&str> = path
        .components()
        .filter_map(|c| c.as_os_str().to_str())
        .collect();
    for win in comps.windows(2) {
        if win[0] == ".ssh"
            && (win[1].starts_with("id_")
                || matches!(win[1], "config" | "authorized_keys" | "known_hosts"))
        {
            return true;
        }
        if win[0] == ".config" && matches!(win[1], "vet" | "Vet" | "vet-native") {
            return true;
        }
        if matches!(win[0], "share" | "state" | "cache")
            && matches!(win[1], "vet" | "Vet" | "vet-native")
        {
            return true;
        }
    }
    false
}

/// Resolve `target` strictly within canonical `root`, rejecting symlink escapes outside `root`.
fn resolve_inside_root(root: &Path, target: &Path) -> Result<(PathBuf, PathBuf), String> {
    let canon_root =
        fs::canonicalize(root).map_err(|e| format!("cannot access workspace root: {e}"))?;
    let canon_target = fs::canonicalize(target).map_err(|e| format!("cannot access path: {e}"))?;
    if !canon_target.starts_with(&canon_root) {
        return Err("path escapes workspace symlink boundary".to_owned());
    }
    Ok((canon_root, canon_target))
}

/// List a directory within `root`, enforcing symlink boundaries and sorting directories first.
pub fn list_directory(
    root: &Path,
    dir: &Path,
    show_hidden: bool,
) -> Result<DirectoryListing, String> {
    let (canon_root, canon_dir) = resolve_inside_root(root, dir)?;
    if !canon_dir.is_dir() {
        return Err("target path is not a directory".to_owned());
    }

    let read = fs::read_dir(&canon_dir).map_err(|e| format!("permission or read error: {e}"))?;
    let mut entries = Vec::new();
    let mut truncated = false;

    for item in read {
        let Ok(de) = item else {
            continue;
        };
        let name = de.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let path = de.path();
        let Ok(sym_meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let is_symlink = sym_meta.file_type().is_symlink();
        let (is_dir, size) = if is_symlink {
            match fs::canonicalize(&path) {
                Ok(resolved) if resolved.starts_with(&canon_root) => {
                    let target_meta = fs::metadata(&resolved).ok();
                    (
                        target_meta.as_ref().is_some_and(|m| m.is_dir()),
                        target_meta.map(|m| m.len()).unwrap_or(0),
                    )
                }
                _ => {
                    // Symlink escapes workspace root or is broken -> never treat as navigable dir.
                    (false, 0)
                }
            }
        } else {
            (sym_meta.is_dir(), sym_meta.len())
        };

        let rel_path = path
            .strip_prefix(&canon_root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| name.clone());

        entries.push(WorkspaceEntry {
            name,
            sensitive: is_sensitive_path(&path),
            path,
            rel_path,
            is_dir,
            is_symlink,
            size,
        });
        if entries.len() >= MAX_DIR_ENTRIES {
            truncated = true;
            break;
        }
    }

    // Directories first, then case-insensitive alphabetical order (tie-break by exact name).
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
            .then_with(|| match a.name.cmp(&b.name) {
                Ordering::Equal => a.rel_path.cmp(&b.rel_path),
                other => other,
            })
    });

    let rel_dir = canon_dir
        .strip_prefix(&canon_root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();

    Ok(DirectoryListing {
        root: canon_root,
        current: canon_dir,
        rel_dir,
        entries,
        truncated,
    })
}

/// Produce a bounded, symlink-safe UTF-8 preview of a file inside `root`.
pub fn preview_file(root: &Path, path: &Path, max_bytes: usize) -> Result<FilePreview, String> {
    let (canon_root, canon_path) = resolve_inside_root(root, path)?;
    let meta = fs::metadata(&canon_path).map_err(|e| format!("cannot stat file: {e}"))?;
    if !meta.is_file() {
        return Err("cannot preview non-file entry".to_owned());
    }
    let total_bytes = meta.len();
    if total_bytes > MAX_EDITOR_FILE_BYTES {
        return Err(format!(
            "file exceeds 10 MiB limit ({:.1} MiB)",
            total_bytes as f64 / (1024.0 * 1024.0)
        ));
    }

    let cap = max_bytes.clamp(256, MAX_PREVIEW_BYTES);
    let mut file = fs::File::open(&canon_path).map_err(|e| format!("cannot open file: {e}"))?;
    let mut buf = vec![0u8; cap.min(total_bytes as usize)];
    let mut read_total = 0usize;
    while read_total < buf.len() {
        let n = file
            .read(&mut buf[read_total..])
            .map_err(|e| format!("read error: {e}"))?;
        if n == 0 {
            break;
        }
        read_total += n;
    }
    buf.truncate(read_total);

    let rel_path = canon_path
        .strip_prefix(&canon_root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| canon_path.display().to_string());
    let sensitive = is_sensitive_path(&canon_path);

    if buf.iter().take(4096).any(|&b| b == 0) {
        return Ok(FilePreview {
            path: canon_path,
            rel_path,
            text: String::new(),
            total_bytes,
            truncated: false,
            is_binary: true,
            sensitive,
        });
    }

    // Trim trailing partial UTF-8 sequence if truncated mid-character.
    let text = match String::from_utf8(buf) {
        Ok(s) => s,
        Err(e) => {
            let valid = e.utf8_error().valid_up_to();
            let bytes = e.into_bytes();
            String::from_utf8_lossy(&bytes[..valid]).into_owned()
        }
    };

    Ok(FilePreview {
        path: canon_path,
        rel_path,
        text,
        total_bytes,
        truncated: (read_total as u64) < total_bytes,
        is_binary: false,
        sensitive,
    })
}
