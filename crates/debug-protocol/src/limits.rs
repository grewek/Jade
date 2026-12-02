//! The protocol's size limits.

/// Longest line either side accepts; bounds buffering on malformed input.
pub const MAX_LINE_BYTES: usize = 64 * 1024;

/// Most problems one `Invariants` reply names; the rest are only counted.
pub const MAX_PROBLEMS: usize = 20;
/// Longest a problem's text gets, in bytes, so a full reply fits in a line.
pub const MAX_PROBLEM_BYTES: usize = 300;

/// Most cells an `InkGrid` may ask for; bounds the reply.
pub const MAX_GRID_CELLS: u32 = 4096;
/// Longest row or column profile a reply carries (logical pixels).
pub const MAX_PROFILE_LEN: u32 = 4096;
/// Palette entries a reply carries at most.
pub const MAX_PALETTE: u8 = 32;
/// Raw bytes in one capture chunk; base64 makes the line about a third longer,
/// still far below `MAX_LINE_BYTES`.
pub const CHUNK_BYTES: usize = 32 * 1024;
/// Largest PNG a capture sends; a bigger one is an error that says to crop or
/// scale.
pub const MAX_CAPTURE_BYTES: usize = 8 * 1024 * 1024;
/// Longest slice `Command::ReadEditorText` returns.
pub const MAX_TEXT_BYTES: usize = 16 * 1024;
