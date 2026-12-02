//! Bugs the app can be made to have at run time, so that a test can prove each
//! of the fuzzer's checks sees one (`DEBUG_HARNESS.md`). Like the rest of the
//! module, not in a normal build.

use std::borrow::Cow;
use std::sync::Mutex;
use std::time::Duration;

use gpui_kit::{App, Entity, Window};
use jade_debug_protocol::{Command, Fault, Modifiers};

use super::input::Effect;
use crate::text_editor::Editor;

/// Past the budget of any frame, the first after a change included.
const SLOW_FRAME: Duration = Duration::from_millis(40);

struct State {
    armed: Option<Fault>,
    /// The note's text from before its last edit, for [`Fault::SaveStale`].
    before_last_edit: Option<String>,
}

static STATE: Mutex<State> = Mutex::new(State {
    armed: None,
    before_last_edit: None,
});

pub(crate) fn arm(fault: Fault) {
    if let Ok(mut state) = STATE.lock() {
        state.armed = Some(fault);
        state.before_last_edit = None;
    }
}

/// Takes the fault away again, for tests that arm one in the process.
#[cfg(test)]
pub(crate) fn disarm() {
    if let Ok(mut state) = STATE.lock() {
        state.armed = None;
    }
}

pub(super) fn is(fault: Fault) -> bool {
    STATE.lock().is_ok_and(|state| state.armed == Some(fault))
}

/// Called before an input is dispatched: the faults that stop the app there.
pub(super) fn before_input() {
    assert!(!is(Fault::Panic), "injected fault: panic");
    while is(Fault::Hang) {
        std::thread::sleep(SLOW_FRAME);
    }
}

pub(super) fn before_frame_ends() {
    if is(Fault::SlowFrame) {
        std::thread::sleep(SLOW_FRAME);
    }
}

/// How often `key` is pressed when asked for once.
pub(super) fn presses(key: &str, modifiers: Modifiers) -> u8 {
    let history = key == "z" && modifiers.ctrl;
    if (key == "left" && is(Fault::DropKey)) || (history && modifiers.shift && is(Fault::RedoDead))
    {
        0
    } else if history && !modifiers.shift && is(Fault::UndoSkips) {
        2
    } else {
        1
    }
}

/// The character of `text` that gets lost: one in the middle of a longer text.
pub(super) fn lost_char(text: &str) -> Option<usize> {
    let chars = text.chars().count();
    (chars >= 3 && is(Fault::DropTypedChar)).then_some(chars / 2)
}

/// The faults that show after an input: in what became of it, or in what the
/// app did besides.
pub(super) fn after_input(
    command: &Command,
    effect: &mut Effect,
    editor: Option<Entity<Editor>>,
    window: &mut Window,
    cx: &mut App,
) {
    let pressed = matches!(command, Command::MouseDown { .. } | Command::Click { .. });
    let pointer = pressed
        || matches!(
            command,
            Command::MouseMove { .. } | Command::MouseUp { .. } | Command::Scroll { .. }
        );
    if pointer && is(Fault::PointerLost) {
        effect.receiver = None;
    }
    if pressed && is(Fault::UnclaimedPress) {
        effect.taken = false;
    }
    let key = match command {
        Command::Key { key, .. } => key.as_str(),
        _ => return,
    };
    if key == "down" && is(Fault::LoseFocus) {
        window.blur(cx);
    }
    if key == "right"
        && is(Fault::WriteOnMove)
        && let Some(editor) = editor
    {
        editor.update(cx, |editor, cx| editor.write_as_a_fault(window, cx));
    }
}

/// Keeps the text an input has just edited away.
pub(super) fn edited(before: String) {
    if let Ok(mut state) = STATE.lock() {
        state.before_last_edit = Some(before);
    }
}

/// What a save of `text` writes.
pub(crate) fn saved(text: &str) -> Cow<'_, str> {
    let Ok(state) = STATE.lock() else {
        return text.into();
    };
    match (state.armed, &state.before_last_edit) {
        (Some(Fault::SaveAltered), _) => format!("{text}x").into(),
        (Some(Fault::SaveStale), Some(before)) => before.clone().into(),
        _ => text.into(),
    }
}

/// Whether a save is to fail, with the error such a save would give.
pub(crate) fn save_error() -> Option<std::io::Error> {
    is(Fault::SaveFails).then(|| std::io::Error::other("injected fault: save fails"))
}

/// Whether backspace is to leave `text` alone with the caret at `cursor`. The
/// editor asks where it deletes, so that the code which explains a no-op runs
/// as it would for a real bug.
pub(crate) fn keeps_char(cursor: usize, text: &str) -> bool {
    is(Fault::DeadBackspace) && cursor > 0 && cursor < text.len()
}
