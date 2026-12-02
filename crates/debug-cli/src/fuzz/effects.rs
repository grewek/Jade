//! What each kind of step has to do. The editor has the focus when a step is
//! taken, so a key or a press that nothing used, or an edit that neither
//! changed the text nor said why not, is a fault.

use jade_debug_protocol::{Consumed, InputReport};

use super::actions::Step;

/// The keys that have to change the text or say why they did not. Every other
/// key moves, selects, copies or switches the view.
const EDIT_KEYS: &[&str] = &[
    "backspace",
    "delete",
    "enter",
    "tab",
    "shift-tab",
    "ctrl-x",
    "ctrl-v",
    "ctrl-z",
    "ctrl-shift-z",
];

/// Whether `step` is one that may change the text.
pub(super) fn is_edit(step: &Step) -> bool {
    match step {
        Step::Type(_) | Step::Paste(_) => true,
        Step::Key(chord) => EDIT_KEYS.contains(chord),
        _ => false,
    }
}

fn on_editor(report: &InputReport) -> bool {
    matches!(report.receiver.as_deref(), Some("editor" | "editor-pane"))
}

/// `step` in the words of a finding.
pub(super) fn name(step: &Step) -> String {
    match step {
        Step::Type(_) => "type".to_owned(),
        Step::Paste(_) => "paste".to_owned(),
        Step::Key(chord) => format!("key {chord}"),
        Step::Click { .. } | Step::ClickText { .. } => "a click".to_owned(),
        Step::DragText { .. } => "a drag".to_owned(),
        Step::Press(_) | Step::PressText { .. } => "a press".to_owned(),
        Step::Move(_) | Step::MoveText { .. } => "a move".to_owned(),
        Step::Release => "a release".to_owned(),
        Step::Scroll(_) => "a scroll".to_owned(),
        Step::Resize(..) => "a resize".to_owned(),
        Step::Wait(_) => "a wait".to_owned(),
        Step::Checkpoint => "a checkpoint".to_owned(),
    }
}

/// What is wrong with the reply to `step`, in words that do not differ from
/// one random step to the next, so that the same fault is one finding.
pub(super) fn fault(step: &Step, report: &InputReport) -> Option<String> {
    let used = report.consumed == Consumed::Yes;
    let silent = report.revision == report.revision_after && report.unchanged.is_none();
    match step {
        Step::Type(_) | Step::Paste(_) | Step::Key(_) => {}
        Step::Click { .. }
        | Step::ClickText { .. }
        | Step::DragText { .. }
        | Step::Press(_)
        | Step::PressText { .. } => {
            return pointer_fault(report);
        }
        // What a move or release does depends on what the press before it hit,
        // and an edit ends a drag: they only have to arrive somewhere.
        Step::Move(_) | Step::MoveText { .. } | Step::Release => {
            return report
                .receiver
                .is_none()
                .then(|| "a move or release reached no named element".into());
        }
        Step::Scroll(_) => {
            let stuck = on_editor(report) && !used && report.unchanged.is_none();
            return match &report.receiver {
                None => Some("a scroll reached no named element".into()),
                Some(_) => {
                    stuck.then(|| "a scroll did not move the note and gave no reason".into())
                }
            };
        }
        // None of these sends input of its own.
        Step::Resize(..) | Step::Wait(_) | Step::Checkpoint => return None,
    }
    let name = name(step);
    if !used {
        Some(format!("{name} was not consumed"))
    } else if is_edit(step) && silent {
        Some(format!("{name} changed nothing and gave no reason"))
    } else {
        None
    }
}

/// A press has to reach something, and the editor takes every one on it. The
/// pane around the editor has nothing to take one.
fn pointer_fault(report: &InputReport) -> Option<String> {
    match report.receiver.as_deref() {
        None => Some("a press reached no named element".into()),
        Some("editor") => {
            (report.consumed != Consumed::Yes).then(|| "the editor did not take a press".into())
        }
        Some(_) => None,
    }
}

/// The reason given for a step that was to change something and did not.
pub(super) fn excuse<'a>(step: &Step, report: &'a InputReport) -> Option<&'a str> {
    let expected = is_edit(step) || matches!(step, Step::Scroll(_));
    let unchanged = report.revision == report.revision_after;
    report
        .unchanged
        .as_deref()
        .filter(|_| expected && unchanged)
}

#[cfg(test)]
mod tests {
    use super::super::actions::{Across, Spot};
    use super::*;
    use jade_debug_protocol::TextRevision;

    fn report(
        consumed: Consumed,
        edits: (u64, u64),
        receiver: Option<&str>,
        why: Option<&str>,
    ) -> InputReport {
        let revision = |edits| Some(TextRevision { editor: 1, edits });
        InputReport {
            consumed,
            receiver: receiver.map(str::to_owned),
            revision: revision(edits.0),
            revision_after: revision(edits.1),
            unchanged: why.map(str::to_owned),
            ..Default::default()
        }
    }

    #[test]
    fn an_edit_has_to_change_the_text_or_say_why_not() {
        let key = Step::Key("backspace");
        let silent = report(Consumed::Yes, (3, 3), None, None);
        assert_eq!(
            fault(&key, &silent).as_deref(),
            Some("key backspace changed nothing and gave no reason")
        );
        let said = report(Consumed::Yes, (3, 3), None, Some("at the start"));
        assert_eq!(fault(&key, &said), None);
        assert_eq!(excuse(&key, &said), Some("at the start"));
        let edited = report(Consumed::Yes, (3, 4), None, Some("at the start"));
        assert_eq!(fault(&key, &edited), None);
        assert_eq!(excuse(&key, &edited), None);
        let typed = Step::Type("a".into());
        assert!(fault(&typed, &silent).is_some());
    }

    #[test]
    fn a_move_only_has_to_be_consumed_and_a_reason_does_not_replace_that() {
        let key = Step::Key("left");
        assert_eq!(
            fault(&key, &report(Consumed::Yes, (3, 3), None, None)),
            None
        );
        let ignored = report(Consumed::No, (3, 3), None, Some("whatever"));
        assert_eq!(
            fault(&key, &ignored).as_deref(),
            Some("key left was not consumed")
        );
    }

    #[test]
    fn a_press_has_to_reach_something_and_the_editor_has_to_take_it() {
        let click = Step::Press(Spot {
            x: Across::Share(1),
            y: 1,
        });
        let on = |receiver, consumed| report(consumed, (3, 3), receiver, None);
        assert!(fault(&click, &on(None, Consumed::Unknown)).is_some());
        assert!(fault(&click, &on(Some("editor"), Consumed::No)).is_some());
        assert_eq!(fault(&click, &on(Some("editor"), Consumed::Yes)), None);
        assert_eq!(fault(&click, &on(Some("editor-pane"), Consumed::No)), None);
    }

    #[test]
    fn a_move_or_release_only_has_to_arrive() {
        let on = |receiver| report(Consumed::Unknown, (3, 3), receiver, None);
        assert!(fault(&Step::Release, &on(None)).is_some());
        assert_eq!(fault(&Step::Release, &on(Some("editor"))), None);
    }

    #[test]
    fn a_scroll_that_did_not_move_the_note_has_to_say_why() {
        let scroll = Step::Scroll(-10);
        let still = report(Consumed::No, (3, 3), Some("editor"), None);
        assert!(fault(&scroll, &still).is_some());
        let at_end = report(Consumed::No, (3, 3), Some("editor"), Some("at the bottom"));
        assert_eq!(fault(&scroll, &at_end), None);
        assert_eq!(excuse(&scroll, &at_end), Some("at the bottom"));
    }
}
