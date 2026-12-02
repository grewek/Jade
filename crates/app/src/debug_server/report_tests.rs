//! What input replies say, against a whole app window.

use gpui_kit::component::WindowExt;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, KeyBinding, TestAppContext, WindowOptions};
use jade_debug_protocol::{
    Answer, Button, Command, Consumed, InputReport, Location, Modifiers, Point, UNNAMED_FOCUS,
};

use super::commands::execute;
use crate::JadeApp;
use crate::app::{DeleteNote, RenameNote};

mod checkpoint_tests;
mod places_tests;
mod writes_tests;

/// Where the third line's checkbox and the first region's divider grip are
/// drawn, from the editor's top left.
const CHECKBOX: (f32, f32) = (8., 60.);
const DIVIDER_Y: f32 = 63.;
/// The grip of a body row in the table test that a drag upwards moves.
const ROW_GRIP: (f32, f32) = (2., 117.);
const COLUMNS: &str = "before\n\n::: columns\n\nleft\n\n---\n\nright\n\n:::\n\nafter";

struct App {
    window: AnyWindowHandle,
    app: Entity<JadeApp>,
    // The registry of named elements is filled only while this is set.
    _vault: tempfile::TempDir,
}

/// An app showing the note `text`, opened by a click, so the note list has the
/// focus.
fn open(cx: &mut TestAppContext, text: &str) -> App {
    let vault = tempfile::tempdir().unwrap();
    std::fs::write(vault.path().join("Note.md"), text).unwrap();
    std::fs::write(vault.path().join("Other.md"), "other").unwrap();
    // SAFETY: tests run single-threaded (`--test-threads=1`).
    unsafe { std::env::set_var("JADE_DEBUG_SOCKET", vault.path().join("unused.sock")) };
    let path = vault.path().to_path_buf();
    cx.executor().allow_parking(); // the writer thread wakes the app
    let (window, app) = cx.update(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys(crate::text_editor::key_bindings());
        cx.bind_keys([
            KeyBinding::new("f2", RenameNote, Some("NoteList")),
            KeyBinding::new("backspace", DeleteNote, Some("NoteList")),
        ]);
        crate::theme::ThemeEngine::install(None, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
            cx.new(|cx| JadeApp::new(path, window, cx))
        })
        .unwrap()
    });
    let mut app = App {
        window,
        app,
        _vault: vault,
    };
    app.draw(cx);
    app.input(cx, click(Location::Target("note-Note".into())));
    app
}

impl App {
    fn draw(&mut self, cx: &mut TestAppContext) {
        for _ in 0..2 {
            cx.update_window(self.window, |_, window, cx| window.render_frame(cx))
                .unwrap();
            cx.run_until_parked();
        }
    }

    fn run(&mut self, cx: &mut TestAppContext, command: Command) -> Answer {
        let app = self.app.downgrade();
        let answer = cx.update(|cx| execute(command, &app, cx));
        // As the headless loop does.
        if let Some(step) = super::clock::take_step() {
            cx.executor().advance_clock(step);
            cx.run_until_parked();
            self.app.update(cx, |app, cx| app.settle_saves(cx));
        }
        self.draw(cx);
        answer
    }

    fn input(&mut self, cx: &mut TestAppContext, command: Command) -> InputReport {
        match self.run(cx, command) {
            Answer::Input(report) => report,
            other => panic!("not an input report: {other:?}"),
        }
    }

    fn focus_editor(&mut self, cx: &mut TestAppContext) {
        assert_eq!(self.run(cx, Command::FocusEditor), Answer::Ok);
    }

    fn text(&self, cx: &mut TestAppContext) -> String {
        self.app.read_with(cx, |app, cx| {
            app.editor().unwrap().read(cx).buffer().text().to_owned()
        })
    }

    fn caret(&self, cx: &mut TestAppContext) -> usize {
        self.app.read_with(cx, |app, cx| {
            app.editor().unwrap().read(cx).buffer().cursor()
        })
    }

    /// The window point `(x, y)` from the editor's top left.
    fn in_editor(&mut self, cx: &mut TestAppContext, x: f32, y: f32) -> Location {
        let Answer::Targets { targets } = self.run(cx, Command::ListTargets) else {
            panic!("no targets");
        };
        let editor = targets.iter().find(|t| t.name == "editor").unwrap();
        Location::Point(Point {
            x: editor.x + x,
            y: editor.y + y,
        })
    }

    fn editor_width(&mut self, cx: &mut TestAppContext) -> f32 {
        let Answer::Targets { targets } = self.run(cx, Command::ListTargets) else {
            panic!("no targets");
        };
        targets.iter().find(|t| t.name == "editor").unwrap().width
    }
}

fn click(at: Location) -> Command {
    Command::Click {
        at,
        button: Button::Left,
        count: 1,
        modifiers: Modifiers::default(),
    }
}

fn press(at: Location, button: Button) -> Command {
    Command::MouseDown {
        at,
        button,
        modifiers: Modifiers::default(),
    }
}

fn held_move(at: Location) -> Command {
    Command::MouseMove {
        at,
        pressed: Some(Button::Left),
        modifiers: Modifiers::default(),
    }
}

fn free_move(at: Location) -> Command {
    Command::MouseMove {
        at,
        pressed: None,
        modifiers: Modifiers::default(),
    }
}

fn release(at: Location) -> Command {
    Command::MouseUp {
        at,
        button: Button::Left,
        modifiers: Modifiers::default(),
    }
}

fn key(name: &str) -> Command {
    Command::Key {
        key: name.into(),
        modifiers: Modifiers::default(),
    }
}

#[gpui_kit::test]
fn a_consumed_key_says_who_had_the_focus_and_that_the_text_changed(cx: &mut TestAppContext) {
    let mut app = open(cx, "text");
    app.focus_editor(cx);
    let report = app.input(cx, key("delete"));
    assert_eq!(report.consumed, Consumed::Yes);
    assert_eq!(report.focus.as_deref(), Some("editor"));
    assert_eq!(report.focus_after.as_deref(), Some("editor"));
    assert_eq!(report.receiver, None);
    assert!(report.revision.is_some());
    assert_ne!(report.revision, report.revision_after);
    assert_eq!(app.text(cx), "ext");

    // A caret move is used too, and leaves the revision alone.
    let report = app.input(cx, key("right"));
    assert_eq!(report.consumed, Consumed::Yes);
    assert_eq!(report.revision, report.revision_after);
}

#[gpui_kit::test]
fn an_unconsumed_key_says_so(cx: &mut TestAppContext) {
    let mut app = open(cx, "text");
    let report = app.input(cx, key("x"));
    assert_eq!(report.consumed, Consumed::No);
    assert_eq!(report.focus.as_deref(), Some("note-list"));
    assert_eq!(report.revision, report.revision_after);

    app.focus_editor(cx);
    let report = app.input(cx, key("f5"));
    assert_eq!(report.consumed, Consumed::No);
    assert_eq!(report.focus.as_deref(), Some("editor"));
}

#[gpui_kit::test]
fn a_click_on_text_names_the_editor_and_moves_the_focus_there(cx: &mut TestAppContext) {
    let mut app = open(cx, "some text");
    let at = app.in_editor(cx, 40., 10.);
    let report = app.input(cx, click(at));
    assert_eq!(report.consumed, Consumed::Yes);
    assert_eq!(report.receiver.as_deref(), Some("editor"));
    assert_eq!(report.focus.as_deref(), Some("note-list"));
    assert_eq!(report.focus_after.as_deref(), Some("editor"));
    assert_eq!(report.revision, report.revision_after);
}

#[gpui_kit::test]
fn a_click_on_a_checkbox_changes_the_revision_and_not_the_focus(cx: &mut TestAppContext) {
    // Not the caret's line, which would show its source and no checkbox.
    let mut app = open(cx, "text\n\n- [ ] a task");
    let at = app.in_editor(cx, CHECKBOX.0, CHECKBOX.1);
    let report = app.input(cx, click(at));
    assert_eq!(app.text(cx), "text\n\n- [x] a task");
    assert_eq!(report.consumed, Consumed::Yes);
    assert_eq!(report.receiver.as_deref(), Some("editor"));
    assert_eq!(report.focus_after.as_deref(), Some("editor"));
    assert_ne!(report.revision, report.revision_after);
}

#[gpui_kit::test]
fn a_click_on_a_column_divider_is_consumed_without_focus_or_edit(cx: &mut TestAppContext) {
    let mut app = open(cx, COLUMNS);
    let width = app.editor_width(cx);
    let at = app.in_editor(cx, width / 2., DIVIDER_Y);
    let report = app.input(cx, click(at));
    assert_eq!(report.consumed, Consumed::Yes);
    assert_eq!(report.receiver.as_deref(), Some("editor"));
    // A press that missed the grip would focus the editor.
    assert_eq!(report.focus_after.as_deref(), Some("note-list"));
    assert_eq!(report.revision, report.revision_after);
}

#[gpui_kit::test]
fn typing_only_enter_or_tab_succeeds_and_changes_the_text(cx: &mut TestAppContext) {
    let mut app = open(cx, "");
    app.focus_editor(cx);
    for (typed, expected) in [("\n", "\n"), ("\t", "\n\t"), ("\n\n", "\n\t\n\n")] {
        let report = app.input(cx, Command::Type { text: typed.into() });
        assert_eq!(report.consumed, Consumed::Yes, "{typed:?}");
        assert_ne!(report.revision, report.revision_after, "{typed:?}");
        assert_eq!(app.text(cx), expected);
    }
}

#[gpui_kit::test]
fn lost_text_is_an_error_that_points_to_the_focus_command(cx: &mut TestAppContext) {
    let mut app = open(cx, "text");
    let answer = app.run(cx, Command::Type { text: "x".into() });
    let Answer::Error { message } = answer else {
        panic!("{answer:?}");
    };
    assert!(message.contains("jade-debug focus"), "{message}");
}

#[gpui_kit::test]
fn a_scroll_is_consumed_only_while_the_note_can_move(cx: &mut TestAppContext) {
    let long: String = (0..200).map(|i| format!("line {i}\n")).collect();
    let mut app = open(cx, &long);
    // After a key, so that the pointer must be found without a click.
    app.input(cx, key("x"));
    let scroll = |dy| Command::Scroll {
        at: Location::Target("editor-pane".into()),
        dx: 0.,
        dy,
        modifiers: Modifiers::default(),
    };
    let report = app.input(cx, scroll(-200.));
    assert_eq!(report.consumed, Consumed::Yes);
    assert_eq!(report.receiver.as_deref(), Some("editor"));
    let report = app.input(cx, scroll(500.));
    assert_eq!(report.consumed, Consumed::Yes, "back to the top");
    let report = app.input(cx, scroll(500.));
    assert_eq!(report.consumed, Consumed::No, "already at the top");
}

#[gpui_kit::test]
fn a_widget_that_does_not_say_is_unknown_and_a_dialog_hides_the_editor(cx: &mut TestAppContext) {
    let mut app = open(cx, "text");
    let behind = app.in_editor(cx, 40., 10.);
    let report = app.input(cx, click(Location::Target("backlinks-sidebar".into())));
    assert_eq!(report.receiver.as_deref(), Some("backlinks-sidebar"));
    assert_eq!(report.consumed, Consumed::Unknown);

    cx.update_window(app.window, |_, window, cx| {
        window.open_dialog(cx, |dialog, _, _| dialog.overlay_closable(false));
    })
    .unwrap();
    app.draw(cx);
    let report = app.input(cx, click(behind));
    assert_eq!(report.receiver, None, "the press never reached the editor");
    assert_eq!(report.consumed, Consumed::Yes, "the backdrop took it");
    assert_eq!(report.focus.as_deref(), Some(UNNAMED_FOCUS));
}

#[gpui_kit::test]
fn backspace_on_the_note_list_is_consumed_and_moves_the_focus(cx: &mut TestAppContext) {
    let mut app = open(cx, "text");
    let report = app.input(cx, key("backspace"));
    assert_eq!(
        report.consumed,
        Consumed::Yes,
        "it opened the delete dialog"
    );
    assert_eq!(report.focus.as_deref(), Some("note-list"));
    assert_ne!(report.focus_after.as_deref(), Some("note-list"));
    assert_eq!(report.revision, report.revision_after);
    let open = cx
        .update_window(app.window, |_, window, cx| window.has_active_dialog(cx))
        .unwrap();
    assert!(open);
}

#[gpui_kit::test]
fn a_focused_dialog_input_is_named(cx: &mut TestAppContext) {
    let mut app = open(cx, "text");
    app.input(cx, key("f2"));
    let report = app.input(cx, click(Location::Target("rename-input".into())));
    assert_eq!(report.focus_after.as_deref(), Some("rename-input"));
    let report = app.input(cx, Command::Type { text: "x".into() });
    assert_eq!(report.focus.as_deref(), Some("rename-input"));
}

#[gpui_kit::test]
fn showing_another_note_changes_the_editor_in_the_revision(cx: &mut TestAppContext) {
    let mut app = open(cx, "text");
    let report = app.input(cx, click(Location::Target("note-Other".into())));
    let (before, after) = (report.revision.unwrap(), report.revision_after.unwrap());
    assert_ne!(before.editor, after.editor);
    assert_eq!(before.edits, after.edits, "neither note was edited");
}

/// Each event alone: in a whole click the release's claim would hide a press
/// that no longer claims.
#[gpui_kit::test]
fn a_press_a_selecting_move_and_a_release_are_each_consumed(cx: &mut TestAppContext) {
    let mut app = open(cx, "some text to select");
    let from = app.in_editor(cx, 4., 10.);
    let to = app.in_editor(cx, 80., 10.);
    let report = app.input(cx, press(from.clone(), Button::Left));
    assert_eq!(report.consumed, Consumed::Yes, "press");
    assert_eq!(report.receiver.as_deref(), Some("editor"));
    let report = app.input(cx, held_move(to.clone()));
    assert_eq!(report.consumed, Consumed::Yes, "selecting move");
    let report = app.input(cx, release(to));
    assert_eq!(report.consumed, Consumed::Yes, "release");
    // With no button down nothing is dragged any more.
    let report = app.input(cx, free_move(from.clone()));
    assert_eq!(report.consumed, Consumed::Unknown, "hover");
    let report = app.input(cx, release(from));
    assert_eq!(report.consumed, Consumed::Unknown, "release of nothing");
}

#[gpui_kit::test]
fn a_right_press_that_places_the_caret_is_consumed(cx: &mut TestAppContext) {
    let mut app = open(cx, "some text");
    let at = app.in_editor(cx, 40., 10.);
    let report = app.input(cx, press(at, Button::Right));
    assert_eq!(report.consumed, Consumed::Yes);
}

#[gpui_kit::test]
fn a_dragged_column_divider_claims_its_moves_and_release(cx: &mut TestAppContext) {
    let mut app = open(cx, COLUMNS);
    let width = app.editor_width(cx);
    let from = app.in_editor(cx, width / 2., DIVIDER_Y);
    let to = app.in_editor(cx, width / 2. + 100., DIVIDER_Y);
    app.input(cx, press(from, Button::Left));
    let report = app.input(cx, held_move(to.clone()));
    assert_eq!(report.consumed, Consumed::Yes, "move");
    let report = app.input(cx, release(to));
    assert_eq!(report.consumed, Consumed::Yes, "release");
    assert_ne!(report.revision, report.revision_after, "the ratio is text");
}

#[gpui_kit::test]
fn a_dragged_table_grip_claims_its_moves_and_release(cx: &mut TestAppContext) {
    let table = "text\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n| 3 | 4 |";
    let mut app = open(cx, table);
    let grip = app.in_editor(cx, ROW_GRIP.0, ROW_GRIP.1);
    let below = app.in_editor(cx, ROW_GRIP.0, ROW_GRIP.1 - 36.);
    // The grips show only once the pointer is over the table.
    app.input(cx, free_move(grip.clone()));
    let report = app.input(cx, press(grip, Button::Left));
    // A press that missed the grip would select text and focus the editor.
    assert_eq!(report.focus_after.as_deref(), Some("note-list"));
    let report = app.input(cx, held_move(below.clone()));
    assert_eq!(report.consumed, Consumed::Yes, "move");
    let report = app.input(cx, release(below));
    assert_eq!(report.consumed, Consumed::Yes, "release");
    assert_ne!(report.revision, report.revision_after, "the rows swapped");
}

fn chord(name: &str, ctrl: bool, shift: bool) -> Command {
    Command::Key {
        key: name.into(),
        modifiers: Modifiers {
            ctrl,
            shift,
            ..Default::default()
        },
    }
}

/// Presses each key in turn; each must leave the text alone and say why.
fn expect_reasons(app: &mut App, cx: &mut TestAppContext, keys: &[(Command, &str)]) {
    for (command, reason) in keys {
        let report = app.input(cx, command.clone());
        assert_eq!(report.unchanged.as_deref(), Some(*reason), "{command:?}");
        assert_eq!(report.revision, report.revision_after, "{command:?}");
        assert_eq!(report.consumed, Consumed::Yes, "{command:?}");
    }
}

#[gpui_kit::test]
fn an_edit_key_with_nothing_to_do_says_why(cx: &mut TestAppContext) {
    let mut app = open(cx, "text");
    app.focus_editor(cx);
    expect_reasons(
        &mut app,
        cx,
        &[
            (key("backspace"), "at the start of the note"),
            (chord("x", true, false), "nothing is selected"),
            (chord("v", true, false), "the clipboard has no text"),
            (chord("z", true, false), "nothing to undo"),
            (chord("z", true, true), "nothing to redo"),
            (
                chord("tab", false, true),
                "shift-tab does nothing outside a table",
            ),
        ],
    );
    app.input(cx, key("end"));
    expect_reasons(&mut app, cx, &[(key("delete"), "at the end of the note")]);
    // A key that does edit gives none, whatever the one before it said.
    let report = app.input(cx, key("backspace"));
    assert_eq!(report.unchanged, None);
    assert_ne!(report.revision, report.revision_after);
}

#[gpui_kit::test]
fn a_key_that_only_moves_between_table_cells_says_so(cx: &mut TestAppContext) {
    let mut app = open(cx, "| a | b |\n| --- | --- |\n| 1 | 2 |\n| 3 | 4 |");
    app.focus_editor(cx);
    app.input(cx, key("home"));
    expect_reasons(
        &mut app,
        cx,
        &[
            (key("backspace"), "at the edge of a table cell"),
            (
                chord("tab", false, true),
                "already in the table's first cell",
            ),
            (key("tab"), "tab moved to another table cell"),
            (key("enter"), "enter moved to the next table row"),
        ],
    );
    // Typed Enter that only moves is no lost text.
    let report = app.input(cx, Command::Type { text: "\n".into() });
    assert_eq!(
        report.unchanged.as_deref(),
        Some("enter moved to the next table row")
    );
}

#[gpui_kit::test]
fn a_key_stopped_at_a_column_edge_says_so(cx: &mut TestAppContext) {
    let mut app = open(cx, COLUMNS);
    app.focus_editor(cx);
    // From "before" down to the first column's text, then to its start.
    for _ in 0..4 {
        app.input(cx, key("down"));
    }
    app.input(cx, key("home"));
    expect_reasons(
        &mut app,
        cx,
        &[(key("backspace"), "at the edge of a column region")],
    );
}

#[gpui_kit::test]
fn a_scroll_that_cannot_move_the_note_says_which_end_it_is_at(cx: &mut TestAppContext) {
    let mut app = open(cx, "short");
    for (dy, end) in [(50., "already at the top"), (-50., "already at the bottom")] {
        let report = app.input(
            cx,
            Command::Scroll {
                at: Location::Target("editor-pane".into()),
                dx: 0.,
                dy,
                modifiers: Modifiers::default(),
            },
        );
        assert_eq!(report.unchanged.as_deref(), Some(end));
    }
}

/// A drag with a key in it: GPUI counts nothing as hovered after a key until
/// the pointer moves or presses again, which a release does not.
#[gpui_kit::test]
fn a_release_after_a_key_still_names_what_it_reached(cx: &mut TestAppContext) {
    let mut app = open(cx, "some text");
    let at = app.in_editor(cx, 40., 10.);
    app.input(cx, press(at.clone(), Button::Left));
    app.input(cx, key("right"));
    let report = app.input(cx, release(at));
    assert_eq!(report.receiver.as_deref(), Some("editor"));
}

/// The fuzzer's steps reach a crash fixed in #181 that no seed found: a key
/// between a grip's press and release removes the dragged row.
#[gpui_kit::test]
fn a_key_during_a_grip_drag_may_remove_the_dragged_row(cx: &mut TestAppContext) {
    let before = "text\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n";
    let mut app = open(cx, before);
    app.focus_editor(cx);
    // A second body row, which one undo removes again.
    let two_rows = format!("{before}| 3 | 4 |");
    let text = two_rows.clone();
    assert_eq!(app.run(cx, Command::SetClipboard { text }), Answer::Ok);
    app.input(cx, chord("a", true, false));
    app.input(cx, chord("v", true, false));
    assert_eq!(app.text(cx), two_rows);
    let grip = app.in_editor(cx, ROW_GRIP.0, ROW_GRIP.1);
    app.input(cx, free_move(grip.clone()));
    let caret = app.caret(cx);
    app.input(cx, press(grip.clone(), Button::Left));
    // A press that missed the grip would place the caret in the row.
    assert_eq!(app.caret(cx), caret);
    app.input(cx, chord("z", true, false));
    assert_eq!(app.text(cx), before);
    app.input(cx, release(grip));
    assert_eq!(app.text(cx), before);
}
