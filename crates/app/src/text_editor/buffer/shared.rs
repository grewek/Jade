//! The text shared with a save in flight (#239): a snapshot costs a count,
//! and an edit copies the text only while a snapshot is still held.

use super::{EditorBuffer, TEXT_GROWTH_CHUNK};
use std::sync::Arc;

impl EditorBuffer {
    /// The text as it is now, for a reader on another thread (the writer of
    /// a save). Later edits leave it unchanged.
    pub fn snapshot(&self) -> Arc<String> {
        Arc::clone(&self.text)
    }

    /// The text for an edit that adds `additional` bytes. Grows in fixed
    /// chunks instead of the default doubling: on an 11MB note one typed
    /// character would otherwise reallocate to ~23MB, leaving an 11MB freed
    /// hole the allocator never returns. While a snapshot is held the edit
    /// copies the text once, with the spare room back; the snapshot keeps
    /// the old one.
    pub(super) fn text_mut(&mut self, additional: usize) -> &mut String {
        if Arc::get_mut(&mut self.text).is_none() {
            let room = additional.max(TEXT_GROWTH_CHUNK);
            let mut copy = String::with_capacity(self.text.len() + room);
            copy.push_str(&self.text);
            self.text = Arc::new(copy);
        }
        // Unshared by now, so this copies nothing.
        let text = Arc::make_mut(&mut self.text);
        if text.capacity() - text.len() < additional {
            text.reserve_exact(additional.max(TEXT_GROWTH_CHUNK));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_is_the_text_itself_not_a_copy() {
        let buffer = EditorBuffer::new("hello");
        let snapshot = buffer.snapshot();
        assert!(std::ptr::eq(buffer.text(), snapshot.as_str()));
    }

    #[test]
    fn edits_while_a_snapshot_is_held_leave_it_as_it_was() {
        let mut buffer = EditorBuffer::new("hello world");
        let snapshot = buffer.snapshot();
        buffer.set_cursor(5, false);
        buffer.insert(",");
        buffer.delete_forward();
        buffer.undo();
        buffer.move_to_end(false);
        buffer.insert("!");
        assert_eq!(snapshot.as_str(), "hello world");
        assert_eq!(buffer.text(), "hello, world!");
    }

    #[test]
    fn an_edit_with_no_snapshot_held_edits_in_place() {
        let mut buffer = EditorBuffer::new("ab");
        let snapshot = buffer.snapshot();
        drop(snapshot);
        let at = buffer.text().as_ptr();
        buffer.move_to_end(false);
        buffer.insert("c");
        assert_eq!(buffer.text().as_ptr(), at, "no reallocation, no copy");
    }

    #[test]
    fn the_copy_an_edit_makes_keeps_room_for_the_next_one() {
        let mut buffer = EditorBuffer::new("ab");
        let snapshot = buffer.snapshot();
        buffer.move_to_end(false);
        buffer.insert("c");
        let at = buffer.text().as_ptr();
        buffer.insert("d");
        assert_eq!(buffer.text().as_ptr(), at, "the next keystroke is in place");
        assert_eq!(snapshot.as_str(), "ab");
    }
}
