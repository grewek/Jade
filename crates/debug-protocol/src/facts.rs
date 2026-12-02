//! Facts, checks and captures of an element's pixels, and the named
//! elements a client aims at.

use serde::{Deserialize, Serialize};

/// Only for links in the docs.
#[cfg(doc)]
use crate::Message;

/// A rectangle in logical pixels. Relative to an element's top-left in
/// `Facts` and `Expect`, in window coordinates in `CaptureInfo::bounds`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Default per-channel difference above which a pixel counts as ink.
pub const DEFAULT_TOLERANCE: u8 = 8;

pub(crate) fn default_tolerance() -> u8 {
    DEFAULT_TOLERANCE
}

/// One fact the app computes from an element's rendered pixels. "Ink" is a
/// pixel that differs from the region's background (its most common colour) by
/// more than the request's tolerance in any channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "fact", rename_all = "snake_case")]
pub enum Fact {
    /// Ink coverage (0..=255) of each cell of a `cols` x `rows` grid laid over
    /// the region, row by row: a thumbnail of the layout.
    InkGrid { cols: u16, rows: u16 },
    /// Ink pixels in each logical-pixel row: text lines, gaps, overlap.
    RowProfile,
    /// Ink pixels in each logical-pixel column.
    ColProfile,
    /// Bounds of all the ink, relative to the region.
    Bbox,
    /// The most common colours (each channel quantized to 4 bits).
    Palette { max: u8 },
    /// The colour at one point of the region.
    Pixel { x: f32, y: f32 },
}

/// The measured value of one [`Fact`], in the same order as asked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "fact", rename_all = "snake_case")]
pub enum FactValue {
    InkGrid {
        cols: u16,
        rows: u16,
        cells: Vec<u8>,
    },
    RowProfile {
        counts: Vec<u32>,
    },
    ColProfile {
        counts: Vec<u32>,
    },
    /// `None` when the region has no ink.
    Bbox {
        rect: Option<Rect>,
    },
    Palette {
        colors: Vec<PaletteEntry>,
    },
    Pixel {
        color: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaletteEntry {
    /// `#rrggbb`.
    pub color: String,
    /// Share of the region's pixels, 0..=100.
    pub percent: f32,
}

/// Something the client expects of an element's pixels, written as geometry
/// so no renderer is needed to state it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "check", rename_all = "snake_case")]
pub enum Check {
    /// At least `min_percent` of `rect` is ink: something is drawn there.
    InkIn {
        rect: Rect,
        #[serde(default = "default_min_percent")]
        min_percent: f32,
    },
    /// At most `max_percent` of `rect` is ink: it is empty.
    Empty {
        rect: Rect,
        #[serde(default)]
        max_percent: f32,
    },
    /// The pixel at (`x`, `y`) is `color` (`#rrggbb`) within `tolerance`.
    Color {
        x: f32,
        y: f32,
        color: String,
        #[serde(default = "default_tolerance")]
        tolerance: u8,
    },
    /// All the ink lies inside `rect`.
    BboxWithin { rect: Rect },
}

fn default_min_percent() -> f32 {
    0.1
}

/// The verdict on one [`Check`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckResult {
    pub passed: bool,
    /// What was measured, so a failure says why.
    pub detail: String,
}

/// What a `Facts` request measured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FactsReply {
    /// The element's size in logical pixels.
    pub width: f32,
    pub height: f32,
    /// Device pixels per logical pixel of the image the facts come from.
    pub scale: f32,
    /// The region's background colour, `#rrggbb`.
    pub background: String,
    pub facts: Vec<FactValue>,
}

/// What a `Capture` request produced; the PNG follows as `chunks`
/// [`Message::Chunk`]s, base64, to be joined in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureInfo {
    /// Size of the PNG in pixels.
    pub width: u32,
    pub height: u32,
    /// Device pixels per logical pixel of the app's frame.
    pub scale: f32,
    /// The captured region in window coordinates (logical pixels).
    pub bounds: Rect,
    /// PNG size in bytes (before base64).
    pub bytes: usize,
    pub chunks: u32,
}

/// A named element and its last-painted bounds (window coordinates).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Whether any part lies inside its ancestors' clip. Clicks aim at the
    /// center of the visible part.
    pub visible: bool,
}
