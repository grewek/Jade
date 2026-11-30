//! Builds an input's [`InputReport`]: what the app looked like around it and
//! whether anything used it.

use gpui_kit::{App, Pixels, Window};
use jade_debug_protocol::{Command, Consumed, InputReport, TextRevision};

use super::input::Effect;
use super::targets;
use crate::JadeApp;

/// What a report compares across an input.
pub(super) struct Seen {
    pub focus: Option<String>,
    pub revision: Option<TextRevision>,
    /// The editor's scroll position, clamped as the next paint will do it.
    scroll_y: Option<Pixels>,
    /// The lowest `scroll_y` goes; 0 for a note that fits.
    lowest: Option<Pixels>,
}

pub(super) fn look(app: &JadeApp, window: &Window, cx: &App) -> Seen {
    let editor = app.editor().map(|e| (e.entity_id().as_u64(), e.read(cx)));
    Seen {
        focus: targets::focused_name(window, cx),
        revision: editor.map(|(id, e)| TextRevision {
            editor: id,
            edits: e.revision(),
        }),
        scroll_y: editor.map(|(_, e)| {
            let handle = e.scroll_handle();
            let lowest = -handle.max_offset().y;
            handle.offset().y.min(Pixels::ZERO).max(lowest)
        }),
        lowest: editor.map(|(_, e)| -e.scroll_handle().max_offset().y),
    }
}

fn on_editor(receiver: Option<&str>) -> bool {
    matches!(receiver, Some("editor" | "editor-pane"))
}

/// Why a scroll on the editor could not move it.
fn scroll_end(command: &Command, receiver: Option<&str>, before: &Seen) -> Option<&'static str> {
    let &Command::Scroll { dy, .. } = command else {
        return None;
    };
    if !on_editor(receiver) {
        return None;
    }
    end_reached(dy, f32::from(before.scroll_y?), f32::from(before.lowest?))
}

/// Plain numbers: `Pixels` orders -0, where a note that fits can stand, below 0.
fn end_reached(dy: f32, at: f32, lowest: f32) -> Option<&'static str> {
    if dy > 0. && at >= 0. {
        Some("already at the top")
    } else if dy < 0. && at <= lowest {
        Some("already at the bottom")
    } else {
        None
    }
}

fn consumed(command: &Command, effect: &Effect, scrolled: bool) -> Consumed {
    if effect.taken || scrolled {
        return Consumed::Yes;
    }
    // The editor's handlers claim every left press and the pane scrolls it, so
    // silence there is a real "no".
    let on_editor = on_editor(effect.receiver.as_deref());
    let tells = match command {
        Command::Type { .. } | Command::Key { .. } => true,
        Command::Scroll { .. } => on_editor,
        Command::Click { button, .. }
        | Command::Drag { button, .. }
        | Command::MouseDown { button, .. } => {
            on_editor && *button == jade_debug_protocol::Button::Left
        }
        _ => false,
    };
    if tells {
        Consumed::No
    } else {
        Consumed::Unknown
    }
}

pub(super) fn report(command: &Command, effect: Effect, before: Seen, after: Seen) -> InputReport {
    let scrolled = matches!(command, Command::Scroll { .. })
        && before.revision == after.revision
        && before.scroll_y != after.scroll_y;
    let consumed = consumed(command, &effect, scrolled);
    let end = scroll_end(command, effect.receiver.as_deref(), &before).filter(|_| !scrolled);
    let unchanged = effect.unchanged.or(end).map(str::to_owned);
    InputReport {
        focus: before.focus,
        focus_after: after.focus,
        receiver: effect.receiver,
        consumed,
        revision: before.revision,
        revision_after: after.revision,
        unchanged,
    }
}

/// Reads "after" again, once the effect is painted: a dialog the input opened
/// only takes the focus then.
pub(super) fn settle(report: &mut InputReport, app: &JadeApp, window: &Window, cx: &App) {
    let after = look(app, window, cx);
    report.focus_after = after.focus;
    report.revision_after = after.revision;
}

/// Whether `command` types text, did nothing with it, left the text alone and
/// nothing said why.
pub(super) fn text_was_lost(command: &Command, report: &InputReport) -> bool {
    matches!(command, Command::Type { text } if !text.is_empty())
        && report.consumed != Consumed::Yes
        && report.revision == report.revision_after
        && report.unchanged.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scroll_past_either_end_has_a_reason_also_at_minus_zero() {
        assert_eq!(end_reached(90., -0., -0.), Some("already at the top"));
        assert_eq!(end_reached(-90., 0., -0.), Some("already at the bottom"));
        assert_eq!(end_reached(-90., -50., -50.), Some("already at the bottom"));
        assert_eq!(end_reached(90., -50., -50.), None);
        assert_eq!(end_reached(-90., 0., -50.), None);
    }
}
