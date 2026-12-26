use rusqlite::{Connection, OptionalExtension, params};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_CHUNK_BYTES: usize = 64 * 1024;
const WORKER_QUEUE_CAP: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistorySession {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub program: String,
    pub created_at: i64,
    pub closed_at: Option<i64>,
    pub chunk_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrollbackChunk {
    pub id: i64,
    pub timestamp: i64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrollbackPage {
    pub chunks: Vec<ScrollbackChunk>,
    pub oldest_chunk_id: Option<i64>,
    pub has_more: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryStats {
    pub session_count: usize,
    pub chunk_count: usize,
    pub size_bytes: u64,
    pub fts_enabled: bool,
    pub available: bool,
    pub last_error: Option<String>,
}

enum HistoryCmd {
    StartSession {
        id: String,
        title: String,
        cwd: String,
        program: String,
        created_at: i64,
    },
    AppendChunk {
        session_id: String,
        timestamp: i64,
        data: String,
    },
    CloseSession {
        id: String,
        closed_at: i64,
    },
    DeleteSession {
        id: String,
        reply: mpsc::Sender<Result<bool, String>>,
    },
    ClearAll {
        reply: mpsc::Sender<Result<(), String>>,
    },
    Prune {
        cutoff_ms: Option<i64>,
        max_bytes: u64,
        reply: mpsc::Sender<Result<usize, String>>,
    },
    ListSessions {
        limit: usize,
        reply: mpsc::Sender<Result<Vec<HistorySession>, String>>,
    },
    Search {
        query: String,
        limit: usize,
        reply: mpsc::Sender<Result<Vec<HistorySession>, String>>,
    },
    ScrollbackPage {
        session_id: String,
        before_id: i64,
        limit: usize,
        reply: mpsc::Sender<Result<ScrollbackPage, String>>,
    },
    Transcript {
        session_id: String,
        max_bytes: usize,
        reply: mpsc::Sender<Result<String, String>>,
    },
    Stats {
        reply: mpsc::Sender<HistoryStats>,
    },
    RetryOpen {
        reply: mpsc::Sender<Result<(), String>>,
    },
    Flush(mpsc::Sender<()>),
}

struct WorkerState {
    db_path: PathBuf,
    conn: Option<Connection>,
    fts_enabled: bool,
    last_error: Option<String>,
    available_flag: Arc<AtomicBool>,
}

impl WorkerState {
    fn open(db_path: PathBuf, available_flag: Arc<AtomicBool>) -> Self {
        let mut state = Self {
            db_path,
            conn: None,
            fts_enabled: false,
            last_error: None,
            available_flag,
        };
        let _ = state.try_open();
        state
    }

    fn try_open(&mut self) -> Result<(), String> {
        if let Some(parent) = self.db_path.parent()
            && let Err(e) = fs::create_dir_all(parent)
        {
            return self.record_error(format!("create history dir: {e}"));
        }
        let conn = match Connection::open(&self.db_path) {
            Ok(c) => c,
            Err(e) => return self.record_error(format!("open history db: {e}")),
        };
        restrict_private_file(&self.db_path);
        if let Err(e) = init_schema(&conn) {
            return self.record_error(format!("init history schema: {e}"));
        }
        let fts_enabled = init_fts5(&conn);
        // Verify existing DB integrity on open (catches corrupt files early).
        if let Err(e) = conn.query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0)) {
            return self.record_error(format!("history db corrupt: {e}"));
        }
        self.conn = Some(conn);
        self.fts_enabled = fts_enabled;
        self.last_error = None;
        self.available_flag.store(true, Ordering::Release);
        Ok(())
    }

    fn record_error(&mut self, err: String) -> Result<(), String> {
        self.conn = None;
        self.fts_enabled = false;
        self.last_error = Some(err.clone());
        self.available_flag.store(false, Ordering::Release);
        Err(err)
    }

    fn conn_mut(&mut self) -> Result<&mut Connection, String> {
        self.conn.as_mut().ok_or_else(|| {
            self.last_error
                .clone()
                .unwrap_or_else(|| "history database unavailable".to_owned())
        })
    }

    fn handle_start(
        &mut self,
        id: String,
        title: String,
        cwd: String,
        program: String,
        created_at: i64,
    ) {
        let Some(conn) = self.conn.as_ref() else {
            return;
        };
        let res = conn.execute(
            "INSERT OR IGNORE INTO sessions (id, title, cwd, program, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, title, cwd, program, created_at],
        );
        if let Err(e) = res {
            let _ = self.record_error(format!("insert session: {e}"));
        }
    }

    fn handle_chunks_batch(&mut self, chunks: Vec<(String, i64, String)>) {
        if chunks.is_empty() || self.conn.is_none() {
            return;
        }
        let fts = self.fts_enabled;
        let res: Result<(), rusqlite::Error> = (|| {
            let conn = self.conn.as_mut().expect("checked");
            let tx = conn.transaction()?;
            {
                let mut insert_chunk = tx.prepare_cached(
                    "INSERT INTO session_chunks (session_id, timestamp, data) VALUES (?1, ?2, ?3)",
                )?;
                let mut insert_fts = if fts {
                    Some(tx.prepare_cached(
                        "INSERT INTO session_search (session_id, content) VALUES (?1, ?2)",
                    )?)
                } else {
                    None
                };
                for (session_id, ts, raw) in chunks {
                    let bounded = truncate_utf8(&raw, MAX_CHUNK_BYTES);
                    insert_chunk.execute(params![&session_id, ts, bounded])?;
                    if let Some(fts_stmt) = insert_fts.as_mut() {
                        let searchable = strip_ansi_and_controls(bounded);
                        if !searchable.trim().is_empty() {
                            fts_stmt.execute(params![&session_id, searchable])?;
                        }
                    }
                }
            }
            tx.commit()
        })();
        if let Err(e) = res {
            let _ = self.record_error(format!("write history chunks: {e}"));
        }
    }

    fn handle_close(&mut self, id: String, closed_at: i64) {
        let Some(conn) = self.conn.as_ref() else {
            return;
        };
        if let Err(e) = conn.execute(
            "UPDATE sessions SET closed_at = ?1 WHERE id = ?2",
            params![closed_at, id],
        ) {
            let _ = self.record_error(format!("close session: {e}"));
        }
    }

    fn handle_delete(&mut self, id: &str) -> Result<bool, String> {
        let fts = self.fts_enabled;
        let conn = self.conn_mut()?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        if fts {
            tx.execute("DELETE FROM session_search WHERE session_id = ?1", [id])
                .map_err(|e| e.to_string())?;
        }
        let deleted = tx
            .execute("DELETE FROM sessions WHERE id = ?1", [id])
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(deleted > 0)
    }

    fn handle_clear(&mut self) -> Result<(), String> {
        let fts = self.fts_enabled;
        let conn = self.conn_mut()?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM session_chunks", [])
            .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM sessions", [])
            .map_err(|e| e.to_string())?;
        if fts {
            tx.execute("DELETE FROM session_search", [])
                .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        let _ = conn.execute_batch("PRAGMA incremental_vacuum;");
        Ok(())
    }

    fn handle_prune(&mut self, cutoff_ms: Option<i64>, max_bytes: u64) -> Result<usize, String> {
        let fts = self.fts_enabled;
        let conn = self.conn_mut()?;
        let mut removed = 0usize;

        if let Some(cutoff) = cutoff_ms {
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            if fts {
                tx.execute(
                    "DELETE FROM session_search WHERE session_id IN (SELECT id FROM sessions WHERE created_at < ?1)",
                    [cutoff],
                )
                .map_err(|e| e.to_string())?;
            }
            removed += tx
                .execute("DELETE FROM sessions WHERE created_at < ?1", [cutoff])
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }

        if max_bytes > 0 {
            let mut safety_deleted = 0usize;
            while db_used_bytes(conn) > max_bytes && safety_deleted < 1000 {
                let oldest_ids: Vec<String> = {
                    let mut stmt = conn
                        .prepare("SELECT id FROM sessions ORDER BY created_at ASC, id ASC LIMIT 25")
                        .map_err(|e| e.to_string())?;
                    stmt.query_map([], |row| row.get::<_, String>(0))
                        .map_err(|e| e.to_string())?
                        .filter_map(Result::ok)
                        .collect()
                };
                if oldest_ids.is_empty() {
                    break;
                }
                let tx = conn.transaction().map_err(|e| e.to_string())?;
                for sid in &oldest_ids {
                    if fts {
                        tx.execute("DELETE FROM session_search WHERE session_id = ?1", [sid])
                            .map_err(|e| e.to_string())?;
                    }
                    removed += tx
                        .execute("DELETE FROM sessions WHERE id = ?1", [sid])
                        .map_err(|e| e.to_string())?;
                    safety_deleted += 1;
                }
                tx.commit().map_err(|e| e.to_string())?;
            }
        }
        let _ = conn.execute_batch("PRAGMA incremental_vacuum;");
        Ok(removed)
    }

    fn handle_list(&mut self, limit: usize) -> Result<Vec<HistorySession>, String> {
        let conn = self.conn_mut()?;
        let mut stmt = conn
            .prepare(
                "SELECT s.id, s.title, s.cwd, s.program, s.created_at, s.closed_at,
                        (SELECT COUNT(*) FROM session_chunks c WHERE c.session_id = s.id)
                 FROM sessions s
                 ORDER BY s.created_at DESC, s.id DESC
                 LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([limit as i64], map_session_row)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    fn handle_search(&mut self, query: &str, limit: usize) -> Result<Vec<HistorySession>, String> {
        let fts = self.fts_enabled;
        let conn = self.conn_mut()?;
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return self.handle_list(limit);
        }
        if fts {
            let Some(sanitized) = sanitize_fts5_query(trimmed) else {
                return Ok(Vec::new());
            };
            let mut stmt = conn
                .prepare(
                    "SELECT s.id, s.title, s.cwd, s.program, s.created_at, s.closed_at,
                            (SELECT COUNT(*) FROM session_chunks c WHERE c.session_id = s.id)
                     FROM session_search f
                     JOIN sessions s ON s.id = f.session_id
                     WHERE session_search MATCH ?1
                     GROUP BY s.id
                     ORDER BY s.created_at DESC, s.id DESC
                     LIMIT ?2",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![sanitized, limit as i64], map_session_row)
                .map_err(|e| e.to_string())?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row.map_err(|e| e.to_string())?);
            }
            Ok(out)
        } else {
            let like_pat = format!("%{trimmed}%");
            let mut stmt = conn
                .prepare(
                    "SELECT s.id, s.title, s.cwd, s.program, s.created_at, s.closed_at,
                            (SELECT COUNT(*) FROM session_chunks c WHERE c.session_id = s.id)
                     FROM sessions s
                     WHERE s.title LIKE ?1
                        OR EXISTS (SELECT 1 FROM session_chunks c WHERE c.session_id = s.id AND c.data LIKE ?1)
                     ORDER BY s.created_at DESC, s.id DESC
                     LIMIT ?2",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![like_pat, limit as i64], map_session_row)
                .map_err(|e| e.to_string())?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row.map_err(|e| e.to_string())?);
            }
            Ok(out)
        }
    }

    fn handle_scrollback_page(
        &mut self,
        session_id: &str,
        before_id: i64,
        limit: usize,
    ) -> Result<ScrollbackPage, String> {
        let conn = self.conn_mut()?;
        let fetch = limit.clamp(1, 200) + 1;
        let mut stmt = conn
            .prepare(
                "SELECT id, timestamp, data
                 FROM session_chunks
                 WHERE session_id = ?1 AND id < ?2
                 ORDER BY timestamp DESC, id DESC
                 LIMIT ?3",
            )
            .map_err(|e| e.to_string())?;
        let mut rows: Vec<ScrollbackChunk> = stmt
            .query_map(params![session_id, before_id, fetch as i64], |row| {
                let raw: String = row.get(2)?;
                Ok(ScrollbackChunk {
                    id: row.get(0)?,
                    timestamp: row.get(1)?,
                    text: strip_ansi_and_controls(&raw),
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;

        let has_more = rows.len() > limit.clamp(1, 200);
        if has_more {
            rows.pop();
        }
        // Reverse from newest-first page selection into chronological order for viewing.
        rows.reverse();
        let oldest_chunk_id = rows.first().map(|c| c.id);
        Ok(ScrollbackPage {
            chunks: rows,
            oldest_chunk_id,
            has_more,
        })
    }

    fn handle_transcript(&mut self, session_id: &str, max_bytes: usize) -> Result<String, String> {
        let conn = self.conn_mut()?;
        let mut stmt = conn
            .prepare(
                "SELECT data FROM session_chunks
                 WHERE session_id = ?1
                 ORDER BY timestamp ASC, id ASC",
            )
            .map_err(|e| e.to_string())?;
        let mut out = String::new();
        let rows = stmt
            .query_map([session_id], |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        for row in rows {
            let chunk = row.map_err(|e| e.to_string())?;
            let clean = strip_ansi_and_controls(&chunk);
            if out.len() + clean.len() > max_bytes {
                let remaining = max_bytes.saturating_sub(out.len());
                out.push_str(truncate_utf8(&clean, remaining));
                break;
            }
            out.push_str(&clean);
        }
        Ok(out)
    }

    fn handle_stats(&self) -> HistoryStats {
        let Some(conn) = self.conn.as_ref() else {
            return HistoryStats {
                session_count: 0,
                chunk_count: 0,
                size_bytes: 0,
                fts_enabled: false,
                available: false,
                last_error: self.last_error.clone(),
            };
        };
        let session_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
            .unwrap_or(0);
        let chunk_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM session_chunks", [], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
            .unwrap_or(0);
        HistoryStats {
            session_count: session_count.max(0) as usize,
            chunk_count: chunk_count.max(0) as usize,
            size_bytes: db_used_bytes(conn),
            fts_enabled: self.fts_enabled,
            available: true,
            last_error: self.last_error.clone(),
        }
    }
}

fn map_session_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistorySession> {
    let count: i64 = row.get(6)?;
    Ok(HistorySession {
        id: row.get(0)?,
        title: row.get(1)?,
        cwd: row.get(2)?,
        program: row.get(3)?,
        created_at: row.get(4)?,
        closed_at: row.get(5)?,
        chunk_count: count.max(0) as usize,
    })
}

fn init_schema(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA auto_vacuum = INCREMENTAL;
         CREATE TABLE IF NOT EXISTS sessions (
             id TEXT PRIMARY KEY,
             title TEXT NOT NULL,
             cwd TEXT NOT NULL,
             program TEXT NOT NULL,
             created_at INTEGER NOT NULL,
             closed_at INTEGER
         );
         CREATE TABLE IF NOT EXISTS session_chunks (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
             timestamp INTEGER NOT NULL,
             data TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS sessions_by_time
             ON sessions(created_at DESC, id DESC);
         CREATE INDEX IF NOT EXISTS session_chunks_by_session_time
             ON session_chunks(session_id, timestamp DESC, id DESC);",
    )
}

fn init_fts5(conn: &Connection) -> bool {
    conn.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS session_search USING fts5(
             session_id UNINDEXED,
             content
         );",
    )
    .is_ok()
}

fn db_used_bytes(conn: &Connection) -> u64 {
    let page_count: i64 = conn
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .unwrap_or(0);
    let freelist_count: i64 = conn
        .query_row("PRAGMA freelist_count", [], |r| r.get(0))
        .unwrap_or(0);
    let page_size: i64 = conn
        .query_row("PRAGMA page_size", [], |r| r.get(0))
        .unwrap_or(4096);
    let used_pages = (page_count - freelist_count).max(0) as u64;
    used_pages.saturating_mul(page_size.max(0) as u64)
}

/// Sanitize a user query for FTS5 MATCH by quoting every whitespace-separated term
/// so FTS5 operators (`OR`, `NOT`, `*`, `:`, `-`, quotes) are matched literally.
pub fn sanitize_fts5_query(query: &str) -> Option<String> {
    let terms: Vec<String> = query
        .split_whitespace()
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect();
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" "))
    }
}

/// Strip ANSI CSI/OSC/DCS/ESC sequences and unsafe C0 control characters while preserving
/// newlines and tabs so transcript viewing never executes terminal escapes.
pub fn strip_ansi_and_controls(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    // CSI: ESC [ ... final byte 0x40..=0x7E
                    chars.next();
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') | Some('P') | Some('^') | Some('_') => {
                    // OSC / DCS / PM / APC terminated by BEL or ST (ESC \)
                    chars.next();
                    let mut prev_esc = false;
                    for c in chars.by_ref() {
                        if c == '\x07' || (prev_esc && c == '\\') {
                            break;
                        }
                        prev_esc = c == '\x1b';
                    }
                }
                Some(_) => {
                    // Two-byte escape
                    chars.next();
                }
                None => {}
            }
            continue;
        }
        if ch == '\r' {
            continue;
        }
        if ch == '\n' || ch == '\t' || !ch.is_control() {
            out.push(ch);
        }
    }
    out
}

fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

#[cfg_attr(not(unix), allow(unused_variables))]
fn restrict_private_file(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(path) {
            let mut perms = meta.permissions();
            perms.set_mode(0o600);
            let _ = fs::set_permissions(path, perms);
        }
    }
}

pub fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

/// Single-writer SQLite terminal history store with FTS5 search and reverse virtual scrollback.
pub struct HistoryStore {
    db_path: PathBuf,
    tx: mpsc::SyncSender<HistoryCmd>,
    available: Arc<AtomicBool>,
}

impl HistoryStore {
    pub fn open(data_dir: &Path) -> Self {
        Self::open_file(data_dir.join("vet_history.db"))
    }

    pub fn open_file(db_path: PathBuf) -> Self {
        let available = Arc::new(AtomicBool::new(false));
        let worker_avail = Arc::clone(&available);
        let worker_path = db_path.clone();
        let (tx, rx) = mpsc::sync_channel::<HistoryCmd>(WORKER_QUEUE_CAP);

        thread::spawn(move || {
            let mut state = WorkerState::open(worker_path, worker_avail);
            let mut pending: Option<HistoryCmd> = None;

            loop {
                let first = match pending.take() {
                    Some(cmd) => cmd,
                    None => match rx.recv() {
                        Ok(cmd) => cmd,
                        Err(_) => break,
                    },
                };

                match first {
                    HistoryCmd::AppendChunk {
                        session_id,
                        timestamp,
                        data,
                    } => {
                        // Coalesce consecutive AppendChunk messages into one SQLite transaction.
                        let mut batch = vec![(session_id, timestamp, data)];
                        while batch.len() < 64 {
                            match rx.try_recv() {
                                Ok(HistoryCmd::AppendChunk {
                                    session_id,
                                    timestamp,
                                    data,
                                }) => batch.push((session_id, timestamp, data)),
                                Ok(other) => {
                                    pending = Some(other);
                                    break;
                                }
                                Err(_) => break,
                            }
                        }
                        state.handle_chunks_batch(batch);
                    }
                    HistoryCmd::StartSession {
                        id,
                        title,
                        cwd,
                        program,
                        created_at,
                    } => state.handle_start(id, title, cwd, program, created_at),
                    HistoryCmd::CloseSession { id, closed_at } => state.handle_close(id, closed_at),
                    HistoryCmd::DeleteSession { id, reply } => {
                        let _ = reply.send(state.handle_delete(&id));
                    }
                    HistoryCmd::ClearAll { reply } => {
                        let _ = reply.send(state.handle_clear());
                    }
                    HistoryCmd::Prune {
                        cutoff_ms,
                        max_bytes,
                        reply,
                    } => {
                        let _ = reply.send(state.handle_prune(cutoff_ms, max_bytes));
                    }
                    HistoryCmd::ListSessions { limit, reply } => {
                        let _ = reply.send(state.handle_list(limit));
                    }
                    HistoryCmd::Search {
                        query,
                        limit,
                        reply,
                    } => {
                        let _ = reply.send(state.handle_search(&query, limit));
                    }
                    HistoryCmd::ScrollbackPage {
                        session_id,
                        before_id,
                        limit,
                        reply,
                    } => {
                        let _ =
                            reply.send(state.handle_scrollback_page(&session_id, before_id, limit));
                    }
                    HistoryCmd::Transcript {
                        session_id,
                        max_bytes,
                        reply,
                    } => {
                        let _ = reply.send(state.handle_transcript(&session_id, max_bytes));
                    }
                    HistoryCmd::Stats { reply } => {
                        let _ = reply.send(state.handle_stats());
                    }
                    HistoryCmd::RetryOpen { reply } => {
                        let _ = reply.send(state.try_open());
                    }
                    HistoryCmd::Flush(done) => {
                        let _ = done.send(());
                    }
                }
            }
        });

        let store = Self {
            db_path,
            tx,
            available,
        };
        store.flush();
        store
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn is_available(&self) -> bool {
        self.available.load(Ordering::Acquire)
    }

    pub fn start_session(
        &self,
        id: impl Into<String>,
        title: impl Into<String>,
        cwd: impl Into<String>,
        program: impl Into<String>,
        created_at: i64,
    ) {
        let _ = self.tx.try_send(HistoryCmd::StartSession {
            id: id.into(),
            title: title.into(),
            cwd: cwd.into(),
            program: program.into(),
            created_at,
        });
    }

    /// Non-blocking bounded enqueue so terminal burst output never stalls rendering.
    pub fn append_chunk(
        &self,
        session_id: impl Into<String>,
        timestamp: i64,
        data: String,
    ) -> bool {
        if !self.is_available() || data.is_empty() {
            return false;
        }
        self.tx
            .try_send(HistoryCmd::AppendChunk {
                session_id: session_id.into(),
                timestamp,
                data,
            })
            .is_ok()
    }

    pub fn close_session(&self, id: impl Into<String>, closed_at: i64) {
        let _ = self.tx.try_send(HistoryCmd::CloseSession {
            id: id.into(),
            closed_at,
        });
    }

    pub fn delete_session(&self, id: impl Into<String>) -> Result<bool, String> {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(HistoryCmd::DeleteSession {
                id: id.into(),
                reply,
            })
            .map_err(|_| "history worker stopped".to_owned())?;
        rx.recv()
            .map_err(|_| "history worker dropped reply".to_owned())?
    }

    pub fn clear_all(&self) -> Result<(), String> {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(HistoryCmd::ClearAll { reply })
            .map_err(|_| "history worker stopped".to_owned())?;
        rx.recv()
            .map_err(|_| "history worker dropped reply".to_owned())?
    }

    pub fn prune(&self, retention_days: u32, max_mb: u32) -> Result<usize, String> {
        let cutoff_ms = if retention_days > 0 {
            Some(now_epoch_ms().saturating_sub(i64::from(retention_days) * 86_400_000))
        } else {
            None
        };
        let max_bytes = u64::from(max_mb).saturating_mul(1024 * 1024);
        self.prune_with_bounds(cutoff_ms, max_bytes)
    }

    pub fn prune_with_bounds(
        &self,
        cutoff_ms: Option<i64>,
        max_bytes: u64,
    ) -> Result<usize, String> {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(HistoryCmd::Prune {
                cutoff_ms,
                max_bytes,
                reply,
            })
            .map_err(|_| "history worker stopped".to_owned())?;
        rx.recv()
            .map_err(|_| "history worker dropped reply".to_owned())?
    }

    pub fn list_sessions(&self, limit: usize) -> Result<Vec<HistorySession>, String> {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(HistoryCmd::ListSessions { limit, reply })
            .map_err(|_| "history worker stopped".to_owned())?;
        rx.recv()
            .map_err(|_| "history worker dropped reply".to_owned())?
    }

    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<HistorySession>, String> {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(HistoryCmd::Search {
                query: query.to_owned(),
                limit,
                reply,
            })
            .map_err(|_| "history worker stopped".to_owned())?;
        rx.recv()
            .map_err(|_| "history worker dropped reply".to_owned())?
    }

    pub fn get_scrollback_page(
        &self,
        session_id: &str,
        before_id: i64,
        limit: usize,
    ) -> Result<ScrollbackPage, String> {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(HistoryCmd::ScrollbackPage {
                session_id: session_id.to_owned(),
                before_id,
                limit,
                reply,
            })
            .map_err(|_| "history worker stopped".to_owned())?;
        rx.recv()
            .map_err(|_| "history worker dropped reply".to_owned())?
    }

    pub fn get_transcript(&self, session_id: &str, max_bytes: usize) -> Result<String, String> {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(HistoryCmd::Transcript {
                session_id: session_id.to_owned(),
                max_bytes,
                reply,
            })
            .map_err(|_| "history worker stopped".to_owned())?;
        rx.recv()
            .map_err(|_| "history worker dropped reply".to_owned())?
    }

    pub fn stats(&self) -> HistoryStats {
        let (reply, rx) = mpsc::channel();
        if self.tx.send(HistoryCmd::Stats { reply }).is_ok()
            && let Ok(stats) = rx.recv()
        {
            return stats;
        }
        HistoryStats {
            session_count: 0,
            chunk_count: 0,
            size_bytes: 0,
            fts_enabled: false,
            available: false,
            last_error: Some("history worker stopped".to_owned()),
        }
    }

    pub fn retry_open(&self) -> Result<(), String> {
        let (reply, rx) = mpsc::channel();
        self.tx
            .send(HistoryCmd::RetryOpen { reply })
            .map_err(|_| "history worker stopped".to_owned())?;
        rx.recv()
            .map_err(|_| "history worker dropped reply".to_owned())?
    }

    pub fn flush(&self) {
        let (done, rx) = mpsc::channel();
        if self.tx.send(HistoryCmd::Flush(done)).is_ok() {
            let _ = rx.recv();
        }
    }
}
