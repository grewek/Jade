//! Guards for the traps in `ARCHITECTURE.md` ("GPUI and UI gotchas",
//! "Headless UI tests"). Each asserts today's behaviour of GPUI; when one
//! fails, the trap is gone and its bullet can go too.

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Entity, KeyDownEvent, Keystroke, PlatformInput, TestAppContext,
    WindowOptions,
};

use crate::text_editor::Editor;

fn open(cx: &mut TestAppContext, bind_keys: bool) -> (AnyWindowHandle, Entity<Editor>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::ThemeEngine::install(None, cx);
        if bind_keys {
            cx.bind_keys(crate::text_editor::key_bindings());
        }
        gpui_kit::open_window(WindowOptions::default(), cx, |_window, cx| {
            cx.new(|cx| Editor::new("hello", cx))
        })
        .expect("open test window")
    })
}

fn text_after(
    cx: &mut TestAppContext,
    bind_keys: bool,
    send: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App),
) -> String {
    let (window, editor) = open(cx, bind_keys);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("editor", cx);
        window.press("end", cx);
        send(window, cx);
    })
    .unwrap();
    editor.read_with(cx, |e, _| e.buffer().text().to_string())
}

#[gpui_kit::test]
fn dispatch_keystroke_adds_text_for_enter_and_a_bare_key_down_does_not(cx: &mut TestAppContext) {
    let simulated = text_after(cx, true, |window, cx| {
        window.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx);
    });
    assert_eq!(simulated, "hello\n\n", "the keystroke inserted twice");

    let bare = text_after(cx, true, |window, cx| {
        let keystroke = Keystroke::parse("enter").unwrap();
        window.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke,
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        );
    });
    assert_eq!(bare, "hello\n", "what the real Linux platform sends");
}

#[gpui_kit::test]
fn tab_inserts_nothing_in_a_window_without_the_editor_bindings(cx: &mut TestAppContext) {
    // Key bindings are app-global: the unbound half must run first.
    let unbound = text_after(cx, false, |window, cx| window.press("tab", cx));
    assert_eq!(unbound, "hello");
    let bound = text_after(cx, true, |window, cx| window.press("tab", cx));
    assert_eq!(bound, "hello\t");
}

/// Views that count a `None`-context action (`Focus`) and clicks on their children (`Panels`).
mod views {
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AppContext, Context, FocusHandle, InteractiveElement, IntoElement, KeyBinding,
        ParentElement, Render, StatefulInteractiveElement, Styled, TestAppContext, TestSupportExt,
        Window, WindowOptions, actions, div, point, px,
    };

    actions!(gotcha, [Ping]);

    struct Focus {
        pings: usize,
        handle: FocusHandle,
        tracked: bool,
    }

    impl Render for Focus {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let view = div()
                .id("view")
                .test_support()
                .size_full()
                .on_action(cx.listener(|this, _: &Ping, _, _| this.pings += 1));
            if self.tracked {
                view.track_focus(&self.handle)
            } else {
                view
            }
        }
    }

    fn pings_after_a_click(cx: &mut TestAppContext, tracked: bool) -> usize {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.bind_keys([KeyBinding::new("ctrl-j", Ping, None)]);
        });
        let (window, view) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |_, cx| {
                cx.new(|cx| Focus {
                    pings: 0,
                    handle: cx.focus_handle(),
                    tracked,
                })
            })
            .expect("open test window")
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("view", cx);
            window.press("ctrl-j", cx);
        })
        .unwrap();
        view.read_with(cx, |view, _| view.pings)
    }

    #[gpui_kit::test]
    fn a_none_context_binding_needs_a_focused_element(cx: &mut TestAppContext) {
        assert_eq!(pings_after_a_click(cx, false), 0, "no `track_focus`");
        assert_eq!(pings_after_a_click(cx, true), 1, "`track_focus`");
    }

    struct Panels {
        hits: [usize; 2],
        same_id: bool,
    }

    impl Render for Panels {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let same_id = self.same_id;
            // The panels are plain divs, as in the sidebar: only ids count in
            // an element's global path.
            let panel = move |n: usize, cx: &mut Context<Self>| {
                let id = if same_id {
                    "item".to_owned()
                } else {
                    format!("item-{n}")
                };
                div().w(px(100.)).h(px(100.)).child(
                    div()
                        .id(id)
                        .size_full()
                        .on_click(cx.listener(move |this, _, _, _| this.hits[n] += 1)),
                )
            };
            div()
                .id("root")
                .test_support()
                .flex()
                .size_full()
                .child(panel(0, cx))
                .child(panel(1, cx))
        }
    }

    fn hits_after_clicking_the_second_panel(cx: &mut TestAppContext, same_id: bool) -> [usize; 2] {
        cx.update(gpui_kit::init);
        let (window, panels) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |_, cx| {
                cx.new(|_| Panels {
                    hits: [0; 2],
                    same_id,
                })
            })
            .expect("open test window")
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click_at("root", point(px(150.), px(50.)), cx);
        })
        .unwrap();
        panels.read_with(cx, |panels, _| panels.hits)
    }

    #[gpui_kit::test]
    fn the_same_element_id_in_two_panels_loses_the_click(cx: &mut TestAppContext) {
        assert_eq!(hits_after_clicking_the_second_panel(cx, false), [0, 1]);
        assert_eq!(hits_after_clicking_the_second_panel(cx, true), [0, 0]);
    }
}
