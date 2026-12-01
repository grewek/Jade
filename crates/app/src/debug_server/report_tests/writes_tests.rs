//! What the text-state query says after the controls that write, each pressed
//! where it is drawn.

use jade_debug_protocol::TextState;

use super::*;

const TABLE: &str = "before\n\n| a | b |\n| - | - |\n| 1 | 2 |\n| 3 | 4 |\n\nafter";
/// At the test window's width the second column does not fit its share.
const STACKED: &str = "before\n\n::: columns 90/10\n\nleft\n\n---\n\nright\n\n:::\n\nafter";
const TABLE_ADD: (f32, f32) = (114., 56.);
/// From the editor's right edge, for the three region buttons.
const ADD_COLUMN: (f32, f32) = (36., 48.);
const UNWRAP: (f32, f32) = (16., 48.);
const RESTORE: (f32, f32) = (16., 64.);

fn text_state(app: &mut App, cx: &mut TestAppContext) -> TextState {
    let query = Command::Query {
        what: jade_debug_protocol::Query::TextState,
    };
    match app.run(cx, query) {
        Answer::TextState(state) => state,
        other => panic!("not a text state: {other:?}"),
    }
}

/// An app on `text`, with nothing left that wrote before.
fn start(cx: &mut TestAppContext, text: &str) -> (App, TextState) {
    let mut app = open(cx, text);
    app.focus_editor(cx);
    text_state(&mut app, cx);
    let state = text_state(&mut app, cx);
    assert!(state.written_by.is_empty(), "{state:?}");
    (app, state)
}

/// One edit since `before`, named `control`.
fn expect_write(app: &mut App, cx: &mut TestAppContext, before: &TextState, control: &str) {
    let after = text_state(app, cx);
    assert_eq!(after.written_by, [control]);
    let edits = |s: &TextState| s.revision.unwrap().edits;
    assert_eq!(edits(&after), edits(before) + 1);
    assert_ne!(after.checksum, before.checksum);
}

fn point_on(app: &mut App, cx: &mut TestAppContext, at: (f32, f32)) -> Location {
    let at = app.in_editor(cx, at.0, at.1);
    app.input(cx, free_move(at.clone()));
    at
}

fn right_of(app: &mut App, cx: &mut TestAppContext, from_right: (f32, f32)) -> Location {
    let x = app.editor_width(cx) - from_right.0;
    point_on(app, cx, (x, from_right.1))
}

#[gpui_kit::test]
fn a_task_checkbox_names_itself(cx: &mut TestAppContext) {
    let mut app = open(cx, "text\n\n- [ ] a task");
    let before = text_state(&mut app, cx);
    let at = app.in_editor(cx, CHECKBOX.0, CHECKBOX.1);
    app.input(cx, click(at));
    expect_write(&mut app, cx, &before, "task checkbox");
}

#[gpui_kit::test]
fn a_table_add_button_names_itself(cx: &mut TestAppContext) {
    let (mut app, before) = start(cx, TABLE);
    let at = point_on(&mut app, cx, TABLE_ADD);
    app.input(cx, click(at));
    expect_write(&mut app, cx, &before, "table add button");
}

#[gpui_kit::test]
fn a_table_grip_names_itself_only_when_the_drag_moved_a_row(cx: &mut TestAppContext) {
    let (mut app, before) = start(
        cx,
        "text\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n| 3 | 4 |\n",
    );
    let grip = point_on(&mut app, cx, ROW_GRIP);
    app.input(cx, press(grip.clone(), Button::Left));
    app.input(cx, release(grip.clone()));
    let unmoved = text_state(&mut app, cx);
    assert_eq!(
        (unmoved.checksum, &unmoved.written_by[..]),
        (before.checksum, &[][..])
    );

    app.input(cx, free_move(grip.clone()));
    app.input(cx, press(grip, Button::Left));
    let above = app.in_editor(cx, ROW_GRIP.0, ROW_GRIP.1 - 36.);
    app.input(cx, held_move(above.clone()));
    app.input(cx, release(above));
    expect_write(&mut app, cx, &before, "table grip drag");
}

#[gpui_kit::test]
fn a_column_divider_drag_names_itself_on_release(cx: &mut TestAppContext) {
    let (mut app, before) = start(cx, COLUMNS);
    let width = app.editor_width(cx);
    let from = point_on(&mut app, cx, (width / 2., DIVIDER_Y));
    let to = app.in_editor(cx, width / 2. + 100., DIVIDER_Y);
    app.input(cx, press(from, Button::Left));
    app.input(cx, held_move(to.clone()));
    assert!(text_state(&mut app, cx).written_by.is_empty(), "a preview");
    app.input(cx, release(to));
    expect_write(&mut app, cx, &before, "column divider drag");
}

#[gpui_kit::test]
fn the_add_column_button_names_itself(cx: &mut TestAppContext) {
    let (mut app, before) = start(cx, COLUMNS);
    let at = right_of(&mut app, cx, ADD_COLUMN);
    app.input(cx, click(at));
    expect_write(&mut app, cx, &before, "add column button");
}

#[gpui_kit::test]
fn the_unwrap_button_names_itself(cx: &mut TestAppContext) {
    let (mut app, before) = start(cx, COLUMNS);
    let at = right_of(&mut app, cx, UNWRAP);
    app.input(cx, click(at));
    expect_write(&mut app, cx, &before, "unwrap columns button");
}

#[gpui_kit::test]
fn the_restore_widths_button_names_itself(cx: &mut TestAppContext) {
    let (mut app, before) = start(cx, STACKED);
    let at = right_of(&mut app, cx, RESTORE);
    app.input(cx, click(at));
    expect_write(&mut app, cx, &before, "restore widths button");
}

#[gpui_kit::test]
fn keys_name_no_control_and_the_query_says_what_typing_would_replace(cx: &mut TestAppContext) {
    let (mut app, before) = start(cx, "plain words\n\n- a list item");
    assert_eq!((before.selection, &before.typing_rewrite), (None, &None));
    app.input(cx, key("delete"));
    let after = text_state(&mut app, cx);
    assert!(after.written_by.is_empty(), "{after:?}");
    assert_ne!(after.checksum, before.checksum);
    assert_eq!(after.len, before.len - 1);

    app.input(cx, chord("right", false, true));
    let selected = text_state(&mut app, cx);
    assert_eq!(selected.selection, Some((after.cursor, after.cursor + 1)));
    assert_eq!(selected.typing_rewrite, None);
    app.input(cx, key("down"));
    app.input(cx, key("down"));
    let in_the_list = text_state(&mut app, cx);
    assert_eq!(in_the_list.typing_rewrite, None);
}

#[gpui_kit::test]
fn the_query_says_where_typing_goes_into_a_table_cell(cx: &mut TestAppContext) {
    let (mut app, before) = start(cx, TABLE);
    assert!(!before.in_table_cell, "{before:?}");
    app.input(cx, key("down"));
    app.input(cx, key("down"));
    let in_the_table = text_state(&mut app, cx);
    assert!(in_the_table.in_table_cell, "{in_the_table:?}");
}

#[gpui_kit::test]
fn the_query_says_where_typing_adds_a_line_around_the_text(cx: &mut TestAppContext) {
    let (mut app, _) = start(cx, "::: columns\n\n---\n\n:::");
    // The first column has no line between its markers.
    app.input(cx, key("down"));
    let state = text_state(&mut app, cx);
    let rewrite = state.typing_rewrite.clone().unwrap_or_default();
    assert!(rewrite.contains("V-4"), "{state:?}");
}
