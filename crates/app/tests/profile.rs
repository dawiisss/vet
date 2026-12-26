use std::{path::Path, process::Command};
use tempfile::tempdir;

fn inspect(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vet"));
    cmd.arg("--paths")
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("APPDATA", home.join("appdata"))
        .env("LOCALAPPDATA", home.join("localappdata"))
        .env("XDG_CONFIG_HOME", home.join("cfg"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_RUNTIME_DIR", home.join("runtime"));
    cmd
}

#[test]
fn explicit_profile_is_self_contained_and_inspection_is_read_only() {
    let home = tempdir().unwrap();
    let root = home.path().join("custom profile");
    let out = inspect(home.path())
        .arg("--profile")
        .arg(&root)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let lines = String::from_utf8(out.stdout).unwrap();
    assert_eq!(lines.lines().count(), 6);
    assert!(lines.starts_with("app_id=com.vet.app\n"));
    for line in lines.lines().skip(1) {
        assert!(Path::new(line.split_once('=').unwrap().1).starts_with(&root));
    }
    assert!(!root.exists());
}

#[cfg(unix)]
#[test]
fn xdg_locations_and_relative_fallbacks_are_distinct() {
    let home = tempdir().unwrap();
    let out = inspect(home.path())
        .env("XDG_CACHE_HOME", "relative")
        .env_remove("XDG_RUNTIME_DIR")
        .output()
        .unwrap();
    assert!(out.status.success());
    let lines = String::from_utf8(out.stdout).unwrap();
    for suffix in [
        "cfg/vet",
        "data/vet",
        "state/vet",
        ".cache/vet",
        "state/vet/run",
    ] {
        assert!(lines.lines().any(|l| l.ends_with(suffix)), "{lines}");
    }
    assert_eq!(home.path().read_dir().unwrap().count(), 0);
}

#[test]
fn ambiguous_parent_paths_are_rejected_before_any_writes() {
    let home = tempdir().unwrap();
    let out = inspect(home.path())
        .arg("--profile")
        .arg(home.path().join("custom/../other"))
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert_eq!(home.path().read_dir().unwrap().count(), 0);
}

#[test]
fn invalid_cli_arguments_do_not_launch() {
    let home = tempdir().unwrap();
    for args in [
        vec!["--profile"],
        vec!["--profile", "relative"],
        vec!["--unknown"],
    ] {
        assert!(
            !inspect(home.path())
                .args(args)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
}

#[cfg(unix)]
#[test]
fn broken_link_profile_is_rejected() {
    use std::os::unix::fs::symlink;
    let home = tempdir().unwrap();
    let broken = home.path().join("broken");
    symlink(home.path().join("missing"), &broken).unwrap();
    assert!(
        !inspect(home.path())
            .arg("--profile")
            .arg(broken)
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[cfg(unix)]
#[test]
fn redirected_cache_must_stay_in_custom_root() {
    let home = tempdir().unwrap();
    let root = home.path().join("profile");
    let other = tempdir().unwrap();
    std::fs::create_dir(&root).unwrap();
    std::os::unix::fs::symlink(other.path(), root.join("cache")).unwrap();
    let output = inspect(home.path())
        .arg("--profile")
        .arg(root)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("outside"));
    assert_eq!(other.path().read_dir().unwrap().count(), 0);
}
