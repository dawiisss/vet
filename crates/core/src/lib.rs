//! Identity, typed handles, tabs, recursive split trees, hibernation, and window transfers.
//!
//! This crate stays independent of OS handles, UI frameworks, and disk formats.

mod command;
mod fuzzy;
mod hibernation;
mod ids;
pub mod sha256;
mod split;
mod theme;
mod workspace;

pub use command::{COMMAND_SPECS, Command, CommandSpec, FocusContext, KeyMap, KeyScope, KeyStroke};
pub use fuzzy::{Recents, completion_suffix, fuzzy_score};
pub use hibernation::{ActivityState, HibernationPolicy};
pub use ids::{DocumentId, IdGen, PaneId, Revision, SessionId, TabId, TransferId, WindowId};
pub use split::{MIN_PANE_RATIO, Pane, PaneKind, RemoveOutcome, SplitDirection, SplitNode};
pub use theme::{
    BUILTIN_THEMES, BuiltinTheme, DEFAULT_THEME_ID, REQUIRED_COLOR_KEYS, RgbColor, ThemePalette,
    builtin_theme, default_palette, resolve_theme,
};
pub use workspace::{
    CancelledTransfer, CommittedTransfer, PendingTransfer, TabState, TransferError, TransferScope,
    WindowCloseEffect, WindowState, Workspace,
};

pub const APP_ID: &str = "com.vet.app";
pub const PROFILE_NAME: &str = "vet";
pub const WINDOW_TITLE: &str = "Vet";
