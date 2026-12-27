//! The diagram and the form edit the same local draft. Only Apply reaches Karabiner.
use super::*;
use crate::config::NATIVE_PROFILE_ID;
use MouseButtonAction as Action;
use gpui_kit::component::button::ButtonCustomVariant;
use std::sync::{Arc, LazyLock};

#[derive(Clone, Copy)]
struct Control {
    number: &'static str,
    label: &'static str,
    picker_id: &'static str,
    map_id: &'static str,
    position: (f32, f32),
    field: fn(&mut MouseSettings) -> &mut Action,
}

const BUTTONS: [Control; 3] = [
    Control {
        number: "3",
        label: "Wheel click",
        picker_id: "middle-action",
        map_id: "map-wheel",
        position: (74., 20.),
        field: |s| &mut s.middle_button_action,
    },
    Control {
        number: "4",
        label: "Back button",
        picker_id: "back-action",
        map_id: "map-back",
        position: (5., 74.),
        field: |s| &mut s.button4_action,
    },
    Control {
        number: "5",
        label: "Forward button",
        picker_id: "forward-action",
        map_id: "map-forward",
        position: (5., 37.),
        field: |s| &mut s.button5_action,
    },
];

impl Control {
    fn action(self, source: &MouseSettings) -> Action {
        *(self.field)(&mut source.clone())
    }
}

const PRESETS: [(&str, &str, MouseSettings); 4] = [
    (
        "mouse-preset-browser",
        "Browser",
        MouseSettings {
            button4_action: Action::BrowserBack,
            button5_action: Action::BrowserForward,
            middle_button_action: Action::Unchanged,
        },
    ),
    (
        "mouse-preset-spaces",
        "Spaces",
        MouseSettings {
            button4_action: Action::DesktopLeft,
            button5_action: Action::DesktopRight,
            middle_button_action: Action::MissionControl,
        },
    ),
    (
        "mouse-preset-edit",
        "Copy & paste",
        MouseSettings {
            button4_action: Action::Copy,
            button5_action: Action::Paste,
            middle_button_action: Action::Unchanged,
        },
    ),
    (
        "mouse-preset-default",
        "No remaps",
        MouseSettings {
            button4_action: Action::Unchanged,
            button5_action: Action::Unchanged,
            middle_button_action: Action::Unchanged,
        },
    ),
];

pub(super) fn mouse_link(snapshot: &EngineSnapshot) -> (&'static str, bool) {
    let cable = snapshot.interfaces.iter().any(|i| {
        i.vendor_id == crate::hid::GLORIOUS_VENDOR_ID
            && i.product_id == crate::hid::GLORIOUS_CABLE_ID
    });
    if !snapshot.mouse_connected() {
        ("Disconnected", false)
    } else if snapshot.mouse_error.is_some() || snapshot.mouse.is_none() {
        (
            if cable {
                "USB detected · mouse unread"
            } else {
                "Receiver detected · mouse unread"
            },
            false,
        )
    } else if cable {
        ("USB connected", true)
    } else {
        ("Wireless connected", true)
    }
}

fn can_write_delay(snapshot: &EngineSnapshot, draft: u8) -> bool {
    snapshot.mouse_writable()
        && (4..=16).contains(&draft)
        && snapshot
            .mouse
            .as_ref()
            .is_some_and(|mouse| mouse.debounce_ms != draft)
}

impl Studio {
    pub(super) fn mouse_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.busy || self.service_failed;
        let connected = self.snapshot.mouse_connected();
        let (link, readable) = mouse_link(&self.snapshot);
        let readout = self
            .snapshot
            .mouse
            .as_ref()
            .filter(|_| self.snapshot.mouse_error.is_none());
        let battery = readout
            .and_then(|m| m.battery_percent)
            .map(|v| format!("{v}%"));
        let profile = readout.map(|m| m.active_profile.to_string());
        let firmware = readout.map(|m| m.firmware.as_str());

        let mut page = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Glorious Model D- Wireless"),
                    )
                    .child(connection(
                        if self.snapshot.preview && !self.snapshot.device_preview {
                            "Sample"
                        } else {
                            link
                        },
                        readable,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .rounded(px(10.))
                    .bg(rgb(SURFACE))
                    .px_4()
                    .py_3()
                    .child(metric("Battery", battery.as_deref().unwrap_or("Not read")))
                    .child(metric("Firmware", firmware.unwrap_or("Not read")))
                    .child(metric(
                        "Onboard profile",
                        profile.as_deref().unwrap_or("Not read"),
                    ))
                    .child(
                        Button::new("read-mouse")
                            .label("Read mouse")
                            .icon(IconName::RefreshCw)
                            .disabled(busy || !connected)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.send(Command::ReadMouse, "Reading mouse settings", cx)
                            })),
                    ),
            );
        if let Some(error) = &self.snapshot.mouse_error {
            if self.error.as_ref() != Some(error) {
                page = page.child(div().text_color(rgb(ERROR)).child(error.clone()));
            }
        } else if !connected {
            page = page.child(
                div()
                    .text_color(rgb(MUTED))
                    .child("Connect the mouse or its receiver to read hardware settings."),
            );
        }
        let mut presets = div().flex().items_center().gap_1();
        for (id, label, settings) in PRESETS {
            let selected = settings == self.draft.mouse;
            presets = presets.child(
                Button::new(id)
                    .label(label)
                    .compact()
                    .when(selected, |b| {
                        b.icon(IconName::Check)
                            .text_color(rgb(ACCENT))
                            .border_color(rgb(ACCENT))
                    })
                    .toggled(selected)
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.draft.mouse = settings.clone();
                        cx.notify();
                    })),
            );
        }

        let mut rows = div().flex().flex_col().flex_1().min_w_0();
        let mut diagram = div()
            .relative()
            .flex_shrink_0()
            .w(px(178.))
            .h(px(178.))
            .child(
                img(MOUSE_TOP.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            );
        for control in BUTTONS {
            let old = control.action(&self.snapshot.state.applied_mouse);
            let new = control.action(&self.draft.mouse);
            let changed = old != new;
            let (x, y) = control.position;
            diagram = diagram.child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .child(self.mouse_action_picker(control, true, cx)),
            );
            rows = rows.child(
                div()
                    .flex()
                    .gap_3()
                    .items_center()
                    .h(px(57.))
                    .when(control.number != "3", |d| {
                        d.border_t_1().border_color(rgb(LINE))
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(24.))
                            .rounded_full()
                            .bg(rgb(if changed { WARM } else { ACCENT }))
                            .text_color(rgb(BASE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(control.number),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(control.label)
                            .when(changed, |d| {
                                d.child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(WARM))
                                        .child(format!("Was {}", mouse_action_title(old))),
                                )
                            }),
                    )
                    .child(self.mouse_action_picker(control, false, cx)),
            );
        }
        let block_reason = if !self.snapshot.karabiner_installed {
            Some("Install Karabiner-Elements to apply button assignments.")
        } else if self.snapshot.state.applied_profile_id != NATIVE_PROFILE_ID {
            Some("Activate Mac Layout in Profiles to apply button assignments.")
        } else if self.snapshot.suspension.is_some() {
            Some("Resolve the profile conflict before applying changes.")
        } else {
            None
        };
        let pending = self.mouse_pending();
        let restore = !pending
            && connected
            && !self.snapshot.mouse_active
            && self.draft.mouse != MouseSettings::default()
            && self.snapshot.keyboard_driver == native::KeyboardDriverStatus::Active;
        page = page
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(section("Buttons", IconName::Mouse))
                    .child(presets),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_6()
                    .child(diagram)
                    .child(rows),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .text_color(rgb(if block_reason.is_some() { WARN } else { MUTED }))
                            .child(block_reason.unwrap_or(if pending && self.snapshot.preview {
                                "This preview leaves your Karabiner profile unchanged."
                            } else if pending {
                                "Only the button assignments will change in Karabiner."
                            } else if restore {
                                "Your saved button assignments are inactive."
                            } else {
                                "Choose a preset or click a numbered button."
                            })),
                    )
                    .child(
                        Button::new("revert-mouse")
                            .label("Discard")
                            .accessibility_label("Discard button changes")
                            .disabled(busy || !pending)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.draft.mouse = this.snapshot.state.applied_mouse.clone();
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("apply-mouse")
                            .label(if self.snapshot.preview {
                                "Try buttons"
                            } else if restore {
                                "Reapply buttons"
                            } else {
                                "Apply buttons"
                            })
                            .when((pending || restore) && block_reason.is_none(), |b| {
                                b.primary()
                            })
                            .disabled(busy || !(pending || restore) || block_reason.is_some())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.send(
                                    Command::ApplyMouse(this.draft.mouse.clone()),
                                    "Applying button assignments",
                                    cx,
                                )
                            })),
                    ),
            )
            .child(self.mouse_debounce(cx))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child("DPI and polling rate can’t be changed here."),
            );
        page.into_any_element()
    }

    fn mouse_action_picker(
        &self,
        control: Control,
        diagram: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let action = control.action(&self.draft.mouse);
        let name = mouse_action_title(action);
        let description = format!("{} • {}", control.label, name);
        let weak = cx.entity().downgrade();
        let trigger = if diagram {
            let changed = action != control.action(&self.snapshot.state.applied_mouse);
            let style = ButtonCustomVariant::new(cx)
                .color(rgb(if changed { WARM } else { ACCENT }).into())
                .foreground(rgb(BASE).into())
                .hover(rgb(TEXT).into())
                .active(rgb(0x90a9e4).into());
            Button::new(control.map_id)
                .custom(style)
                .bg(rgb(if changed { WARM } else { ACCENT }))
                .label(control.number)
                .tooltip(description.clone())
                .compact()
                .w(px(32.))
                .h(px(32.))
                .rounded(px(16.))
                .border_2()
                .border_color(rgb(BASE))
        } else {
            Button::new(control.picker_id)
                .w(px(177.))
                .label(name)
                .dropdown_caret(true)
        };
        trigger
            .accessibility_label(description)
            .disabled(self.busy || self.service_failed)
            .dropdown_menu(move |mut menu, _, _| {
                for value in [
                    Action::Unchanged,
                    Action::BrowserBack,
                    Action::BrowserForward,
                    Action::DesktopLeft,
                    Action::DesktopRight,
                    Action::MissionControl,
                    Action::Copy,
                    Action::Paste,
                ] {
                    let weak = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(mouse_action_title(value))
                            .checked(action == value)
                            .on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    if !this.busy && !this.service_failed {
                                        *(control.field)(&mut this.draft.mouse) = value;
                                        cx.notify();
                                    }
                                });
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    fn adjust_delay(&mut self, step: i8, cx: &mut Context<Self>) {
        if self.busy || self.service_failed || !self.snapshot.mouse_writable() {
            return;
        }
        self.debounce = self.debounce.saturating_add_signed(step).clamp(4, 16);
        self.debounce_edited = can_write_delay(&self.snapshot, self.debounce);
        cx.notify();
    }

    fn mouse_debounce(&self, cx: &mut Context<Self>) -> AnyElement {
        let unavailable = !self.snapshot.mouse_writable();
        let blocked = unavailable || self.busy || self.service_failed;
        let changed = can_write_delay(&self.snapshot, self.debounce);
        let current = self
            .snapshot
            .mouse
            .as_ref()
            .filter(|_| !unavailable)
            .map(|m| m.debounce_ms);
        let label = match current {
            Some(ms) if changed => format!("On mouse   {ms} ms  →  {} ms", self.debounce),
            Some(ms) => format!("On mouse   {ms} ms"),
            None => "Read the mouse to enable changes.".into(),
        };
        div().border_t_1().border_color(rgb(LINE)).pt_1().flex().flex_col().gap_2()
            .child(div().flex().items_center().justify_between()
                .child(section("Click debounce", IconName::Timer))
                .child(div().text_xs().text_color(rgb(MUTED)).child("4–16 ms")))
            .child(div().text_sm().text_color(rgb(MUTED))
                .child(if self.snapshot.preview {"Try a longer delay for unwanted double-clicks. The mouse will not change."}else{"Increase the delay if one click registers twice. Apply saves it to the active mouse profile."}))
            .child(div().flex().items_center().gap_2()
                .child(div().flex_1().min_w_0().text_color(rgb(if changed {WARM} else {TEXT})).child(label))
                .child(Button::new("debounce-minus").icon(IconName::Minus)
                    .accessibility_label("Decrease debounce by one millisecond").tooltip("Decrease debounce to a minimum of 4 ms")
                    .disabled(blocked || self.debounce <= 4)
                    .on_click(cx.listener(|this, _, _, cx| this.adjust_delay(-1, cx))))
                .child(div().w(px(52.)).text_center().font_weight(FontWeight::MEDIUM)
                    .child(if unavailable { "—".to_owned() } else { format!("{} ms", self.debounce) }))
                .child(Button::new("debounce-plus").icon(IconName::Plus)
                    .accessibility_label("Increase debounce by one millisecond").tooltip("Increase debounce to a maximum of 16 ms")
                    .disabled(blocked || self.debounce >= 16)
                    .on_click(cx.listener(|this, _, _, cx| this.adjust_delay(1, cx))))
                .child(Button::new("revert-debounce").icon(IconName::Undo).ghost()
                    .accessibility_label("Discard debounce change").tooltip("Restore the value read from the mouse")
                    .disabled(blocked || !changed)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(mouse) = &this.snapshot.mouse {
                            this.debounce = mouse.debounce_ms;
                            this.debounce_edited = false;
                            cx.notify();
                        }
                    })))
                .child(Button::new("apply-debounce").label(if self.snapshot.preview {"Try delay"}else{"Apply & verify"})
                    .accessibility_label(if self.snapshot.preview {"Simulate mouse debounce"}else{"Apply and verify mouse debounce"})
                    .when(changed, |b| b.primary()).disabled(blocked || !changed)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if can_write_delay(&this.snapshot, this.debounce) {
                            this.send(Command::Debounce(this.snapshot.mouse_target(), this.debounce), "Writing and verifying debounce", cx);
                        }
                    }))))
            .into_any_element()
    }
}

// Use the same shell as the overview, upright so the physical thumb buttons
// line up with their focusable hotspots. The two leaders end on the switches.
static MOUSE_TOP: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let svg = include_str!("../../Resources/ModelD.svg")
        .replace("rotate(24 150 160)", "rotate(0 150 160)")
        .replace("</svg>", &format!(
            r##"<path d="M39 96H54L74 106M39 160H55L73 149" stroke="#{ACCENT:06x}" fill="none" stroke-width="2.5" stroke-linecap="round"/></svg>"##
        ));
    Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
});

#[cfg(test)]
mod tests {
    use super::{
        Action, BUTTONS, EngineSnapshot, MouseSettings, PRESETS, can_write_delay, mouse_link,
    };
    use crate::hid::{
        GLORIOUS_RECEIVER_ID, GLORIOUS_VENDOR_ID, Interface, MouseSettings as Hardware,
    };

    #[test]
    fn presets_bind_physical_buttons_and_reset_to_passthrough() {
        let mut mouse = MouseSettings::default();
        for (control, value) in BUTTONS.into_iter().zip([
            Action::MissionControl,
            Action::DesktopLeft,
            Action::DesktopRight,
        ]) {
            *(control.field)(&mut mouse) = value;
            assert_eq!(control.action(&mouse), value);
        }
        assert_eq!(mouse, PRESETS[1].2);
        assert_eq!(PRESETS[0].2.button4_action, Action::BrowserBack);
        assert_eq!(PRESETS[2].2.button5_action, Action::Paste);
        assert_eq!(PRESETS[3].2, MouseSettings::default());
    }

    #[test]
    fn hardware_requires_a_new_bounded_value_and_a_reliable_read() {
        let mut snapshot = EngineSnapshot {
            interfaces: vec![Interface {
                manufacturer: "Glorious".into(),
                product: "Model D- Wireless".into(),
                vendor_id: GLORIOUS_VENDOR_ID,
                product_id: GLORIOUS_RECEIVER_ID,
                usage_page: 65535,
                usage: 0,
                input_size: 8,
                output_size: 0,
                feature_size: 64,
                registry_id: 1,
                transport: "USB".into(),
            }],
            mouse: Some(Hardware {
                active_profile: 1,
                debounce_ms: 10,
                battery_percent: None,
                firmware: String::new(),
            }),
            ..EngineSnapshot::default()
        };
        for value in [3, 10, 17] {
            assert!(!can_write_delay(&snapshot, value));
        }
        for value in [4, 9, 16] {
            assert!(can_write_delay(&snapshot, value));
        }
        assert_eq!(mouse_link(&snapshot), ("Wireless connected", true));
        snapshot.mouse_error = Some("Read failed".into());
        assert_eq!(
            mouse_link(&snapshot),
            ("Receiver detected · mouse unread", false)
        );
        assert!(!can_write_delay(&snapshot, 9));
        snapshot.mouse_error = None;
        snapshot.mouse = None;
        assert!(!can_write_delay(&snapshot, 9));
    }
}
