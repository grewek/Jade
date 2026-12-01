//! The checks made every so many steps, and after the last: the autosave
//! leaves the file equal to the editor, and undo and redo give back the texts
//! they have to. A checkpoint is a text and its place in the undo history.

use jade_debug_protocol::{Command, SinceMark};

use super::super::findings::Kind;
use super::{Run, Stop, key};

/// Steps from one checkpoint to the next: few enough that their undo steps
/// stay well within the app's capped history.
pub(super) const EVERY: u32 = 20;
/// Longer than the autosave waits after the last edit.
const AUTOSAVE_DUE_MS: u32 = 1000;

/// How many steps to undo, and whether that has to give the checkpoint's text.
/// Where the checkpoint is out of reach, all there is is undone: redo still
/// has to lead back.
fn plan(since: SinceMark, undo_depth: usize) -> (usize, bool) {
    match since {
        SinceMark::Steps(steps) => (steps, true),
        SinceMark::Dropped | SinceMark::Rewound => (undo_depth, false),
    }
}

impl Run<'_> {
    /// Makes the text as it is now the checkpoint.
    pub(super) fn set_checkpoint(&mut self) -> Result<(), Stop> {
        self.send(Command::MarkHistory)?;
        self.checkpoint = self.read_text()?;
        // Also empties what wrote up to here.
        self.state = self.text_state()?;
        Ok(())
    }

    fn check_saved(&mut self) -> Result<(), Stop> {
        self.note_down("fuzzer: wait for the autosave");
        self.send(Command::AdvanceClock {
            ms: AUTOSAVE_DUE_MS,
        })?;
        let saved = self.app.saved_note().map_err(Stop::Broken)?;
        let text = self.read_text()?;
        self.findings.disk_checks += 1;
        if saved != text.as_bytes() {
            self.note_down(&format!(
                "the file has {} bytes, the editor {}",
                saved.len(),
                text.len()
            ));
            self.record(Kind::Disk, "the file differs from the editor after a save");
        }
        Ok(())
    }

    /// Presses `chord` `times` times; the text after.
    fn press_times(&mut self, chord: &str, times: usize) -> Result<String, Stop> {
        for _ in 0..times {
            self.app.call(key(chord))?;
        }
        self.read_text()
    }

    fn check_undo(&mut self) -> Result<(), Stop> {
        let state = self.text_state()?;
        let before = self.read_text()?;
        let (steps, to_checkpoint) = plan(state.since_mark, state.undo_depth);
        self.findings.undo_check(state.since_mark);
        self.note_down(&format!("fuzzer: undo {steps} steps and redo them"));
        let undone = self.press_times("ctrl-z", steps)?;
        if to_checkpoint && undone != self.checkpoint {
            self.note_down(&format!(
                "undone to {} bytes; the checkpoint has {}",
                undone.len(),
                self.checkpoint.len()
            ));
            self.record(Kind::Undo, "undo did not give back the checkpoint's text");
        }
        let redone = self.press_times("ctrl-shift-z", steps)?;
        if redone != before {
            self.note_down(&format!(
                "redone to {} bytes; before the undo {}",
                redone.len(),
                before.len()
            ));
            self.record(
                Kind::Undo,
                "redo did not give back the text before the undo",
            );
        }
        Ok(())
    }

    /// Both checks, then the next checkpoint. The disk comes first: undo and
    /// redo are edits, which would save a change that nothing else had.
    pub(super) fn checkpoint(&mut self) -> Result<(), Stop> {
        self.check_saved()?;
        self.check_undo()?;
        self.waits.checkpoint();
        self.set_checkpoint()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_checkpoint_in_reach_has_to_come_back() {
        assert_eq!(plan(SinceMark::Steps(3), 40), (3, true));
        assert_eq!(plan(SinceMark::Dropped, 100), (100, false));
        assert_eq!(plan(SinceMark::Rewound, 2), (2, false));
    }
}
