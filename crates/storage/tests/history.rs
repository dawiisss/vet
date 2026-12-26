use rusqlite::Connection;
use std::fs;
use tempfile::tempdir;
use vet_storage::{HistoryStore, sanitize_fts5_query, strip_ansi_and_controls};

#[test]
fn equal_timestamps_sort_deterministically_by_id_desc_and_fts5_handles_special_chars() {
    let dir = tempdir().unwrap();
    let store = HistoryStore::open(dir.path());
    assert!(store.is_available());
    assert!(store.stats().fts_enabled);

    // Three sessions with identical timestamps must sort deterministically by id DESC.
    store.start_session("sess-a", "Bash A", "~/work", "/bin/bash", 1_700_000_000);
    store.start_session("sess-c", "Bash C", "~/work", "/bin/bash", 1_700_000_000);
    store.start_session("sess-b", "Bash B", "~/work", "/bin/bash", 1_700_000_000);

    store.append_chunk(
        "sess-a",
        1_700_000_001,
        "\x1b[32malpha_marker\x1b[0m foo \"quoted\" OR NOT *\n".to_owned(),
    );
    store.append_chunk("sess-b", 1_700_000_001, "beta_marker ready\n".to_owned());
    store.append_chunk("sess-c", 1_700_000_001, "gamma_marker ready\n".to_owned());
    store.flush();

    let all = store.list_sessions(10).unwrap();
    let ids: Vec<&str> = all.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, vec!["sess-c", "sess-b", "sess-a"]);

    // FTS5 query with special operators/quotes is sanitized safely without syntax errors.
    assert_eq!(
        sanitize_fts5_query("alpha_marker \"quoted\" OR *").as_deref(),
        Some("\"alpha_marker\" \"\"\"quoted\"\"\" \"OR\" \"*\"")
    );
    let hits = store.search("alpha_marker", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "sess-a");

    let operator_hits = store.search("foo \"quoted\" OR NOT *", 10).unwrap();
    assert_eq!(operator_hits.len(), 1);
    assert_eq!(operator_hits[0].id, "sess-a");

    // Verify no browser_history table exists in native SQLite schema.
    let conn = Connection::open(store.db_path()).unwrap();
    let browser_tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name LIKE '%browser%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(browser_tables, 0);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(store.db_path()).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[test]
fn virtual_scrollback_reverse_pagination_and_transcript_strip_escapes() {
    let dir = tempdir().unwrap();
    let store = HistoryStore::open(dir.path());
    store.start_session("sess-scroll", "Scroll", "~", "/bin/bash", 10_000);

    // 105 chunks sharing equal timestamps -> deterministic ordering via id DESC.
    for i in 1..=105 {
        store.append_chunk(
            "sess-scroll",
            10_000,
            format!("\x1b]2;malicious-title\x07\x1b[31mline-{i:03}\x1b[0m\n"),
        );
    }
    store.flush();

    // Reverse paginate 40 chunks at a time.
    let p1 = store
        .get_scrollback_page("sess-scroll", i64::MAX, 40)
        .unwrap();
    assert!(p1.has_more);
    assert_eq!(p1.chunks.len(), 40);
    assert_eq!(p1.chunks[0].text, "line-066\n");
    assert_eq!(p1.chunks[39].text, "line-105\n");

    let p2 = store
        .get_scrollback_page("sess-scroll", p1.oldest_chunk_id.unwrap(), 40)
        .unwrap();
    assert!(p2.has_more);
    assert_eq!(p2.chunks.len(), 40);
    assert_eq!(p2.chunks[0].text, "line-026\n");
    assert_eq!(p2.chunks[39].text, "line-065\n");

    let p3 = store
        .get_scrollback_page("sess-scroll", p2.oldest_chunk_id.unwrap(), 40)
        .unwrap();
    assert!(!p3.has_more);
    assert_eq!(p3.chunks.len(), 25);
    assert_eq!(p3.chunks[0].text, "line-001\n");
    assert_eq!(p3.chunks[24].text, "line-025\n");

    let transcript = store.get_transcript("sess-scroll", 1024 * 1024).unwrap();
    assert!(!transcript.contains('\x1b'));
    assert!(!transcript.contains("malicious-title"));
    assert!(transcript.starts_with("line-001\n"));
    assert!(transcript.ends_with("line-105\n"));

    assert_eq!(
        strip_ansi_and_controls("\x1b[38;2;1;2;3mhi\x1b[0m\r\n"),
        "hi\n"
    );
}

#[test]
fn retention_time_and_size_pruning_delete_and_clear() {
    let dir = tempdir().unwrap();
    let store = HistoryStore::open(dir.path());
    store.start_session("old-1", "Old", "~", "/bin/bash", 1_000);
    store.append_chunk("old-1", 1_001, "ancient output".to_owned());
    store.start_session("mid-2", "Mid", "~", "/bin/bash", 5_000);
    store.append_chunk("mid-2", 5_001, "middle output".to_owned());
    store.start_session("new-3", "New", "~", "/bin/bash", 9_000);
    store.append_chunk("new-3", 9_001, "fresh output".to_owned());
    store.flush();

    // Time cutoff removes old-1 only.
    let pruned = store.prune_with_bounds(Some(2_000), 0).unwrap();
    assert_eq!(pruned, 1);
    assert_eq!(store.list_sessions(10).unwrap().len(), 2);
    assert!(store.search("ancient", 10).unwrap().is_empty());

    // Delete single session removes mid-2.
    assert!(store.delete_session("mid-2").unwrap());
    let remaining = store.list_sessions(10).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, "new-3");

    // Size bound (1 byte) forces pruning of oldest remaining sessions cleanly.
    let size_pruned = store.prune_with_bounds(None, 1).unwrap();
    assert_eq!(size_pruned, 1);
    assert!(store.list_sessions(10).unwrap().is_empty());

    // Re-add and clear_all.
    store.start_session("tmp", "Tmp", "~", "/bin/bash", 12_000);
    store.append_chunk("tmp", 12_001, "temporary".to_owned());
    store.flush();
    store.clear_all().unwrap();
    assert_eq!(store.stats().session_count, 0);
    assert_eq!(store.stats().chunk_count, 0);
}

#[test]
fn db_outage_keeps_store_safe_and_recovers_after_repair() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("vet_history.db");
    fs::write(&db_path, b"not a valid sqlite database file at all").unwrap();

    let store = HistoryStore::open_file(db_path.clone());
    assert!(!store.is_available());
    assert!(store.stats().last_error.is_some());
    assert!(!store.append_chunk("x", 1, "ignored while unavailable".to_owned()));

    // Repair by removing corrupt file and invoking retry_open().
    fs::remove_file(&db_path).unwrap();
    store.retry_open().unwrap();
    assert!(store.is_available());
    store.start_session("rec-1", "Recovered", "~", "/bin/bash", 100);
    store.append_chunk("rec-1", 101, "recovered_token".to_owned());
    store.flush();
    let found = store.search("recovered_token", 10).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "rec-1");
}
