//! Turns protocol input commands into real GPUI platform events, dispatched
//! through `Window::dispatch_event` so hit-testing, focus and key bindings run
//! exactly as for a user. No repaint is forced: the window redraws itself
//! when the event invalidates it, as it would for real input.

use gpui_kit::{
    App, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, ScrollDelta, ScrollWheelEvent,
    Window, point, px,
};
use jade_debug_protocol as proto;
use jade_debug_protocol::{Command, Fault, Location};

use super::{claim, faults, targets};

const MAX_CLICK_COUNT: u8 = 3;
const MAX_DRAG_STEPS: u8 = 100;

pub(super) fn is_input(command: &Command) -> bool {
    matches!(
        command,
        Command::Type { .. }
            | Command::Key { .. }
            | Command::MouseMove { .. }
            | Command::MouseDown { .. }
            | Command::MouseUp { .. }
            | Command::Click { .. }
            | Command::Drag { .. }
            | Command::Scroll { .. }
    )
}

/// What dispatching an input command came to.
#[derive(Default)]
pub(super) struct Effect {
    /// The named element the pointer reached.
    pub receiver: Option<String>,
    /// Something stopped or claimed one of the command's events.
    pub taken: bool,
    /// See [`claim::unchanged`].
    pub unchanged: Option<&'static str>,
}

pub(super) fn apply(
    command: &Command,
    window: &mut Window,
    cx: &mut App,
) -> Result<Effect, String> {
    // A claim or reason left by real input would count for this command.
    claim::take();
    claim::take_reason();
    faults::before_input();
    let mut injector = Injector {
        window,
        cx,
        effect: Effect::default(),
    };
    injector.run(command)?;
    let mut effect = injector.effect;
    effect.unchanged = claim::take_reason();
    Ok(effect)
}

fn to_modifiers(m: proto::Modifiers) -> Modifiers {
    Modifiers {
        control: m.ctrl,
        alt: m.alt,
        shift: m.shift,
        platform: m.meta,
        function: false,
    }
}

fn to_button(button: proto::Button) -> MouseButton {
    match button {
        proto::Button::Left => MouseButton::Left,
        proto::Button::Right => MouseButton::Right,
        proto::Button::Middle => MouseButton::Middle,
    }
}

/// A raw point, or the center of the visible part of a named element.
fn resolve(at: &Location) -> Result<proto::Point, String> {
    match at {
        Location::Point(point) => Ok(*point),
        Location::Target(name) => super::targets::resolve(name),
        // `places::resolve` makes it a point before the command gets here.
        Location::Text { line, col } => Err(format!("line {line} col {col} is no point")),
    }
}

fn to_point(at: proto::Point) -> Result<Point<Pixels>, String> {
    if !at.x.is_finite() || !at.y.is_finite() {
        return Err(format!("non-finite coordinates ({}, {})", at.x, at.y));
    }
    Ok(point(px(at.x), px(at.y)))
}

/// One command being turned into platform events.
struct Injector<'a> {
    window: &'a mut Window,
    cx: &'a mut App,
    effect: Effect,
}

impl Injector<'_> {
    fn run(&mut self, command: &Command) -> Result<(), String> {
        match command {
            Command::Type { text } => self.type_text(text),
            Command::Key { key, modifiers } => {
                for _ in 0..faults::presses(key, *modifiers) {
                    self.press_key(key, to_modifiers(*modifiers))?;
                }
            }
            Command::MouseMove {
                at,
                pressed,
                modifiers,
            } => {
                self.mouse_move(resolve(at)?, *pressed, *modifiers)?;
                self.note_receiver();
            }
            Command::MouseDown {
                at,
                button,
                modifiers,
            } => {
                self.mouse_down(resolve(at)?, *button, *modifiers, 1)?;
                self.note_receiver();
            }
            Command::MouseUp {
                at,
                button,
                modifiers,
            } => {
                self.mouse_up(resolve(at)?, *button, *modifiers, 1)?;
                self.note_receiver();
            }
            Command::Drag {
                from,
                dx,
                dy,
                steps,
                button,
                modifiers,
            } => self.drag(resolve(from)?, (*dx, *dy), *steps, *button, *modifiers)?,
            Command::Click {
                at,
                button,
                count,
                modifiers,
            } => self.click(resolve(at)?, *button, *count, *modifiers)?,
            Command::Scroll {
                at,
                dx,
                dy,
                modifiers,
            } => self.scroll(resolve(at)?, (*dx, *dy), *modifiers)?,
            other => return Err(format!("not an input command: {other:?}")),
        }
        Ok(())
    }

    /// Sends one platform event and notes whether something used it.
    fn dispatch(&mut self, event: PlatformInput) {
        let stopped = !self.window.dispatch_event(event, self.cx).propagate;
        self.effect.taken |= claim::take() || stopped;
    }

    /// To be called right after a mouse event, which the hit test is for.
    fn note_receiver(&mut self) {
        self.effect.receiver = targets::hovered(self.window);
    }

    /// Moves the pointer to where an input starts. What reacts to the pointer
    /// merely arriving did not use the input.
    fn arrive(&mut self, at: proto::Point, modifiers: proto::Modifiers) -> Result<(), String> {
        let taken = self.effect.taken;
        self.mouse_move(at, None, modifiers)?;
        self.effect.taken = taken;
        Ok(())
    }

    /// A bare key-down and key-up, as the real Linux platform sends them.
    fn press_key(&mut self, key: &str, modifiers: Modifiers) -> Result<(), String> {
        if key.is_empty() || key.len() > 32 {
            return Err(format!("invalid key name {key:?}"));
        }
        let keystroke = Keystroke {
            modifiers,
            key: key.to_owned(),
            key_char: None,
        };
        let down = KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        };
        self.dispatch(PlatformInput::KeyDown(down));
        let up = PlatformInput::KeyUp(KeyUpEvent { keystroke });
        self.window.dispatch_event(up, self.cx);
        Ok(())
    }

    fn type_text(&mut self, text: &str) {
        let lost = faults::lost_char(text);
        for (index, c) in text.chars().enumerate() {
            if !faults::is(Fault::LoseText) && lost != Some(index) {
                self.type_char(c);
            }
        }
    }

    /// Enter and Tab go bare (the editor handles them as keys, and
    /// `dispatch_keystroke` would also insert text); everything else is a
    /// keystroke carrying its character, like the headless tests do.
    fn type_char(&mut self, c: char) {
        let bare = match c {
            '\n' => Some("enter"),
            '\t' => Some("tab"),
            _ => None,
        };
        if let Some(key) = bare {
            // A name `press_key` accepts, so it cannot fail.
            let sent = self.press_key(key, Modifiers::default());
            debug_assert!(sent.is_ok(), "{sent:?}");
            return;
        }
        let key = if c == ' ' {
            "space".to_owned()
        } else {
            c.to_lowercase().to_string()
        };
        let keystroke = Keystroke {
            modifiers: Modifiers {
                shift: c.is_uppercase(),
                ..Default::default()
            },
            key,
            key_char: Some(c.to_string()),
        };
        let handled = self.window.dispatch_keystroke(keystroke, self.cx);
        self.effect.taken |= claim::take() || handled;
    }

    fn mouse_move(
        &mut self,
        at: proto::Point,
        pressed: Option<proto::Button>,
        modifiers: proto::Modifiers,
    ) -> Result<(), String> {
        self.dispatch(PlatformInput::MouseMove(MouseMoveEvent {
            position: to_point(at)?,
            pressed_button: pressed.map(to_button),
            modifiers: to_modifiers(modifiers),
        }));
        Ok(())
    }

    fn mouse_down(
        &mut self,
        at: proto::Point,
        button: proto::Button,
        modifiers: proto::Modifiers,
        click_count: usize,
    ) -> Result<(), String> {
        self.dispatch(PlatformInput::MouseDown(MouseDownEvent {
            button: to_button(button),
            position: to_point(at)?,
            modifiers: to_modifiers(modifiers),
            click_count,
            first_mouse: false,
        }));
        Ok(())
    }

    fn mouse_up(
        &mut self,
        at: proto::Point,
        button: proto::Button,
        modifiers: proto::Modifiers,
        click_count: usize,
    ) -> Result<(), String> {
        self.dispatch(PlatformInput::MouseUp(MouseUpEvent {
            button: to_button(button),
            position: to_point(at)?,
            modifiers: to_modifiers(modifiers),
            click_count,
        }));
        Ok(())
    }

    /// Move, then down/up per click with a rising click count (a double click
    /// is `click_count` 1 then 2, as the platform reports it).
    fn click(
        &mut self,
        at: proto::Point,
        button: proto::Button,
        count: u8,
        modifiers: proto::Modifiers,
    ) -> Result<(), String> {
        if !(1..=MAX_CLICK_COUNT).contains(&count) {
            return Err(format!(
                "click count must be 1..={MAX_CLICK_COUNT}, got {count}"
            ));
        }
        self.arrive(at, modifiers)?;
        for click_count in 1..=usize::from(count) {
            self.mouse_down(at, button, modifiers, click_count)?;
            if click_count == 1 {
                self.note_receiver();
            }
            self.mouse_up(at, button, modifiers, click_count)?;
        }
        Ok(())
    }

    /// Press at `from`, then `steps` held-button moves covering `delta`, then
    /// release.
    fn drag(
        &mut self,
        from: proto::Point,
        delta: (f32, f32),
        steps: u8,
        button: proto::Button,
        modifiers: proto::Modifiers,
    ) -> Result<(), String> {
        if !(1..=MAX_DRAG_STEPS).contains(&steps) {
            return Err(format!(
                "drag steps must be 1..={MAX_DRAG_STEPS}, got {steps}"
            ));
        }
        let at = |fraction: f32| proto::Point {
            x: from.x + delta.0 * fraction,
            y: from.y + delta.1 * fraction,
        };
        self.arrive(from, modifiers)?;
        self.mouse_down(from, button, modifiers, 1)?;
        self.note_receiver();
        for step in 1..=steps {
            let fraction = f32::from(step) / f32::from(steps);
            self.mouse_move(at(fraction), Some(button), modifiers)?;
        }
        self.mouse_up(at(1.0), button, modifiers, 1)
    }

    fn scroll(
        &mut self,
        at: proto::Point,
        (dx, dy): (f32, f32),
        modifiers: proto::Modifiers,
    ) -> Result<(), String> {
        if !dx.is_finite() || !dy.is_finite() {
            return Err(format!("non-finite scroll delta ({dx}, {dy})"));
        }
        // A wheel event leaves the input modality alone, and after a key
        // nothing counts as hovered; a pointer move first changes that.
        self.arrive(at, modifiers)?;
        let wheel = ScrollWheelEvent {
            position: to_point(at)?,
            delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
            modifiers: to_modifiers(modifiers),
            ..Default::default()
        };
        if !faults::is(Fault::StuckScroll) {
            self.dispatch(PlatformInput::ScrollWheel(wheel));
        }
        self.note_receiver();
        Ok(())
    }
}
