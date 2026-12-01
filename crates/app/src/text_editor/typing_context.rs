//! Whether the editor rewrites text typed where the caret is, for the debug
//! socket's text-state query. Everywhere else typed text has to go into the
//! note byte for byte.

use super::Editor;

impl Editor {
    /// Why text typed now would not just replace the selection; `None` where it
    /// would. A table cell's escapes are not listed: they only change
    /// characters that the fuzzer leaves out anyway.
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
