//! The diagram and the form edit the same draft. Only Apply contacts the worker.
use super::*;
use gpui_kit::component::{button::ButtonCustomVariant, checkbox::Checkbox};

const PRINT_ACTIONS: [(PrintScreenAction, &str); 4] = [
    (PrintScreenAction::Unchanged, "Unchanged"),
    (PrintScreenAction::ScreenshotToolbar, "Screenshot toolbar"),
    (PrintScreenAction::ScreenshotSelection, "Capture selection"),
    (PrintScreenAction::ScreenshotClipboard, "Copy selection"),
];
const HOME_ACTIONS: [(HomeEndAction, &str); 3] = [
    (HomeEndAction::Unchanged, "Unchanged"),
    (HomeEndAction::Line, "Line start / end"),
    (HomeEndAction::Document, "Document start / end"),
];

fn action_name<T: PartialEq>(actions: &[(T, &'static str)], value: T) -> &'static str {
    actions
        .iter()
        .find(|(v, _)| *v == value)
        .expect("complete action list")
        .1
}

fn pc_layout() -> KeyboardSettings {
    KeyboardSettings {
        left_alt_as_command: false,
        left_windows_as_option: false,
        right_alt_as_command: false,
        right_windows_as_option: false,
        menu_as_option: false,
        iso_angle_bracket_fix: false,
        print_screen_action: PrintScreenAction::Unchanged,
        home_end_action: HomeEndAction::Unchanged,
    }
}

#[derive(Clone, Copy)]
enum Key {
    LeftWin,
    LeftAlt,
    RightAlt,
    RightWin,
    Menu,
    Iso,
}

impl Key {
    const ALL: [Key; 6] = [
        Self::LeftWin,
        Self::LeftAlt,
        Self::RightAlt,
        Self::RightWin,
        Self::Menu,
        Self::Iso,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::LeftWin => "left-win",
            Self::LeftAlt => "left-alt",
            Self::RightAlt => "right-alt",
            Self::RightWin => "right-win",
            Self::Menu => "menu-option",
            Self::Iso => "iso-fix",
        }
    }

    fn source(self) -> &'static str {
        match self {
            Self::LeftWin => "Left Win",
            Self::LeftAlt => "Left Alt",
            Self::RightAlt => "Right Alt",
            Self::RightWin => "Right Win",
            Self::Menu => "Menu",
            Self::Iso => "ISO key",
        }
    }

    fn enabled(self, k: &KeyboardSettings) -> bool {
        match self {
            Self::LeftWin => k.left_windows_as_option,
            Self::LeftAlt => k.left_alt_as_command,
            Self::RightWin => k.right_windows_as_option,
            Self::RightAlt => k.right_alt_as_command,
            Self::Menu => k.menu_as_option,
            Self::Iso => k.iso_angle_bracket_fix,
        }
    }

    fn set(self, k: &mut KeyboardSettings, on: bool) {
        match self {
            Self::LeftWin => k.left_windows_as_option = on,
            Self::LeftAlt => k.left_alt_as_command = on,
            Self::RightWin => k.right_windows_as_option = on,
            Self::RightAlt => k.right_alt_as_command = on,
            Self::Menu => k.menu_as_option = on,
            Self::Iso => k.iso_angle_bracket_fix = on,
        }
    }

    fn output(self, on: bool) -> &'static str {
        match (self, on) {
            (Self::LeftWin | Self::RightWin, true) | (Self::LeftAlt | Self::RightAlt, false) => {
                "Option"
            }
            (Self::LeftWin | Self::RightWin, false) | (Self::LeftAlt | Self::RightAlt, true) => {
                "Command"
            }
            (Self::Menu, true) => "Right Option",
            (Self::Iso, true) => "< >",
            (Self::Menu | Self::Iso, false) => "Unchanged",
        }
    }
}

fn changes(applied: &KeyboardSettings, draft: &KeyboardSettings) -> Vec<String> {
    let mut rows = Vec::new();
    let mut compare = |name: &str, before: &str, after: &str| {
        if before != after {
            rows.push(format!("{name}    {before}  →  {after}"));
        }
    };
    for key in Key::ALL {
        compare(
            key.source(),
            key.output(key.enabled(applied)),
            key.output(key.enabled(draft)),
        );
    }
    compare(
        "Print Screen",
        action_name(&PRINT_ACTIONS, applied.print_screen_action),
        action_name(&PRINT_ACTIONS, draft.print_screen_action),
    );
    compare(
        "Home / End",
        action_name(&HOME_ACTIONS, applied.home_end_action),
        action_name(&HOME_ACTIONS, draft.home_end_action),
    );
    rows
}

fn modifier_warning(k: &KeyboardSettings) -> Option<&'static str> {
    let outputs = Key::ALL.map(|key| key.output(key.enabled(k)));
    if !outputs.contains(&"Command") {
        Some("No key here sends Command. Shortcuts like ⌘C may stop working.")
    } else if !outputs.contains(&"Option") && !outputs.contains(&"Right Option") {
        Some("No key here sends Option. You may lose access to special characters.")
    } else {
        None
    }
}

impl Studio {
    fn keyboard_locked(&self) -> bool {
        !self.loaded || self.busy || self.service_failed
    }

    fn keycap(&self, key: Key, cx: &mut Context<Self>) -> AnyElement {
        let on = key.enabled(&self.draft.keyboard);
        let edited = on != key.enabled(&self.snapshot.state.applied_keyboard);
        let name = match key {
            Key::LeftWin | Key::RightWin => "Win",
            Key::LeftAlt | Key::RightAlt => "Alt",
            Key::Menu => "Menu",
            Key::Iso => "ISO",
        };
        let glyph = match key.output(on) {
            "Command" => "⌘",
            "Option" | "Right Option" => "⌥",
            "< >" => "< >",
            _ => "–",
        };
        let label = format!(
            "{}  →  {}. Click for {}",
            key.source(),
            key.output(on),
            key.output(!on)
        );
        let ink = if on { BASE } else { TEXT };
        let colors = ButtonCustomVariant::new(cx)
            .color(rgb(if on { WARM } else { 0x263450 }).into())
            .foreground(rgb(ink).into())
            .hover(rgb(if on { 0xffc99f } else { 0x364d74 }).into())
            .active(rgb(if on { 0xf69b61 } else { 0x415a88 }).into());
        Button::new(SharedString::from(format!("key-{}", key.id())))
            .custom(colors)
            .bg(rgb(if on { WARM } else { 0x263450 }))
            .w_full()
            .h_full()
            .px_0()
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(if on { 0xffd7b5 } else { ACCENT }))
            .when(edited, |button| button.border_2().border_color(rgb(ACCENT)))
            .accessibility_label(label.clone())
            .tooltip(label)
            .toggled(on)
            .disabled(self.keyboard_locked())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .line_height(px(16.))
                    .child(div().text_size(px(11.)).text_color(rgb(ink)).child(name))
                    .child(
                        div()
                            .text_size(px(15.))
                            .text_color(rgb(ink))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(glyph),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                key.set(&mut this.draft.keyboard, !on);
                cx.notify();
            }))
            .into_any_element()
    }

    // Swiss ISO reference. Letter keys are for orientation only, not a live input source.
    fn keyboard_visual(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut board = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .bg(rgb(0x0a0e18))
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(LINE));
        for (index, keys) in [
            "Esc 1 2 3 4 5 6 7 8 9 0 ' ^ ⌫ Print",
            "Tab Q W E R T Z U I O P Ü ¨ EnterTop Home",
            "Caps A S D F G H J K L Ö Ä $ ↵ End",
            "Shift ISO Y X C V B N M , . - Shift ↑ Del",
            "Ctrl LWin LAlt Space RAlt RWin Menu ← ↓ →",
        ]
        .into_iter()
        .enumerate()
        {
            let height = if index >= 3 { 40. } else { 28. };
            let mut line = div().flex().gap_1().w_full();
            for (i, key) in keys.split_whitespace().enumerate() {
                let width = match key {
                    "⌫" => 2.,
                    "Tab" | "EnterTop" => 1.5,
                    "Caps" => 1.75,
                    "Shift" if i > 0 => 1.75,
                    "Shift" | "Ctrl" | "LWin" | "LAlt" | "↵" => 1.25,
                    "Space" => 6.25,
                    _ => 1.,
                };
                let slot = div().flex_1().flex_grow(width).min_w_0().h(px(height));
                let special = matches!(
                    key,
                    "Esc"
                        | "Tab"
                        | "Caps"
                        | "Shift"
                        | "Ctrl"
                        | "Space"
                        | "⌫"
                        | "↵"
                        | "Print"
                        | "Home"
                        | "End"
                        | "Del"
                        | "←"
                        | "↑"
                        | "↓"
                        | "→"
                );
                let editable = match key {
                    "LWin" => Some(Key::LeftWin),
                    "LAlt" => Some(Key::LeftAlt),
                    "RWin" => Some(Key::RightWin),
                    "RAlt" => Some(Key::RightAlt),
                    "Menu" => Some(Key::Menu),
                    "ISO" => Some(Key::Iso),
                    _ => None,
                };
                line = line.child(if let Some(key) = editable {
                    slot.child(self.keycap(key, cx))
                } else if key == "EnterTop" {
                    // A single, stepped ISO Return key spans the two letter rows.
                    slot.rounded(px(5.)).rounded_br(px(0.)).bg(rgb(0x33405b))
                } else {
                    slot.flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .bg(rgb(if special { 0x33405b } else { 0x28324a }))
                        .border_b_2()
                        .border_color(rgb(0x20283b))
                        .when(key == "↵", |key| {
                            key.rounded_t(px(0.)).mt(px(-4.)).h(px(height + 4.))
                        })
                        .text_size(px(12.))
                        .text_color(rgb(if special { TEXT } else { 0xc3cde3 }))
                        .when(key == "Space", |d| {
                            d.child(div().w(px(36.)).h(px(2.)).rounded_full().bg(rgb(0x778bb1)))
                        })
                        .when(key != "Space", |d| d.child(key))
                });
            }
            board = board.child(line);
        }
        board.into_any_element()
    }

    fn mapping_check(&self, key: Key, cx: &mut Context<Self>) -> AnyElement {
        let label = format!("{} → {}", key.source(), key.output(true));
        Checkbox::new(key.id())
            .label(label.clone())
            .accessibility_label(label)
            .checked(key.enabled(&self.draft.keyboard))
            .disabled(self.keyboard_locked())
            .on_change(cx.listener(move |this, checked, _, cx| {
                key.set(&mut this.draft.keyboard, *checked);
                cx.notify();
            }))
            .into_any_element()
    }

    fn keyboard_picker<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        label: &'static str,
        options: &'static [(T, &'static str)],
        current: T,
        set: fn(&mut KeyboardSettings, T),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let weak = cx.entity().downgrade();
        let value_label = action_name(options, current);
        Button::new(id)
            .label(value_label)
            .accessibility_label(format!("{label}, {value_label}"))
            .dropdown_caret(true)
            .w(px(174.))
            .disabled(self.keyboard_locked())
            .dropdown_menu(move |mut menu, _, _| {
                for &(value, title) in options {
                    let weak = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(title)
                            .checked(value == current)
                            .on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    if !this.keyboard_locked() {
                                        set(&mut this.draft.keyboard, value);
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

    pub(super) fn keyboard_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let k = &self.draft.keyboard;
        let pending = changes(&self.snapshot.state.applied_keyboard, k);
        let blocked = if self.service_failed {
            Some("Restart Tactpair before applying changes.")
        } else if !self.snapshot.karabiner_installed {
            Some("Install Karabiner-Elements to apply this layout.")
        } else if self.snapshot.state.applied_profile_id != crate::config::NATIVE_PROFILE_ID
            || self.snapshot.suspension.is_some()
        {
            Some("Open Profiles and activate the Mac layout to edit mappings.")
        } else if !self.snapshot.keyboard_connected() && !self.snapshot.state.automatic {
            Some("Connect the keyboard or enable automatic layout before applying.")
        } else {
            None
        };
        let mut head = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().child(title(
                "Endgame Gear KB65HE",
                "Swiss ISO · Click a highlighted key to change it.",
            )));
        for (id, label, preset) in [
            ("keyboard-mac", "Mac defaults", KeyboardSettings::default()),
            ("keyboard-pc", "PC keys", pc_layout()),
        ] {
            let selected = k == &preset;
            head = head.child(
                Button::new(id)
                    .label(label)
                    .toggled(selected)
                    .when(selected, |b| {
                        b.icon(IconName::Check).text_color(rgb(ACCENT))
                    })
                    .disabled(self.keyboard_locked())
                    .tooltip(format!(
                        "Load {label} into the draft, including Print Screen and Home / End"
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.draft.keyboard = preset.clone();
                        cx.notify();
                    })),
            );
        }

        let mut mappings = div().flex().gap_4().px_1().py_1();
        for (top, bottom) in [
            (Key::LeftAlt, Key::LeftWin),
            (Key::RightAlt, Key::RightWin),
            (Key::Menu, Key::Iso),
        ] {
            mappings = mappings.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.mapping_check(top, cx))
                    .child(self.mapping_check(bottom, cx)),
            );
        }
        let print = self.keyboard_picker(
            "print-screen",
            "Print Screen",
            &PRINT_ACTIONS,
            k.print_screen_action,
            |k, v| k.print_screen_action = v,
            cx,
        );
        let home = self.keyboard_picker(
            "home-end",
            "Home / End",
            &HOME_ACTIONS,
            k.home_end_action,
            |k, v| k.home_end_action = v,
            cx,
        );
        let mut review = div()
            .flex()
            .flex_col()
            .gap_2()
            .border_t_1()
            .border_color(rgb(LINE))
            .pt_2();
        if !pending.is_empty() {
            review = review.child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(ACCENT))
                    .child(if pending.len() == 1 {
                        "1 change".to_owned()
                    } else {
                        format!("{} changes", pending.len())
                    }),
            );
            for pair in pending.chunks(2) {
                review = review.child(div().flex().gap_3().children(pair.iter().map(|change| {
                    div()
                        .flex_1()
                        .text_sm()
                        .text_color(rgb(TEXT))
                        .child(change.clone())
                })));
            }
        }
        if let Some(reason) = blocked.or_else(|| modifier_warning(k)) {
            review = review.child(div().text_color(rgb(WARN)).child(reason));
        }
        let connected = self.snapshot.keyboard_connected();
        review = review.child(div().text_xs().text_color(rgb(MUTED)).child(
            if self.snapshot.preview {
                "This preview leaves your Karabiner profile unchanged."
            } else {
                "Applying sets the virtual keyboard to ISO for the entire Karabiner profile."
            },
        ));
        let actions = div()
            .flex()
            .items_center()
            .gap_3()
            .child(div().flex_1())
            .child(
                Button::new("revert-keyboard")
                    .label("Discard changes")
                    .icon(IconName::Undo)
                    .disabled(self.keyboard_locked() || !self.keyboard_pending())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.draft.keyboard = this.snapshot.state.applied_keyboard.clone();
                        cx.notify();
                    })),
            )
            .child(
                Button::new("apply-keyboard")
                    .primary()
                    .label(if self.snapshot.preview {
                        "Try layout"
                    } else if !connected {
                        "Save for reconnect"
                    } else if !self.snapshot.keyboard_active && !self.keyboard_pending() {
                        "Reapply layout"
                    } else {
                        "Apply layout"
                    })
                    .icon(IconName::Check)
                    .disabled(
                        self.keyboard_locked()
                            || blocked.is_some()
                            || (!self.keyboard_pending() && self.snapshot.keyboard_active),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send(
                            Command::ApplyKeyboard(this.draft.keyboard.clone()),
                            "Applying keyboard layout",
                            cx,
                        )
                    })),
            );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(head)
            .child(self.keyboard_visual(cx))
            .child(mappings)
            .child(
                div()
                    .flex()
                    .gap_5()
                    .child(div().flex_1().min_w_0().child(row("Print Screen", print)))
                    .child(div().flex_1().min_w_0().child(row("Home / End", home))),
            )
            .child(review)
            .child(actions)
            .child(div().text_xs().text_color(rgb(MUTED)).child(
                "Use Endgame Gear software for actuation, Rapid Trigger, SOCD and lighting.",
            ))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Key, KeyboardSettings, changes, modifier_warning, pc_layout};
    use crate::karabiner::{keyboard_rules, keyboard_simple_modifications};

    #[test]
    fn pc_preset_removes_all_studio_key_rules_and_reviews_all_eight_changes() {
        let mac = KeyboardSettings::default();
        let pc = pc_layout();
        assert!(keyboard_rules(&pc).is_empty());
        assert!(keyboard_simple_modifications(&pc).is_empty());
        assert_eq!(changes(&mac, &pc).len(), 8);
        assert!(changes(&mac, &mac).is_empty());
        assert!(modifier_warning(&mac).is_none());
        assert!(modifier_warning(&pc).is_none());
    }

    #[test]
    fn each_key_edits_exactly_one_assignment_and_toggles_back() {
        let mac = KeyboardSettings::default();
        for key in Key::ALL {
            let mut draft = mac.clone();
            key.set(&mut draft, false);
            assert!(!key.enabled(&draft));
            assert_eq!(changes(&mac, &draft).len(), 1);
            assert_eq!(keyboard_simple_modifications(&draft).len(), 5);
            key.set(&mut draft, true);
            assert_eq!(draft, mac);
        }
    }

    #[test]
    fn warns_about_losing_command_or_option() {
        let mut k = KeyboardSettings::default();
        Key::LeftAlt.set(&mut k, false);
        Key::RightAlt.set(&mut k, false);
        assert!(modifier_warning(&k).unwrap().contains("Command"));
        Key::LeftWin.set(&mut k, false);
        Key::RightWin.set(&mut k, false);
        assert!(modifier_warning(&k).is_none());
        Key::LeftAlt.set(&mut k, true);
        Key::RightAlt.set(&mut k, true);
        Key::Menu.set(&mut k, false);
        assert!(modifier_warning(&k).unwrap().contains("Option"));
    }
}
