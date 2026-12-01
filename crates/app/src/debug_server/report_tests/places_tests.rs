//! Mouse commands that name a line and column of the note.

use gpui_kit::TestAppContext;
use jade_debug_protocol::{Answer, Location, NO_PLACE};

use super::{click, open};

#[gpui_kit::test]
fn a_click_at_a_line_and_column_puts_the_caret_there(cx: &mut TestAppContext) {
    let mut app = open(cx, "alpha\n\nbeta gamma\n");
    app.focus_editor(cx);
    for (line, col, caret) in [(2, 5, 12), (0, 2, 2), (2, 0, 7)] {
        app.input(cx, click(Location::Text { line, col }));
        assert_eq!(app.caret(cx), caret, "line {line} col {col}");
    }
}

#[gpui_kit::test]
fn a_place_the_note_does_not_have_is_an_error_that_says_so(cx: &mut TestAppContext) {
    let mut app = open(cx, "alpha\n");
    app.focus_editor(cx);
    for (line, col) in [(0, 6), (9, 0)] {
        let answer = app.run(cx, click(Location::Text { line, col }));
        let Answer::Error { message } = answer else {
            panic!("line {line} col {col}: {answer:?}");
        };
        assert!(message.starts_with(NO_PLACE), "{message}");
    }
    assert_eq!(app.caret(cx), 0);
}
