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
