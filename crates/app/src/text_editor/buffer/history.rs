//! Undo and redo.

use super::{EditorBuffer, TextEdit};

impl EditorBuffer {
    /// Undoes the most recent text-modifying operation, if any, returning
    /// the text change it made.
    pub(in crate::text_editor) fn undo(&mut self) -> Option<TextEdit> {
        let entry = self.undo_stack.pop()?;
        let (inverse, edit) = self.apply(entry);
        self.redo_stack.push(inverse);
        Some(edit)
    }

    /// Reapplies the most recently undone operation, if any, returning the
    /// text change it made.
    pub(in crate::text_editor) fn redo(&mut self) -> Option<TextEdit> {
        let entry = self.redo_stack.pop()?;
        let (inverse, edit) = self.apply(entry);
        self.undo_stack.push(inverse);
        Some(edit)
    }

    /// Whether there is nothing to redo (`redo`), or to undo.
    pub(in crate::text_editor) fn history_is_empty(&self, redo: bool) -> bool {
        if redo {
            self.redo_stack.is_empty()
        } else {
            self.undo_stack.is_empty()
        }
    }
}
