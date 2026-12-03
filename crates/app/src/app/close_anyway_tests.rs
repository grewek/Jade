//! A failed save asks "close anyway or cancel" before text is dropped (#237).

use super::save_failure_tests::{
    SavesFail, close_dialog, dialog_open, is_dirty, open, open_on_a_timer, type_into_open_note,
};
use super::tests::{open_app, three_note_vault};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext, VisualTestContext};

fn click(cx: &mut TestAppContext, window: AnyWindowHandle, button: &str) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(button.to_string(), cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn tabs(cx: &mut TestAppContext, app: &Entity<super::JadeApp>) -> Vec<String> {
    cx.update(|cx| {
        app.read(cx)
            .tabs
            .iter()
            .map(|tab| tab.note_id.clone())
            .collect()
    })
}

fn disk(dir: &tempfile::TempDir, note: &str) -> String {
    std::fs::read_to_string(dir.path().join(format!("{note}.md"))).unwrap()
}

/// A vault with note A open and unsaved text in it that cannot be saved.
fn failing_note_a(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    AnyWindowHandle,
    Entity<super::JadeApp>,
    SavesFail,
) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    let fault = SavesFail::arm();
    type_into_open_note(cx, window, &app, "x");
    (dir, window, app, fault)
}

fn close_tab_a(cx: &mut TestAppContext, window: AnyWindowHandle, app: &Entity<super::JadeApp>) {
    cx.update_window(window, |_, window, cx| {
        app.update(cx, |app, cx| app.close_tab(0, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
}

fn open_note_b(cx: &mut TestAppContext, window: AnyWindowHandle, app: &Entity<super::JadeApp>) {
    cx.update_window(window, |_, window, cx| {
        app.update(cx, |app, cx| app.open_note("B".into(), window, cx));
    })
    .unwrap();
    cx.run_until_parked();
}

/// The window's close request, as the close button sends it.
fn ask_to_close(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    let mut visual = VisualTestContext::from_window(window, cx);
    let closed = visual.simulate_close();
    cx.run_until_parked();
    closed
}

#[gpui_kit::test]
fn closing_a_tab_whose_save_fails_asks_and_cancel_keeps_it(cx: &mut TestAppContext) {
    let (dir, window, app, _fault) = failing_note_a(cx);

    close_tab_a(cx, window, &app);
    assert!(dialog_open(cx, window), "the user is asked");
    assert_eq!(
        tabs(cx, &app),
        ["A"],
        "nothing is dropped before the answer"
    );

    click(cx, window, "cancel");
    assert!(!dialog_open(cx, window));
    assert_eq!(tabs(cx, &app), ["A"], "cancel keeps the tab");
    assert!(is_dirty(cx, &app, 0), "and its unsaved text");
    assert_eq!(disk(&dir, "A"), "A");
}

#[gpui_kit::test]
fn closing_a_tab_anyway_drops_the_text_knowingly(cx: &mut TestAppContext) {
    let (dir, window, app, _fault) = failing_note_a(cx);

    close_tab_a(cx, window, &app);
    click(cx, window, "ok");

    assert!(tabs(cx, &app).is_empty(), "close anyway closes the tab");
    assert!(!dialog_open(cx, window), "and asks nothing more");
    assert_eq!(disk(&dir, "A"), "A", "the lost text never reached the disk");
}

#[gpui_kit::test]
fn a_tab_closed_anyway_and_reopened_is_a_fresh_clean_tab(cx: &mut TestAppContext) {
    let (_dir, window, app, _fault) = failing_note_a(cx);

    close_tab_a(cx, window, &app);
    // An autosave while the question is open fails on its own account.
    type_into_open_note(cx, window, &app, "y");
    super::save_failure_tests::autosave(cx, &app);
    click(cx, window, "ok");
    open(cx, window, "A");

    assert_eq!(tabs(cx, &app), ["A"]);
    assert!(!is_dirty(cx, &app, 0), "a late result does not touch it");
    let text = cx.update(|cx| {
        app.read(cx)
            .active_editor_for_test(cx)
            .buffer()
            .text()
            .to_owned()
    });
    assert_eq!(text, "A");
}

#[gpui_kit::test]
fn opening_another_note_over_a_failing_tab_asks_and_cancel_keeps_it(cx: &mut TestAppContext) {
    let (dir, window, app, _fault) = failing_note_a(cx);

    open_note_b(cx, window, &app);
    assert!(dialog_open(cx, window), "the user is asked");
    assert_eq!(tabs(cx, &app), ["A"]);

    click(cx, window, "cancel");
    assert_eq!(tabs(cx, &app), ["A"], "cancel keeps the note in its tab");
    assert!(is_dirty(cx, &app, 0));
    assert_eq!(disk(&dir, "A"), "A");
}

#[gpui_kit::test]
fn opening_another_note_anyway_replaces_the_failing_tab(cx: &mut TestAppContext) {
    let (dir, window, app, _fault) = failing_note_a(cx);

    open_note_b(cx, window, &app);
    click(cx, window, "ok");

    assert_eq!(tabs(cx, &app), ["B"], "the other note takes the tab");
    assert!(!is_dirty(cx, &app, 0));
    assert_eq!(disk(&dir, "A"), "A");
    assert!(!dialog_open(cx, window));
}

#[gpui_kit::test]
fn quitting_with_a_failing_save_asks_and_cancel_keeps_the_window(cx: &mut TestAppContext) {
    let (dir, window, app, _fault) = failing_note_a(cx);

    assert!(!ask_to_close(cx, window), "the window does not close yet");
    assert!(dialog_open(cx, window), "the user is asked");

    click(cx, window, "cancel");
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
    assert_eq!(tabs(cx, &app), ["A"]);
    assert!(is_dirty(cx, &app, 0));
    assert_eq!(disk(&dir, "A"), "A");
}

#[gpui_kit::test]
fn quitting_anyway_closes_the_window_without_the_text(cx: &mut TestAppContext) {
    let (dir, window, _app, _fault) = failing_note_a(cx);

    assert!(!ask_to_close(cx, window));
    click(cx, window, "ok");

    assert_eq!(cx.update(|cx| cx.windows().len()), 0, "quit anyway closes");
    assert_eq!(disk(&dir, "A"), "A");
}

#[gpui_kit::test]
fn quitting_when_every_save_works_asks_nothing_and_saves(cx: &mut TestAppContext) {
    let (dir, window, _app, fault) = failing_note_a(cx);
    drop(fault);

    assert!(ask_to_close(cx, window), "the window may close");
    assert!(!dialog_open(cx, window));
    assert!(disk(&dir, "A").contains('x'), "the text was saved first");
}

#[gpui_kit::test]
fn a_failing_save_that_is_refused_twice_asks_both_times(cx: &mut TestAppContext) {
    let (_dir, window, app, _fault) = failing_note_a(cx);

    close_tab_a(cx, window, &app);
    close_dialog(cx, window);
    close_tab_a(cx, window, &app);

    assert!(
        dialog_open(cx, window),
        "closing the question is a cancel, and it asks again"
    );
    assert_eq!(tabs(cx, &app), ["A"]);
}

#[test]
fn several_failed_notes_are_named_in_one_title() {
    let names = ["a", "b", "c", "d", "e", "f", "g"].map(String::from);
    let (title, list) = super::dialogs::save_failed_words(&names);
    assert_eq!(title, "Could not save 7 notes");
    assert_eq!(list, " Not saved: a, b, c, d, e, and 2 more.");
    let (title, list) = super::dialogs::save_failed_words(&names[..1]);
    assert_eq!(title, "Could not save \"a\"");
    assert!(list.is_empty());
}

#[gpui_kit::test]
fn a_save_pending_when_a_tab_is_closed_anyway_does_not_touch_the_reopened_tab(
    cx: &mut TestAppContext,
) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    // Every write fails, each after a message from `release`: the first goes
    // at once (the close), the second waits for the timer.
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let gate = std::sync::Mutex::new(gate);
    app.update(cx, |app, _| {
        app.vault.set_save_hooks(
            Box::new(move |_, _| {
                gate.lock().unwrap().recv().ok();
                Err(std::io::Error::other("disk full"))
            }),
            || {},
        );
    });
    type_into_open_note(cx, window, &app, "x");
    release.send(()).unwrap();
    close_tab_a(cx, window, &app);
    assert!(dialog_open(cx, window));

    // A save queued while the question is open fails after the answer.
    cx.update_window(window, |_, _, cx| {
        app.update(cx, |app, cx| {
            app.request_save(0, super::tabs::Notice::Never, cx)
        })
    })
    .unwrap()
    .unwrap();
    let timer = open_on_a_timer(release);
    click(cx, window, "ok");
    open(cx, window, "A");
    app.update(cx, |app, cx| app.settle_saves(cx));

    timer.join().unwrap();
    assert!(!is_dirty(cx, &app, 0), "the late failure meets no new tab");
}

#[gpui_kit::test]
fn a_second_close_request_while_asked_opens_no_second_question(cx: &mut TestAppContext) {
    let (_dir, window, app, _fault) = failing_note_a(cx);

    assert!(!ask_to_close(cx, window));
    assert!(!ask_to_close(cx, window), "still refused");
    click(cx, window, "cancel");
    assert!(
        !dialog_open(cx, window),
        "one answer closes the only question"
    );
    assert_eq!(tabs(cx, &app), ["A"]);
}

/// Opens the delete dialog, a stand-in for any other dialog.
fn open_other_dialog(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    app: &Entity<super::JadeApp>,
) {
    cx.update_window(window, |_, window, cx| {
        super::JadeApp::open_delete_dialog("B".into(), "B".into(), app.clone(), window, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// With the question answered by `answer`, another open dialog must not
/// make the window's close button do nothing (#262).
fn answered_question_leaves_the_close_button_working(
    cx: &mut TestAppContext,
    answer: fn(&mut TestAppContext, AnyWindowHandle),
) {
    let (dir, window, app, fault) = failing_note_a(cx);
    close_tab_a(cx, window, &app);
    answer(cx, window);
    assert!(!dialog_open(cx, window));

    open_other_dialog(cx, window, &app);
    assert!(!ask_to_close(cx, window), "the failing save is asked about");
    close_dialog(cx, window);
    assert!(dialog_open(cx, window), "the question was on top of it");

    // With the save working, the window saves and closes.
    drop(fault);
    assert!(ask_to_close(cx, window));
    assert!(disk(&dir, "A").contains('x'));
}

#[gpui_kit::test]
fn another_dialog_after_a_cancelled_question_does_not_block_closing(cx: &mut TestAppContext) {
    answered_question_leaves_the_close_button_working(cx, |cx, window| click(cx, window, "cancel"));
}

#[gpui_kit::test]
fn another_dialog_after_a_dismissed_question_does_not_block_closing(cx: &mut TestAppContext) {
    answered_question_leaves_the_close_button_working(cx, close_dialog);
}

#[gpui_kit::test]
fn another_dialog_after_close_anyway_does_not_block_closing(cx: &mut TestAppContext) {
    let (_dir, window, app, _fault) = failing_note_a(cx);
    close_tab_a(cx, window, &app);
    click(cx, window, "ok");
    open(cx, window, "A");
    type_into_open_note(cx, window, &app, "y");

    // A tab closed anyway used the same flag.
    open_other_dialog(cx, window, &app);
    assert!(!ask_to_close(cx, window), "a new failure is asked about");
    close_dialog(cx, window);
    assert!(dialog_open(cx, window), "the question was on top of it");
}
