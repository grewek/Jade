//! What the fuzzer does: the actions, and their random but repeatable choice.
//! An action depends only on the random numbers and the steps chosen before,
//! never on what the app answered, so any part of a sequence can be replayed.
//! Places are therefore given relative to the editor pane.

use std::fmt;

use jade_debug_protocol::Modifiers;

use super::rng::Rng;

/// A place in the editor pane; `y` is in thousandths of its height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Spot {
    pub x: Across,
    pub y: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Across {
    /// Thousandths of the pane's width.
    Share(u32),
    /// Logical pixels from the pane's left edge, where the text starts and a
    /// table has its row grips: too narrow for a place anywhere to hit.
    Edge(u32),
}

impl fmt::Display for Spot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.x {
            Across::Share(x) => write!(f, "{x}‰,{}‰", self.y),
            Across::Edge(x) => write!(f, "edge+{x}px,{}‰", self.y),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Step {
    Type(String),
    Paste(String),
    /// A key with its modifiers, as in `ctrl-shift-left`.
    Key(&'static str),
    Click {
        at: Spot,
        count: u8,
        modifiers: Modifiers,
    },
    /// The left button goes down and stays down. A drag is this, any number
    /// of moves and `Release`, with other steps in between.
    Press(Spot),
    /// The pointer moves, with the button held if it is down.
    Move(Spot),
    /// The button comes up where the pointer last was.
    Release,
    /// Wheel scroll in pixels; negative scrolls down.
    Scroll(i32),
    /// A new window size.
    Resize(u32, u32),
    /// The app's clock moves on by this many milliseconds, so that what waits
    /// for time, such as the autosave, can happen between two other steps.
    Wait(u32),
    /// A click where the caret would be drawn at a line and column. No random
    /// step: only a script rewritten for the catalog has one, and `DragText`.
    ClickText {
        line: usize,
        col: usize,
    },
    /// Press at that place, move by pixels with the button held, release.
    DragText {
        line: usize,
        col: usize,
        dx: i32,
        dy: i32,
    },
    /// `Press` at the place where the caret would be drawn at a line and
    /// column. Only a script rewritten for the catalog has one.
    PressText {
        line: usize,
        col: usize,
    },
    /// `Move` to such a place.
    MoveText {
        line: usize,
        col: usize,
    },
    /// The fuzzer's own checks of the saved file and of undo and redo. No
    /// random step: a script has one at fixed places.
    Checkpoint,
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Step::Type(text) => write!(f, "type {text:?}"),
            Step::Paste(text) => write!(f, "paste {text:?}"),
            Step::Key(chord) => write!(f, "key {chord}"),
            Step::Click {
                at,
                count,
                modifiers,
            } => {
                write!(f, "click {at} x{count}")?;
                if modifiers.ctrl {
                    f.write_str(" ctrl")?;
                }
                if modifiers.shift {
                    f.write_str(" shift")?;
                }
                Ok(())
            }
            Step::Press(at) => write!(f, "press {at}"),
            Step::Move(to) => write!(f, "move {to}"),
            Step::Release => f.write_str("release"),
            Step::Scroll(dy) => write!(f, "scroll {dy}"),
            Step::Resize(w, h) => write!(f, "resize {w}x{h}"),
            Step::Wait(ms) => write!(f, "wait {ms} ms"),
            Step::ClickText { line, col } => write!(f, "click line {line} col {col}"),
            Step::DragText { line, col, dx, dy } => {
                write!(f, "drag from line {line} col {col} by {dx},{dy}")
            }
            Step::PressText { line, col } => write!(f, "press line {line} col {col}"),
            Step::MoveText { line, col } => write!(f, "move to line {line} col {col}"),
            Step::Checkpoint => f.write_str("checkpoint: autosave, undo and redo"),
        }
    }
}

/// Pieces of text: words, and Markdown syntax that is often left open or put
/// where it does not belong. No link may point at a file that exists besides
/// the note itself: opening one is not implemented on the headless platform.
const PIECES: &[&str] = &[
    "a",
    "word ",
    "two words ",
    " ",
    " ",
    "\n",
    "\n",
    "\n\n",
    "é",
    "漢字 ",
    "😀",
    "\t",
    "\\",
    "# ",
    "### ",
    "- ",
    "- [ ] ",
    "- [x] ",
    "1. ",
    "  ",
    "> ",
    "> [!note] ",
    "> [!tip]- ",
    "+",
    "-",
    "---\n",
    "===\n",
    "```",
    "```rust\n",
    "~~~",
    "`",
    "$",
    "$$",
    "$$\n",
    "x^2_i ",
    "\\frac{a}{b}",
    "\\newcommand{\\a}{b}",
    "**",
    "*",
    "_",
    "~~",
    "[[",
    "]]",
    "[[Note]]",
    "[[Note#a|b]]",
    "[t](u)",
    "<https://example.invalid>",
    "![[i.png]]",
    "![i](i.png)",
    "|",
    " | ",
    "| a | b |\n| --- | --- |\n",
    "| 1 | 2 |\n",
    "<br>",
    "::: columns\n\n",
    "::: aside left\n\n",
    "\n---\n\n",
    "\n:::\n\n",
    "<jade-columns>\n",
    "</jade-columns>\n",
    "<!-- c -->",
];

/// Pieces with no Markdown in them: typed into a paragraph, they have to
/// arrive as they are. All of [`PIECES`] hold too much syntax for that to be
/// tried often.
const WORDS: &[&str] = &["a", "word ", "two words ", " ", "é", "漢字 ", "😀"];
/// How many in a hundred typed texts are made of [`WORDS`] only.
const PLAIN_PERCENT: u64 = 50;

/// Whole blocks, for the note a run starts with.
const BLOCKS: &[&str] = &[
    "# A heading",
    "A paragraph with **bold**, *italic*, `code` and a [[Note]] link. It is long enough to \
     wrap onto a second row in a narrow window.",
    "- one\n- two\n    - nested\n- [ ] a task",
    "> a quote\n> on two lines",
    "> [!note]- A folded callout\n> with a body",
    "> [!warning] An open callout\n> body\n> - with a list",
    "```rust\nfn main() {}\n```",
    "$$\n\\sum_{i=0}^{n} x_i\n$$",
    "| Name | Notes |\n| --- | --- |\n| a | $x$ and more words in a cell |\n| b |  |",
    "::: columns\n\nleft side\n\n---\n\nright side\n\n:::",
    "::: aside right\n\n| k | v |\n| - | - |\n| 1 | 2 |\n\n---\n\ntext beside the table\n\n:::",
    "---",
    "![[missing.png]]",
    "Inline $a^2 + b^2$ and a very-long-word-without-any-space-to-break-it-at-all-here.",
];

const MOVES: &[&str] = &[
    "left",
    "right",
    "up",
    "down",
    "home",
    "end",
    "ctrl-left",
    "ctrl-right",
    "shift-left",
    "shift-right",
    "shift-up",
    "shift-down",
    "shift-home",
    "shift-end",
    "ctrl-shift-left",
    "ctrl-shift-right",
];
const EDITS: &[&str] = &[
    "backspace",
    "backspace",
    "backspace",
    "delete",
    "delete",
    "enter",
    "enter",
    "tab",
    "shift-tab",
];
const COMMANDS: &[&str] = &[
    "ctrl-a",
    "ctrl-c",
    "ctrl-x",
    "ctrl-v",
    "ctrl-z",
    "ctrl-z",
    "ctrl-z",
    "ctrl-shift-z",
    "ctrl-/",
];

/// Most pieces one typed or pasted text is made of.
const MAX_TYPED_PIECES: u32 = 4;
const MAX_PASTED_PIECES: u32 = 12;
const MAX_NOTE_BLOCKS: u32 = 14;
const MAX_SCROLL: u32 = 900;
/// How many in a hundred steps move the clock on, and by how much at most:
/// the autosave is due after half of that.
const WAIT_PERCENT: u64 = 4;
const MAX_WAIT_MS: u32 = 1000;
/// The sidebars do not give way, so below about 570 px the editor has no width
/// at all (#142): the narrowest windows go a little under that.
const MIN_WINDOW_WIDTH: u32 = 500;
/// Narrower than this a window is one of the narrow ones.
const NARROW_BELOW: u32 = 800;
const MAX_WINDOW_WIDTH: u32 = 1400;
/// How far right of the edge a place on it may be: within a row grip.
const MAX_EDGE: u32 = 4;

fn text(rng: &mut Rng, from: &[&str], most: u32) -> String {
    let count = rng.between(1, most);
    (0..count).map(|_| *rng.pick(from)).collect()
}

fn typed_text(rng: &mut Rng) -> String {
    let from = match rng.chance(PLAIN_PERCENT) {
        true => WORDS,
        false => PIECES,
    };
    text(rng, from, MAX_TYPED_PIECES)
}

fn spot(rng: &mut Rng) -> Spot {
    // Inside the edges, so a place never rounds out of the pane.
    Spot {
        x: Across::Share(rng.between(5, 995)),
        y: rng.between(5, 995),
    }
}

/// A place to press or to move to, often on the text's edge.
fn drag_spot(rng: &mut Rng) -> Spot {
    let mut spot = spot(rng);
    if rng.chance(25) {
        spot.x = Across::Edge(rng.between(0, MAX_EDGE));
    }
    spot
}

/// The blocks of the note a run starts with.
pub(super) fn note(rng: &mut Rng) -> Vec<&'static str> {
    let count = rng.between(1, MAX_NOTE_BLOCKS);
    (0..count).map(|_| *rng.pick(BLOCKS)).collect()
}

/// The next step. `held` is whether the button is down after the steps chosen
/// so far; start with `false`.
pub(super) fn step(rng: &mut Rng, held: &mut bool) -> Step {
    // While dragging, moves and the release come soon, or few drags would end.
    let step = match *held {
        true => match rng.below(100) {
            0..30 => Step::Move(drag_spot(rng)),
            30..42 => Step::Release,
            _ => other_step(rng, true),
        },
        false => other_step(rng, false),
    };
    match step {
        Step::Press(_) => *held = true,
        Step::Release => *held = false,
        _ => {}
    }
    step
}

fn other_step(rng: &mut Rng, held: bool) -> Step {
    if rng.chance(WAIT_PERCENT) {
        return Step::Wait(rng.between(0, MAX_WAIT_MS));
    }
    match rng.below(100) {
        0..30 => Step::Type(typed_text(rng)),
        30..35 => Step::Paste(text(rng, PIECES, MAX_PASTED_PIECES)),
        35..50 => Step::Key(rng.pick(MOVES)),
        50..62 => Step::Key(rng.pick(EDITS)),
        62..72 => Step::Key(rng.pick(COMMANDS)),
        // A button that is down cannot be pressed or clicked.
        72..90 if held => Step::Move(drag_spot(rng)),
        72..82 => Step::Click {
            at: spot(rng),
            count: *rng.pick(&[1, 1, 1, 1, 2, 3]),
            modifiers: Modifiers {
                ctrl: rng.chance(10),
                shift: rng.chance(15),
                ..Default::default()
            },
        },
        82..87 => Step::Press(drag_spot(rng)),
        87..90 => Step::Move(drag_spot(rng)),
        90..97 => {
            let by = rng.between(1, MAX_SCROLL) as i32;
            Step::Scroll(if rng.chance(60) { -by } else { by })
        }
        _ => {
            let width = match rng.chance(25) {
                true => rng.between(MIN_WINDOW_WIDTH, NARROW_BELOW - 1),
                false => rng.between(NARROW_BELOW, MAX_WINDOW_WIDTH),
            };
            Step::Resize(width, rng.between(300, 900))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(seed: u64) -> (Vec<&'static str>, Vec<Step>) {
        let mut rng = Rng::new(seed);
        let note = note(&mut rng);
        let mut held = false;
        (note, (0..2000).map(|_| step(&mut rng, &mut held)).collect())
    }

    #[test]
    fn a_seed_gives_the_same_run_and_another_seed_another() {
        assert_eq!(run(7), run(7));
        assert_ne!(run(7).1, run(8).1);
    }

    #[test]
    fn every_kind_of_step_is_chosen_with_sane_values() {
        let (_, steps) = run(1);
        let mut kinds = std::collections::HashSet::new();
        for step in &steps {
            kinds.insert(std::mem::discriminant(step));
            match step {
                Step::Type(text) | Step::Paste(text) => assert!(!text.is_empty()),
                Step::Click { at, .. } | Step::Press(at) | Step::Move(at) => {
                    let across = match at.x {
                        Across::Share(x) => x < 1000,
                        Across::Edge(x) => x <= MAX_EDGE,
                    };
                    assert!(across && at.y < 1000);
                }
                Step::Scroll(dy) => assert!(*dy != 0 && dy.unsigned_abs() <= MAX_SCROLL),
                Step::Resize(width, _) => {
                    assert!((MIN_WINDOW_WIDTH..=MAX_WINDOW_WIDTH).contains(width));
                }
                Step::Wait(ms) => assert!(*ms <= MAX_WAIT_MS),
                Step::Key(_) | Step::Release => {}
                Step::ClickText { .. }
                | Step::DragText { .. }
                | Step::PressText { .. }
                | Step::MoveText { .. }
                | Step::Checkpoint => {
                    panic!("no random step")
                }
            }
        }
        assert_eq!(kinds.len(), 10);
    }

    #[test]
    fn a_few_steps_move_the_clock_some_far_enough_to_save() {
        let (_, steps) = run(1);
        let waits: Vec<u32> = steps
            .iter()
            .filter_map(|s| match s {
                Step::Wait(ms) => Some(*ms),
                _ => None,
            })
            .collect();
        let share = 100 * waits.len() / steps.len();
        assert!((2..8).contains(&share), "{share} % waits");
        assert!(waits.iter().any(|&ms| ms < 500) && waits.iter().any(|&ms| ms > 500));
    }

    #[test]
    fn many_typed_texts_are_plain_words_and_the_rest_still_syntax() {
        let (_, steps) = run(1);
        let plain = |text: &str| text.chars().all(|c| WORDS.iter().any(|w| w.contains(c)));
        let typed: Vec<bool> = steps
            .iter()
            .filter_map(|s| match s {
                Step::Type(text) => Some(plain(text)),
                _ => None,
            })
            .collect();
        let share = 100 * typed.iter().filter(|&&p| p).count() / typed.len();
        assert!((45..75).contains(&share), "{share} % plain");
    }

    #[test]
    fn drags_hold_other_steps_and_the_button_is_never_pressed_twice() {
        let (_, steps) = run(1);
        let (mut held, mut moved, mut edited) = (false, false, false);
        for step in &steps {
            match step {
                Step::Press(_) => {
                    assert!(!held);
                    held = true;
                }
                Step::Release => {
                    assert!(held, "only a button that is down comes up");
                    held = false;
                }
                Step::Click { .. } => assert!(!held),
                Step::Move(_) => moved |= held,
                Step::Key("ctrl-z") => edited |= held,
                _ => {}
            }
        }
        assert!(moved && edited, "other steps happen during a drag");
    }

    #[test]
    fn there_are_places_on_the_edge_and_windows_without_room_for_the_editor() {
        let (_, steps) = run(1);
        assert!(steps.iter().any(|s| matches!(
            s,
            Step::Press(Spot {
                x: Across::Edge(_),
                ..
            })
        )));
        assert!(
            steps
                .iter()
                .any(|s| matches!(s, Step::Resize(w, _) if *w < 570))
        );
    }
}
