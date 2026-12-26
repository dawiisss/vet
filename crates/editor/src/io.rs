use std::{
    fmt,
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use vet_core::Revision;

/// Maximum UTF-8 file size supported by the native editor (matches Vet Electron's 10 MiB limit).
pub const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Debug)]
pub enum EditorError {
    Io { path: PathBuf, source: io::Error },
    TooLarge { path: PathBuf, bytes: u64 },
    InvalidUtf8 { path: PathBuf },
    IsDirectory { path: PathBuf },
    NoPath,
}

impl fmt::Display for EditorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::TooLarge { path, bytes } => write!(
                f,
                "{}: file is {} bytes (limit {} bytes)",
                path.display(),
                bytes,
                MAX_FILE_BYTES
            ),
            Self::InvalidUtf8 { path } => {
                write!(f, "{}: file is not valid UTF-8 text", path.display())
            }
            Self::IsDirectory { path } => write!(f, "{}: path is a directory", path.display()),
            Self::NoPath => write!(f, "document has no file path"),
        }
    }
}

impl std::error::Error for EditorError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

pub(crate) fn read_utf8_file(path: &Path) -> Result<String, EditorError> {
    let meta = fs::metadata(path).map_err(|source| EditorError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if meta.is_dir() {
        return Err(EditorError::IsDirectory {
            path: path.to_path_buf(),
        });
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(EditorError::TooLarge {
            path: path.to_path_buf(),
            bytes: meta.len(),
        });
    }
    let file = fs::File::open(path).map_err(|source| EditorError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut bytes = Vec::with_capacity(meta.len().min(MAX_FILE_BYTES) as usize);
    let mut limited = file.take(MAX_FILE_BYTES + 1);
    limited
        .read_to_end(&mut bytes)
        .map_err(|source| EditorError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(EditorError::TooLarge {
            path: path.to_path_buf(),
            bytes: bytes.len() as u64,
        });
    }
    if bytes.contains(&0) {
        return Err(EditorError::InvalidUtf8 {
            path: path.to_path_buf(),
        });
    }
    String::from_utf8(bytes).map_err(|_| EditorError::InvalidUtf8 {
        path: path.to_path_buf(),
    })
}

/// Immutable snapshot prepared for an asynchronous or synchronous ordered write.
#[derive(Clone, Debug)]
pub struct SavePayload {
    pub path: PathBuf,
    pub revision: Revision,
    pub order: u64,
    pub bytes: Vec<u8>,
}

/// Persist a prepared save snapshot to disk without mutating document state.
pub fn write_save(payload: &SavePayload) -> Result<(Revision, u64), EditorError> {
    if payload.bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(EditorError::TooLarge {
            path: payload.path.clone(),
            bytes: payload.bytes.len() as u64,
        });
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&payload.path)
        .map_err(|source| EditorError::Io {
            path: payload.path.clone(),
            source,
        })?;
    file.write_all(&payload.bytes)
        .and_then(|()| file.sync_data())
        .map_err(|source| EditorError::Io {
            path: payload.path.clone(),
            source,
        })?;
    Ok((payload.revision, payload.order))
}
