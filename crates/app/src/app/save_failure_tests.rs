//! A save that fails must never mark a note clean (#237).

use super::tests::{open_app, temp_vault, three_note_vault};
use gpui_kit::component::WindowExt;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, Focusable, TestAppContext};
use jade_debug_protocol::Fault;

/// Makes every save fail until dropped.
pub(super) struct SavesFail;

impl SavesFail {
    pub(super) fn arm() -> Self {
        crate::debug_server::faults::arm(Fault::SaveFails);
        Self
    }
}

impl Drop for SavesFail {
    fn drop(&mut self) {
        crate::debug_server::faults::disarm();
    }
}

pub(super) fn type_into_open_note(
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

pub(super) fn open(cx: &mut TestAppContext, window: AnyWindowHandle, note: &str) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(note.to_string(), cx);
        window.render_frame(cx);
    })
    .unwrap();
}

/// Lets the autosave fire and the writer thread finish.
pub(super) fn autosave(cx: &mut TestAppContext, app: &Entity<super::JadeApp>) {
    cx.executor().advance_clock(super::AUTOSAVE_DEBOUNCE);
    cx.run_until_parked();
    app.update(cx, |app, cx| app.settle_saves(cx));
}

pub(super) fn dialog_open(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    cx.update_window(window, |_, window, cx| window.has_active_dialog(cx))
        .unwrap()
}

pub(super) fn close_dialog(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.close_dialog(cx))
        .unwrap();
    cx.run_until_parked();
}

pub(super) fn is_dirty(cx: &mut TestAppContext, app: &Entity<super::JadeApp>, ix: usize) -> bool {
    cx.update(|cx| app.read(cx).tabs[ix].dirty)
}

#[gpui_kit::test]
fn a_failed_autosave_keeps_the_tab_dirty_tells_once_and_retries(cx: &mut TestAppContext) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    let fault = SavesFail::arm();

    type_into_open_note(cx, window, &app, "x");
    autosave(cx, &app);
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
    autosave(cx, &app);
    assert!(is_dirty(cx, &app, 0));
    assert!(!dialog_open(cx, window), "told once per run of failures");

    drop(fault);
    type_into_open_note(cx, window, &app, "z");
    autosave(cx, &app);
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
    autosave(cx, &app);
    assert!(dialog_open(cx, window));
}

#[gpui_kit::test]
fn a_refused_action_says_why_even_after_the_autosave_has_told(cx: &mut TestAppContext) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    let _fault = SavesFail::arm();
    type_into_open_note(cx, window, &app, "x");
    autosave(cx, &app);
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
    autosave(cx, &app);
    assert!(!is_dirty(cx, &app, 0));
    assert!(!dialog_open(cx, window));
}

/// Makes the writer wait for a message on the returned sender before each
/// write. Call before the first save.
fn hold_writes(
    cx: &mut TestAppContext,
    app: &Entity<super::JadeApp>,
) -> std::sync::mpsc::Sender<()> {
    let (open, gate) = std::sync::mpsc::channel::<()>();
    let gate = std::sync::Mutex::new(gate);
    app.update(cx, |app, _| {
        app.vault.set_save_hooks(
            Box::new(move |path, text| {
                gate.lock().unwrap().recv().ok();
                jade_core::Note::save_path(path, text)
            }),
            || {},
        );
    });
    open
}

pub(super) fn open_on_a_timer(open: std::sync::mpsc::Sender<()>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(50));
        open.send(()).unwrap();
    })
}

#[gpui_kit::test]
fn the_autosave_does_not_wait_for_the_disk(cx: &mut TestAppContext) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    let gate = hold_writes(cx, &app);
    type_into_open_note(cx, window, &app, "x");

    // The writer is held: the autosave returns all the same.
    cx.executor().advance_clock(super::AUTOSAVE_DEBOUNCE);
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("A.md")).unwrap(),
        "A"
    );
    assert!(is_dirty(cx, &app, 0), "dirty until the write is done");

    gate.send(()).unwrap();
    app.update(cx, |app, cx| app.settle_saves(cx));
    assert!(
        std::fs::read_to_string(dir.path().join("A.md"))
            .unwrap()
            .contains('x')
    );
    assert!(!is_dirty(cx, &app, 0));
}

#[gpui_kit::test]
fn an_edit_made_while_a_save_is_written_keeps_the_tab_dirty(cx: &mut TestAppContext) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    let gate = hold_writes(cx, &app);
    type_into_open_note(cx, window, &app, "x");
    cx.executor().advance_clock(super::AUTOSAVE_DEBOUNCE);
    cx.run_until_parked();

    type_into_open_note(cx, window, &app, "y");
    gate.send(()).unwrap();
    app.update(cx, |app, cx| app.settle_saves(cx));
    assert!(
        is_dirty(cx, &app, 0),
        "the written text lacks the last edit"
    );
    // The writer holds the text as it was at the save, not the live buffer (#239).
    let written = std::fs::read_to_string(dir.path().join("A.md")).unwrap();
    assert!(
        written.contains('x') && !written.contains('y'),
        "{written:?}"
    );

    gate.send(()).unwrap();
    autosave(cx, &app);
    assert!(!is_dirty(cx, &app, 0));
    let on_disk = std::fs::read_to_string(dir.path().join("A.md")).unwrap();
    assert!(
        on_disk.contains('x') && on_disk.contains('y'),
        "{on_disk:?}"
    );
}

#[gpui_kit::test]
fn a_note_closed_and_reopened_shows_its_latest_text(cx: &mut TestAppContext) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    let gate = hold_writes(cx, &app);
    type_into_open_note(cx, window, &app, "x");
    let release = open_on_a_timer(gate);

    cx.update_window(window, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.close_tab(0, window, cx);
            app.open_note("A".into(), window, cx);
        });
    })
    .unwrap();
    release.join().unwrap();

    let text = cx.update(|cx| {
        app.read(cx)
            .editor()
            .unwrap()
            .read(cx)
            .buffer()
            .text()
            .to_owned()
    });
    assert!(
        text.contains('x'),
        "the editor shows the new text: {text:?}"
    );
    assert!(
        std::fs::read_to_string(dir.path().join("A.md"))
            .unwrap()
            .contains('x')
    );
}

#[gpui_kit::test]
fn a_rename_waits_for_the_pending_saves(cx: &mut TestAppContext) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    let gate = hold_writes(cx, &app);
    type_into_open_note(cx, window, &app, "x");
    cx.executor().advance_clock(super::AUTOSAVE_DEBOUNCE);
    cx.run_until_parked();
    let release = open_on_a_timer(gate);

    cx.update_window(window, |_, window, cx| {
        app.update(cx, |app, cx| app.rename_note("B", "Renamed", window, cx));
    })
    .unwrap();
    release.join().unwrap();

    assert!(dir.path().join("Renamed.md").exists());
    assert!(
        std::fs::read_to_string(dir.path().join("A.md"))
            .unwrap()
            .contains('x')
    );
}

#[gpui_kit::test]
fn search_finds_the_new_text_once_the_write_completes(cx: &mut TestAppContext) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    let gate = hold_writes(cx, &app);
    type_into_open_note(cx, window, &app, "zebra");
    cx.executor().advance_clock(super::AUTOSAVE_DEBOUNCE);
    cx.run_until_parked();
    let search = |cx: &mut TestAppContext| {
        app.update(cx, |app, cx| app.search.refresh(&app.vault, cx));
        cx.run_until_parked();
        app.read_with(cx, |app, _| app.search.results().len())
    };
    app.update(cx, |app, _| app.search.set_query_for_test("zebra"));
    assert_eq!(search(cx), 0, "not written yet");

    gate.send(()).unwrap();
    app.update(cx, |app, cx| app.settle_saves(cx));

    assert_eq!(search(cx), 1);
}

#[gpui_kit::test]
fn quitting_waits_for_the_pending_save(cx: &mut TestAppContext) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    let gate = hold_writes(cx, &app);
    type_into_open_note(cx, window, &app, "x");
    cx.executor().advance_clock(super::AUTOSAVE_DEBOUNCE);
    cx.run_until_parked();
    // One write for the pending autosave, one for the save at quit.
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(50));
        gate.send(()).unwrap();
        gate.send(()).ok();
    });

    cx.quit();

    let on_disk = std::fs::read_to_string(dir.path().join("A.md")).unwrap();
    release.join().unwrap();
    assert!(on_disk.contains('x'), "{on_disk:?}");
}

#[gpui_kit::test]
fn a_failed_save_that_a_later_one_made_good_refuses_nothing(cx: &mut TestAppContext) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    let (gate, held) = std::sync::mpsc::channel::<()>();
    let (started, running) = std::sync::mpsc::channel::<()>();
    let held = std::sync::Mutex::new(held);
    let first = std::sync::atomic::AtomicBool::new(true);
    app.update(cx, |app, _| {
        app.vault.set_save_hooks(
            Box::new(move |path, text| {
                started.send(()).ok();
                held.lock().unwrap().recv().ok();
                if first.swap(false, std::sync::atomic::Ordering::Relaxed) {
                    return Err(std::io::Error::other("disk full"));
                }
                jade_core::Note::save_path(path, text)
            }),
            || {},
        );
    });
    type_into_open_note(cx, window, &app, "x");
    cx.executor().advance_clock(super::AUTOSAVE_DEBOUNCE);
    cx.run_until_parked();
    // The autosave is running, so closing queues a second save behind it.
    running.recv().unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(50));
        gate.send(()).unwrap();
        gate.send(()).unwrap();
    });

    cx.update_window(window, |_, window, cx| {
        app.update(cx, |app, cx| app.close_tab(0, window, cx));
    })
    .unwrap();
    release.join().unwrap();
    cx.run_until_parked();

    assert_eq!(cx.update(|cx| app.read(cx).tabs.len()), 0);
    assert!(!dialog_open(cx, window), "nothing was lost");
}

/// Without `settle_saves`: the writer thread's signal alone brings the result.
#[gpui_kit::test]
fn a_finished_save_wakes_the_app(cx: &mut TestAppContext) {
    let dir = three_note_vault();
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "A");
    type_into_open_note(cx, window, &app, "x");
    cx.executor().advance_clock(super::AUTOSAVE_DEBOUNCE);

    let started = std::time::Instant::now();
    loop {
        cx.run_until_parked();
        if !is_dirty(cx, &app, 0) {
            break;
        }
        assert!(started.elapsed().as_secs() < 10, "the app was not woken");
        std::thread::yield_now();
    }
}

fn linking_vault(count: usize) -> tempfile::TempDir {
    let dir = temp_vault();
    std::fs::write(dir.path().join("Target.md"), "target").unwrap();
    for i in 0..count {
        std::fs::write(dir.path().join(format!("L{i}.md")), "see [[Target]]").unwrap();
    }
    dir
}

#[gpui_kit::test]
fn failed_link_rewrites_are_told_once_in_their_own_words(cx: &mut TestAppContext) {
    let dir = linking_vault(3);
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    let _fault = SavesFail::arm();

    cx.update_window(window, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.rename_note("Target", "Renamed", window, cx)
        });
    })
    .unwrap();
    cx.run_until_parked();
    app.update(cx, |app, cx| app.settle_saves(cx));
    cx.run_until_parked();

    assert!(dialog_open(cx, window), "the user is told");
    close_dialog(cx, window);
    app.update(cx, |app, cx| app.settle_saves(cx));
    cx.run_until_parked();
    assert!(!dialog_open(cx, window), "once for the three notes");
    for i in 0..3 {
        let text = std::fs::read_to_string(dir.path().join(format!("L{i}.md"))).unwrap();
        assert_eq!(
            text, "see [[Target]]",
            "a failed write leaves the note as it was"
        );
    }
    assert!(dir.path().join("Renamed.md").exists());
}

#[gpui_kit::test]
fn an_open_rewritten_note_reloads_without_waiting_for_the_writer(cx: &mut TestAppContext) {
    let dir = linking_vault(2);
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    open(cx, window, "L1");
    let gate = hold_writes(cx, &app);
    gate.send(()).unwrap(); // the save of the open tab before the rename

    cx.update_window(window, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.rename_note("Target", "Renamed", window, cx)
        });
    })
    .unwrap();

    let shown = cx.update(|cx| {
        app.read(cx)
            .editor()
            .unwrap()
            .read(cx)
            .buffer()
            .text()
            .to_owned()
    });
    assert_eq!(
        shown, "see [[Renamed]]",
        "taken from the rewrite, not the disk"
    );
    assert!(!is_dirty(cx, &app, 0));
    let on_disk = std::fs::read_to_string(dir.path().join("L1.md")).unwrap();
    assert_eq!(on_disk, "see [[Target]]", "the writer has not run");
    gate.send(()).unwrap();
    gate.send(()).unwrap();
    app.update(cx, |app, cx| app.settle_saves(cx));
    let on_disk = std::fs::read_to_string(dir.path().join("L1.md")).unwrap();
    assert_eq!(on_disk, "see [[Renamed]]");
    assert!(!is_dirty(cx, &app, 0));
}

fn rename_via_app(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    app: &Entity<super::JadeApp>,
    id: &str,
    to: &str,
) {
    cx.update_window(window, |_, window, cx| {
        app.update(cx, |app, cx| app.rename_note(id, to, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
}

fn untold(cx: &mut TestAppContext, app: &Entity<super::JadeApp>) -> usize {
    cx.update(|cx| app.read(cx).failed_rewrites.len())
}

#[gpui_kit::test]
fn rewrites_that_fail_one_after_another_are_all_told_in_one_dialog(cx: &mut TestAppContext) {
    let dir = linking_vault(3);
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    let (open, gate) = std::sync::mpsc::channel::<()>();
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
    rename_via_app(cx, window, &app, "Target", "Renamed");

    // The first write fails while the others still wait: nothing is told yet.
    open.send(()).unwrap();
    while untold(cx, &app) < 1 {
        app.update(cx, |app, cx| app.collect_saves(cx));
        std::thread::yield_now();
    }
    cx.run_until_parked();
    assert!(!dialog_open(cx, window), "the run is not over yet");

    open.send(()).unwrap();
    open.send(()).unwrap();
    app.update(cx, |app, cx| app.settle_saves(cx));
    cx.run_until_parked();

    assert_eq!(untold(cx, &app), 0, "all three were told");
    assert!(dialog_open(cx, window));
    close_dialog(cx, window);
    assert!(!dialog_open(cx, window), "in one dialog");
}

#[gpui_kit::test]
fn failures_of_an_earlier_rename_are_still_told_by_the_next_one(cx: &mut TestAppContext) {
    let dir = temp_vault();
    for name in ["Target", "Other"] {
        std::fs::write(dir.path().join(format!("{name}.md")), name).unwrap();
    }
    for i in 0..2 {
        let text = "[[Target]] [[Other]]";
        std::fs::write(dir.path().join(format!("L{i}.md")), text).unwrap();
    }
    let (window, app) = open_app(cx, dir.path().to_path_buf());
    let _fault = SavesFail::arm();

    rename_via_app(cx, window, &app, "Target", "Renamed");
    rename_via_app(cx, window, &app, "Other", "Renamed2");
    app.update(cx, |app, cx| app.settle_saves(cx));
    cx.run_until_parked();

    assert_eq!(untold(cx, &app), 0);
    let mut told = 0;
    while dialog_open(cx, window) {
        close_dialog(cx, window);
        told += 1;
        assert!(told < 5);
    }
    assert!(told >= 1, "the failures of both renames are told");
}
