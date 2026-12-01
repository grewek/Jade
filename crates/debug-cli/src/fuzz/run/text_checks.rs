//! The checks that read the note's text around a step: typed text arrives
//! whole, and a step that is no edit does not write.

use std::ops::Range;

use jade_debug_protocol::{Answer, Command, MAX_TEXT_BYTES, Query, TextState};

use super::super::actions::Step;
use super::super::findings::Kind;
use super::super::{effects, typed, writes};
use super::{Run, Stop};

/// A note's text and the bytes of it that typing is to replace.
pub(super) type Typing = (String, Range<usize>);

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

    /// The whole note, which the app hands out in slices.
    pub(super) fn read_text(&mut self) -> Result<String, Stop> {
        let mut text = String::new();
        loop {
            let command = Command::ReadEditorText {
                start: text.len(),
                len: MAX_TEXT_BYTES,
            };
            match self.app.call(command)? {
                Answer::Text {
                    start,
                    text: slice,
                    total_len,
                } if start == text.len() && (!slice.is_empty() || start == total_len) => {
                    text.push_str(&slice);
                    if text.len() >= total_len {
                        return Ok(text);
                    }
                }
                other => return Err(Stop::Broken(format!("no text: {other:?}"))),
            }
        }
    }

    /// The text `step` types into and what it replaces there, where what it
    /// types has to arrive whole; counts the `type` steps checked and, by the
    /// reason, those left out.
    pub(super) fn before_typing(&mut self, step: &Step) -> Result<Option<Typing>, Stop> {
        let Step::Type(typed) = step else {
            return Ok(None);
        };
        let left_out = match (typed::is_literal(typed), &self.state.typing_rewrite) {
            (false, _) => Some("a character in the text may be rewritten".to_owned()),
            (true, rewrite) => rewrite.clone(),
        };
        if let Some(reason) = left_out {
            self.findings.typed_left_out(&reason);
            return Ok(None);
        }
        self.findings.typed_checked += 1;
        let cursor = self.state.cursor;
        let (start, end) = self.state.selection.unwrap_or((cursor, cursor));
        Ok(Some((self.read_text()?, start..end)))
    }

    pub(super) fn check_typed(&mut self, step: &Step, before: Option<Typing>) -> Result<(), Stop> {
        let (Step::Type(typed), Some((before, replaced))) = (step, before) else {
            return Ok(());
        };
        // Its `written_by` is lost, which an edit's may be.
        let caret_after = self.text_state()?.cursor;
        let after = self.read_text()?;
        let start = (&*before, replaced.clone());
        if let Some(fault) = typed::fault(start, typed, (&after, caret_after)) {
            self.note_down(&format!(
                "typed over bytes {replaced:?} of {}; now {} bytes, caret {caret_after}",
                before.len(),
                after.len()
            ));
            self.record(Kind::Typed, fault);
        }
        Ok(())
    }

    /// What the step just taken did to the text.
    pub(super) fn check_writes(&mut self, step: &Step) -> Result<(), Stop> {
        let after = self.text_state()?;
        if after.revision != self.state.revision {
            let between = self.waits.edit();
            self.findings.waited(between);
        }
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
