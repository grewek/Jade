//! What input replies say, against a whole app window.

use gpui_kit::component::WindowExt;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext, WindowOptions};
use jade_debug_protocol::{
    Answer, Button, Command, Consumed, InputReport, Location, Modifiers, Point, UNNAMED_FOCUS,
};

use super::commands::execute;
use crate::JadeApp;

/// Where the third line's checkbox and the first region's divider grip are
/// drawn, from the editor's top left.
const CHECKBOX: (f32, f32) = (8., 60.);
const DIVIDER_Y: f32 = 63.;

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
    // SAFETY: tests run single-threaded (`--test-threads=1`).
    unsafe { std::env::set_var("JADE_DEBUG_SOCKET", vault.path().join("unused.sock")) };
    let path = vault.path().to_path_buf();
    let (window, app) = cx.update(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys(crate::text_editor::key_bindings());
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
    let text = "before\n\n::: columns\n\nleft\n\n---\n\nright\n\n:::\n\nafter";
    let mut app = open(cx, text);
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
