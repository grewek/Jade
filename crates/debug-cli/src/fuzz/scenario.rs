//! A shortened run as a scenario of the acceptance catalog (#140), which has to
//! mean the same on another rendering path: it clicks lines and columns, not
//! places in a pane. The fuzzer notes where each pointer step took the caret,
//! rewrites the script in the catalog's steps and runs that again. Only a
//! script that still shows the finding is written out.

use std::fmt::Write as _;

use super::actions::Step;
use super::findings::Kind;
use super::script::Script;

/// The window a fuzz run starts with.
pub(super) const SIZE: &str = "1000x700";
/// How the text of a layout problem found in a drawn frame starts.
const FRAME_PROBLEM: &str = "frame: ";

/// What one step of a script came to, as far as rewriting it needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Noted {
    /// Nothing the catalog's step would need to know.
    Plain,
    /// A press or click: where the pointer was, and the caret after it.
    Pressed {
        line: usize,
        col: usize,
        at: (f32, f32),
    },
    /// A move to this window point, and the caret after it: with the button
    /// held, the place the pointer is over.
    Moved {
        line: usize,
        col: usize,
        at: (f32, f32),
    },
    /// A checkpoint, which undid and redid this many steps.
    Undid(usize),
    /// Nothing was sent: the step does nothing in a run of the catalog too.
    Unsent,
    /// The fuzzer had to act on its own, which no scenario does.
    Helped,
}

/// Whether the catalog can say what is wrong. It can for a frame that drew
/// something off its lines: `every_frame_consistent`.
pub(super) fn can_expect(kind: Kind, text: &str) -> Result<(), &'static str> {
    if kind == Kind::Invariant && text.starts_with(FRAME_PROBLEM) {
        Ok(())
    } else {
        Err("the catalog has no expectation for this finding")
    }
}

/// A press with the moves up to its release, or up to the script's end, as one
/// click or drag, and how many steps that is; `None` where something else
/// happens while the button is down, which takes the steps of its own.
fn gesture(steps: &[Step], noted: &[Noted]) -> Result<Option<(Step, usize)>, &'static str> {
    let Some(&Noted::Pressed { line, col, at }) = noted.first() else {
        return Err("a press was not noted");
    };
    let mut to = None;
    let mut taken = 1;
    while let Some(step) = steps.get(taken) {
        match (step, noted.get(taken)) {
            (Step::Move(_), Some(&Noted::Moved { at: point, .. })) => to = Some(point),
            // Waiting changes nothing a drag of the catalog could say.
            (Step::Move(_) | Step::Wait(_) | Step::Press(_), _) => {}
            (Step::Release, _) => {
                taken += 1;
                break;
            }
            _ => return Ok(None),
        }
        taken += 1;
    }
    let step = match to {
        Some((x, y)) => Step::DragText {
            line,
            col,
            dx: (x - at.0).round() as i32,
            dy: (y - at.1).round() as i32,
        },
        None => Step::ClickText { line, col },
    };
    Ok(Some((step, taken)))
}

/// `script` in the steps the catalog has, with what a run of it noted.
pub(super) fn rewrite(script: &Script, noted: &[Noted]) -> Result<Script, &'static str> {
    if noted.contains(&Noted::Helped) {
        return Err("the fuzzer had to act on its own during the run");
    }
    let mut steps = Vec::with_capacity(script.steps.len());
    let mut at = 0;
    let mut held = false;
    // A finding ends a run, so there may be fewer notes than steps.
    while let (Some(step), Some(&note)) = (script.steps.get(at), noted.get(at)) {
        let mut taken = 1;
        match (step, note) {
            (_, Noted::Unsent) | (Step::Wait(_), _) => {}
            (
                Step::Click {
                    count, modifiers, ..
                },
                Noted::Pressed { line, col, .. },
            ) => {
                if *count != 1 || modifiers.ctrl || modifiers.shift {
                    return Err("the catalog clicks once and without modifiers");
                }
                steps.push(Step::ClickText { line, col });
            }
            (Step::Press(_), Noted::Pressed { line, col, .. }) => {
                match gesture(&script.steps[at..], &noted[at..])? {
                    Some((step, used)) => {
                        steps.push(step);
                        taken = used;
                    }
                    None => {
                        steps.push(Step::PressText { line, col });
                        held = true;
                    }
                }
            }
            (Step::Move(_), Noted::Moved { line, col, .. }) if held => {
                steps.push(Step::MoveText { line, col });
            }
            (Step::Release, _) if held => {
                steps.push(Step::Release);
                held = false;
            }
            (Step::Press(_), _) => return Err("a press was not noted"),
            (Step::Move(_) | Step::Release, _) => {
                return Err("the catalog moves the pointer only after a press");
            }
            (Step::Checkpoint, Noted::Undid(count)) => {
                steps.extend(std::iter::repeat_n(Step::Key("ctrl-z"), count));
                steps.extend(std::iter::repeat_n(Step::Key("ctrl-shift-z"), count));
            }
            (Step::Click { .. } | Step::Checkpoint, _) => return Err("a step was not noted"),
            (step, _) => steps.push(step.clone()),
        }
        at += taken;
    }
    Ok(Script {
        blocks: script.blocks.clone(),
        steps,
    })
}

/// `text` as a TOML basic string.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One `[[step]]`, for the steps [`rewrite`] gives.
fn step_toml(step: &Step) -> Result<String, &'static str> {
    Ok(match step {
        Step::ClickText { line, col } => format!("click = {{ line = {line}, col = {col} }}"),
        Step::DragText { line, col, dx, dy } => format!(
            "drag = {{ from = {{ line = {line}, col = {col} }}, dx = {dx}.0, dy = {dy}.0 }}"
        ),
        Step::PressText { line, col } => format!("press = {{ line = {line}, col = {col} }}"),
        Step::MoveText { line, col } => format!("move = {{ line = {line}, col = {col} }}"),
        Step::Release => "release = {}".to_owned(),
        Step::Type(text) => format!("type = {}", quoted(text)),
        Step::Paste(text) => format!("paste = {}", quoted(text)),
        Step::Key("ctrl-z") => "undo = {}".to_owned(),
        Step::Key("ctrl-shift-z") => "redo = {}".to_owned(),
        Step::Key(chord) => format!("key = {}", quoted(chord)),
        Step::Scroll(dy) => format!("scroll = {{ dy = {dy}.0 }}"),
        Step::Resize(width, height) => format!("resize = \"{width}x{height}\""),
        Step::Click { .. } | Step::Press(_) | Step::Move(_) | Step::Wait(_) | Step::Checkpoint => {
            return Err("a step the catalog does not have");
        }
    })
}

/// The scenario file for a rewritten script that shows `finding`. Its id, rules
/// and stage are for whoever adds it to fill in.
pub(super) fn render(seed: u64, finding: &str, script: &Script) -> Result<String, &'static str> {
    let mut out = format!(
        "# {}\nid = \"fuzz-seed-{seed}\"\nspec = []\nsource = \"#140, fuzz seed {seed}\"\n\
         # The stage that brings the block at fault; 10 is never mandatory before then.\n\
         from_stage = 10\nsize = \"{SIZE}\"\nnote = {}\n",
        finding.lines().next().unwrap_or_default(),
        quoted(&script.note()),
    );
    for step in &script.steps {
        let _ = write!(out, "\n[[step]]\n{}\n", step_toml(step)?);
    }
    out.push_str("\n[[expect]]\nevery_frame_consistent = true\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::actions::{Across, Spot};
    use super::*;
    use jade_debug_protocol::Modifiers;

    const SPOT: Spot = Spot {
        x: Across::Share(1),
        y: 1,
    };

    fn script(steps: Vec<Step>) -> Script {
        Script {
            blocks: vec!["one", "two"],
            steps,
        }
    }

    fn click(count: u8) -> Step {
        Step::Click {
            at: SPOT,
            count,
            modifiers: Modifiers::default(),
        }
    }

    const PRESSED: Noted = Noted::Pressed {
        line: 2,
        col: 1,
        at: (10., 20.),
    };

    fn moved(x: f32, y: f32) -> Noted {
        Noted::Moved {
            line: 4,
            col: 0,
            at: (x, y),
        }
    }

    #[test]
    fn pointer_steps_become_clicks_and_drags_at_lines_and_columns() {
        let steps = vec![
            click(1),
            Step::Press(SPOT),
            Step::Move(SPOT),
            Step::Wait(5),
            Step::Move(SPOT),
            Step::Release,
            Step::Press(SPOT),
            Step::Release,
            Step::Press(SPOT),
        ];
        let noted = [
            PRESSED,
            PRESSED,
            moved(0., 0.),
            Noted::Plain,
            moved(40.4, 18.),
            Noted::Plain,
            PRESSED,
            Noted::Plain,
            PRESSED,
        ];
        let click_text = Step::ClickText { line: 2, col: 1 };
        let drag = Step::DragText {
            line: 2,
            col: 1,
            dx: 30,
            dy: -2,
        };
        assert_eq!(
            rewrite(&script(steps), &noted).unwrap().steps,
            [click_text.clone(), drag, click_text.clone(), click_text]
        );
    }

    #[test]
    fn what_happens_while_the_button_is_down_keeps_the_press_and_the_moves() {
        let typed = Step::Type("a".into());
        let steps = vec![
            Step::Press(SPOT),
            typed.clone(),
            Step::Wait(5),
            Step::Move(SPOT),
            Step::Release,
            Step::Move(SPOT),
        ];
        let noted = [
            PRESSED,
            Noted::Plain,
            Noted::Plain,
            moved(7., 7.),
            Noted::Plain,
            moved(9., 9.),
        ];
        // The last move, after the release, is only a hover: not sayable.
        assert!(rewrite(&script(steps.clone()), &noted).is_err());
        let held = rewrite(&script(steps[..5].to_vec()), &noted[..5]).unwrap();
        assert_eq!(
            held.steps,
            [
                Step::PressText { line: 2, col: 1 },
                typed,
                Step::MoveText { line: 4, col: 0 },
                Step::Release,
            ]
        );
        let toml = render(1, "frame: x", &held).unwrap();
        for line in [
            "press = { line = 2, col = 1 }",
            "move = { line = 4, col = 0 }",
            "release = {}",
        ] {
            assert!(toml.contains(&format!("[[step]]\n{line}\n")), "{toml}");
        }
    }

    #[test]
    fn checkpoints_become_undo_and_redo_and_waits_and_unsent_steps_go() {
        let steps = vec![
            Step::Wait(900),
            Step::Release,
            Step::Checkpoint,
            Step::Key("up"),
        ];
        let noted = [Noted::Plain, Noted::Unsent, Noted::Undid(2)];
        let rewritten = rewrite(&script(steps), &noted).unwrap();
        let undo = Step::Key("ctrl-z");
        let redo = Step::Key("ctrl-shift-z");
        // The last step has no note: the run ended before it.
        assert_eq!(rewritten.steps, [undo.clone(), undo, redo.clone(), redo]);
    }

    #[test]
    fn what_the_catalog_cannot_say_is_refused() {
        let refused = |steps: Vec<Step>, noted: &[Noted]| rewrite(&script(steps), noted).is_err();
        assert!(refused(vec![click(2)], &[PRESSED]));
        assert!(refused(vec![Step::Move(SPOT)], &[moved(1., 1.)]));
        assert!(refused(vec![Step::Release], &[Noted::Plain]));
        assert!(refused(vec![Step::Key("up")], &[Noted::Helped]));
        assert!(can_expect(Kind::Invariant, "frame: x").is_ok());
        assert!(can_expect(Kind::Invariant, "the caret is in a character").is_err());
        assert!(can_expect(Kind::Undo, "frame: x").is_err());
    }

    #[test]
    fn a_scenario_file_holds_the_note_the_steps_and_the_expectation() {
        let steps = vec![
            Step::ClickText { line: 0, col: 3 },
            Step::Type("a\"\\\n\u{7}".into()),
            Step::Key("ctrl-z"),
        ];
        let toml = render(7, "frame: wrong\nmore", &script(steps)).unwrap();
        assert!(
            toml.starts_with("# frame: wrong\nid = \"fuzz-seed-7\"\n"),
            "{toml}"
        );
        assert!(toml.contains("note = \"one\\n\\ntwo\"\n"), "{toml}");
        assert!(
            toml.contains("[[step]]\nclick = { line = 0, col = 3 }\n"),
            "{toml}"
        );
        assert!(toml.contains("type = \"a\\\"\\\\\\n\\u0007\"\n"), "{toml}");
        assert!(toml.contains("[[step]]\nundo = {}\n"), "{toml}");
        assert!(
            toml.ends_with("[[expect]]\nevery_frame_consistent = true\n"),
            "{toml}"
        );
        assert!(render(7, "x", &script(vec![Step::Move(SPOT)])).is_err());
    }
}
