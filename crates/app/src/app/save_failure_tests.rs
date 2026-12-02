//! A save that fails must never mark a note clean (#237).

use super::tests::{open_app, temp_vault, three_note_vault};
use gpui_kit::component::WindowExt;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, Focusable, TestAppContext};
use jade_debug_protocol::Fault;

/// Makes every save fail until dropped.
struct SavesFail;

impl SavesFail {
    fn arm() -> Self {
        crate::debug_server::faults::arm(Fault::SaveFails);
        Self
    }
}

impl Drop for SavesFail {
    fn drop(&mut self) {
        crate::debug_server::faults::disarm();
    }
}

fn type_into_open_note(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    app: &Entity<super::JadeApp>,
    text: &str,
) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let editor = app.read(cx).editor().cloned().expect("editor is open");
        editor.read(cx).focus_handle(cx).focus(window, cx);
        window.render_frame(cx);
        window.input(text, cx);
    })
    .unwrap();
}

fn open(cx: &mut TestAppContext, window: AnyWindowHandle, note: &str) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(note.to_string(), cx);
        window.render_frame(cx);
    })
    .unwrap();
}

fn autosave(cx: &mut TestAppContext) {
    cx.executor().advance_clock(super::AUTOSAVE_DEBOUNCE);
    cx.run_until_parked();
}

fn dialog_open(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    cx.update_window(window, |_, window, cx| window.has_active_dialog(cx))
        .unwrap()
}

fn close_dialog(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.close_dialog(cx))
        .unwrap();
    cx.run_until_parked();
}

fn is_dirty(cx: &mut TestAppContext, app: &Entity<super::JadeApp>, ix: usize) -> bool {
    cx.update(|cx| app.read(cx).tabs[ix].dirty)
}

#[gpui_kit::test]
fn a_failed_autosave_keeps_the_tab_dirty_tells_once_and_retries(cx: &mut TestAppContext) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    let fault = SavesFail::arm();

    type_into_open_note(cx, window, &app, "x");
    autosave(cx);
    assert!(
        is_dirty(cx, &app, 0),
        "a failed save does not mark the note clean"
    );
    assert!(dialog_open(cx, window), "the user is told");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("A.md")).unwrap(),
        "A"
    );

    close_dialog(cx, window);
    type_into_open_note(cx, window, &app, "y");
    autosave(cx);
    assert!(is_dirty(cx, &app, 0));
    assert!(!dialog_open(cx, window), "told once per run of failures");

    drop(fault);
    type_into_open_note(cx, window, &app, "z");
    autosave(cx);
    assert!(
        !is_dirty(cx, &app, 0),
        "the next save that works clears the mark"
    );
    assert!(
        std::fs::read_to_string(dir.path().join("A.md"))
            .unwrap()
            .contains('z')
    );

    // A new run of failures is announced again.
    let _fault = SavesFail::arm();
    type_into_open_note(cx, window, &app, "w");
    autosave(cx);
    assert!(dialog_open(cx, window));
}

#[gpui_kit::test]
fn a_refused_action_says_why_even_after_the_autosave_has_told(cx: &mut TestAppContext) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    let _fault = SavesFail::arm();
    type_into_open_note(cx, window, &app, "x");
    autosave(cx);
    assert!(dialog_open(cx, window));
    close_dialog(cx, window);

    cx.update_window(window, |_, window, cx| {
        app.update(cx, |app, cx| app.close_tab(0, window, cx));
    })
    .unwrap();
    cx.run_until_parked();

    assert_eq!(cx.update(|cx| app.read(cx).tabs.len()), 1);
    assert!(dialog_open(cx, window), "the refused close is explained");
}

#[gpui_kit::test]
fn a_tab_whose_save_fails_stays_open_when_closed(cx: &mut TestAppContext) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    let _fault = SavesFail::arm();
    type_into_open_note(cx, window, &app, "x");

    cx.update_window(window, |_, window, cx| {
        app.update(cx, |app, cx| app.close_tab(0, window, cx));
    })
    .unwrap();
    cx.run_until_parked();

    assert_eq!(
        cx.update(|cx| app.read(cx).tabs.len()),
        1,
        "the text is not dropped"
    );
    assert!(dialog_open(cx, window));
}

#[gpui_kit::test]
fn a_note_whose_save_fails_is_not_replaced_by_opening_another(cx: &mut TestAppContext) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    let _fault = SavesFail::arm();
    type_into_open_note(cx, window, &app, "x");

    cx.update_window(window, |_, window, cx| {
        app.update(cx, |app, cx| app.open_note("B".into(), window, cx));
    })
    .unwrap();
    cx.run_until_parked();

    let shown = cx.update(|cx| app.read(cx).tabs[0].note_id.clone());
    assert_eq!(shown, "A");
}

#[gpui_kit::test]
fn a_rename_is_refused_while_a_save_fails(cx: &mut TestAppContext) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    let _fault = SavesFail::arm();
    type_into_open_note(cx, window, &app, "x");

    cx.update_window(window, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.rename_note("B", "Renamed", window, cx);
            app.rename_folder("nowhere", "Other", window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();

    assert!(dir.path().join("B.md").exists(), "the vault is unchanged");
    assert!(!dir.path().join("Renamed.md").exists());
    assert!(dialog_open(cx, window));
}

#[gpui_kit::test]
fn a_save_that_works_does_not_tell_anything(cx: &mut TestAppContext) {
    let dir = temp_vault();
    std::fs::write(dir.path().join("A.md"), "A").unwrap();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    type_into_open_note(cx, window, &app, "x");
    autosave(cx);
    assert!(!is_dirty(cx, &app, 0));
    assert!(!dialog_open(cx, window));
}
