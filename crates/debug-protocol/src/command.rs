//! What a client sends: requests, commands and their parts.

use serde::{Deserialize, Serialize};

use crate::facts::{Check, Fact, Rect, default_tolerance};
use crate::input::{Button, Location, Modifiers};

/// Only for links in the docs.
#[cfg(doc)]
use crate::{Answer, Event, NO_PLACE, TextState};

pub type ReqId = u64;

/// A stream of pushed [`Event`]s a client can subscribe to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    /// The editor's paint trace (one event per frame that differs).
    Paint,
    /// Periodic RSS samples.
    Memory,
    /// Per-frame paint durations.
    Frames,
    /// Every injected or real input event the window handles.
    Input,
}

/// A one-shot question answered by [`Answer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Query {
    Memory,
    /// Selected note, sidebar tab, search query, open dialog, vault error.
    AppState,
    FrameTimes,
    EditorState,
    WindowSize,
    /// The active theme: id, kind and a few resolved colors.
    Theme,
    /// What is wrong with the app right now, empty when nothing is; see
    /// [`Answer::Invariants`].
    Invariants,
    /// How the app was built.
    Build,
    /// What the open note's text is, and which controls wrote it since the
    /// last such query; see [`Answer::TextState`].
    TextState,
}

/// A bug the app can be made to have, to prove that the fuzzer's checks see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    /// The `left` key never arrives.
    DropKey,
    /// The middle character of a typed text is lost.
    DropTypedChar,
    /// No typed character arrives.
    LoseText,
    /// The `right` key, which only moves, also writes.
    WriteOnMove,
    /// One undo takes two steps back.
    UndoSkips,
    /// Redo does nothing.
    RedoDead,
    /// Backspace does nothing in the middle of a note.
    DeadBackspace,
    /// A save writes other text than the editor's.
    SaveAltered,
    /// A save writes the text from before the last edit.
    SaveStale,
    /// Every save fails, as on a folder that cannot be written to.
    SaveFails,
    /// The `down` key takes the focus away.
    LoseFocus,
    /// The invariants query finds a problem.
    BrokenInvariant,
    /// Every editor frame is over budget.
    SlowFrame,
    /// A resize leaves the window as it is.
    IgnoreResize,
    /// The pointer reaches no element.
    PointerLost,
    /// The editor takes no press.
    UnclaimedPress,
    /// The wheel does not scroll.
    StuckScroll,
    /// The next input panics.
    Panic,
    /// The next input never returns.
    Hang,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    /// Switches the running app to theme `id` without touching `config.toml`.
    SetTheme {
        id: String,
    },
    /// Types text, one keystroke per character (`\n` and `\t` are Enter and Tab).
    Type {
        text: String,
    },
    /// Presses a named key (`"enter"`, `"tab"`, `"a"` with modifiers) as a bare
    /// key-down and key-up, like the real platform: no text is produced.
    Key {
        key: String,
        #[serde(default)]
        modifiers: Modifiers,
    },
    MouseMove {
        at: Location,
        /// The button held during the move; set it to feed a drag.
        #[serde(default)]
        pressed: Option<Button>,
        #[serde(default)]
        modifiers: Modifiers,
    },
    MouseDown {
        at: Location,
        #[serde(default)]
        button: Button,
        #[serde(default)]
        modifiers: Modifiers,
    },
    MouseUp {
        at: Location,
        #[serde(default)]
        button: Button,
        #[serde(default)]
        modifiers: Modifiers,
    },
    /// Move, down and up in one command.
    Click {
        at: Location,
        #[serde(default)]
        button: Button,
        /// 1 = single, 2 = double click.
        #[serde(default = "default_click_count")]
        count: u8,
        #[serde(default)]
        modifiers: Modifiers,
    },
    /// Press at `from`, move by (`dx`, `dy`) in `steps` equal held-button moves,
    /// release there.
    Drag {
        from: Location,
        dx: f32,
        dy: f32,
        #[serde(default = "default_drag_steps")]
        steps: u8,
        #[serde(default)]
        button: Button,
        #[serde(default)]
        modifiers: Modifiers,
    },
    Scroll {
        at: Location,
        dx: f32,
        dy: f32,
        #[serde(default)]
        modifiers: Modifiers,
    },
    ListTargets,
    /// Sets the history checkpoint here and ends the undo group, so that no
    /// later edit merges into a step from before it. See [`TextState::since_mark`].
    MarkHistory,
    /// Moves the app's clock on, so that what waits for time happens, such as
    /// the autosave. A headless app only: its clock does not move by itself.
    AdvanceClock {
        ms: u32,
    },
    /// Puts `text` on the clipboard, so a paste can be driven. In a live
    /// window this is the system's clipboard.
    SetClipboard {
        text: String,
    },
    /// Gives the open note's editor the keyboard focus without a click, which
    /// could land on a control that acts or keeps the focus. The caret stays.
    FocusEditor,
    /// The window point of a place in the text; [`NO_PLACE`] is its error.
    PlaceOf {
        line: usize,
        col: usize,
    },
    /// Resizes the window, in logical pixels.
    Resize {
        width: f32,
        height: f32,
    },
    /// Measures `facts` on the pixels of the element `target` (or `rect` of it)
    /// as last painted. Needs the headless mode (see `jade-debug launch`).
    Facts {
        target: String,
        facts: Vec<Fact>,
        #[serde(default)]
        rect: Option<Rect>,
        #[serde(default = "default_tolerance")]
        tolerance: u8,
    },
    /// Checks the `checks` against the pixels of the element `target`.
    Expect {
        target: String,
        checks: Vec<Check>,
        #[serde(default = "default_tolerance")]
        tolerance: u8,
    },
    /// A PNG of the element `target` (or `rect` of it), optionally scaled by
    /// `scale` (0 < scale <= 1), sent as chunks after the reply.
    Capture {
        target: String,
        #[serde(default)]
        rect: Option<Rect>,
        #[serde(default)]
        scale: Option<f32>,
    },
    /// Reads up to `MAX_TEXT_BYTES` of the open note's text from byte `start`
    /// (rounded down to a character boundary; `len` counts from the rounded
    /// start and is cut at one too), to check what typing produced.
    ReadEditorText {
        start: usize,
        len: usize,
    },
    /// Gives the app `fault` from now on. Only one is armed at a time.
    InjectFault {
        fault: Fault,
    },
    /// Closes the app cleanly (flushing the open note) after replying.
    Quit,
    Query {
        what: Query,
    },
    Subscribe {
        topic: Topic,
    },
    Unsubscribe {
        topic: Topic,
    },
    /// Replies with the next event on `topic`, or an error after `timeout_ms`.
    Await {
        topic: Topic,
        timeout_ms: u32,
    },
}

fn default_click_count() -> u8 {
    1
}

/// Held-button moves a `Drag` makes when `steps` is omitted.
pub const DEFAULT_DRAG_STEPS: u8 = 8;

fn default_drag_steps() -> u8 {
    DEFAULT_DRAG_STEPS
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub req: ReqId,
    #[serde(flatten)]
    pub command: Command,
}
