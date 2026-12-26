//! Select and validate every writable app location before creating any of them.
use std::{
    env,
    fs::{self, File},
    io::{self, ErrorKind},
    path::{Component, Path, PathBuf},
};
use vet_core::PROFILE_NAME;

pub struct Paths {
    pub config: PathBuf,
    pub data: PathBuf,
    pub state: PathBuf,
    cache: PathBuf,
    runtime: PathBuf,
}

fn absolute_env(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

// Resolve links even when the last few components do not exist. A broken link
// is an error, not a missing directory we can safely create.
fn resolve_dir(path: &Path) -> io::Result<PathBuf> {
    if !path.is_absolute() || path.components().any(|p| p == Component::ParentDir) {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "expected an absolute path without '..'",
        ));
    }
    for parent in path.ancestors() {
        match fs::symlink_metadata(parent) {
            Ok(_) => {
                let base = parent.canonicalize()?;
                if !base.is_dir() {
                    return Err(io::Error::new(
                        ErrorKind::NotADirectory,
                        base.display().to_string(),
                    ));
                }
                return Ok(base.join(path.strip_prefix(parent).expect("ancestor")));
            }
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        ErrorKind::NotFound,
        "profile has no existing ancestor",
    ))
}

impl Paths {
    pub fn resolve(custom: Option<PathBuf>) -> io::Result<Self> {
        let home = env::home_dir().ok_or_else(|| io::Error::other("no home directory"))?;
        #[cfg(windows)]
        let paths = resolve_windows_paths(
            &home,
            absolute_env("APPDATA"),
            absolute_env("LOCALAPPDATA"),
            custom.as_deref(),
        );
        #[cfg(not(windows))]
        let paths = if let Some(root) = &custom {
            Self::under(root)
        } else {
            let config_home =
                absolute_env("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
            let cache_home = absolute_env("XDG_CACHE_HOME").unwrap_or_else(|| home.join(".cache"));
            let state = absolute_env("XDG_STATE_HOME")
                .unwrap_or_else(|| home.join(".local/state"))
                .join(PROFILE_NAME);
            Self {
                config: config_home.join(PROFILE_NAME),
                data: absolute_env("XDG_DATA_HOME")
                    .unwrap_or_else(|| home.join(".local/share"))
                    .join(PROFILE_NAME),
                runtime: absolute_env("XDG_RUNTIME_DIR")
                    .map(|p| p.join(PROFILE_NAME))
                    .unwrap_or_else(|| state.join("run")),
                state,
                cache: cache_home.join(PROFILE_NAME),
            }
        };
        paths.validate(custom.as_deref())?;
        Ok(paths)
    }

    fn under(root: &Path) -> Self {
        Self {
            config: root.join("config"),
            data: root.join("data"),
            state: root.join("state"),
            cache: root.join("cache"),
            runtime: root.join("run"),
        }
    }

    pub fn entries(&self) -> [(&'static str, &Path); 5] {
        [
            ("config", &self.config),
            ("data", &self.data),
            ("state", &self.state),
            ("cache", &self.cache),
            ("runtime", &self.runtime),
        ]
    }

    fn validate(&self, custom: Option<&Path>) -> io::Result<()> {
        let root = custom.map(resolve_dir).transpose()?;
        for dir in custom.into_iter().chain(self.entries().map(|(_, dir)| dir)) {
            let actual = resolve_dir(dir)?;
            if root.as_ref().is_some_and(|root| !actual.starts_with(root)) {
                return Err(io::Error::new(
                    ErrorKind::InvalidInput,
                    "storage directory points outside the requested profile",
                ));
            }
        }
        Ok(())
    }

    pub fn acquire(&self) -> io::Result<File> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        for (_, dir) in self.entries() {
            builder.create(dir)?;
        }
        // Keep the lock with persistent state, even if the runtime directory changes.
        let path = self.state.join("instance.lock");
        if path.is_symlink() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "refusing symlinked lock",
            ));
        }
        let mut options = File::options();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(path)?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(fs::TryLockError::WouldBlock) => Err(io::Error::new(
                ErrorKind::WouldBlock,
                "Vet profile is already in use",
            )),
            Err(fs::TryLockError::Error(e)) => Err(e),
        }
    }
}

#[cfg(any(windows, test))]
fn resolve_windows_paths(
    home: &Path,
    appdata: Option<PathBuf>,
    local_appdata: Option<PathBuf>,
    custom: Option<&Path>,
) -> Paths {
    let roaming = appdata.unwrap_or_else(|| home.join("AppData").join("Roaming"));
    let local = local_appdata.unwrap_or_else(|| home.join("AppData").join("Local"));
    if let Some(root) = custom {
        Paths::under(root)
    } else {
        let local_root = local.join(PROFILE_NAME);
        Paths {
            config: roaming.join(PROFILE_NAME).join("config"),
            data: local_root.join("data"),
            state: local_root.join("state"),
            cache: local_root.join("cache"),
            runtime: local_root.join("run"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn windows_profile_paths_resolve_under_appdata_and_localappdata() {
        let home = PathBuf::from("/tmp/fake-win-home");
        let roaming = home.join("AppData/Roaming");
        let local = home.join("AppData/Local");
        let paths = resolve_windows_paths(&home, Some(roaming.clone()), Some(local.clone()), None);
        assert_eq!(paths.config, roaming.join(PROFILE_NAME).join("config"));
        assert_eq!(paths.data, local.join(PROFILE_NAME).join("data"));
        assert_eq!(paths.state, local.join(PROFILE_NAME).join("state"));
    }

    #[test]
    fn lease_excludes_second_writer_and_releases_on_drop() {
        let temp = tempdir().unwrap();
        let paths = Paths::under(temp.path());
        let lease = paths.acquire().unwrap();
        assert_eq!(paths.acquire().unwrap_err().kind(), ErrorKind::WouldBlock);
        let _independent = Paths::under(&temp.path().join("other")).acquire().unwrap();
        drop(lease);
        let _restart = paths.acquire().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn private_directories_and_lock() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempdir().unwrap();
        let paths = Paths::under(temp.path());
        let lock = paths.acquire().unwrap();
        for (_, dir) in paths.entries() {
            assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        }
        assert_eq!(lock.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn lock_cannot_redirect_to_another_file() {
        let temp = tempdir().unwrap();
        let paths = Paths::under(temp.path());
        fs::create_dir(&paths.state).unwrap();
        let victim = temp.path().join("untouched");
        std::os::unix::fs::symlink(&victim, paths.state.join("instance.lock")).unwrap();
        assert!(paths.acquire().is_err());
        assert!(!victim.exists());
    }
}
