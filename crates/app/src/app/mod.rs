use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use crate::debug_server::{self, targets::DebugName};
use crate::text_editor::{Editor, EditorEvent};
use crate::theme::{Alpha, ConfigDirs, Role, ThemeEngine};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{IconName, IndexPath, Sizable as _, Theme, WindowExt};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use jade_core::link_scan::LinkKind;
use jade_core::{Destination, Vault, search_targets};

use crate::text_editor::TextSettings;

mod chrome;
mod dialogs;
mod notes;
mod saves;
mod search;
mod sidebar;
mod tabs;
mod welcome;

pub(crate) use sidebar::SidebarSide;
#[allow(unused_imports)]
use {chrome::*, dialogs::*, saves::*, search::*, sidebar::*, tabs::*};

/// The window's `app_id`; must match the desktop entry's file name.
const APP_ID: &str = "jade";

/// IBM Plex — the typeface Zed itself uses — bundled under the SIL Open Font
/// License (OFL 1.1, see `assets/fonts/*/LICENSE.txt`), which explicitly
/// permits embedding/redistributing it with an application.
const IBM_PLEX_SANS: &str = "IBM Plex Sans";
const IBM_PLEX_MONO: &str = "IBM Plex Mono";

#[expect(
    clippy::expect_used,
    reason = "the fonts are compiled in; failing to add them is a broken build"
)]
fn install_fonts(cx: &mut App) {
    use std::borrow::Cow;

    cx.text_system()
        .add_fonts(vec![
            Cow::Borrowed(
                include_bytes!("../../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf")
                    .as_slice(),
            ),
            Cow::Borrowed(
                include_bytes!("../../assets/fonts/ibm-plex-sans/IBMPlexSans-Italic.ttf")
                    .as_slice(),
            ),
            Cow::Borrowed(
                include_bytes!("../../assets/fonts/ibm-plex-mono/IBMPlexMono-Regular.ttf")
                    .as_slice(),
            ),
            Cow::Borrowed(
                include_bytes!("../../assets/fonts/ibm-plex-mono/IBMPlexMono-Italic.ttf")
                    .as_slice(),
            ),
            Cow::Borrowed(
                include_bytes!("../../assets/fonts/ibm-plex-mono/IBMPlexMono-Bold.ttf").as_slice(),
            ),
            Cow::Borrowed(
                include_bytes!("../../assets/fonts/ibm-plex-mono/IBMPlexMono-BoldItalic.ttf")
                    .as_slice(),
            ),
            Cow::Borrowed(
                include_bytes!("../../assets/fonts/latin-modern-math/latinmodern-math.otf")
                    .as_slice(),
            ),
        ])
        .expect("failed to load bundled fonts");

    let theme = Theme::global_mut(cx);
    theme.font_family = IBM_PLEX_SANS.into();
    theme.mono_font_family = IBM_PLEX_MONO.into();
}

/// Idle time after the last edit before the note is written to disk.
const AUTOSAVE_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(500);

actions!(jade, [RenameNote, DeleteNote, OpenCommandPalette]);

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SidebarTab {
    #[default]
    Vault,
    Search,
}

pub(crate) struct JadeApp {
    vault: Vault,
    /// Raised by the writer thread after each save; see `saves.rs`.
    saves: Arc<Signal>,
    _saves_task: Task<()>,
    /// Open notes, one tab each; at most one tab per note.
    pub(crate) tabs: Tabs,
    _quit_subscription: Subscription,
    /// Every tab was saved (or the user chose to lose it) when the window was
    /// asked to close, so the quit hook has nothing left to save.
    quit_checked: bool,
    /// Whether the "close anyway" question is open: cleared when its dialog is
    /// dropped, however it closes (#262).
    asking: Option<Rc<Cell<bool>>>,
    pub(crate) error: Option<String>,
    /// Bumped whenever a note's text on disk or the set of notes changes;
    /// tells `backlink_cache` it is out of date.
    content_generation: u64,
    /// Failed link rewrites (note, error) not yet shown: told together once
    /// the writer is idle, so no later failure of the run is lost.
    failed_rewrites: Vec<(String, String)>,
    backlink_cache: std::cell::RefCell<Option<BacklinkCache>>,
    sidebar_focus: FocusHandle,
    collapsed_folders: std::collections::HashSet<String>,
    pub(crate) sidebar_tab: SidebarTab,
    /// Hides the whole sidebar (tabs, vault tree, search); the toggle rail stays.
    pub(crate) sidebar_collapsed: bool,
    /// Hides the right sidebar (backlinks); its toggle rail stays.
    pub(crate) backlinks_collapsed: bool,
    pub(crate) sidebar_width: Pixels,
    pub(crate) backlinks_width: Pixels,
    resize_start: Option<ResizeStart>,
    pub(crate) search: Search,
    /// Scroll state of the three sidebar lists (vault tree, search results,
    /// backlinks); the fixed parts above each list stay put.
    vault_scroll: ScrollHandle,
    search_scroll: ScrollHandle,
    backlinks_scroll: ScrollHandle,
    /// The note the vault tree was last scrolled to, so a wheel scroll is not
    /// undone on every frame.
    vault_scrolled_to: Option<String>,
}

/// The vault at `path`; when it cannot be read, an empty one at that path and
/// the reason, which the main pane shows.
fn load_vault(path: PathBuf, saves: &Arc<Signal>) -> (Vault, Option<String>) {
    let (mut vault, error) = match Vault::open(&path) {
        Ok(vault) => (vault, None),
        Err(err) => (Vault::empty(path), Some(err.to_string())),
    };
    install_save_hooks(&mut vault, saves);
    (vault, error)
}

/// The direct parent folder id of a note/folder id, or `None` at the vault root.
fn parent_of(id: &str) -> Option<&str> {
    id.rsplit_once('/').map(|(parent, _)| parent)
}

impl JadeApp {
    pub(crate) fn new(vault_path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let saves = Arc::new(Signal::default());
        let (vault, error) = load_vault(vault_path, &saves);
        Self::with_vault(vault, error, saves, window, cx)
    }

    /// First start: no vault yet. The welcome dialog fills it in through
    /// [`Self::open_vault`]; until then nothing can write, because the empty
    /// vault's root is the empty path and the dialog blocks the UI.
    pub(crate) fn new_unconfigured(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let saves = Arc::new(Signal::default());
        let mut vault = Vault::empty(PathBuf::new());
        install_save_hooks(&mut vault, &saves);
        Self::with_vault(vault, None, saves, window, cx)
    }

    /// Switches to the vault at `path`. Only called while no note is open
    /// (first start), so there are no tabs or pending saves to carry over.
    pub(crate) fn open_vault(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        assert!(
            self.tabs.active_index().is_none(),
            "open_vault needs no open notes"
        );
        (self.vault, self.error) = load_vault(path, &self.saves);
        self.collapsed_folders.clear();
        self.content_generation += 1;
        self.search.mark_stale();
        cx.notify();
    }

    fn with_vault(
        vault: Vault,
        error: Option<String>,
        saves: Arc<Signal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sidebar_focus = cx.focus_handle();
        let saves_task = Self::watch_saves(Arc::clone(&saves), cx);
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |app, cx| app.window_may_close(window, cx))
                .unwrap_or(true)
        });

        Self {
            vault,
            saves,
            _saves_task: saves_task,
            tabs: Tabs::new(),
            // A quit that does not come through the window (the harness's) has
            // nobody to ask, and the app is going: a failed save is lost (#260).
            _quit_subscription: cx.on_app_quit(|this, cx| {
                if !this.quit_checked {
                    let _ = this.persist_all_tabs(Notice::OncePerRun, cx);
                }
                async {}
            }),
            quit_checked: false,
            asking: None,
            error,
            sidebar_focus,
            collapsed_folders: Default::default(),
            sidebar_tab: SidebarTab::default(),
            sidebar_collapsed: false,
            content_generation: 0,
            failed_rewrites: Vec::new(),
            backlink_cache: std::cell::RefCell::new(None),
            backlinks_collapsed: false,
            sidebar_width: SIDEBAR_WIDTH_DEFAULT,
            backlinks_width: SIDEBAR_WIDTH_DEFAULT,
            resize_start: None,
            search: Search::new(window, cx),
            vault_scroll: ScrollHandle::new(),
            search_scroll: ScrollHandle::new(),
            backlinks_scroll: ScrollHandle::new(),
            vault_scrolled_to: None,
        }
    }
}

impl Render for JadeApp {
    #[expect(
        clippy::too_many_lines,
        reason = "predates linting jade-app in CI (#168)"
    )]
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        debug_server::targets::begin_frame();
        debug_server::targets::name_focus("note-list", &self.sidebar_focus);
        let tab_bar = div()
            .flex()
            .flex_row()
            .gap_1()
            .mb_2()
            .child(self.render_sidebar_tab_button(SidebarTab::Vault, "Vault", cx))
            .child(self.render_sidebar_tab_button(SidebarTab::Search, "Search", cx));

        // The "NoteList" key context (and its F2/Backspace bindings) is scoped to
        // just the vault tree, not the whole sidebar — otherwise Backspace while
        // typing in the search input above would delete the selected note instead
        // of erasing a character.
        let sidebar_content: AnyElement = match self.sidebar_tab {
            SidebarTab::Vault => {
                let mut tree_rows = Vec::new();
                let mut selected_row = None;
                self.render_tree_level(None, 0, &mut tree_rows, &mut selected_row, cx);
                // Scroll to the open note when it changes (a new tab, a link
                // followed), not on every frame, so the wheel stays in charge.
                let selected = self.selected_id().map(str::to_string);
                if selected != self.vault_scrolled_to {
                    if let Some(row) = selected_row {
                        self.vault_scroll.scroll_to_item(row);
                    }
                    self.vault_scrolled_to = selected;
                }
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap_1()
                    .key_context("NoteList")
                    .track_focus(&self.sidebar_focus)
                    .on_action(cx.listener(Self::rename_selected))
                    .on_action(cx.listener(Self::delete_selected))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_1()
                            .child(
                                Button::new("new-note")
                                    .label("New note")
                                    .on_click(cx.listener(|this, _event, window, cx| {
                                        this.create_note(None, window, cx);
                                    }))
                                    .debug_name("new-note"),
                            )
                            .child(
                                Button::new("new-folder")
                                    .label("New folder")
                                    .on_click(cx.listener(|_this, _event, window, cx| {
                                        let app_entity = cx.entity();
                                        JadeApp::open_create_folder_dialog(
                                            None, app_entity, window, cx,
                                        );
                                    }))
                                    .debug_name("new-folder"),
                            ),
                    )
                    .child(scroll_list("vault-scroll", &self.vault_scroll, tree_rows))
                    .debug_name("note-list")
                    .into_any_element()
            }
            SidebarTab::Search => self.render_search_panel(cx),
        };

        // Without an explicit color the 1px borders below are not visible.
        let divider = ThemeEngine::color(cx, Role::Border);
        let secondary = ThemeEngine::color(cx, Role::BackgroundSecondary);
        let tertiary = ThemeEngine::color(cx, Role::BackgroundTertiary);
        let sidebar = div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .w(self.sidebar_width)
            .p_2()
            .bg(secondary)
            .border_r_1()
            .border_color(divider)
            .child(tab_bar)
            .child(sidebar_content)
            .child(self.render_resize_handle(SidebarSide::Left, cx));

        let content: AnyElement = if let Some(err) = &self.error {
            div()
                .p_4()
                .child(format!("Could not open vault: {err}"))
                .into_any_element()
        } else if self.tabs.active_index().is_some() {
            let mut editor_pane = div()
                .id("note-editor-pane")
                .size_full()
                .overflow_y_scroll()
                .children(self.editor().cloned());
            // Tracked so `text_editor::element`'s `autoscroll_to_cursor` can
            // scroll this container itself (see `Editor::scroll_handle`'s
            // doc comment) — without this, moving the cursor below the
            // visible area via the keyboard has nothing to adjust.
            // The scrollbar overlays a wrapper rather than the scroll container,
            // or it would scroll away with the content. `Scrollbar`'s default
            // mode shows it while scrolling and fades it out after idle.
            // Padded on the right: the scrollbar (absolute, over the padding box)
            // sits there, beside the pane and not over its text. The pane itself
            // stays unpadded, since the editor takes its width from the pane's.
            let mut editor_area = div().relative().flex_1().min_h_0().pr(px(16.));
            if let Some(editor) = self.editor() {
                let handle = editor.read(cx).scroll_handle();
                editor_pane = editor_pane.track_scroll(handle);
                editor_area = editor_area
                    .child(editor_pane.debug_name("editor-pane"))
                    .child(
                        div().absolute().inset_0().child(
                            Scrollbar::vertical(handle)
                                .id("editor-scrollbar")
                                .viewport_from_layout(),
                        ),
                    );
            } else {
                editor_area = editor_area.child(editor_pane.debug_name("editor-pane"));
            }

            div()
                .flex()
                .flex_col()
                .size_full()
                .p_4()
                .child(editor_area)
                .into_any_element()
        } else {
            div()
                .p_4()
                .child("Select a note, or create a new one.")
                .into_any_element()
        };

        let toggle_icon = if self.sidebar_collapsed {
            IconName::PanelLeftOpen
        } else {
            IconName::PanelLeftClose
        };
        let toggle = Button::new("toggle-sidebar")
            .icon(toggle_icon)
            .on_click(cx.listener(|this, _event, _window, cx| {
                this.sidebar_collapsed = !this.sidebar_collapsed;
                cx.notify();
            }))
            .debug_name("toggle-sidebar");
        let rail = div()
            .flex()
            .flex_col()
            .flex_none()
            .p_1()
            .bg(tertiary)
            .border_r_1()
            .border_color(divider)
            .child(toggle);

        let backlinks_toggle = Button::new("toggle-backlinks")
            .icon(if self.backlinks_collapsed {
                IconName::PanelRightOpen
            } else {
                IconName::PanelRightClose
            })
            .on_click(cx.listener(|this, _event, _window, cx| {
                this.backlinks_collapsed = !this.backlinks_collapsed;
                cx.notify();
            }))
            .debug_name("toggle-backlinks");
        let right_rail = div()
            .flex()
            .flex_col()
            .flex_none()
            .p_1()
            .bg(tertiary)
            .border_l_1()
            .border_color(divider)
            .child(backlinks_toggle);
        let right_sidebar = div()
            .relative()
            .flex()
            .flex_col()
            .gap_1()
            .w(self.backlinks_width)
            .flex_none()
            .min_h_0()
            .p_2()
            .bg(secondary)
            .border_l_1()
            .border_color(divider)
            .children(
                self.selected_id()
                    .filter(|_| self.error.is_none())
                    .map(|id| self.render_backlinks_panel(id, cx)),
            )
            .child(self.render_resize_handle(SidebarSide::Right, cx));

        div()
            .flex()
            .flex_row()
            .size_full()
            .bg(ThemeEngine::color(cx, Role::Background))
            .text_color(ThemeEngine::color(cx, Role::Text))
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<SidebarSide>, _window, cx| {
                    let side = *event.drag(cx);
                    this.resize_sidebar(event.event.position.x, side, cx);
                }),
            )
            .child(rail)
            .when(!self.sidebar_collapsed, |this| {
                this.child(sidebar.debug_name("sidebar"))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .when(!self.tabs.is_empty(), |this| {
                        this.child(self.render_tab_bar(cx))
                    })
                    .child(div().flex_1().min_h_0().child(content))
                    .children(self.render_status_bar(cx)),
            )
            .when(!self.backlinks_collapsed, |this| {
                this.child(right_sidebar.debug_name("backlinks-sidebar"))
            })
            .child(right_rail)
    }
}

/// Opens the window and runs the app until it is closed; the `jade-app` binary
/// is just this call.
pub fn run() {
    let cli_vault = std::env::args().nth(1).map(PathBuf::from);

    #[cfg(feature = "debug-socket")]
    if debug_server::headless::requested() {
        return debug_server::headless::run(cli_vault);
    }

    debug_server::start_if_enabled();

    // Registers the bundled Lucide icon SVGs (`Dialog`'s own close "x",
    // `Button::icon(...)`, etc.) with GPUI's asset loader — without this,
    // every `IconName` renders as empty (the button itself still paints,
    // just with nothing inside it), not just the close button specifically.
    gpui_kit::application()
        .with_assets(crate::assets::JadeAssets)
        .run(move |cx| {
            let config_dirs = setup(cx);
            // Wayland picks the window icon from the desktop entry whose name
            // is this id (`packaging/jade.desktop`); the compositor ignores
            // any icon the app sends.
            let options = WindowOptions {
                app_id: Some(APP_ID.to_owned()),
                ..WindowOptions::default()
            };
            let vault_path = crate::vault_path::resolve(
                cli_vault,
                crate::theme::configured_vault(config_dirs.as_ref()),
            );
            let first_start = vault_path.is_none();
            #[expect(clippy::expect_used, reason = "without a window there is no app")]
            let (window_handle, app) =
                gpui_kit::open_window(options, cx, move |window, cx| match vault_path {
                    Some(path) => cx.new(|cx| JadeApp::new(path, window, cx)),
                    None => cx.new(|cx| JadeApp::new_unconfigured(window, cx)),
                })
                .expect("failed to open window");
            if first_start {
                let app = app.clone();
                cx.defer(move |cx| {
                    _ = window_handle.update(cx, |_, window, cx| {
                        JadeApp::open_welcome_dialog(app, config_dirs, window, cx);
                    });
                });
            }
            debug_server::install(&app, cx);
        });
}

/// Registers what a window needs before it opens: components, fonts, the theme
/// and editor settings (with their file watcher), and the key bindings. Shared
/// by [`run`] and the debug server's headless mode, so both start the same app.
pub(crate) fn setup(cx: &mut App) -> Option<ConfigDirs> {
    gpui_kit::init(cx);
    install_fonts(cx);
    let config_dirs = ConfigDirs::from_environment();
    let mut notices = ThemeEngine::install(config_dirs.clone(), cx);
    notices.extend(crate::text_editor::TextSettings::install(
        config_dirs.as_ref(),
        cx,
    ));
    if let Some(dirs) = config_dirs.clone() {
        let reload = |dirs: &ConfigDirs, cx: &mut App| {
            crate::text_editor::TextSettings::reload(Some(dirs), cx)
        };
        notices.extend(crate::theme::watch(dirs, reload, cx));
    }
    // A file that does not parse is reported by every reader of it, once.
    let mut seen = Vec::new();
    for notice in notices {
        if !seen.contains(&notice) {
            eprintln!("jade: {notice}");
            seen.push(notice);
        }
    }
    cx.bind_keys([
        KeyBinding::new("f2", RenameNote, Some("NoteList")),
        KeyBinding::new("backspace", DeleteNote, Some("NoteList")),
        KeyBinding::new("ctrl-p", OpenCommandPalette, None),
    ]);
    cx.bind_keys(crate::text_editor::key_bindings());
    bind_open_command_palette(cx);
    config_dirs
}

/// Registers `OpenCommandPalette`'s handler globally (`cx.on_action`, not an
/// element-attached `.on_action(cx.listener(...))`) — see `JadeApp::
/// open_command_palette`'s own doc comment for why this specific mechanism
/// is required for Ctrl+P to work with nothing in the app currently
/// focused. Split out so both `main()` and the test helper `open_app` call
/// the exact same registration, same reasoning `cx.bind_keys([...])` is
/// already duplicated between the two rather than risking them drifting
/// apart.
fn bind_open_command_palette(cx: &mut App) {
    cx.on_action(|_: &OpenCommandPalette, cx| {
        // Not `cx.active_window()` — that's a genuine OS-level "which
        // window has platform focus" query (`App::active_window` delegates
        // straight to `self.platform.active_window()`), which is legitimately
        // always `None` under the headless test platform (no real window
        // manager to ask), and not something to lean on for a single-window
        // app regardless. `cx.windows()` just lists every window GPUI
        // itself has open, with no OS-focus dependency at all.
        let Some(window_handle) = cx.windows().into_iter().next() else {
            return;
        };
        cx.defer(move |cx| {
            _ = window_handle.update(cx, |_, window, cx| {
                JadeApp::open_command_palette(window, cx);
            });
        });
    });
}

// Deliberately not `use super::*;` / `use gpui_kit::*;` here: with `test-support`
// enabled, that glob also re-exports GPUI's `test` attribute macro, which then
// shadows the plain `#[test]` its own expansion relies on and recurses forever.

#[cfg(test)]
mod close_anyway_tests;
#[cfg(test)]
mod save_failure_tests;
#[cfg(test)]
mod tests;
