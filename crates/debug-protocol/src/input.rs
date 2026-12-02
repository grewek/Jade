//! Where and how a mouse command lands.

use serde::{Deserialize, Serialize};

/// Window coordinates in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    #[default]
    Left,
    Right,
    Middle,
}

/// Where a mouse command lands: raw coordinates, or a named element. A name
/// aims at the centre of the element's visible part as last painted, whatever
/// is drawn there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Location {
    Point(Point),
    Target(String),
    /// Where the caret would be drawn at a zero-based line and column (in
    /// characters) of the open note. The error for a place that cannot be
    /// aimed at starts with [`NO_PLACE`].
    Text {
        line: usize,
        col: usize,
    },
}

/// How the app's error for a [`Location::Text`] it cannot aim at starts.
pub const NO_PLACE: &str = "no such place in the text";
