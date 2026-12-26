use std::path::PathBuf;
use tempfile::tempdir;
use vet_core::SplitDirection;
use vet_storage::{
    SESSION_SCHEMA_VERSION, SessionStore, SnapshotNode, SnapshotPane, SnapshotTab,
    WorkspaceSnapshot, convert_legacy_electron_session, validate_workspace_name,
};

#[test]
fn snapshot_roundtrip_named_workspaces_and_paused_autosave() {
    let dir = tempdir().unwrap();
    let mut store = SessionStore::open(dir.path());
    assert!(!store.has_saved_session());

    let snap = WorkspaceSnapshot {
        schema_version: SESSION_SCHEMA_VERSION,
        active_tab_index: Some(0),
        tabs: vec![SnapshotTab {
            id: "tab-1".into(),
            label: Some("Dev".into()),
            focused_leaf: "pane-2".into(),
            root: SnapshotNode::Branch {
                direction: SplitDirection::Horizontal,
                sizes: vec![0.4, 0.6],
                children: vec![
                    SnapshotNode::Leaf {
                        id: "pane-1".into(),
                        pane: SnapshotPane::Terminal {
                            cwd: Some(PathBuf::from("/tmp")),
                            program: None,
                            args: vec![],
                        },
                    },
                    SnapshotNode::Leaf {
                        id: "pane-2".into(),
                        pane: SnapshotPane::Editor {
                            path: PathBuf::from("/tmp/notes.rs"),
                            line: Some(12),
                            col: Some(4),
                        },
                    },
                ],
            },
        }],
    };
    store.save_now(&snap).unwrap();
    assert!(store.has_saved_session());
    assert_eq!(store.load_session().unwrap(), Some(snap.clone()));

    // Pausing autosave protects session.json from being overwritten by a fallback empty layout!
    store.autosave_paused = true;
    assert!(!store.autosave(&WorkspaceSnapshot::empty()));
    store.flush();
    assert_eq!(store.load_session().unwrap(), Some(snap.clone()));

    // Named workspaces validate reserved names and persist cleanly.
    assert!(validate_workspace_name("..").is_err());
    assert!(validate_workspace_name("default").is_err());
    assert!(validate_workspace_name("a/b").is_err());
    store.save_named_workspace("backend", snap.clone()).unwrap();

    let reopened = SessionStore::open(dir.path());
    assert_eq!(reopened.named_workspaces().get("backend"), Some(&snap));
}

#[test]
fn empty_session_stays_empty_and_future_schema_is_rejected() {
    let dir = tempdir().unwrap();
    let mut store = SessionStore::open(dir.path());
    store.save_now(&WorkspaceSnapshot::empty()).unwrap();
    let loaded = store.load_session().unwrap().unwrap();
    assert!(loaded.tabs.is_empty());
    assert_eq!(loaded.active_tab_index, None);

    let future = r#"{ "schemaVersion": 99, "tabs": [] }"#;
    assert!(WorkspaceSnapshot::from_json5_str(future).is_err());
}

#[test]
fn legacy_electron_layout_conversion_matches_migration_fixture() {
    // Layout fixture: 20% shell, 50% browser, 30% editor -> 40% shell, 60% editor.
    let legacy = r#"{
      activeTabId: "t1",
      tabs: [
        {
          id: "t1",
          title: "Work",
          activePaneId: "ed-1",
          splitTree: {
            direction: "horizontal",
            sizes: [0.2, 0.5, 0.3],
            children: [
              { terminalId: "term-1", cwd: "/tmp" },
              { browserId: "br-1", url: "https://example.com" },
              { editorId: "ed-1", filePath: "/tmp/app.rs" },
            ],
          },
        },
        {
          id: "t2",
          title: "Browser Only",
          splitTree: { browserId: "br-2", url: "https://example.org" },
        },
      ],
    }"#;
    let res = convert_legacy_electron_session(legacy).unwrap();
    assert_eq!(res.browser_panes_removed, 2);
    assert_eq!(res.tabs_removed, 1);
    assert!(!res.converted_to_empty);
    assert_eq!(res.snapshot.tabs.len(), 1);
    let tab = &res.snapshot.tabs[0];
    assert_eq!(tab.focused_leaf, "ed-1");
    match &tab.root {
        SnapshotNode::Branch {
            direction,
            sizes,
            children,
        } => {
            assert_eq!(*direction, SplitDirection::Horizontal);
            assert_eq!(children.len(), 2);
            assert!((sizes[0] - 0.4).abs() < 1e-3, "sizes={sizes:?}");
            assert!((sizes[1] - 0.6).abs() < 1e-3, "sizes={sizes:?}");
        }
        other => panic!("expected branch, got {other:?}"),
    }

    // Browser-only session converts cleanly to empty and flags converted_to_empty.
    let browser_only = r#"{ tabs: [{ id: "b", splitTree: { browserId: "br-only" } }] }"#;
    let res2 = convert_legacy_electron_session(browser_only).unwrap();
    assert!(res2.converted_to_empty);
    assert!(res2.snapshot.tabs.is_empty());
    assert_eq!(res2.browser_panes_removed, 1);

    // Duplicate leaf IDs are rejected before pruning.
    let dup = r#"{
      tabs: [{
        id: "t1",
        splitTree: {
          direction: "horizontal",
          children: [{ terminalId: "same" }, { terminalId: "same" }]
        }
      }]
    }"#;
    assert!(convert_legacy_electron_session(dup).is_err());
}
