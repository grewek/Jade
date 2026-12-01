//! Counts the clock steps that fell between two edits. Only there can the
//! autosave run while the editing goes on; the report shows how often it did.

/// How long the app waits after the last edit before it saves
/// (`AUTOSAVE_DEBOUNCE`). Only the report's count depends on it.
const AUTOSAVE_AFTER_MS: u32 = 500;

/// The waits since the last edit, which count once another edit follows.
#[derive(Debug, Default)]
pub(super) struct Waits {
    edited: bool,
    steps: u32,
    ms: u32,
}

/// What an edit made of the waits before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Between {
    /// The clock steps since the edit before.
    pub steps: u32,
    /// Together they let the autosave become due.
    pub saved: bool,
}

impl Waits {
    pub(super) fn wait(&mut self, ms: u32) {
        if self.edited {
            self.steps += 1;
            self.ms = self.ms.saturating_add(ms);
        }
    }

    pub(super) fn edit(&mut self) -> Between {
        let between = Between {
            steps: self.steps,
            saved: self.ms >= AUTOSAVE_AFTER_MS,
        };
        *self = Self {
            edited: true,
            ..Default::default()
        };
        between
    }

    /// A checkpoint saves on its own, so no wait reaches across it.
    pub(super) fn checkpoint(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Between = Between {
        steps: 0,
        saved: false,
    };

    #[test]
    fn only_waits_with_an_edit_on_both_sides_count() {
        let mut waits = Waits::default();
        waits.wait(900);
        assert_eq!(waits.edit(), NONE, "no edit before");
        waits.wait(900);
        waits.checkpoint();
        assert_eq!(waits.edit(), NONE, "a checkpoint in between");
        assert_eq!(waits.edit(), NONE);
    }

    #[test]
    fn waits_add_up_until_the_autosave_is_due() {
        let mut waits = Waits::default();
        waits.edit();
        waits.wait(499);
        let short = Between {
            steps: 1,
            saved: false,
        };
        assert_eq!(waits.edit(), short);
        waits.wait(250);
        waits.wait(250);
        let due = Between {
            steps: 2,
            saved: true,
        };
        assert_eq!(waits.edit(), due);
    }
}
