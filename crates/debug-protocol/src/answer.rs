//! What the app answers: replies and the state they carry.

use serde::{Deserialize, Serialize};

use crate::facts::{CaptureInfo, CheckResult, FactsReply, Target};
use crate::frames::FrameSample;
use crate::input::Point;
use crate::message::Event;

/// Only for links in the docs.
#[cfg(doc)]
use crate::Command;

/// [`InputReport::focus`] when something without a name has the focus.
pub const UNNAMED_FOCUS: &str = "(unnamed)";

/// Which text was shown, and in which state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextRevision {
    /// Which editor: each open note has its own.
    pub editor: u64,
    /// That editor's count of edits.
    pub edits: u64,
}

/// Whether an input was used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Consumed {
    /// A handler took it, or it scrolled the editor.
    Yes,
    /// Nothing took it. Said only where the app can tell: keys, typed text,
    /// and a left press or a scroll on the editor.
    No,
    /// A pointer input that no handler claimed, where one may still have
    /// acted: most widgets do not say whether they used a click.
    #[default]
    Unknown,
}

/// What happened to one input command. "After" is read once the window has
/// painted the effect.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct InputReport {
    /// `debug_name` of what had the keyboard focus before the input, or
    /// [`UNNAMED_FOCUS`]; `None` when nothing had it.
    pub focus: Option<String>,
    pub focus_after: Option<String>,
    /// For a pointer input, the innermost named element under the pointer at
    /// the press (for a move, release or scroll: at that event). `None` for
    /// keys, and where no named element is hit, e.g. behind a dialog.
    pub receiver: Option<String>,
    pub consumed: Consumed,
    /// The open note's text revision: it changes with every edit, and when
    /// another note is shown. `None` with no note open.
    pub revision: Option<TextRevision>,
    pub revision_after: Option<TextRevision>,
    /// Why the editor deliberately did nothing, said by the code that decided
    /// so, e.g. "nothing to undo"; for a scroll, that the note ends there.
    /// With several keys in one command, the last one said.
    pub unchanged: Option<String>,
}

/// The open note's text, as far as a client needs to tell whether it changed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TextState {
    /// `None` with no note open, and then so is all below but `written_by`.
    pub revision: Option<TextRevision>,
    pub len: usize,
    /// Over the whole text, so that a change which raised no revision shows.
    /// Comparable within one run of the app only.
    pub checksum: u64,
    /// The pointer controls that wrote since the last query, one entry per
    /// edit, e.g. "task checkbox". Keys and typed text name none. Reading
    /// empties it.
    pub written_by: Vec<String>,
    pub cursor: usize,
    /// The selected bytes, which typed text replaces.
    pub selection: Option<(usize, usize)>,
    /// Why the editor would rewrite text typed now; `None` where it goes in
    /// as it is.
    pub typing_rewrite: Option<String>,
    /// Whether typed text goes into a table cell, which rewrites some
    /// characters (`SPEC.md` E-7).
    pub in_table_cell: bool,
    /// The steps there are to undo.
    pub undo_depth: usize,
    /// How far back the checkpoint of [`Command::MarkHistory`] is; without
    /// one, the checkpoint is where the editor opened.
    pub since_mark: SinceMark,
}

/// Where the history checkpoint is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SinceMark {
    /// Undoing this many steps gives the text of the checkpoint.
    Steps(usize),
    /// Steps newer than the checkpoint were dropped: the history is capped.
    #[default]
    Dropped,
    /// Undo went back past the checkpoint.
    Rewound,
}

/// App-level state that is not in the editor.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AppState {
    /// The active tab's note.
    pub note: Option<String>,
    /// Note ids of the open tabs, left to right.
    pub tabs: Vec<String>,
    pub active_tab: Option<usize>,
    /// The status bar's counts for the active note (0 with no note).
    pub words: usize,
    pub chars: usize,
    /// Links in the active note (0 with no note).
    pub links: usize,
    /// Of those, how many point at nothing.
    pub broken_links: usize,
    /// `"vault"` or `"search"`.
    pub sidebar_tab: String,
    pub search_query: String,
    pub search_results: usize,
    /// Widths in px of the left sidebar and the backlinks sidebar.
    pub sidebar_width: f32,
    pub backlinks_width: f32,
    pub dialog_open: bool,
    /// Why the vault failed to open, if it did.
    pub error: Option<String>,
}

/// The active theme; colors are `#rrggbb`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ThemeState {
    pub id: String,
    /// `"light"` or `"dark"`.
    pub kind: String,
    pub background: String,
    pub text: String,
    pub accent: String,
}

/// What the open note's editor currently holds.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EditorState {
    /// Id of the selected note; `None` when no note is open.
    pub note: Option<String>,
    pub cursor: usize,
    /// Selected byte range, if any.
    pub selection: Option<(usize, usize)>,
    pub len: usize,
    pub lines: usize,
    pub scroll_y: f32,
    pub focused: bool,
}

/// Process memory; the heap figures come from glibc and are absent elsewhere.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MemoryInfo {
    pub rss_kib: u64,
    #[serde(default)]
    pub heap_in_use_mib: Option<u64>,
    #[serde(default)]
    pub heap_free_retained_mib: Option<u64>,
    #[serde(default)]
    pub mmapped_mib: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Answer {
    Ok,
    /// Reply to an input command that was delivered.
    Input(InputReport),
    Error {
        message: String,
    },
    Targets {
        targets: Vec<Target>,
    },
    Memory(MemoryInfo),
    /// Oldest first; the app keeps the last `FRAME_HISTORY` frames.
    FrameTimes {
        frames: Vec<FrameSample>,
    },
    EditorState(EditorState),
    AppState(AppState),
    Theme(ThemeState),
    /// Reply to `Query::Build`. `debug` is a build with debug assertions,
    /// whose frame times say nothing about the shipped app.
    Build {
        debug: bool,
    },
    /// Reply to `Query::Invariants`: the caret and selection lie in the open
    /// note on character boundaries, state patched edit by edit equals one
    /// built from the text, and no frame since the last such query had a
    /// layout problem. `omitted` counts the problems beyond `problems`.
    Invariants {
        problems: Vec<String>,
        omitted: usize,
    },
    /// Reply to `Query::TextState`.
    TextState(TextState),
    /// Reply to `ReadEditorText`: `text` starts at byte `start`; `total_len`
    /// is the whole note, so `start + text.len() < total_len` means more.
    Text {
        start: usize,
        text: String,
        total_len: usize,
    },
    /// Reply to `PlaceOf`.
    Place(Point),
    WindowSize {
        width: f32,
        height: f32,
    },
    Facts(FactsReply),
    /// Reply to `Expect`: `passed` is true when every check did.
    Expect {
        passed: bool,
        results: Vec<CheckResult>,
    },
    Capture(CaptureInfo),
    /// Reply to `Await`: the event that arrived.
    Event {
        event: Event,
    },
}
