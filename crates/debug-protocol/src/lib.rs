//! Wire protocol of Jade's debug socket: newline-delimited JSON. A client sends
//! [`Request`]s; the app answers each with a [`Message::Response`] carrying the
//! same `req` id and pushes [`Message::Event`]s to subscribed clients. No GPUI
//! dependency, so the app, test harness and CLI clients share these types.

pub mod base64;
mod syntax;

pub use syntax::numbers;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// Longest line either side accepts; bounds buffering on malformed input.
pub const MAX_LINE_BYTES: usize = 64 * 1024;

pub type ReqId = u64;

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

/// Most problems one `Invariants` reply names; the rest are only counted.
pub const MAX_PROBLEMS: usize = 20;
/// Longest a problem's text gets, in bytes, so a full reply fits in a line.
pub const MAX_PROBLEM_BYTES: usize = 300;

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
        #[serde(default = "one")]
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

fn one() -> u8 {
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

fn default_tolerance() -> u8 {
    DEFAULT_TOLERANCE
}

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

/// Longest slice `Command::ReadEditorText` returns.
pub const MAX_TEXT_BYTES: usize = 16 * 1024;
/// Frames the app remembers for `Query::FrameTimes`.
pub const FRAME_HISTORY: usize = 240;
/// 60 fps, the per-frame ceiling (`CLAUDE.md` Performance).
pub const FRAME_BUDGET_US: u32 = 16_660;

/// One editor frame: building it (`render_us`, layout and measuring) plus
/// painting it (`paint_us`). `interval_us` is the time since the previous
/// frame started, so a long gap means the window was idle, not slow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FrameSample {
    pub frame: u64,
    pub render_us: u32,
    pub paint_us: u32,
    pub interval_us: u32,
}

impl FrameSample {
    pub fn total_us(&self) -> u32 {
        self.render_us.saturating_add(self.paint_us)
    }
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "topic", rename_all = "snake_case")]
pub enum Event {
    Paint {
        frame: u64,
        consistent: bool,
        trace: String,
    },
    Memory(MemoryInfo),
    Frames(FrameSample),
    Input {
        description: String,
    },
}

impl Event {
    pub fn topic(&self) -> Topic {
        match self {
            Event::Paint { .. } => Topic::Paint,
            Event::Memory(_) => Topic::Memory,
            Event::Frames(_) => Topic::Frames,
            Event::Input { .. } => Topic::Input,
        }
    }
}

/// Everything the app sends to a client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    Response {
        req: ReqId,
        answer: Answer,
    },
    Event {
        event: Event,
    },
    /// Part `index` of `total` of a capture's PNG (base64), sent right after
    /// the `Capture` reply to the same `req`.
    Chunk {
        req: ReqId,
        index: u32,
        total: u32,
        data: String,
    },
}

#[derive(Debug)]
pub enum LineError {
    TooLong(usize),
    Json(serde_json::Error),
}

/// Serializes `value` as one line, newline included.
pub fn encode_line<T: Serialize>(value: &T) -> Result<String, serde_json::Error> {
    let mut line = serde_json::to_string(value)?;
    assert!(
        !line.contains('\n'),
        "serde_json emits compact single-line JSON"
    );
    line.push('\n');
    Ok(line)
}

/// Parses one line (with or without its trailing newline).
pub fn decode_line<T: DeserializeOwned>(line: &str) -> Result<T, LineError> {
    if line.len() > MAX_LINE_BYTES {
        return Err(LineError::TooLong(line.len()));
    }
    serde_json::from_str(line.trim_end()).map_err(LineError::Json)
}

#[cfg(test)]
mod tests;
