//! Places in the note by line and column, as the acceptance catalog names them:
//! where the caret would be drawn there.

use gpui_kit::{App, Bounds, Entity, EntityInputHandler, Pixels, Window};
use jade_debug_protocol::{Command, Location, NO_PLACE, Point};

use crate::text_editor::{Editor, line_is_drawn};

/// The old path draws a table as a box, which the input method's caret
/// rectangle does not follow: positions in one are not known.
pub(super) const NO_TABLE_POSITIONS: &str =
    "this rendering path reports no positions inside tables";

/// Where the caret would be drawn at the zero-based `line` and `col` (in
/// characters), from the input method's caret rectangle; `None` when there is
/// no such place or its line is not drawn.
pub(super) fn bounds_at(
    editor: &Entity<Editor>,
    (line, col): (usize, usize),
    window: &mut Window,
    cx: &mut App,
) -> Option<Bounds<Pixels>> {
    // The editor is only asked about lines drawn with a height: its caret
    // rectangle underflows for a hidden line, such as one inside a drawn
    // formula block, and a debug build panics.
    if !line_is_drawn(line) {
        return None;
    }
    let element = super::targets::bounds("editor")?;
    editor.update(cx, |editor, cx| {
        let utf16 = utf16_offset(editor.buffer().text(), line, col)?;
        editor.bounds_for_range(utf16..utf16, element, window, cx)
    })
}

pub(super) fn in_table(editor: &Entity<Editor>, line: usize, cx: &App) -> bool {
    let editor = editor.read(cx);
    let start: usize = editor
        .buffer()
        .text()
        .split_inclusive('\n')
        .take(line)
        .map(str::len)
        .sum();
    editor.is_table_line_at(start)
}

/// The window point to click for the caret to go to `line` and `col`.
pub(super) fn point_of(
    editor: &Entity<Editor>,
    (line, col): (usize, usize),
    window: &mut Window,
    cx: &mut App,
) -> Result<Point, String> {
    if in_table(editor, line, cx) {
        return Err(NO_TABLE_POSITIONS.into());
    }
    let caret = bounds_at(editor, (line, col), window, cx)
        .ok_or_else(|| format!("line {line} col {col} does not exist or is not on screen"))?;
    let middle = caret.origin.y + caret.size.height / 2.;
    Ok(Point {
        // Just inside the character, so the click is not on its boundary.
        x: f32::from(caret.origin.x) + 1.,
        y: middle.into(),
    })
}

/// `command` with each place in the text replaced by its window point.
pub(super) fn resolve(
    mut command: Command,
    editor: Option<&Entity<Editor>>,
    window: &mut Window,
    cx: &mut App,
) -> Result<Command, String> {
    let at = match &mut command {
        Command::MouseMove { at, .. }
        | Command::MouseDown { at, .. }
        | Command::MouseUp { at, .. }
        | Command::Click { at, .. }
        | Command::Scroll { at, .. }
        | Command::Drag { from: at, .. } => at,
        _ => return Ok(command),
    };
    if let Location::Text { line, col } = *at {
        let editor = editor.ok_or("no note is open")?;
        let point = point_of(editor, (line, col), window, cx)
            .map_err(|why| format!("{NO_PLACE}: {why}"))?;
        *at = Location::Point(point);
    }
    Ok(command)
}

/// The UTF-16 offset of a line and character column, if the text has them.
fn utf16_offset(text: &str, line: usize, col: usize) -> Option<usize> {
    let mut lines = text.split('\n');
    let before: usize = lines
        .by_ref()
        .take(line)
        .map(|l| l.encode_utf16().count() + 1)
        .sum();
    let found = lines.next()?;
    let in_line = found.chars().take(col).map(char::len_utf16).sum::<usize>();
    (found.chars().count() >= col).then_some(before + in_line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_counts_characters_and_gives_utf16_units() {
        let text = "ab\n😀é x";
        assert_eq!(utf16_offset(text, 0, 2), Some(2));
        assert_eq!(utf16_offset(text, 1, 2), Some(6));
        assert_eq!(utf16_offset(text, 1, 5), None);
        assert_eq!(utf16_offset(text, 2, 0), None);
    }
}
