use super::*;
use std::collections::HashSet;

// These are events delivered to the app after remapping, not raw HID reports.
// Keep only checklist flags and counters. Never retain a Keystroke or key text.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Signal {
    Command,
    Option,
    Control,
    Shift,
    Less,
    Greater,
    Left,
    Right,
    Middle,
    Scroll,
    Back,
    Forward,
}

type Check = (Signal, &'static str, &'static str);
const KEYS: [Check; 6] = [
    (Signal::Command, "Command", "Press Command or try ⌘ C."),
    (Signal::Option, "Option", "Press Option."),
    (Signal::Control, "Control", "Press Control."),
    (Signal::Shift, "Shift", "Press Shift."),
    (Signal::Less, "<", "Type the less-than sign (<)."),
    (Signal::Greater, ">", "Type the greater-than sign (>)."),
];
const MOUSE: [Check; 6] = [
    (Signal::Left, "Left", "Click the left button here."),
    (Signal::Right, "Right", "Right-click here."),
    (Signal::Middle, "Middle", "Click the scroll wheel here."),
    (Signal::Scroll, "Scroll", "Scroll inside the test area."),
    (Signal::Back, "Back", "Press the back button here."),
    (Signal::Forward, "Forward", "Press the forward button here."),
];

#[derive(Default)]
pub(super) struct InputTest {
    seen: HashSet<Signal>,
    double_clicks: usize,
}

impl InputTest {
    pub(super) fn check_count(&self) -> usize {
        self.seen.len()
    }

    fn prompt(&self) -> &'static str {
        KEYS.iter()
            .chain(&MOUSE)
            .find(|(signal, _, _)| !self.seen.contains(signal))
            .map_or("All inputs received.", |(_, _, prompt)| prompt)
    }

    fn modifiers(&mut self, modifiers: &Modifiers) -> Option<&'static str> {
        let mut feedback = None;
        for (down, signal, name) in [
            (modifiers.platform, Signal::Command, "Command received"),
            (modifiers.alt, Signal::Option, "Option received"),
            (modifiers.control, Signal::Control, "Control received"),
            (modifiers.shift, Signal::Shift, "Shift received"),
        ] {
            if down {
                self.seen.insert(signal);
                feedback = Some(name);
            }
        }
        feedback
    }

    fn key(&mut self, stroke: &Keystroke) -> &'static str {
        let modifier = self.modifiers(&stroke.modifiers);
        if stroke.modifiers.platform {
            match stroke.key.as_str() {
                "c" => return "Command + C received",
                "v" => return "Command + V received",
                _ => {}
            }
        }
        if stroke.modifiers.platform || stroke.modifiers.control {
            return modifier.unwrap_or("Shortcut received");
        }
        // The produced character can differ from the physical key, e.g. Shift + <.
        match stroke.key_char.as_deref().unwrap_or(&stroke.key) {
            "<" => {
                self.seen.insert(Signal::Less);
                "Less-than sign received"
            }
            ">" => {
                self.seen.insert(Signal::Greater);
                "Greater-than sign received"
            }
            _ => modifier.unwrap_or("Key received"),
        }
    }

    fn button(&mut self, button: MouseButton, click_count: usize) -> &'static str {
        let (signal, name) = match button {
            MouseButton::Left => (Signal::Left, "Left click"),
            MouseButton::Right => (Signal::Right, "Right click"),
            MouseButton::Middle => (Signal::Middle, "Middle click"),
            MouseButton::Navigate(NavigationDirection::Back) => (Signal::Back, "Back button"),
            MouseButton::Navigate(NavigationDirection::Forward) => {
                (Signal::Forward, "Forward button")
            }
        };
        self.seen.insert(signal);
        if click_count == 2 {
            self.double_clicks += 1;
            "Double-click received"
        } else {
            name
        }
    }

    fn scroll(&mut self, delta: ScrollDelta) -> Option<&'static str> {
        let change = delta.pixel_delta(px(1.));
        let direction = if change.y > px(0.) {
            "Scroll up"
        } else if change.y < px(0.) {
            "Scroll down"
        } else if change.x != px(0.) {
            "Horizontal scroll"
        } else {
            return None;
        };
        self.seen.insert(Signal::Scroll);
        Some(direction)
    }

    fn check_row(&self, icon: IconName, checks: &[Check]) -> AnyElement {
        let mut line = div()
            .flex()
            .items_center()
            .gap_3()
            .child(Icon::new(icon).size_4().text_color(rgb(MUTED)));
        for &(signal, label, _) in checks {
            let seen = self.seen.contains(&signal);
            line = line.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(rgb(if seen { GOOD } else { MUTED }))
                    .child(
                        Icon::new(if seen {
                            IconName::CircleCheck
                        } else {
                            IconName::Circle
                        })
                        .size_3(),
                    )
                    .child(label),
            );
        }
        line.into_any_element()
    }
}

impl Studio {
    pub(super) fn diagnostics_page(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let active = self.test_focus.is_focused(window);
        let test = &self.input_test;
        let total = KEYS.len() + MOUSE.len();
        let count = test.check_count();
        let prompt = if count == total {
            "All inputs received."
        } else if active {
            test.prompt()
        } else if count == 0 {
            "Click here to start"
        } else {
            "Click here to continue"
        };
        let feedback = if active && (count > 0 || self.key_count > 0) {
            self.shortcut_seen.as_str()
        } else if active {
            "Test area focused"
        } else {
            "Try the keys and buttons below in any order."
        };
        let pad = div()
            .id("input-test")
            .track_focus(&self.test_focus)
            .tab_stop(true)
            .key_context("PeripheralTest")
            .role(Role::Group)
            .aria_label("Input test")
            .aria_description(format!(
                "{prompt} {feedback} {count} of {total} inputs received. Escape stops the test."
            ))
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .border_1()
            .border_color(rgb(LINE))
            .rounded(px(8.))
            .bg(rgb(SURFACE))
            .p_5()
            .hover(|d| d.border_color(rgb(MUTED)))
            .focus(|d| d.border_color(rgb(ACCENT)))
            .on_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                this.test_focus.focus(window, cx);
                this.click_count += 1;
                this.shortcut_seen = this
                    .input_test
                    .button(event.button, event.click_count)
                    .into();
                cx.notify();
            }))
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, window, cx| {
                if this.test_focus.is_focused(window)
                    && let Some(direction) = this.input_test.scroll(event.delta)
                {
                    this.shortcut_seen = direction.into();
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_modifiers_changed(
                cx.listener(|this, event: &ModifiersChangedEvent, window, cx| {
                    if this.test_focus.is_focused(window)
                        && let Some(message) = this.input_test.modifiers(&event.modifiers)
                    {
                        this.shortcut_seen = message.into();
                        cx.notify();
                    }
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if !this.test_focus.is_focused(window) || event.is_held {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "escape" => {
                        window.blur(cx);
                        cx.stop_propagation();
                    }
                    "tab" => return,
                    _ => {
                        this.key_count += 1;
                        this.shortcut_seen = this.input_test.key(&event.keystroke).into();
                    }
                }
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_lg()
                            .child(prompt),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(if count == total { ACCENT } else { MUTED }))
                            .child(format!("{count} of {total} received")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_color(rgb(if active { ACCENT } else { MUTED }))
                            .child(feedback.to_owned()),
                    )
                    .when(active, |d| {
                        d.child(div().text_xs().text_color(rgb(MUTED)).child("Esc to pause"))
                    }),
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .pt_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(test.check_row(IconName::Keyboard, &KEYS))
                    .child(test.check_row(IconName::Mouse, &MOUSE)),
            )
            .test_support();

        let mut page = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(title(
                        "Input test",
                        "Only this area receives test input. Typed text is never saved.",
                    ))
                    .child(
                        Button::new("clear-test")
                            .label("Reset test")
                            .icon(IconName::Undo)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.input_test = InputTest::default();
                                this.key_count = 0;
                                this.click_count = 0;
                                this.shortcut_seen = "No shortcut yet".into();
                                if this.test_focus.is_focused(window) {
                                    window.blur(cx);
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(pad)
            .child(div().flex().gap_1().children((0..total).map(|n| {
                div()
                    .flex_1()
                    .h(px(4.))
                    .rounded_full()
                    .bg(rgb(if n < count { GOOD } else { LINE }))
            })))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().text_xs().text_color(rgb(MUTED)).child(format!(
                        "Key events {}   ·   Clicks {}   ·   Double-clicks {}",
                        self.key_count, self.click_count, test.double_clicks
                    )))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(Button::new("test-keyboard").label("Edit keys").on_click(
                                cx.listener(|this, _, _, cx| this.navigate(Page::Keyboard, cx)),
                            ))
                            .child(Button::new("test-mouse").label("Edit buttons").on_click(
                                cx.listener(|this, _, _, cx| this.navigate(Page::Mouse, cx)),
                            )),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child("Remapped mouse buttons can send shortcuts instead of clicks."),
            )
            .child(section("Device interfaces", IconName::Cpu));
        if self.snapshot.interfaces.is_empty() {
            page = page.child(
                div()
                    .text_color(rgb(MUTED))
                    .child("No supported devices connected"),
            );
        }
        for interface in &self.snapshot.interfaces {
            page = page.child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .text_xs()
                    .child(div().flex_1().min_w_0().child(interface.product.clone()))
                    .child(div().text_color(rgb(MUTED)).child(format!(
                        "{:04X}:{:04X}   ·   Usage {:04X}/{:04X}   ·   Feature {} bytes",
                        interface.vendor_id,
                        interface.product_id,
                        interface.usage_page,
                        interface.usage,
                        interface.feature_size
                    ))),
            );
        }
        page = page.child(section("Recent actions", IconName::Activity));
        for (message, error) in self.activity.iter().take(12) {
            page = page.child(
                div()
                    .text_sm()
                    .text_color(rgb(if *error { ERROR } else { MUTED }))
                    .child(message.clone()),
            );
        }
        if self.activity.is_empty() {
            page = page.child(div().text_color(rgb(MUTED)).child("No actions yet"));
        }
        page.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{InputTest, Signal};
    use gpui_kit::{Keystroke, Modifiers, MouseButton, ScrollDelta, point, px};

    #[test]
    fn checks_modifiers_and_shifted_iso_without_retaining_text() {
        let mut test = InputTest::default();
        let mut stroke = Keystroke {
            key: "a".into(),
            ..Default::default()
        };
        assert_eq!(test.key(&stroke), "Key received");
        assert_eq!(test.check_count(), 0);
        stroke.key = "c".into();
        stroke.modifiers.platform = true;
        assert_eq!(test.key(&stroke), "Command + C received");
        stroke.key = "<".into();
        test.key(&stroke);
        assert!(!test.seen.contains(&Signal::Less));
        stroke.key_char = Some(">".into());
        stroke.modifiers = Modifiers {
            shift: true,
            ..Default::default()
        };
        test.key(&stroke);
        assert!(test.seen.contains(&Signal::Greater));
        assert!(!test.seen.contains(&Signal::Less));
        stroke.key_char = None;
        test.key(&stroke);
        assert_eq!(test.check_count(), 4);
        assert_eq!(test.prompt(), "Press Option.");
    }

    #[test]
    fn distinguishes_all_buttons_double_clicks_and_scroll_without_counting_idle_events() {
        let mut test = InputTest::default();
        for button in MouseButton::all() {
            test.button(button, 1);
        }
        test.button(MouseButton::Left, 2);
        assert_eq!(test.double_clicks, 1);
        assert_eq!(test.check_count(), 5);
        assert_eq!(test.scroll(ScrollDelta::default()), None);
        assert_eq!(test.check_count(), 5);
        assert_eq!(
            test.scroll(ScrollDelta::Lines(point(0., -1.))),
            Some("Scroll down")
        );
        assert_eq!(
            test.scroll(ScrollDelta::Pixels(point(px(0.), px(2.)))),
            Some("Scroll up")
        );
        assert_eq!(test.check_count(), 6);
    }
}
