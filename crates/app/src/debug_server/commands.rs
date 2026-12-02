//! Commands that must run on the GPUI main thread, with window access.

use gpui_kit::component::WindowExt;
use gpui_kit::{App, ClipboardItem, Focusable, WeakEntity, px, size};
use jade_debug_protocol::{
    Answer, AppState, Command, EditorState, Event, Fault, MAX_TEXT_BYTES, NO_PLACE, Query,
    ThemeState, Topic,
};

use super::{faults, input, places, report};
use crate::JadeApp;
use crate::theme::{Kind, Role, ThemeEngine};

fn error(message: impl Into<String>) -> Answer {
    Answer::Error {
        message: message.into(),
    }
}

pub(super) fn execute(command: Command, app: &WeakEntity<JadeApp>, cx: &mut App) -> Answer {
    match command {
        Command::Query {
            what: Query::WindowSize,
        } => window_size(cx),
        Command::Query {
            what: Query::EditorState,
        } => editor_state(app, cx),
        Command::Query {
            what: Query::AppState,
        } => app_state(app, cx),
        Command::Query { what: Query::Theme } => theme_state(cx),
        Command::Query { what: Query::Build } => Answer::Build {
            debug: cfg!(debug_assertions),
        },
        Command::Query {
            what: Query::Invariants,
        } => super::invariants::query(app, cx),
        Command::Query {
            what: Query::TextState,
        } => super::text_state::query(app, cx),
        Command::MarkHistory => super::text_state::mark_history(app, cx),
        Command::AdvanceClock { ms } => super::clock::request(ms),
        Command::InjectFault { fault } => {
            super::faults::arm(fault);
            Answer::Ok
        }
        Command::SetTheme { id } => match ThemeEngine::set(&id, cx) {
            Ok(()) => Answer::Ok,
            Err(messages) => error(messages.join("; ")),
        },
        Command::ReadEditorText { start, len } => read_text(app, start, len, cx),
        // The pump quits after the reply is sent.
        Command::Quit => Answer::Ok,
        Command::ListTargets => Answer::Targets {
            targets: super::targets::list(),
        },
        Command::SetClipboard { text } => {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            Answer::Ok
        }
        Command::Resize { width, height } => resize(width, height, cx),
        Command::FocusEditor => focus_editor(app, cx),
        Command::PlaceOf { line, col } => place_of(app, line, col, cx),
        command if input::is_input(&command) => inject(&command, app, cx),
        other => error(format!("not implemented yet: {other:?}")),
    }
}

fn hex(color: gpui_kit::Hsla) -> String {
    let c = gpui_kit::Rgba::from(color);
    let byte = |v: f32| (v * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b))
}

fn theme_state(cx: &App) -> Answer {
    let engine = ThemeEngine::global(cx);
    let kind = match engine.kind() {
        Kind::Light => "light",
        Kind::Dark => "dark",
    };
    Answer::Theme(ThemeState {
        id: engine.active_id().to_owned(),
        kind: kind.into(),
        background: hex(engine.palette().color(Role::Background)),
        text: hex(engine.palette().color(Role::Text)),
        accent: hex(engine.palette().color(Role::Accent)),
    })
}

pub(super) fn first_window(cx: &App) -> Option<gpui_kit::AnyWindowHandle> {
    cx.windows().into_iter().next()
}

fn window_size(cx: &mut App) -> Answer {
    let Some(handle) = first_window(cx) else {
        return error("no window is open");
    };
    match handle.update(cx, |_, window, _| window.viewport_size()) {
        Ok(size) => Answer::WindowSize {
            width: size.width.into(),
            height: size.height.into(),
        },
        Err(err) => error(format!("window unavailable: {err}")),
    }
}

/// Smallest and largest window side a `Resize` accepts.
const WINDOW_SIDES: std::ops::RangeInclusive<f32> = 100.0..=8192.0;

fn resize(width: f32, height: f32, cx: &mut App) -> Answer {
    if !WINDOW_SIDES.contains(&width) || !WINDOW_SIDES.contains(&height) {
        return error(format!(
            "window sides must be within {WINDOW_SIDES:?}, got {width}x{height}"
        ));
    }
    let Some(handle) = first_window(cx) else {
        return error("no window is open");
    };
    if faults::is(Fault::IgnoreResize) {
        return Answer::Ok;
    }
    let resized = handle.update(cx, |_, window, cx| {
        window.resize(size(px(width), px(height)));
        // The headless platform's resize fires no callback of its own.
        window.bounds_changed(cx);
    });
    match resized {
        Ok(()) => Answer::Ok,
        Err(err) => error(format!("window unavailable: {err}")),
    }
}

fn focus_editor(app: &WeakEntity<JadeApp>, cx: &mut App) -> Answer {
    let (Some(app), Some(handle)) = (app.upgrade(), first_window(cx)) else {
        return error("the app window is gone");
    };
    let focused = handle.update(cx, |_, window, cx| {
        // Typing would reach the note behind it, which a user cannot do.
        if window.has_active_dialog(cx) {
            return Err("a dialog is open");
        }
        let editor = app.read(cx).editor().cloned().ok_or("no note is open")?;
        window.focus(&editor.focus_handle(cx), cx);
        Ok(())
    });
    match focused {
        Ok(Ok(())) => Answer::Ok,
        Ok(Err(why)) => error(why),
        Err(err) => error(format!("window unavailable: {err}")),
    }
}

fn place_of(app: &WeakEntity<JadeApp>, line: usize, col: usize, cx: &mut App) -> Answer {
    let (Some(app), Some(handle)) = (app.upgrade(), first_window(cx)) else {
        return error("the app window is gone");
    };
    let found = handle.update(cx, |_, window, cx| {
        let editor = app.read(cx).editor().cloned().ok_or("no note is open")?;
        places::point_of(&editor, (line, col), window, cx)
            .map_err(|why| format!("{NO_PLACE}: {why}"))
    });
    match found {
        Ok(Ok(point)) => Answer::Place(point),
        Ok(Err(why)) => error(why),
        Err(err) => error(format!("window unavailable: {err}")),
    }
}

/// What input answers when typed text reached nothing.
const NOT_CONSUMED: &str = "nothing consumed the typed text: no text field has focus. \
     Focus the note's editor (`jade-debug focus`) or click an input first";

fn inject(command: &Command, app: &WeakEntity<JadeApp>, cx: &mut App) -> Answer {
    let (Some(app), Some(handle)) = (app.upgrade(), first_window(cx)) else {
        return error("the app window is gone");
    };
    if super::wants(Topic::Input) {
        super::emit(&Event::Input {
            description: format!("{command:?}"),
        });
    }
    let applied = handle.update(cx, |_, window, cx| {
        let editor = app.read(cx).editor().cloned();
        let command = &places::resolve(command.clone(), editor.as_ref(), window, cx)?;
        let before = report::look(app.read(cx), window, cx);
        let kept = faults::is(Fault::SaveStale)
            .then(|| editor_text(app.read(cx), cx))
            .flatten();
        let mut effect = input::apply(command, window, cx)?;
        faults::after_input(
            command,
            &mut effect,
            app.read(cx).editor().cloned(),
            window,
            cx,
        );
        if let Some(text) = kept.filter(|text| editor_text(app.read(cx), cx).as_ref() != Some(text))
        {
            faults::edited(text);
        }
        let after = report::look(app.read(cx), window, cx);
        Ok::<_, String>(report::report(command, effect, before, after))
    });
    match applied {
        Ok(Ok(report)) if report::text_was_lost(command, &report) => error(NOT_CONSUMED),
        Ok(Ok(report)) => Answer::Input(report),
        Ok(Err(message)) => error(message),
        Err(err) => error(format!("window unavailable: {err}")),
    }
}

fn editor_text(app: &JadeApp, cx: &App) -> Option<String> {
    app.editor()
        .map(|editor| editor.read(cx).buffer().text().to_owned())
}

fn editor_state(app: &WeakEntity<JadeApp>, cx: &mut App) -> Answer {
    let (Some(app), Some(handle)) = (app.upgrade(), first_window(cx)) else {
        return error("the app window is gone");
    };
    let state = handle.update(cx, |_, window, cx| {
        let app = app.read(cx);
        let mut state = EditorState {
            note: app.selected_id().map(str::to_string),
            ..Default::default()
        };
        let Some(editor) = app.editor() else {
            return state;
        };
        let editor = editor.read(cx);
        let buffer = editor.buffer();
        state.cursor = buffer.cursor();
        state.selection = buffer.selection().map(|r| (r.start, r.end));
        state.len = buffer.text().len();
        state.lines = buffer.text().bytes().filter(|&b| b == b'\n').count() + 1;
        state.scroll_y = editor.scroll_handle().offset().y.into();
        state.focused = editor.focus_handle(cx).is_focused(window);
        state
    });
    match state {
        Ok(state) => Answer::EditorState(state),
        Err(err) => error(format!("window unavailable: {err}")),
    }
}

fn app_state(app: &WeakEntity<JadeApp>, cx: &mut App) -> Answer {
    let (Some(app), Some(handle)) = (app.upgrade(), first_window(cx)) else {
        return error("the app window is gone");
    };
    let state = handle.update(cx, |_, window, cx| {
        let dialog_open = window.has_active_dialog(cx);
        let app = app.read(cx);
        AppState {
            note: app.selected_id().map(str::to_string),
            tabs: app.tabs.iter().map(|tab| tab.note_id.clone()).collect(),
            active_tab: app.tabs.active_index(),
            words: app.editor().map_or(0, |e| e.read(cx).word_count()),
            chars: app.editor().map_or(0, |e| e.read(cx).char_count()),
            links: app.editor().map_or(0, |e| e.read(cx).link_count()),
            broken_links: app.editor().map_or(0, |e| e.read(cx).broken_link_count()),
            sidebar_tab: match app.sidebar_tab {
                crate::SidebarTab::Vault => "vault",
                crate::SidebarTab::Search => "search",
            }
            .into(),
            search_query: app.search.query().to_string(),
            search_results: app.search.results().len(),
            sidebar_width: f32::from(app.sidebar_width),
            backlinks_width: f32::from(app.backlinks_width),
            dialog_open,
            error: app.error.clone(),
        }
    });
    match state {
        Ok(state) => Answer::AppState(state),
        Err(err) => error(format!("window unavailable: {err}")),
    }
}

/// A slice of the open note, cut on character boundaries.
fn read_text(app: &WeakEntity<JadeApp>, start: usize, len: usize, cx: &App) -> Answer {
    let Some(app) = app.upgrade() else {
        return error("the app window is gone");
    };
    let Some(editor) = app.read(cx).editor().cloned() else {
        return error("no note is open");
    };
    let text = editor.read(cx).buffer().text();
    let start = text.floor_char_boundary(start.min(text.len()));
    let end = text.floor_char_boundary(
        start
            .saturating_add(len.min(MAX_TEXT_BYTES))
            .min(text.len()),
    );
    Answer::Text {
        start,
        text: text[start..end].to_owned(),
        total_len: text.len(),
    }
}

#[cfg(test)]
mod tests;
