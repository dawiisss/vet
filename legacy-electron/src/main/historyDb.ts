import { app } from "electron";
import * as path from "path";
import * as fs from "fs";
import type { Database as DatabaseType, Statement } from "better-sqlite3";
import { getConfig } from "./config";

const DB_DIR = path.join(app.getPath("home"), ".config", "vet");
const DB_FILE = path.join(DB_DIR, "vet_history.db");

let db: DatabaseType | null = null;
let dbInitError: string | null = null;
let dbReady = false;

const CHUNK_BATCH_SIZE = 50;
let insertChunkStmt: Statement | null = null;
let insertBatchStmt: Statement | null = null;
let insertSearchStmt: Statement | null = null;
let updateSessionCloseStmt: Statement | null = null;
let insertSessionStmt: Statement | null = null;

export function isHistoryAvailable(): boolean {
  return dbReady;
}

export function getDbInitError(): string | null {
  return dbInitError;
}

interface OutputChunk {
  sessionId: string;
  timestamp: number;
  data: string;
}

let writeBuffer: OutputChunk[] = [];
let flushInterval: NodeJS.Timeout | null = null;
interface ActiveSession {
  title: string;
  createdAt: number;
  connectionType: string;
  connectionTarget: string;
  recorded: boolean;
}

const activeSessions = new Map<string, ActiveSession>();

function deleteSessionIds(ids: string[]): void {
  if (!db || ids.length === 0) return;
  for (let offset = 0; offset < ids.length; offset += 500) {
    const batch = ids.slice(offset, offset + 500);
    const placeholders = batch.map(() => "?").join(",");
    db.prepare(`DELETE FROM session_search WHERE session_id IN (${placeholders})`).run(...batch);
    db.prepare(`DELETE FROM sessions WHERE id IN (${placeholders})`).run(...batch);
  }
}

const ANSI_REGEX = new RegExp(
  [
    "[\\u001B\\u009B][[\\]()#;?]*(?:(?:(?:(?:;[-a-zA-Z\\d\\/#&.:=?%@~_]+)*|[a-zA-Z\\d]+(?:;[-a-zA-Z\\d\\/#&.:=?%@~_]*)*)?\\u0007)",
    "(?:(?:\\d{1,4}(?:;\\d{0,4})*)?[\\dA-PR-TZcf-nq-uy=><~]))",
  ].join("|"),
  "g",
);

export function initHistoryDb() {
  if (dbReady) return;
  try {
    const Database = require("better-sqlite3") as typeof import("better-sqlite3");
    if (!fs.existsSync(DB_DIR)) fs.mkdirSync(DB_DIR, { recursive: true });
    db = new Database(DB_FILE);
    db.pragma("journal_mode = WAL");
    db.pragma("synchronous = NORMAL");
    db.pragma("foreign_keys = ON");
    db.pragma("auto_vacuum = INCREMENTAL");

    db.exec(`
      CREATE TABLE IF NOT EXISTS sessions (
        id TEXT PRIMARY KEY,
        title TEXT,
        created_at INTEGER,
        closed_at INTEGER,
        connection_type TEXT,
        connection_target TEXT
      );
    `);

    db.exec(`
      CREATE TABLE IF NOT EXISTS session_chunks (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        session_id TEXT REFERENCES sessions(id) ON DELETE CASCADE,
        timestamp INTEGER,
        data TEXT
      );
    `);

    db.exec(`
      CREATE VIRTUAL TABLE IF NOT EXISTS session_search USING fts5(
        session_id UNINDEXED,
        text
      );
    `);

    db.exec(`
      CREATE TABLE IF NOT EXISTS browser_history (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        url TEXT NOT NULL,
        title TEXT,
        timestamp INTEGER NOT NULL
      );
    `);

    // Also upgrade existing databases. The chunk index supports reverse
    // paging, ordered transcript reads and the session deletion cascade.
    db.exec(`
      CREATE INDEX IF NOT EXISTS session_chunks_by_session_time
        ON session_chunks(session_id, timestamp, id);
      CREATE INDEX IF NOT EXISTS sessions_by_time ON sessions(created_at, id);
      CREATE INDEX IF NOT EXISTS browser_history_by_time ON browser_history(timestamp, id);
    `);

    const insertChunk = "INSERT INTO session_chunks (session_id, timestamp, data) VALUES ";
    insertChunkStmt = db.prepare(insertChunk + "(?, ?, ?)");
    insertBatchStmt = db.prepare(insertChunk + Array(CHUNK_BATCH_SIZE).fill("(?, ?, ?)").join(","));
    insertSearchStmt = db.prepare(
      "INSERT INTO session_search (session_id, text) VALUES (?, ?)",
    );
    insertSessionStmt = db.prepare(
      "INSERT INTO sessions (id, title, created_at, connection_type, connection_target) VALUES (?, ?, ?, ?, ?)",
    );
    updateSessionCloseStmt = db.prepare(
      "UPDATE sessions SET closed_at = ? WHERE id = ?",
    );

    flushInterval = setInterval(flushBuffer, 500);

    setTimeout(pruneHistory, 2000);

    dbReady = true;
    dbInitError = null;
  } catch (err: any) {
    console.error("Failed to initialize history DB:", err);
    dbInitError = err instanceof Error ? err.message : String(err);
    closeDatabase();
  }
}

export function startSession(
  id: string,
  title: string,
  connectionType: string,
  connectionTarget: string,
) {
  const session: ActiveSession = { title, connectionType, connectionTarget, createdAt: Date.now(), recorded: false };
  activeSessions.set(id, session);
  if (dbReady && getConfig().historyLoggingEnabled !== false) recordSession(id, session);
}

function recordSession(id: string, session: ActiveSession): boolean {
  if (session.recorded) return true;
  if (!insertSessionStmt) return false;
  try {
    insertSessionStmt.run(id, session.title, session.createdAt, session.connectionType, session.connectionTarget);
    session.recorded = true;
    return true;
  } catch (err) {
    console.error("DB Insert Error:", err);
    return false;
  }
}

export function closeSession(id: string) {
  const session = activeSessions.get(id);
  activeSessions.delete(id);
  if (!session?.recorded || !dbReady || !updateSessionCloseStmt) return;
  flushBuffer();
  try {
    updateSessionCloseStmt.run(Date.now(), id);
    setTimeout(pruneHistory, 500);
  } catch (err) {
    console.error("DB Update Error:", err);
  }
}

export function logOutput(sessionId: string, data: string) {
  if (!dbReady || !insertChunkStmt || !insertSearchStmt || getConfig().historyLoggingEnabled === false) return;
  const session = activeSessions.get(sessionId);
  if (!session || !recordSession(sessionId, session)) return;

  writeBuffer.push({
    sessionId,
    timestamp: Date.now(),
    data,
  });

  if (writeBuffer.length > 500) {
    flushBuffer();
  }
}

function flushBuffer() {
  if (!db || !insertChunkStmt || !insertSearchStmt || writeBuffer.length === 0) return;

  const chunks = writeBuffer;
  writeBuffer = [];

  const trx = db.transaction(() => {
    const sessionTextMap = new Map<string, string>();

    // Keep individual timestamps and row IDs, but cross the native binding
    // once per batch during bursts. Retry failed batches row by row.
    let inserted = 0;
    const values: (string | number)[] = [];
    while (inserted + CHUNK_BATCH_SIZE <= chunks.length) {
      values.length = 0;
      for (let i = inserted; i < inserted + CHUNK_BATCH_SIZE; i++) {
        const chunk = chunks[i]!;
        values.push(chunk.sessionId, chunk.timestamp, chunk.data);
      }
      try {
        insertBatchStmt!.run(...values);
        inserted += CHUNK_BATCH_SIZE;
      } catch (err) {
        if (!db!.inTransaction) throw err;
        break;
      }
    }

    for (const [index, chunk] of chunks.entries()) {
      if (index >= inserted) {
        try {
          insertChunkStmt!.run(chunk.sessionId, chunk.timestamp, chunk.data);
        } catch (err) {
          console.warn("Failed to insert chunk:", err);
          continue;
        }
      }
      const plainText = chunk.data.includes("\x1b") || chunk.data.includes("\x9b")
        ? chunk.data.replace(ANSI_REGEX, "")
        : chunk.data;
      if (plainText.trim()) {
        const existing = sessionTextMap.get(chunk.sessionId) || "";
        sessionTextMap.set(chunk.sessionId, existing + plainText);
      }
    }

    for (const [sessionId, text] of sessionTextMap.entries()) {
      try {
        insertSearchStmt!.run(sessionId, text);
      } catch { /* intentional ignore */ }
    }
  });

  try {
    trx();
  } catch (err) {
    console.error("DB Flush Error:", err);
  }
}

export function searchHistory(query: string): any[] {
  if (!db) return [];
  try {
    // Sanitize for FTS5: escape double quotes and wrap each term in quotes
    // to prevent special characters from being interpreted as FTS5 operators
    const sanitized = query
      .replace(/"/g, '""')
      .split(/\s+/)
      .filter(Boolean)
      .map((term) => `"${term}"`)
      .join(" ");
    if (!sanitized) return [];

    const stmt = db.prepare(`
      SELECT 
        s.id, s.title, s.created_at, s.closed_at, s.connection_type, s.connection_target,
        snippet(session_search, 1, '<b>', '</b>', '...', 20) AS snippet
      FROM session_search ss
      JOIN sessions s ON ss.session_id = s.id
      WHERE session_search MATCH ?
      ORDER BY s.created_at DESC, s.id DESC
      LIMIT 100
    `);
    const rows = stmt.all(sanitized) as any[];

    const uniqueSessions: any[] = [];
    const seen = new Set<string>();
    for (const row of rows) {
      if (!seen.has(row.id)) {
        seen.add(row.id);
        uniqueSessions.push(row);
      }
    }
    return uniqueSessions;
  } catch (err) {
    console.error("Search DB Error:", err);
    return [];
  }
}

export function getSessionDetails(id: string): any | null {
  if (!db) return null;
  try {
    const stmt = db.prepare("SELECT * FROM sessions WHERE id = ?");
    return stmt.get(id) || null;
  } catch {
    return null;
  }
}

export function getSessionTranscript(id: string): string {
  if (!db) return "";
  flushBuffer();
  try {
    const stmt = db.prepare(
      "SELECT data FROM session_chunks WHERE session_id = ? ORDER BY timestamp ASC, id ASC",
    );
    const rows = stmt.all(id) as { data: string }[];
    return rows.map((r) => r.data).join("");
  } catch {
    return "";
  }
}

export function getScrollbackChunk(
  id: string,
  beforeTimestamp: number,
  beforeId: number = Number.MAX_SAFE_INTEGER,
  _limitLines: number = 1000,
): { id: number; data: string; timestamp: number }[] {
  if (!db) return [];
  flushBuffer();
  try {
    const stmt = db.prepare(`
      SELECT id, timestamp, data FROM session_chunks
      WHERE session_id = ? AND (timestamp, id) < (?, ?)
      ORDER BY timestamp DESC, id DESC LIMIT 50
    `);
    const rows = stmt.all(id, beforeTimestamp, beforeId) as {
      id: number;
      data: string;
      timestamp: number;
    }[];
    return rows.reverse();
  } catch {
    return [];
  }
}

export function clearHistory() {
  if (!db) return;
  flushBuffer();
  try {
    const trx = db.transaction(() => {
      db!.exec("DELETE FROM session_search");
      db!.exec("DELETE FROM session_chunks");
      const idleIds = db!.prepare("SELECT id FROM sessions").all() as { id: string }[];
      const idsToDelete = idleIds
        .map((row) => row.id)
        .filter((id) => !activeSessions.has(id));
      deleteSessionIds(idsToDelete);
    });
    trx();
    db.pragma("incremental_vacuum");
  } catch (err) {
    console.error("Clear DB Error:", err);
  }
}

export function deleteSession(id: string) {
  if (!db) return;
  flushBuffer();
  try {
    const trx = db.transaction(() => {
      db!.prepare("DELETE FROM session_search WHERE session_id = ?").run(id);
      db!.prepare("DELETE FROM sessions WHERE id = ?").run(id);
    });
    trx();
    activeSessions.delete(id);
  } catch (err) {
    console.error("Delete Session Error:", err);
  }
}

function getDatabaseSizeMb(): number {
  try {
    const stats = fs.statSync(DB_FILE);
    return stats.size / (1024 * 1024);
  } catch {
    return 0;
  }
}

function getLogicalDatabaseSizeMb(): number {
  if (!db) return 0;
  try {
    const pageCount = db.pragma("page_count", { simple: true }) as number;
    const freelistCount = db.pragma("freelist_count", { simple: true }) as number;
    const pageSize = db.pragma("page_size", { simple: true }) as number;

    const logicalSize = (pageCount - freelistCount) * pageSize;
    return logicalSize / (1024 * 1024);
  } catch (err) {
    console.error("Failed to get logical DB size:", err);
    return getDatabaseSizeMb();
  }
}

function pruneHistory() {
  if (!db || !dbReady) return;
  const config = getConfig();
  const limitMb = config.historyDatabaseLimitMb || 100;
  const keepDays = config.historyKeepDays || 30;

  try {
    const cutoffTime = Date.now() - keepDays * 24 * 60 * 60 * 1000;

    const oldSessionRows = db.prepare(
      "SELECT id FROM sessions WHERE created_at < ?",
    ).all(cutoffTime) as { id: string }[];
    const expiredIds = oldSessionRows
      .map((row) => row.id)
      .filter((id) => !activeSessions.has(id));
    const pruneBrowserStmt = db.prepare(
      "DELETE FROM browser_history WHERE timestamp < ?",
    );
    const pruneTrx = db.transaction(() => {
      if (expiredIds.length) {
        deleteSessionIds(expiredIds);
      }
      pruneBrowserStmt.run(cutoffTime);
    });
    pruneTrx();

    let sizeMb = getLogicalDatabaseSizeMb();
    if (sizeMb > limitMb) {
      let deletedCount = 0;
      while (sizeMb > limitMb) {
        const oldestStmt = db.prepare(
          "SELECT id FROM sessions ORDER BY created_at ASC, id ASC LIMIT ?",
        );
        const oldest = (oldestStmt.all(100 + activeSessions.size) as { id: string }[])
          .filter((row) => !activeSessions.has(row.id))
          .slice(0, 100);
        if (oldest.length === 0) break;

        const ids = oldest.map((row) => row.id);
        const trx = db.transaction(() => {
          deleteSessionIds(ids);
        });
        trx();

        deletedCount += oldest.length;
        sizeMb = getLogicalDatabaseSizeMb();

        if (deletedCount > 1000) {
          console.warn("Pruning stopped: reached safety limit of 1000 deleted sessions");
          break;
        }
      }
    }
    db.pragma("incremental_vacuum");
  } catch (err) {
    console.error("Prune Error:", err);
  }
}

export function getHistorySessions(): any[] {
  if (!db) return [];
  try {
    const stmt = db.prepare(
      "SELECT * FROM sessions ORDER BY created_at DESC, id DESC LIMIT 100",
    );
    return stmt.all();
  } catch {
    return [];
  }
}

export function addBrowserVisit(url: string, title: string) {
  if (!db) return;
  const config = getConfig();
  if (config.historyLoggingEnabled === false) return;

  try {
    const lastStmt = db.prepare(
      "SELECT id, url, timestamp FROM browser_history ORDER BY timestamp DESC, id DESC LIMIT 1",
    );
    const lastVisit = lastStmt.get() as
      | { id: number; url: string; timestamp: number }
      | undefined;

    if (lastVisit && lastVisit.url === url) {
      const updateStmt = db.prepare(
        "UPDATE browser_history SET timestamp = ?, title = ? WHERE id = ?",
      );
      updateStmt.run(Date.now(), title || null, lastVisit.id);
    } else {
      const insertStmt = db.prepare(
        "INSERT INTO browser_history (url, title, timestamp) VALUES (?, ?, ?)",
      );
      insertStmt.run(url, title || null, Date.now());
    }
  } catch (err) {
    console.error("DB addBrowserVisit Error:", err);
  }
}

export function getBrowserHistory(): any[] {
  if (!db) return [];
  try {
    const stmt = db.prepare(
      "SELECT * FROM browser_history ORDER BY timestamp DESC, id DESC LIMIT 100",
    );
    return stmt.all();
  } catch (err) {
    console.error("Get Browser History Error:", err);
    return [];
  }
}

export function searchBrowserHistory(query: string): any[] {
  if (!db) return [];
  try {
    const stmt = db.prepare(`
      SELECT * FROM browser_history 
      WHERE url LIKE ? ESCAPE '\\' OR title LIKE ? ESCAPE '\\' 
      ORDER BY timestamp DESC, id DESC LIMIT 100
    `);
    const escaped = query.replace(/[%_]/g, "\\$&");
    const searchPattern = `%${escaped}%`;
    return stmt.all(searchPattern, searchPattern);
  } catch (err) {
    console.error("Search Browser History Error:", err);
    return [];
  }
}

export function deleteBrowserVisit(id: number) {
  if (!db) return;
  try {
    const stmt = db.prepare("DELETE FROM browser_history WHERE id = ?");
    stmt.run(id);
  } catch (err) {
    console.error("Delete Browser Visit Error:", err);
  }
}

export function clearBrowserHistory() {
  if (!db) return;
  try {
    db.exec("DELETE FROM browser_history");
    db.pragma("incremental_vacuum");
  } catch (err) {
    console.error("Clear Browser History Error:", err);
  }
}

export function cleanupHistoryDb() {
  if (flushInterval) {
    clearInterval(flushInterval);
    flushInterval = null;
  }
  if (db) {
    flushBuffer();
    try {
      db.pragma("wal_checkpoint(TRUNCATE)");
    } catch (err) {
      console.error("Error checkpointing database:", err);
    }
  }
  closeDatabase();
  activeSessions.clear();
  writeBuffer = [];
}

function closeDatabase() {
  try {
    db?.close();
  } catch (err) {
    console.error("Error closing database:", err);
  }
  db = null;
  insertChunkStmt = null;
  insertBatchStmt = null;
  insertSearchStmt = null;
  insertSessionStmt = null;
  updateSessionCloseStmt = null;
  dbReady = false;
}
