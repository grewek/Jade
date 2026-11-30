//! A step that is not an edit does not write (`SPEC.md` P-1). Judged from the
//! text's revision and checksum around the step, and from the controls the app
//! says wrote.

use jade_debug_protocol::TextState;

/// What the fuzzer sent the left button to do in a step.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Gestures {
    pub pressed: bool,
    pub released: bool,
}

#[derive(Debug, Clone, Copy)]
enum On {
    Press,
    Release,
}

struct Exception {
    /// As the app names it where it writes.
    control: &'static str,
    on: On,
    /// What allows it: a `SPEC.md` rule, else the maintainer's approval.
    why: &'static str,
}

const fn allows(control: &'static str, on: On, why: &'static str) -> Exception {
    Exception { control, on, why }
}

const APPROVED: &str = "approved by the maintainer (#185; SPEC rule: #193)";

/// The only ways a step that is not an edit may write. A new entry needs a
/// `SPEC.md` rule or the maintainer's approval.
const ALLOWED: &[Exception] = &[
    allows("task checkbox", On::Press, APPROVED),
    allows("table add button", On::Press, APPROVED),
    allows("table grip drag", On::Release, APPROVED),
    allows("restore widths button", On::Press, APPROVED),
    allows("column divider drag", On::Release, "SPEC L-10, L-11"),
    // L-5 and L-6 describe the menu commands; the buttons were approved.
    allows("add column button", On::Press, "SPEC L-5 (#185)"),
    allows("unwrap columns button", On::Press, "SPEC L-6 (#185)"),
];

fn exception(control: &str, gestures: Gestures) -> Option<&'static Exception> {
    ALLOWED.iter().find(|e| {
        e.control == control
            && match e.on {
                On::Press => gestures.pressed,
                On::Release => gestures.released,
            }
    })
}

/// What a step that is not an edit wrote: for each allowed write its control
/// and what allows it, or what is wrong.
pub(super) fn judge(
    before: &TextState,
    after: &TextState,
    gestures: Gestures,
) -> Result<Vec<String>, String> {
    let changed = (before.len, before.checksum) != (after.len, after.checksum);
    let edits = match (before.revision, after.revision) {
        (Some(was), Some(is)) if was.editor == is.editor => is.edits.saturating_sub(was.edits),
        // Another editor counts its edits from its own start.
        _ if changed => return Err("left another text in the editor".into()),
        _ => 0,
    };
    if edits == 0 {
        return match changed {
            true => Err("changed the text without a new revision".into()),
            false => Ok(Vec::new()),
        };
    }
    let mut allowed = Vec::with_capacity(after.written_by.len());
    for control in &after.written_by {
        match exception(control, gestures) {
            Some(e) => allowed.push(format!("{control}: {}", e.why)),
            None => return Err(format!("wrote through the {control}, which it may not")),
        }
    }
    // One name stands for one edit, so a second write cannot hide behind it.
    if (allowed.len() as u64) < edits {
        return Err("wrote without naming a control".into());
    }
    Ok(allowed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jade_debug_protocol::TextRevision;

    fn state(editor: u64, edits: u64, checksum: u64, written_by: &[&str]) -> TextState {
        TextState {
            revision: Some(TextRevision { editor, edits }),
            checksum,
            written_by: written_by.iter().map(|&s| s.to_owned()).collect(),
            ..Default::default()
        }
    }

    const PRESS: Gestures = Gestures {
        pressed: true,
        released: false,
    };
    const RELEASE: Gestures = Gestures {
        pressed: false,
        released: true,
    };
    const NEITHER: Gestures = Gestures {
        pressed: false,
        released: false,
    };

    fn fault(after: TextState, gestures: Gestures) -> Option<String> {
        judge(&state(1, 3, 10, &[]), &after, gestures).err()
    }

    #[test]
    fn a_step_that_left_the_text_alone_wrote_nothing() {
        assert_eq!(fault(state(1, 3, 10, &[]), NEITHER), None);
        assert_eq!(fault(state(2, 0, 10, &[]), PRESS), None, "reopened");
    }

    #[test]
    fn a_change_shows_in_the_revision_or_the_checksum() {
        let unnamed = Some("wrote without naming a control".to_owned());
        assert_eq!(fault(state(1, 4, 11, &[]), PRESS), unnamed);
        assert_eq!(fault(state(1, 4, 10, &[]), PRESS), unnamed, "same bytes");
        assert_eq!(
            fault(state(1, 3, 11, &[]), PRESS).as_deref(),
            Some("changed the text without a new revision")
        );
        assert_eq!(
            fault(state(2, 0, 11, &[]), PRESS).as_deref(),
            Some("left another text in the editor")
        );
    }

    #[test]
    fn a_named_control_may_write_on_its_own_gesture_only() {
        let ticked = state(1, 4, 11, &["task checkbox"]);
        let allowed = judge(&state(1, 3, 10, &[]), &ticked, PRESS);
        assert_eq!(allowed, Ok(vec![format!("task checkbox: {APPROVED}")]));
        for gestures in [RELEASE, NEITHER] {
            assert!(fault(ticked.clone(), gestures).is_some());
        }
        let dragged = state(1, 4, 11, &["column divider drag"]);
        assert_eq!(fault(dragged.clone(), RELEASE), None);
        assert!(fault(dragged, PRESS).is_some());
        assert!(fault(state(1, 4, 11, &["something new"]), PRESS).is_some());
    }

    #[test]
    fn one_name_does_not_cover_a_second_edit() {
        let twice = state(1, 5, 11, &["task checkbox"]);
        assert_eq!(
            fault(twice, PRESS).as_deref(),
            Some("wrote without naming a control")
        );
    }
}
