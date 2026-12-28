//! One PTY owner and one persistent VT parser per terminal.
mod kitty;
mod links;
mod screen;
mod session;
mod sixel;

pub use alacritty_terminal::{grid, index, selection, term, vte::ansi};
pub use links::{
    DetectedSpan, LinkMatch, LinkTarget, detect_link_at, detect_link_with_span, validate_safe_url,
};
pub use screen::{Screen, Size, palette};
pub use session::{Batch, Launch, Output, Session};
pub use sixel::{
    CompletedCommand, ImageSpan, MAX_IMAGES_PER_SCREEN, MAX_SIXEL_HEIGHT, MAX_SIXEL_WIDTH,
    OscEditRequest, PromptEvent, PromptMark, TerminalImage, TerminalNotification,
};
