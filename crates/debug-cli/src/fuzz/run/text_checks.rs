//! The checks that compare the note's text around a step: a step that is no
//! edit does not write.

use jade_debug_protocol::{Answer, Command, Query, TextState};

use super::super::actions::Step;
use super::super::findings::Kind;
use super::super::{effects, writes};
use super::{Run, Stop};

impl Run<'_> {
    pub(super) fn text_state(&mut self) -> Result<TextState, Stop> {
        let query = Command::Query {
            what: Query::TextState,
        };
        match self.app.call(query)? {
            Answer::TextState(state) => Ok(state),
            other => Err(Stop::Broken(format!("no text state: {other:?}"))),
        }
    }

    /// What the step just taken did to the text.
    pub(super) fn check_writes(&mut self, step: &Step) -> Result<(), Stop> {
        let after = self.text_state()?;
        if !effects::is_edit(step) {
            match writes::judge(&self.state, &after, self.gestures) {
                Ok(allowed) => {
                    for write in &allowed {
                        self.note_down(&format!("wrote: {write}"));
                        self.findings.allowed_write(write);
                    }
                }
                Err(fault) => {
                    self.note_down(&format!(
                        "text: {} -> {} bytes, written by {:?}",
                        self.state.len, after.len, after.written_by
                    ));
                    let text = format!("{} {fault}", effects::name(step));
                    self.record(Kind::Write, &text);
                }
            }
        }
        self.state = after;
        Ok(())
    }
}
