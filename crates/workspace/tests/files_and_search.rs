use std::{fs, path::Path, sync::atomic::AtomicBool, time::Duration};
use tempfile::tempdir;
use vet_workspace::{
    SearchOptions, SearchOutcome, is_sensitive_path, list_directory, preview_file, search_workspace,
};

#[test]
fn list_directory_sorts_directories_first_enforces_symlink_boundaries_and_flags_sensitive_paths() {
    let outside = tempdir().unwrap();
    let secret = outside.path().join("outside.txt");
    fs::write(&secret, "outside secret").unwrap();

    let ws = tempdir().unwrap();
    fs::create_dir(ws.path().join("z_dir")).unwrap();
    fs::create_dir(ws.path().join("a_dir")).unwrap();
    fs::write(ws.path().join("b.rs"), "fn b() {}\n").unwrap();
    fs::write(ws.path().join("A.txt"), "hello\n").unwrap();
    fs::write(ws.path().join(".bashrc"), "export X=1\n").unwrap();
    fs::write(ws.path().join("bin.dat"), b"abc\x00def").unwrap();

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outside.path(), ws.path().join("escape_dir")).unwrap();
        std::os::unix::fs::symlink(&secret, ws.path().join("escape_file")).unwrap();
    }

    let listing = list_directory(ws.path(), ws.path(), false).unwrap();
    let names: Vec<&str> = listing.entries.iter().map(|e| e.name.as_str()).collect();
    // Directories come first (a_dir, z_dir), then files case-insensitively (A.txt, b.rs, bin.dat, ...), hidden omitted.
    assert_eq!(names[0], "a_dir");
    assert_eq!(names[1], "z_dir");
    assert!(listing.entries[0].is_dir && listing.entries[1].is_dir);
    assert!(!listing.entries[2].is_dir);
    assert!(!names.contains(&".bashrc"));

    // Hidden toggle reveals .bashrc and flags it sensitive.
    let hidden = list_directory(ws.path(), ws.path(), true).unwrap();
    let bashrc = hidden.entries.iter().find(|e| e.name == ".bashrc").unwrap();
    assert!(bashrc.sensitive);

    // Symlink escapes outside workspace root are rejected for both listing and preview.
    #[cfg(unix)]
    {
        assert!(list_directory(ws.path(), &ws.path().join("escape_dir"), false).is_err());
        assert!(preview_file(ws.path(), &ws.path().join("escape_file"), 1024).is_err());
    }

    // Preview detects text vs binary cleanly.
    let txt_prev = preview_file(ws.path(), &ws.path().join("b.rs"), 1024).unwrap();
    assert!(!txt_prev.is_binary);
    assert_eq!(txt_prev.text, "fn b() {}\n");

    let bin_prev = preview_file(ws.path(), &ws.path().join("bin.dat"), 1024).unwrap();
    assert!(bin_prev.is_binary);

    // Sensitive path classification covers shell rc, SSH keys, and both Vet profiles.
    assert!(is_sensitive_path(Path::new("/home/u/.zshrc")));
    assert!(is_sensitive_path(Path::new("/home/u/.ssh/id_ed25519")));
    assert!(is_sensitive_path(Path::new(
        "/home/u/.config/vet/config.json5"
    )));
    assert!(is_sensitive_path(Path::new(
        "/home/u/.config/vet-native/config.json5"
    )));
    assert!(!is_sensitive_path(Path::new("/home/u/project/src/main.rs")));
}

#[test]
fn workspace_search_handles_case_whole_word_regex_invalid_cancel_truncation_and_timeout() {
    let ws = tempdir().unwrap();
    let src = ws.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("lib.rs"),
        "// café Foo\nfn foobar() {}\nfn foo() {}\nfn FOO() {}\n",
    )
    .unwrap();
    fs::write(ws.path().join("binary.bin"), b"foo\x00foo").unwrap();

    let cancel = AtomicBool::new(false);

    // 1. Whole-word + case-sensitive matches only exact `foo` on line 3, col 4 (skipping binary.bin).
    let out = search_workspace(
        ws.path(),
        &SearchOptions {
            query: "foo".into(),
            case_sensitive: true,
            whole_word: true,
            is_regex: false,
            ..SearchOptions::default()
        },
        &cancel,
    );
    let SearchOutcome::Completed {
        groups,
        total_matches,
        truncated,
        ..
    } = out
    else {
        panic!("expected Completed");
    };
    assert_eq!(total_matches, 1);
    assert!(!truncated);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].rel_path, "src/lib.rs");
    assert_eq!(groups[0].matches[0].line, 3);
    assert_eq!(groups[0].matches[0].col, 4);

    // 2. UTF-8 character column accuracy on line 1 (`// café Foo` -> `Foo` starts at 1-based col 9).
    let utf8_out = search_workspace(
        ws.path(),
        &SearchOptions {
            query: "Foo".into(),
            case_sensitive: true,
            ..SearchOptions::default()
        },
        &cancel,
    );
    let SearchOutcome::Completed { groups, .. } = utf8_out else {
        panic!("expected Completed");
    };
    assert_eq!(groups[0].matches[0].line, 1);
    assert_eq!(groups[0].matches[0].col, 9);

    // 3. Regex mode works and invalid regex returns InvalidRegex.
    let re_out = search_workspace(
        ws.path(),
        &SearchOptions {
            query: r"fn\s+foo\w*".into(),
            case_sensitive: true,
            is_regex: true,
            ..SearchOptions::default()
        },
        &cancel,
    );
    let SearchOutcome::Completed { total_matches, .. } = re_out else {
        panic!("expected Completed");
    };
    assert_eq!(total_matches, 2);

    let bad_re = search_workspace(
        ws.path(),
        &SearchOptions {
            query: "[unclosed".into(),
            is_regex: true,
            ..SearchOptions::default()
        },
        &cancel,
    );
    assert!(matches!(bad_re, SearchOutcome::InvalidRegex(_)));

    // 4. Truncation bound sets truncated = true.
    let trunc = search_workspace(
        ws.path(),
        &SearchOptions {
            query: "foo".into(),
            max_results: 2,
            ..SearchOptions::default()
        },
        &cancel,
    );
    assert!(matches!(
        trunc,
        SearchOutcome::Completed {
            total_matches: 2,
            truncated: true,
            ..
        }
    ));

    // 5. Cancellation flag returns Cancelled.
    let pre_cancelled = AtomicBool::new(true);
    let cancelled = search_workspace(
        ws.path(),
        &SearchOptions {
            query: "foo".into(),
            ..SearchOptions::default()
        },
        &pre_cancelled,
    );
    assert_eq!(cancelled, SearchOutcome::Cancelled);

    // 6. Zero timeout returns TimedOut cleanly.
    let timed_out = search_workspace(
        ws.path(),
        &SearchOptions {
            query: "foo".into(),
            timeout: Duration::ZERO,
            ..SearchOptions::default()
        },
        &cancel,
    );
    assert!(matches!(timed_out, SearchOutcome::TimedOut { .. }));
}
