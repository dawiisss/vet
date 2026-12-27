//! JSON5 configuration, hot reload, session snapshots, SQLite history, and sidebar collections.

mod collections;
mod history;
pub mod json5;
mod session;
mod settings;

pub use collections::{
    ClipboardEntry, ClipboardStore, ProfileStore, ShellProfile, Snippet, SnippetStore,
    parse_clipboard_json, parse_profiles_json, parse_snippets_json, validate_profile_name,
};
pub use history::{
    HistorySession, HistoryStats, HistoryStore, ScrollbackChunk, ScrollbackPage, now_epoch_ms,
    sanitize_fts5_query, strip_ansi_and_controls,
};
pub use session::{
    ConvertedLayout, SESSION_SCHEMA_VERSION, SessionStore, SnapshotNode, SnapshotPane, SnapshotTab,
    WorkspaceSnapshot, convert_legacy_electron_session, validate_workspace_name,
};
pub use settings::{
    ALL_SIDEBAR_PANELS, AppSettings, CursorPreference, EditorOpenMode, PreviewOpenMode,
    ReloadOutcome, RendererPreference, SettingsStore, SidebarPlacement, TabBarPosition,
};

fn atomic_write_private(
    path: &std::path::Path,
    bytes: &[u8],
    tmp_extension: &str,
) -> Result<(), String> {
    use std::{
        fs::{self, OpenOptions},
        io::Write,
    };

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create dir {}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension(tmp_extension);
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(&tmp)
        .map_err(|e| format!("open {}: {e}", tmp.display()))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_data())
        .map_err(|e| format!("write {}: {e}", tmp.display()))?;
    drop(file);
    fs::rename(&tmp, path).map_err(|e| format!("rename to {}: {e}", path.display()))
}
