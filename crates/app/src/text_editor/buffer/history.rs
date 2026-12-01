//! Undo and redo.

use super::{EditorBuffer, TextEdit};

/// A checkpoint in the history, for the debug socket's undo check.
#[cfg(any(test, feature = "debug-socket"))]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Mark {
    /// The undo steps that lead to the checkpoint's text.
    depth: usize,
    lost: Option<Lost>,
}

#[cfg(any(test, feature = "debug-socket"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lost {
    Dropped,
    Rewound,
}

#[cfg(any(test, feature = "debug-socket"))]
impl Mark {
    /// The oldest undo step was dropped.
    pub(super) fn dropped_oldest(&mut self) {
        match self.depth.checked_sub(1) {
            Some(depth) => self.depth = depth,
            None => self.lost = self.lost.or(Some(Lost::Dropped)),
        }
    }

    /// A new step goes on top of `len` others, which discards what was
    /// undone: below the checkpoint, that was the way back to it.
    pub(super) fn pushed(&mut self, len: usize) {
        if len < self.depth {
            self.lost = self.lost.or(Some(Lost::Rewound));
        }
    }
}

#[cfg(any(test, feature = "debug-socket"))]
impl EditorBuffer {
    pub(crate) fn mark_history(&mut self) {
        self.end_undo_group();
        self.mark = Mark {
            depth: self.undo_stack.len(),
            lost: None,
        };
    }

    /// The steps there are to undo, and how far back the checkpoint is.
    pub(crate) fn history_since_mark(&self) -> (usize, jade_debug_protocol::SinceMark) {
        use jade_debug_protocol::SinceMark;
        let depth = self.undo_stack.len();
        let since = match (self.mark.lost, depth.checked_sub(self.mark.depth)) {
            (Some(Lost::Dropped), _) => SinceMark::Dropped,
            (None, Some(steps)) => SinceMark::Steps(steps),
            (Some(Lost::Rewound), _) | (None, None) => SinceMark::Rewound,
        };
        (depth, since)
    }
}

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

#[cfg(test)]
mod tests {
    use jade_debug_protocol::SinceMark;

    use super::super::UNDO_STACK_CAP;
    use super::EditorBuffer;

    /// `count` undo steps of one byte each.
    fn push(buffer: &mut EditorBuffer, count: usize) {
        for _ in 0..count {
            buffer.end_undo_group();
            buffer.insert("x");
        }
    }

    fn since(buffer: &EditorBuffer) -> SinceMark {
        buffer.history_since_mark().1
    }

    #[test]
    fn the_steps_since_the_checkpoint_lead_back_to_its_text() {
        let mut buffer = EditorBuffer::new("");
        buffer.insert("a");
        buffer.mark_history();
        // Without the end of the group this would merge into "a".
        buffer.insert("b");
        buffer.insert("c");
        assert_eq!(since(&buffer), SinceMark::Steps(1));
        push(&mut buffer, 1);
        assert_eq!(since(&buffer), SinceMark::Steps(2));
        buffer.undo();
        buffer.undo();
        assert_eq!((buffer.text(), since(&buffer)), ("a", SinceMark::Steps(0)));
    }

    #[test]
    fn undoing_past_the_checkpoint_loses_it_only_if_an_edit_follows() {
        let mut buffer = EditorBuffer::new("");
        push(&mut buffer, 2);
        buffer.mark_history();
        buffer.undo();
        assert_eq!(since(&buffer), SinceMark::Rewound);
        buffer.redo();
        assert_eq!(since(&buffer), SinceMark::Steps(0));
        buffer.undo();
        push(&mut buffer, 2);
        assert_eq!(since(&buffer), SinceMark::Rewound);
    }

    #[test]
    fn the_checkpoint_is_dropped_with_the_steps_that_lead_to_it() {
        let mut buffer = EditorBuffer::new("");
        push(&mut buffer, 2);
        buffer.mark_history();
        push(&mut buffer, UNDO_STACK_CAP);
        assert_eq!(since(&buffer), SinceMark::Steps(UNDO_STACK_CAP));
        push(&mut buffer, 1);
        assert_eq!(since(&buffer), SinceMark::Dropped);
        assert_eq!(buffer.history_since_mark().0, UNDO_STACK_CAP);
    }
}
