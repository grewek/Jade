//! One run of a script, each step followed by the checks.

use std::collections::VecDeque;
use std::path::Path;

use jade_debug_protocol::{
    Answer, AppState, Button, Command, FRAME_BUDGET_US, Fault, FrameSample, InputReport, Location,
    Modifiers, NO_PLACE, Point, Query, Target, TextState,
};

use super::actions::{Across, Spot, Step};
use super::app::{App, Gone, NOTE};
use super::effects;
use super::findings::{Findings, Kind, Seen, Target as Sought};
use super::scenario::Noted;
use super::script::Script;
use super::waits::Waits;
use super::writes::Gestures;
use crate::render::input_text;

mod checkpoints;
mod rewritten;
mod text_checks;

/// How the app's error for typed text that reached nothing starts.
const TEXT_LOST: &str = "nothing consumed the typed text";
/// Steps shown with a finding.
const TRAIL: usize = 8;
/// What the first frame after opening a note or a resize may take
/// (`SPEC.md`'s two exceptions to the frame budget).
const FIRST_FRAME_BUDGET_US: u32 = 33_000;
/// A window at least this wide has room for the editor.
const ROOM_FOR_THE_EDITOR: f32 = 600.;
/// Why a pointer step in a narrow window is not sent.
const NO_WIDTH: &str = "not sent: the editor pane has no width";
/// Why a second press is not sent: only a shortened script has one.
const BUTTON_DOWN: &str = "not sent: the button is down";
/// Why a release may reach nothing.
const OFF_THE_PANE: &str = "released where a resize during the drag left no editor pane";

/// Why a run stopped before its last step.
enum Stop {
    Gone(Gone),
    /// The fuzzer itself cannot go on.
    Broken(String),
}

impl From<Gone> for Stop {
    fn from(gone: Gone) -> Self {
        Stop::Gone(gone)
    }
}

/// How a script is run.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct How<'a> {
    pub trace: bool,
    /// The bug the app is given, for the test of the checks.
    pub fault: Option<Fault>,
    /// End the run as soon as this finding shows.
    pub until: Option<&'a Sought>,
    /// Say nothing about new findings: a replay has seen them all before.
    pub quiet: bool,
    /// Note what each step came to, which asks the app more than a run does.
    pub note: bool,
}

#[derive(Clone, Copy)]
struct Held {
    /// Where the pointer was last.
    at: Point,
    /// The window was resized since the press.
    resized: bool,
}

impl Held {
    /// Whether a release that reached nothing is explained: a resize during
    /// the drag, and no editor pane where the pointer is. Off the pane for any
    /// other cause stays a finding.
    fn explains_a_miss(self, on_the_pane: bool) -> bool {
        self.resized && !on_the_pane
    }
}

struct Run<'a> {
    app: App,
    seed: u64,
    step: u32,
    /// How many of the script's steps were begun.
    taken: usize,
    /// The last steps, each with what it came to and what the fuzzer did
    /// after it, one line each.
    trail: VecDeque<String>,
    how: How<'a>,
    /// The drag under way, while the left button is down in the app.
    held: Option<Held>,
    last_frame: u64,
    /// The next frame is the first after opening or resizing.
    first_frame_next: bool,
    /// The text as the last step left it.
    state: TextState,
    /// The text at the last checkpoint.
    checkpoint: String,
    waits: Waits,
    /// What the left button was sent to do in the step being taken.
    gestures: Gestures,
    /// Where the step being taken put the pointer.
    pointer: Option<Point>,
    /// The step being taken sent nothing.
    unsent: bool,
    /// The fuzzer acted on its own during the step being taken.
    helped: bool,
    /// How many steps the last checkpoint undid.
    undone: usize,
    noted: Vec<Noted>,
    findings: &'a mut Findings,
}

fn click(at: Location, count: u8, modifiers: Modifiers) -> Command {
    Command::Click {
        at,
        button: Button::Left,
        count,
        modifiers,
    }
}

fn key(chord: &str) -> Command {
    // `ctrl-shift-left`; the key itself may be `/` but never `-`.
    let mut parts = chord.split('-').rev();
    let key = parts.next().unwrap_or_default().to_owned();
    let mut modifiers = Modifiers::default();
    for part in parts {
        modifiers.ctrl |= part == "ctrl";
        modifiers.shift |= part == "shift";
    }
    Command::Key { key, modifiers }
}

fn contains(pane: &Target, at: Point) -> bool {
    (pane.x..pane.x + pane.width).contains(&at.x) && (pane.y..pane.y + pane.height).contains(&at.y)
}

/// The window point at `spot` of `pane`.
fn point_in(pane: &Target, spot: Spot) -> Point {
    let across = match spot.x {
        Across::Share(x) => pane.width * x as f32 / 1000.,
        // Never beyond a pane narrower than that.
        Across::Edge(x) => (x as f32).min(pane.width / 2.),
    };
    Point {
        x: pane.x + across,
        y: pane.y + pane.height * spot.y as f32 / 1000.,
    }
}

/// The frames newer than `last` that are over budget, the first of them judged
/// by the larger budget when it is `first_after_a_change`.
fn slow_frames(frames: &[FrameSample], last: u64, first_after_a_change: bool) -> Vec<FrameSample> {
    frames
        .iter()
        .filter(|f| f.frame > last)
        .enumerate()
        .filter(|&(i, f)| {
            let budget = if i == 0 && first_after_a_change {
                FIRST_FRAME_BUDGET_US
            } else {
                FRAME_BUDGET_US
            };
            f.total_us() > budget
        })
        .map(|(_, f)| *f)
        .collect()
}

impl Run<'_> {
    fn record(&mut self, kind: Kind, text: &str) {
        let (seed, step, trail) = (self.seed, self.step, &self.trail);
        let new = self.findings.add(kind, text, || Seen {
            seed,
            step,
            trail: trail.iter().cloned().collect(),
        });
        if new && !self.how.quiet {
            let line = text.lines().next().unwrap_or_default();
            eprintln!("seed {seed} step {step}: new finding: {line}");
        }
    }

    /// Adds a line to the step being taken.
    fn note_down(&mut self, line: &str) {
        if self.how.trace {
            eprintln!("seed {} step {}:   {line}", self.seed, self.step);
        }
        if let Some(entry) = self.trail.back_mut() {
            entry.push_str("\n        ");
            entry.push_str(line);
        }
    }

    /// Sends a command that has to succeed.
    fn send(&mut self, command: Command) -> Result<(), Stop> {
        match self.app.call(command.clone())? {
            Answer::Ok => Ok(()),
            other => Err(Stop::Broken(format!("{command:?} answered {other:?}"))),
        }
    }

    /// Sends an input and notes down what it came to. `None` for typed text
    /// that reached nothing, which is a finding already.
    fn input(&mut self, command: Command) -> Result<Option<InputReport>, Stop> {
        match self.app.call(command.clone())? {
            Answer::Input(report) => {
                self.note_down(&input_text(&report));
                Ok(Some(report))
            }
            // A rewritten script may name a place this app does not have: the
            // run then goes on, and counts as one the fuzzer had to help.
            Answer::Error { message } if message.starts_with(NO_PLACE) => {
                self.note_down(&message);
                self.helped = true;
                Ok(None)
            }
            Answer::Error { message } if message.starts_with(TEXT_LOST) => {
                self.note_down(&message);
                self.record(Kind::Effect, TEXT_LOST);
                Ok(None)
            }
            other => Err(Stop::Broken(format!("{command:?} answered {other:?}"))),
        }
    }

    /// The editor pane; `None` where a narrow window leaves it no width.
    fn pane(&mut self) -> Result<Option<Target>, Stop> {
        let Answer::Targets { targets } = self.app.call(Command::ListTargets)? else {
            return Err(Stop::Broken("cannot list targets".into()));
        };
        let pane = targets.into_iter().find(|t| t.name == "editor-pane");
        match pane {
            Some(pane) if pane.visible => Ok(Some(pane)),
            Some(pane) if pane.width <= 0. && self.window_width()? < ROOM_FOR_THE_EDITOR => {
                Ok(None)
            }
            _ => Err(Stop::Broken("there is no editor pane".into())),
        }
    }

    /// The window point at `spot`, or `None` and a note that nothing is sent.
    fn place(&mut self, spot: Spot) -> Result<Option<Point>, Stop> {
        let point = self.pane()?.map(|pane| point_in(&pane, spot));
        if point.is_none() {
            self.note_down(NO_WIDTH);
            self.findings.excuse(NO_WIDTH);
            self.unsent = true;
        }
        self.pointer = point;
        Ok(point)
    }

    fn window_width(&mut self) -> Result<f32, Stop> {
        Ok(self.window_size()?.0)
    }

    fn window_size(&mut self) -> Result<(f32, f32), Stop> {
        let query = Command::Query {
            what: Query::WindowSize,
        };
        match self.app.call(query)? {
            Answer::WindowSize { width, height } => Ok((width, height)),
            other => Err(Stop::Broken(format!("no window size: {other:?}"))),
        }
    }

    /// Lets the button go, should a drag be under way. The reply is not
    /// returned for judging where it need not have reached anything.
    fn release(&mut self) -> Result<Option<InputReport>, Stop> {
        let Some(held) = self.held.take() else {
            // Its press was not sent, or the fuzzer has let go already.
            self.note_down("not sent: the button is up");
            self.unsent = true;
            return Ok(None);
        };
        let on_the_pane = self.pane()?.is_some_and(|pane| contains(&pane, held.at));
        self.gestures.released = true;
        let report = self.input(Command::MouseUp {
            at: Location::Point(held.at),
            button: Button::Left,
            modifiers: Modifiers::default(),
        })?;
        if held.explains_a_miss(on_the_pane)
            && report.as_ref().is_some_and(|r| r.receiver.is_none())
        {
            self.note_down(OFF_THE_PANE);
            self.findings.excuse(OFF_THE_PANE);
            return Ok(None);
        }
        Ok(report)
    }

    fn app_state(&mut self) -> Result<AppState, Stop> {
        match self.app.call(Command::Query {
            what: Query::AppState,
        })? {
            Answer::AppState(state) => Ok(state),
            other => Err(Stop::Broken(format!("no app state: {other:?}"))),
        }
    }

    /// Checks that the focus is still in the editor, and brings the fuzzer
    /// back to the note should the step have left it. Only leaving the note or
    /// opening a dialog may take the focus.
    fn return_to_the_note(&mut self) -> Result<(), Stop> {
        let mut state = self.app_state()?;
        let left = state.dialog_open || state.note.as_deref() != Some(NOTE);
        if state.dialog_open {
            self.helped = true;
            self.note_down("fuzzer: close the dialog");
            self.input(key("escape"))?;
            state = self.app_state()?;
        }
        if state.note.as_deref() != Some(NOTE) || state.dialog_open {
            self.helped = true;
            return self.open_note();
        }
        if !self.editor_focused()? {
            if !left {
                self.record(Kind::Focus, "the editor lost the focus");
            }
            self.helped = true;
            self.focus_editor()?;
        }
        Ok(())
    }

    fn open_note(&mut self) -> Result<(), Stop> {
        // A button that is down cannot click.
        if self.held.is_some() {
            self.note_down("fuzzer: release the button");
            self.release()?;
        }
        let note = Location::Target(format!("note-{NOTE}"));
        self.note_down("fuzzer: open the note");
        self.input(click(note, 1, Modifiers::default()))?;
        self.focus_editor()?;
        self.first_frame_next = true;
        Ok(())
    }

    fn editor_focused(&mut self) -> Result<bool, Stop> {
        let query = Command::Query {
            what: Query::EditorState,
        };
        match self.app.call(query)? {
            Answer::EditorState(state) => Ok(state.focused),
            other => Err(Stop::Broken(format!("no editor state: {other:?}"))),
        }
    }

    /// Checked, because a key nothing takes is no error: steps without the
    /// focus would be lost unnoticed.
    fn focus_editor(&mut self) -> Result<(), Stop> {
        self.note_down("fuzzer: focus the editor");
        self.send(Command::FocusEditor)?;
        if self.editor_focused()? {
            Ok(())
        } else {
            Err(Stop::Broken("the editor did not take the focus".into()))
        }
    }

    /// Takes `step`; the reply to its input, if it sends one.
    fn perform(&mut self, step: &Step) -> Result<Option<InputReport>, Stop> {
        match step {
            Step::Type(text) => self.input(Command::Type { text: text.clone() }),
            Step::Paste(text) => {
                self.send(Command::SetClipboard { text: text.clone() })?;
                self.input(key("ctrl-v"))
            }
            Step::Key(chord) => self.input(key(chord)),
            Step::Click {
                at,
                count,
                modifiers,
            } => match self.place(*at)? {
                Some(at) => {
                    self.gestures = Gestures {
                        pressed: true,
                        released: true,
                    };
                    self.input(click(Location::Point(at), *count, *modifiers))
                }
                None => Ok(None),
            },
            Step::Press(at) => {
                if self.refuse_a_second_press() {
                    return Ok(None);
                }
                match self.place(*at)? {
                    Some(at) => self.press_at(at),
                    None => Ok(None),
                }
            }
            Step::PressText { line, col } => {
                if self.refuse_a_second_press() {
                    return Ok(None);
                }
                match self.place_in_text(*line, *col)? {
                    Some(at) => self.press_at(at),
                    None => Ok(None),
                }
            }
            Step::Move(to) => match self.place(*to)? {
                Some(to) => self.move_to(to),
                None => Ok(None),
            },
            Step::MoveText { line, col } => match self.place_in_text(*line, *col)? {
                Some(to) => self.move_to(to),
                None => Ok(None),
            },
            Step::Release => self.release(),
            Step::Scroll(dy) => self.scroll(*dy),
            Step::Wait(ms) => {
                self.send(Command::AdvanceClock { ms: *ms })?;
                self.waits.wait(*ms);
                Ok(None)
            }
            Step::ClickText { .. } | Step::DragText { .. } => self.perform_in_text(step),
            Step::Checkpoint => {
                self.checkpoint()?;
                Ok(None)
            }
            Step::Resize(width, height) => {
                self.resize(*width as f32, *height as f32)?;
                Ok(None)
            }
        }
    }

    /// Whether a press has to be left out because the button is down already.
    fn refuse_a_second_press(&mut self) -> bool {
        let down = self.held.is_some();
        if down {
            self.note_down(BUTTON_DOWN);
            self.unsent = true;
        }
        down
    }

    fn press_at(&mut self, at: Point) -> Result<Option<InputReport>, Stop> {
        self.held = Some(Held { at, resized: false });
        self.gestures.pressed = true;
        self.input(Command::MouseDown {
            at: Location::Point(at),
            button: Button::Left,
            modifiers: Modifiers::default(),
        })
    }

    fn move_to(&mut self, to: Point) -> Result<Option<InputReport>, Stop> {
        let pressed = self.held.as_mut().map(|held| {
            held.at = to;
            Button::Left
        });
        self.input(Command::MouseMove {
            at: Location::Point(to),
            pressed,
            modifiers: Modifiers::default(),
        })
    }

    fn scroll(&mut self, dy: i32) -> Result<Option<InputReport>, Stop> {
        // The middle of the pane, where its name would aim too.
        let middle = Spot {
            x: Across::Share(500),
            y: 500,
        };
        match self.place(middle)? {
            Some(at) => self.input(Command::Scroll {
                at: Location::Point(at),
                dx: 0.,
                dy: dy as f32,
                modifiers: Modifiers::default(),
            }),
            None => Ok(None),
        }
    }

    fn resize(&mut self, width: f32, height: f32) -> Result<(), Stop> {
        self.first_frame_next = true;
        if let Some(held) = &mut self.held {
            held.resized = true;
        }
        self.send(Command::Resize { width, height })?;
        let (w, h) = self.window_size()?;
        if (w, h) != (width, height) {
            self.note_down(&format!("the window is {w}x{h}"));
            self.record(Kind::Effect, "a resize did not give the window its size");
        }
        Ok(())
    }

    /// What the reply says about whether `step` did what it has to.
    fn judge(&mut self, step: &Step, report: &InputReport) {
        if let Some(reason) = effects::excuse(step, report) {
            self.findings.excuse(reason);
        }
        if let Some(fault) = effects::fault(step, report) {
            self.record(Kind::Effect, &fault);
        }
    }

    fn check(&mut self) -> Result<(), Stop> {
        // Frames first: the next query draws frames of its own.
        let times = Command::Query {
            what: Query::FrameTimes,
        };
        let Answer::FrameTimes { frames } = self.app.call(times)? else {
            return Err(Stop::Broken("no frame times".into()));
        };
        let mut slow = slow_frames(&frames, self.last_frame, self.first_frame_next);
        if !self.findings.judges_frames() {
            slow.clear();
        }
        if let Some(newest) = frames.last().filter(|f| f.frame > self.last_frame) {
            self.last_frame = newest.frame;
            self.first_frame_next = false;
        }
        if let Some(worst) = slow.iter().max_by_key(|f| f.total_us()) {
            let text = format!("a frame took {:.1} ms", f64::from(worst.total_us()) / 1000.);
            self.record(Kind::SlowFrame, &text);
        }
        let query = Command::Query {
            what: Query::Invariants,
        };
        match self.app.call(query)? {
            Answer::Invariants { problems, .. } => {
                for problem in &problems {
                    self.record(Kind::Invariant, problem);
                }
                Ok(())
            }
            other => Err(Stop::Broken(format!("no invariants: {other:?}"))),
        }
    }

    fn ask_build(&mut self) -> Result<(), Stop> {
        let query = Command::Query { what: Query::Build };
        match self.app.call(query)? {
            Answer::Build { debug } => {
                // A frame made slow on purpose has to be judged in any build.
                self.findings.debug_build = debug && self.how.fault != Some(Fault::SlowFrame);
                Ok(())
            }
            other => Err(Stop::Broken(format!("no build type: {other:?}"))),
        }
    }

    /// Takes `step` and checks what it came to.
    fn take(&mut self, step: &Step) -> Result<(), Stop> {
        // The fuzzer's own: there is no step of the app's to judge.
        if *step == Step::Checkpoint {
            self.perform(step)?;
            self.keep_note(step)?;
            return self.check();
        }
        let typing = self.before_typing(step)?;
        self.gestures = Gestures::default();
        if let Some(report) = self.perform(step)? {
            self.judge(step, &report);
        }
        self.keep_note(step)?;
        self.check_typed(step, typing)?;
        self.return_to_the_note()?;
        if self.helped
            && let Some(noted) = self.noted.last_mut()
        {
            *noted = Noted::Helped;
        }
        self.check_writes(step)?;
        self.check()
    }

    fn keep_note(&mut self, step: &Step) -> Result<(), Stop> {
        if self.how.note {
            let noted = self.what_came_of(step)?;
            self.noted.push(noted);
        }
        Ok(())
    }

    fn found(&self) -> bool {
        self.how
            .until
            .is_some_and(|sought| self.findings.has(sought))
    }

    fn steps(&mut self, steps: &[Step]) -> Result<(), Stop> {
        self.ask_build()?;
        self.open_note()?;
        self.check()?;
        self.set_checkpoint()?;
        // After the start, which the fault would otherwise hit first.
        if let Some(fault) = self.how.fault {
            self.send(Command::InjectFault { fault })?;
        }
        for step in steps {
            if self.found() {
                break;
            }
            // A checkpoint has no number: it goes with the step before it.
            if *step != Step::Checkpoint {
                self.step += 1;
                if self.trail.len() == TRAIL {
                    self.trail.pop_front();
                }
                self.trail.push_back(format!("{}: {step}", self.step));
            }
            if self.how.trace {
                eprintln!("seed {} step {}: {step}", self.seed, self.step);
            }
            self.taken += 1;
            (self.pointer, self.unsent, self.helped) = (None, false, false);
            self.take(step)?;
        }
        Ok(())
    }
}

/// What a run came to, besides its findings.
#[derive(Debug, Default)]
pub(super) struct Ran {
    /// How many of the script's steps were taken.
    pub taken: usize,
    /// With [`How::note`], one per step that was performed to its end.
    pub noted: Vec<Noted>,
}

/// Runs `script` on a new app and adds what is wrong to `findings`, as found
/// in the run of `seed`. A crash or hang ends the run. `Err` means the fuzzer
/// itself failed.
pub(super) fn run(
    bin: &Path,
    seed: u64,
    script: &Script,
    how: How<'_>,
    findings: &mut Findings,
) -> Result<Ran, String> {
    let mut run = Run {
        app: App::start(bin, &script.note(), seed)?,
        seed,
        step: 0,
        taken: 0,
        trail: VecDeque::with_capacity(TRAIL),
        how,
        held: None,
        last_frame: 0,
        first_frame_next: true,
        state: TextState::default(),
        checkpoint: String::new(),
        waits: Waits::default(),
        gestures: Gestures::default(),
        pointer: None,
        unsent: false,
        helped: false,
        undone: 0,
        noted: Vec::new(),
        findings,
    };
    let gone = match run.steps(&script.steps) {
        Ok(()) => {
            let Run {
                app,
                seed,
                step,
                taken,
                trail,
                noted,
                findings,
                ..
            } = run;
            if let Err(gone) = app.quit() {
                let (kind, text) = describe(&gone);
                findings.add(kind, text, || Seen {
                    seed,
                    step,
                    trail: trail.into(),
                });
            }
            return Ok(Ran { taken, noted });
        }
        Err(Stop::Broken(why)) => {
            return Err(format!("seed {seed} step {}: {why}", run.step));
        }
        Err(Stop::Gone(gone)) => gone,
    };
    let (kind, text) = describe(&gone);
    run.record(kind, text);
    Ok(Ran {
        taken: run.taken,
        noted: run.noted,
    })
}

fn describe(gone: &Gone) -> (Kind, &str) {
    match gone {
        Gone::Crash(text) => (Kind::Crash, text),
        Gone::Hang(text) => (Kind::Hang, text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_become_keys_with_modifiers() {
        let expect = |chord: &str, name: &str, ctrl, shift| {
            let Command::Key { key, modifiers } = key(chord) else {
                panic!("not a key");
            };
            assert_eq!(
                (key.as_str(), modifiers.ctrl, modifiers.shift),
                (name, ctrl, shift)
            );
        };
        expect("left", "left", false, false);
        expect("ctrl-shift-left", "left", true, true);
        expect("ctrl-/", "/", true, false);
    }

    #[test]
    fn places_on_the_edge_stay_inside_a_thin_pane() {
        let pane = |width| Target {
            name: "editor-pane".into(),
            x: 100.,
            y: 50.,
            width,
            height: 200.,
            visible: true,
        };
        let edge = Spot {
            x: Across::Edge(4),
            y: 500,
        };
        let at = point_in(&pane(300.), edge);
        assert!(contains(&pane(300.), at) && !contains(&pane(0.), at));
        assert_eq!((at.x, at.y), (104., 150.));
        assert_eq!(point_in(&pane(2.), edge).x, 101.);
    }

    #[test]
    fn only_a_resize_explains_a_release_that_reached_nothing_off_the_pane() {
        let held = |resized| Held {
            at: Point { x: 1., y: 1. },
            resized,
        };
        assert!(held(true).explains_a_miss(false));
        assert!(!held(false).explains_a_miss(false), "nothing moved it");
        assert!(!held(true).explains_a_miss(true), "the pane is still there");
    }

    #[test]
    fn only_new_frames_are_judged_and_the_first_after_a_change_gets_more_time() {
        let frame = |frame, render_us| FrameSample {
            frame,
            render_us,
            ..Default::default()
        };
        let frames = [
            frame(1, 90_000),
            frame(2, 20_000),
            frame(3, 20_000),
            frame(4, 5_000),
        ];
        let numbers = |slow: Vec<FrameSample>| slow.iter().map(|f| f.frame).collect::<Vec<_>>();
        assert_eq!(numbers(slow_frames(&frames, 1, false)), [2, 3]);
        assert_eq!(numbers(slow_frames(&frames, 1, true)), [3]);
        assert_eq!(numbers(slow_frames(&frames, 0, true)), [1, 2, 3]);
    }
}
