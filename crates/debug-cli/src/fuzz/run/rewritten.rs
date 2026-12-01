//! What only rewriting a script for the catalog needs: what a run notes of
//! each step, and the steps that name places in the text.

use jade_debug_protocol::{
    Answer, Button, Command, DEFAULT_DRAG_STEPS, InputReport, Location, Modifiers, Query,
};

use super::super::actions::Step;
use super::super::scenario::Noted;
use super::super::writes::Gestures;
use super::{Run, Stop, click};

impl Run<'_> {
    /// Takes a click or drag at a line and column; the reply to it.
    pub(super) fn perform_in_text(&mut self, step: &Step) -> Result<Option<InputReport>, Stop> {
        let command = match *step {
            Step::ClickText { line, col } => {
                let at = Location::Text { line, col };
                click(at, 1, Modifiers::default())
            }
            Step::DragText { line, col, dx, dy } => Command::Drag {
                from: Location::Text { line, col },
                dx: dx as f32,
                dy: dy as f32,
                steps: DEFAULT_DRAG_STEPS,
                button: Button::Left,
                modifiers: Modifiers::default(),
            },
            _ => return Err(Stop::Broken(format!("{step} names no place in the text"))),
        };
        self.gestures = Gestures {
            pressed: true,
            released: true,
        };
        self.input(command)
    }

    /// What `step`, which was just performed, came to.
    pub(super) fn what_came_of(&mut self, step: &Step) -> Result<Noted, Stop> {
        Ok(match step {
            _ if self.unsent => Noted::Unsent,
            Step::Press(_) | Step::Click { .. } => match self.pointer {
                Some(at) => {
                    let (line, col) = self.caret()?;
                    Noted::Pressed {
                        line,
                        col,
                        at: (at.x, at.y),
                    }
                }
                None => Noted::Unsent,
            },
            Step::Move(_) => match self.pointer {
                Some(at) => Noted::Moved((at.x, at.y)),
                None => Noted::Unsent,
            },
            Step::Checkpoint => Noted::Undid(self.undone),
            _ => Noted::Plain,
        })
    }

    /// The caret's zero-based line and column, in characters.
    fn caret(&mut self) -> Result<(usize, usize), Stop> {
        let query = Command::Query {
            what: Query::EditorState,
        };
        let cursor = match self.app.call(query)? {
            Answer::EditorState(state) => state.cursor,
            other => return Err(Stop::Broken(format!("no editor state: {other:?}"))),
        };
        let text = self.read_text()?;
        line_and_column(&text, cursor)
            .ok_or_else(|| Stop::Broken(format!("the caret at byte {cursor} is outside the text")))
    }
}

fn line_and_column(text: &str, cursor: usize) -> Option<(usize, usize)> {
    let before = text.get(..cursor)?;
    let line_start = before.rfind('\n').map_or(0, |at| at + 1);
    Some((
        before.matches('\n').count(),
        before[line_start..].chars().count(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caret_is_a_line_and_a_column_of_characters() {
        assert_eq!(line_and_column("ab\n😀é x", 0), Some((0, 0)));
        assert_eq!(line_and_column("ab\n😀é x", 9), Some((1, 2)));
        assert_eq!(line_and_column("ab", 3), None);
        assert_eq!(line_and_column("é", 1), None);
    }
}
