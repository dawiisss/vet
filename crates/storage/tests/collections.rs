use std::{collections::BTreeMap, fs, path::PathBuf};
use tempfile::tempdir;
use vet_storage::{ClipboardStore, ProfileStore, ShellProfile, SnippetStore};

#[test]
fn shell_profiles_crud_validation_and_corrupt_file_protection() {
    let dir = tempdir().unwrap();
    let mut store = ProfileStore::open(dir.path());
    assert!(store.profiles().is_empty());

    // Reject invalid / reserved names and empty programs.
    assert!(
        store
            .add_or_update(ShellProfile {
                id: String::new(),
                name: "default".into(),
                program: "/bin/sh".into(),
                args: vec![],
                cwd: None,
                env: BTreeMap::new(),
            })
            .is_err()
    );
    assert!(
        store
            .add_or_update(ShellProfile {
                id: String::new(),
                name: "bad/name".into(),
                program: "/bin/sh".into(),
                args: vec![],
                cwd: None,
                env: BTreeMap::new(),
            })
            .is_err()
    );

    let mut env = BTreeMap::new();
    env.insert("FOO".into(), "bar".into());
    let saved = store
        .add_or_update(ShellProfile {
            id: String::new(),
            name: "Dev Shell".into(),
            program: "/bin/bash".into(),
            args: vec!["--noprofile".into()],
            cwd: Some(PathBuf::from("/tmp")),
            env,
        })
        .unwrap();
    assert_eq!(saved.id, "profile-dev-shell");

    // Duplicate name with a different ID is rejected.
    assert!(
        store
            .add_or_update(ShellProfile {
                id: "other-id".into(),
                name: "dev shell".into(),
                program: "/bin/sh".into(),
                args: vec![],
                cwd: None,
                env: BTreeMap::new(),
            })
            .is_err()
    );

    // Reload from disk and verify fields & permissions.
    let reloaded = ProfileStore::open(dir.path());
    assert_eq!(reloaded.profiles().len(), 1);
    assert_eq!(reloaded.profiles()[0], saved);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(reloaded.path()).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    // Corrupt profiles.json on disk must NOT be overwritten by writes.
    let corrupt_dir = tempdir().unwrap();
    let corrupt_path = corrupt_dir.path().join("profiles.json");
    let raw_corrupt = "{ broken: [ }";
    fs::write(&corrupt_path, raw_corrupt).unwrap();
    let mut corrupt_store = ProfileStore::open(corrupt_dir.path());
    assert!(corrupt_store.last_error().is_some());
    assert!(
        corrupt_store
            .add_or_update(ShellProfile {
                id: String::new(),
                name: "Safe".into(),
                program: "/bin/sh".into(),
                args: vec![],
                cwd: None,
                env: BTreeMap::new(),
            })
            .is_err()
    );
    assert_eq!(fs::read_to_string(&corrupt_path).unwrap(), raw_corrupt);
}

#[test]
fn snippets_multiline_duplicate_rejection_and_malformed_import() {
    let dir = tempdir().unwrap();
    let mut store = SnippetStore::open(dir.path());

    let added = store
        .add(
            "Deploy Check",
            "git status\ncargo test --workspace",
            Some("Run status and tests".into()),
            vec!["git".into(), "rust".into()],
        )
        .unwrap();
    assert!(added.content.contains('\n'));

    // Case-insensitive duplicate name rejected.
    assert!(store.add("deploy check", "echo dup", None, vec![]).is_err());

    // Malformed import rejected cleanly without touching existing snippets.
    assert!(store.import_json("[{ broken }").is_err());
    assert_eq!(store.snippets().len(), 1);

    // Valid import skips duplicate name and adds new entries without executing anything.
    let imported = store
        .import_json(
            r#"[
              { "name": "Deploy Check", "content": "ignored duplicate" },
              { "name": "Tail Logs", "content": "journalctl -f\n" }
            ]"#,
        )
        .unwrap();
    assert_eq!(imported, 1);

    let reloaded = SnippetStore::open(dir.path());
    assert_eq!(reloaded.snippets().len(), 2);
    assert_eq!(
        reloaded.find_by_name("deploy check").unwrap().content,
        "git status\ncargo test --workspace"
    );
    assert_eq!(
        reloaded.find_by_name("Tail Logs").unwrap().content,
        "journalctl -f\n"
    );
}

#[test]
fn clipboard_capture_dedup_retention_delete_clear_and_reload() {
    let dir = tempdir().unwrap();
    let mut store = ClipboardStore::open(dir.path(), 3);

    assert!(store.capture("first").unwrap());
    assert!(store.capture("second").unwrap());
    assert!(store.capture("third").unwrap());
    // Re-capturing "first" deduplicates and moves it to the top.
    assert!(store.capture("first").unwrap());
    let texts: Vec<&str> = store.entries().iter().map(|e| e.text.as_str()).collect();
    assert_eq!(texts, vec!["first", "third", "second"]);

    // 4th distinct item evicts oldest ("second") per max_items = 3.
    assert!(store.capture("fourth").unwrap());
    let texts: Vec<&str> = store.entries().iter().map(|e| e.text.as_str()).collect();
    assert_eq!(texts, vec!["fourth", "first", "third"]);

    // Reload from disk preserves exact order.
    let mut reloaded = ClipboardStore::open(dir.path(), 3);
    assert_eq!(reloaded.entries().len(), 3);
    assert_eq!(reloaded.entries()[0].text, "fourth");

    // Delete middle item, then clear all.
    let del_id = reloaded.entries()[1].id.clone();
    assert!(reloaded.delete(&del_id).unwrap());
    assert_eq!(reloaded.entries().len(), 2);

    reloaded.clear().unwrap();
    assert!(reloaded.entries().is_empty());
    let after_clear = ClipboardStore::open(dir.path(), 3);
    assert!(after_clear.entries().is_empty());
}
