//! What the fuzzer's checkpoints need from the app: a clock that can be moved
//! on, so that the autosave runs, and a checkpoint in the undo history.

use jade_debug_protocol::{Query, SinceMark};

use super::*;

fn since_mark(app: &mut App, cx: &mut TestAppContext) -> (usize, SinceMark) {
    let query = Command::Query {
        what: Query::TextState,
    };
    match app.run(cx, query) {
        Answer::TextState(state) => (state.undo_depth, state.since_mark),
        other => panic!("not a text state: {other:?}"),
    }
}

fn type_text(app: &mut App, cx: &mut TestAppContext, text: &str) {
    app.input(cx, Command::Type { text: text.into() });
}

#[gpui_kit::test]
fn the_autosave_runs_once_the_clock_is_moved_on(cx: &mut TestAppContext) {
    let mut app = open(cx, "text");
    app.focus_editor(cx);
    type_text(&mut app, cx, "new ");
    let path = app._vault.path().join("Note.md");
    let saved = || std::fs::read_to_string(&path).unwrap();
    assert_eq!(saved(), "text", "nothing is due yet");
    assert_eq!(app.run(cx, Command::AdvanceClock { ms: 1000 }), Answer::Ok);
    assert_eq!(saved(), app.text(cx));
    assert_eq!(saved(), "new text");
}

#[gpui_kit::test]
fn a_checkpoint_ends_the_undo_group(cx: &mut TestAppContext) {
    let mut app = open(cx, "text");
    app.focus_editor(cx);
    type_text(&mut app, cx, "ab");
    assert_eq!(app.run(cx, Command::MarkHistory), Answer::Ok);
    assert_eq!(since_mark(&mut app, cx), (1, SinceMark::Steps(0)));
    // Without the checkpoint this would merge into the step of "ab".
    type_text(&mut app, cx, "c");
    assert_eq!(since_mark(&mut app, cx), (2, SinceMark::Steps(1)));
    app.input(cx, chord("z", true, false));
    assert_eq!(app.text(cx), "abtext");
}

#[gpui_kit::test]
fn a_second_clock_step_does_not_replace_one_not_yet_taken(cx: &mut TestAppContext) {
    let app = open(cx, "text");
    let app = app.app.downgrade();
    // Without the app's loop between them, which takes the step.
    let mut ask = |ms| cx.update(|cx| execute(Command::AdvanceClock { ms }, &app, cx));
    assert_eq!(ask(10), Answer::Ok);
    let second = ask(20);
    assert!(matches!(second, Answer::Error { .. }), "{second:?}");
    let taken = crate::debug_server::clock::take_step();
    assert_eq!(taken, Some(std::time::Duration::from_millis(10)));
}

#[gpui_kit::test]
fn the_clock_does_not_jump_too_far(cx: &mut TestAppContext) {
    let mut app = open(cx, "text");
    let answer = app.run(cx, Command::AdvanceClock { ms: u32::MAX });
    assert!(matches!(answer, Answer::Error { .. }), "{answer:?}");
}
