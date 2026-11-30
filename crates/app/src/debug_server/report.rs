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
    }
}

fn consumed(command: &Command, effect: &Effect, scrolled: bool) -> Consumed {
    if effect.taken || scrolled {
        return Consumed::Yes;
    }
    // The editor's handlers claim every left press and the pane scrolls it, so
    // silence there is a real "no".
    let on_editor = matches!(effect.receiver.as_deref(), Some("editor" | "editor-pane"));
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
    InputReport {
        focus: before.focus,
        focus_after: after.focus,
        receiver: effect.receiver,
        consumed,
        revision: before.revision,
        revision_after: after.revision,
    }
}

/// Reads "after" again, once the effect is painted: a dialog the input opened
/// only takes the focus then.
pub(super) fn settle(report: &mut InputReport, app: &JadeApp, window: &Window, cx: &App) {
    let after = look(app, window, cx);
    report.focus_after = after.focus;
    report.revision_after = after.revision;
}

/// Whether `command` types text, did nothing with it and left the text alone.
pub(super) fn text_was_lost(command: &Command, report: &InputReport) -> bool {
    matches!(command, Command::Type { text } if !text.is_empty())
        && report.consumed != Consumed::Yes
        && report.revision == report.revision_after
}
