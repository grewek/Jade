//! Whether the editor rewrites text typed where the caret is, for the debug
//! socket's text-state query. Everywhere else typed text has to go into the
//! note byte for byte.

#[cfg(any(test, feature = "debug-socket"))]
use gpui_kit::{Context, Window};

use super::Editor;

impl Editor {
    /// An edit that no input asked for and that names no control: the debug
    /// socket's write fault.
    #[cfg(any(test, feature = "debug-socket"))]
    pub(crate) fn write_as_a_fault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.buffer.cursor();
        self.replace_in_buffer(at..at, "x", window, cx);
    }

    /// Whether typed text goes into a table cell, asked the way the typing
    /// path asks it.
    pub(crate) fn types_into_table_cell(&self) -> bool {
        let cursor = self.buffer.cursor();
        self.cell_input(cursor..cursor, "").is_some()
    }

    /// Why text typed now would not just replace the selection; `None` where it
    /// would. A table cell's escapes are not listed: they depend on the typed
    /// text ([`Self::types_into_table_cell`]).
    pub(crate) fn typing_rewrite(&self) -> Option<&'static str> {
        if self.marked_range.is_some() {
            return Some("an input method is composing");
        }
        let cursor = self.buffer.cursor();
        let range = self.buffer.selection().unwrap_or(cursor..cursor);
        // Asked for a word: for blanks alone it may add less.
        (self.column_padding(&range, "a") != ("", ""))
            .then_some("a line is added around text typed next to a region (SPEC V-4)")
    }
}
