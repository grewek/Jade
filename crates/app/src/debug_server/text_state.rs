//! The text-state query: what the fuzzer compares to tell whether a step
//! wrote, and who it was.

use std::hash::{DefaultHasher, Hash, Hasher};

use gpui_kit::{App, WeakEntity};
use jade_debug_protocol::{Answer, TextRevision, TextState};

use super::claim;
use crate::JadeApp;

pub(super) fn query(app: &WeakEntity<JadeApp>, cx: &App) -> Answer {
    let Some(app) = app.upgrade() else {
        return Answer::Error {
            message: "the app window is gone".into(),
        };
    };
    let mut state = TextState {
        written_by: claim::take_writes()
            .into_iter()
            .map(str::to_owned)
            .collect(),
        ..Default::default()
    };
    if let Some(editor) = app.read(cx).editor() {
        let id = editor.entity_id().as_u64();
        let editor = editor.read(cx);
        let buffer = editor.buffer();
        let mut hasher = DefaultHasher::new();
        buffer.text().hash(&mut hasher);
        state.revision = Some(TextRevision {
            editor: id,
            edits: editor.revision(),
        });
        state.len = buffer.text().len();
        state.checksum = hasher.finish();
        state.cursor = buffer.cursor();
        state.selection = buffer.selection().map(|r| (r.start, r.end));
        state.typing_rewrite = editor.typing_rewrite().map(str::to_owned);
        state.in_table_cell = editor.types_into_table_cell();
        (state.undo_depth, state.since_mark) = buffer.history_since_mark();
    }
    Answer::TextState(state)
}

pub(super) fn mark_history(app: &WeakEntity<JadeApp>, cx: &mut App) -> Answer {
    let Some(editor) = app.upgrade().and_then(|a| a.read(cx).editor().cloned()) else {
        return Answer::Error {
            message: "no note is open".into(),
        };
    };
    editor.update(cx, |editor, _| editor.mark_history());
    Answer::Ok
}
