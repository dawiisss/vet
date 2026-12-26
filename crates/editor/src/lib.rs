//! Revisioned native text editor model, safe file I/O, search, and syntax tokens.

mod document;
mod io;
mod syntax;

pub use document::{Document, LineEnding, Position, Selection, visual_col_to_byte};
pub use io::{EditorError, MAX_FILE_BYTES, SavePayload, write_save};
pub use syntax::{Language, Token, TokenKind, highlight_line};
