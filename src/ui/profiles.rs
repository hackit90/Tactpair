//! Personal layouts are local snapshots. Applying rules to Karabiner is a separate action.
use super::*;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Confirmation {
    Native,
    Remove,
    Community(&'static str, &'static str, &'static str),
    Delete(String, Layout),
}

impl Confirmation {
    fn command(self, draft: &Settings) -> (Command, &'static str) {
        match self {
            Self::Native => (
                Command::ActivateNative(draft.clone()),
                "Applying keyboard and mouse mappings",
            ),
            Self::Remove => (Command::RemoveMappings, "Removing Tactpair mappings"),
            Self::Community(id, label, file) => (
                Command::Community {
                    id: id.into(),
                    title: label.into(),
                    file: file.into(),
                },
                "Loading community rules",
            ),
            Self::Delete(name, layout) => (
                Command::EditLayout {
                    name,
                    layout,
                    delete: true,
                },
                "Deleting layout",
            ),
        }
    }
}

fn draft_label(keyboard: bool, mouse: bool) -> &'static str {
    match (keyboard, mouse) {
        (true, true) => "Both drafts have changes.",
        (true, false) => "The keyboard draft has changes.",
        (false, true) => "The mouse draft has changes.",
        (false, false) => "Both drafts match the saved mappings.",
    }
}

fn layout_summary(layout: &Layout) -> String {
    let k = &layout.keyboard;
    let keys = [
        k.left_alt_as_command,
        k.right_alt_as_command,
        k.left_windows_as_option,
        k.right_windows_as_option,
        k.menu_as_option,
        k.iso_angle_bracket_fix,
    ]
    .into_iter()
    .filter(|&on| on)
    .count()
        + usize::from(k.print_screen_action != PrintScreenAction::Unchanged)
        + 2 * usize::from(k.home_end_action != HomeEndAction::Unchanged);
    let m = &layout.mouse;
    let buttons = [m.middle_button_action, m.button4_action, m.button5_action]
        .into_iter()
        .filter(|a| *a != MouseButtonAction::Unchanged)
        .count();
    format!(
        "{} key{}   ·   {} mouse button{}",
        keys,
        if keys == 1 { "" } else { "s" },
        buttons,
        if buttons == 1 { "" } else { "s" }
    )
}

impl Studio {
    fn profiles_locked(&self) -> bool {
        !self.loaded || self.busy || self.service_failed
    }

    pub(super) fn save_layout(&mut self, cx: &mut Context<Self>) {
        if self.profiles_locked() || self.confirm.is_some() {
            return;
        }
        let name = self.layout_name.read(cx).value().trim().to_owned();
        let layout = Layout::capture(&self.draft);
        // Give immediate feedback without touching the worker on invalid input.
        // The worker repeats validation against the latest on-disk state.
        if let Err(e) = self
            .snapshot
            .state
            .clone()
            .edit_layout(&name, &layout, false)
        {
            self.error = Some(e.to_string());
            cx.notify();
            return;
        }
        self.send(
            Command::EditLayout {
                name,
                layout,
                delete: false,
            },
            "Saving layout",
            cx,
        );
    }

    fn load_layout(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.profiles_locked() || self.confirm.is_some() {
            return;
        }
        let Some(saved) = self.snapshot.state.personal_layouts.get(name) else {
            return;
        };
        let before = Layout::capture(&self.draft);
        if *saved != before {
            self.before_load = Some((before, saved.clone()));
            saved.load_into(&mut self.draft);
        }
        self.status = format!("Loaded “{name}” into the keyboard and mouse drafts");
        cx.notify();
    }

    fn undo_layout(&mut self, cx: &mut Context<Self>) {
        if self.profiles_locked() || self.confirm.is_some() {
            return;
        }
        if let Some((before, loaded)) = self.before_load.take()
            && Layout::capture(&self.draft) == loaded
        {
            before.load_into(&mut self.draft);
            self.status = "Previous keyboard and mouse drafts restored".into();
        }
        cx.notify();
    }

    fn confirm_layout_action(&self, action: &Confirmation, cx: &mut Context<Self>) -> AnyElement {
        let target = &self.snapshot.profile_name;
        let drafts = draft_label(self.keyboard_pending(), self.mouse_pending());
        let scope = layout_summary(&Layout::capture(&self.draft));
        let (heading, detail, button) = match action {
            Confirmation::Native if self.snapshot.preview => (
                "Try both drafts?".to_owned(),
                format!("{drafts} Preview {scope} for this session. Your Karabiner profile stays unchanged."),
                "Try both drafts"),
            Confirmation::Remove if self.snapshot.preview => (
                "Remove mappings from this preview?".to_owned(),
                "This pauses automatic layout for this session. Your Karabiner profiles stay unchanged.".to_owned(),
                "Remove in preview"),
            Confirmation::Community(_, label, _) if self.snapshot.preview => (
                format!("Try {label}?"),
                "Simulate switching profiles for this session. No rules are downloaded or installed.".to_owned(),
                "Try profile"),
            Confirmation::Native => (
                format!("Apply both drafts to “{target}”?"),
                format!("{drafts} Tactpair will replace its rules ({scope}), enable automatic layout and set the profile’s virtual keyboard to ISO. Offline devices get these mappings on reconnect."),
                "Apply both drafts"),
            Confirmation::Remove => (
                "Remove Tactpair mappings from all Karabiner profiles?".to_owned(),
                "This pauses automatic layout and restores the settings Tactpair replaced. Personal layouts, current drafts and other rules stay in place.".to_owned(),
                "Remove mappings"),
            Confirmation::Community(_, label, _) => (
                format!("Activate {label} in “{target}”?"),
                "Tactpair will download and check these rules, then replace its keyboard and mouse mappings. Rules may affect other keyboards. Automatic Mac layout stops until reactivated. Your drafts stay here.".to_owned(),
                "Download & activate"),
            Confirmation::Delete(name, _) => (
                format!("Delete “{name}” from personal layouts?"),
                "This removes the saved copy. Your drafts and Karabiner mappings stay in place.".to_owned(),
                "Delete layout"),
        };
        let stale = matches!(action, Confirmation::Delete(name, layout)
            if self.snapshot.state.personal_layouts.get(name) != Some(layout));
        let unavailable = matches!(action, Confirmation::Native | Confirmation::Community(..))
            && !self.snapshot.karabiner_installed;
        let destructive = matches!(action, Confirmation::Remove | Confirmation::Delete(..));
        let review = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .bg(rgb(SURFACE))
            .rounded(px(6.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(heading))
            .child(div().text_color(rgb(MUTED)).child(detail))
            .when(stale, |d| {
                d.child(
                    div()
                        .text_color(rgb(WARN))
                        .child("The saved copy changed. Cancel and review the updated layout."),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel-profile")
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("confirm-profile")
                            .label(button)
                            .map(|b| if destructive { b.danger() } else { b.primary() })
                            .disabled(self.profiles_locked() || stale || unavailable)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(action) = this.confirm.take() {
                                    let (command, message) = action.command(&this.draft);
                                    this.send(command, message, cx);
                                }
                            })),
                    ),
            );
        review.into_any_element()
    }

    fn personal_layouts(&self, cx: &mut Context<Self>) -> AnyElement {
        let locked = self.profiles_locked() || self.confirm.is_some();
        let draft = Layout::capture(&self.draft);
        let can_undo = self
            .before_load
            .as_ref()
            .is_some_and(|(_, loaded)| *loaded == draft);
        let mut section = div().flex().flex_col().gap_3()
            .child(title("Personal layouts", "Save the current keyboard and mouse drafts together. Loading a layout leaves your devices unchanged."))
            .child(div().flex().items_center().gap_3()
                .child(div().flex_1().min_w_0().child(Input::new(&self.layout_name)
                    .id("layout-name").aria_label("Layout name, up to 32 characters").cleanable(true).disabled(locked)))
                .child(Button::new("save-layout").primary().label("Save layout").icon(IconName::Save)
                    .disabled(locked || self.layout_name.read(cx).value().trim().is_empty())
                    .on_click(cx.listener(|this, _, _, cx| this.save_layout(cx)))))
            .child(div().flex().items_center().gap_2().min_h(px(32.))
                .child(div().flex_1().min_w_0().text_color(rgb(MUTED))
                    .child(draft_label(self.keyboard_pending(), self.mouse_pending())))
                .when(can_undo, |d| d.child(Button::new("undo-load").icon(IconName::Undo)
                    .label("Undo load").disabled(locked)
                    .on_click(cx.listener(|this, _, _, cx| this.undo_layout(cx))))));
        let mut showed_delete = false;
        for (i, (name, layout)) in self.snapshot.state.personal_layouts.iter().enumerate() {
            if let Some(action @ Confirmation::Delete(target, _)) = &self.confirm
                && target == name
            {
                section = section.child(self.confirm_layout_action(action, cx));
                showed_delete = true;
                continue;
            }
            let load_name = name.clone();
            let delete = Confirmation::Delete(name.clone(), layout.clone());
            section = section.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().font_weight(FontWeight::MEDIUM).child(name.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child(layout_summary(layout)),
                            ),
                    )
                    .child(
                        Button::new(SharedString::from(format!("load-layout-{i}")))
                            .label(if layout == &draft {
                                "In draft"
                            } else {
                                "Load draft"
                            })
                            .accessibility_label(format!("Load {name} into both drafts"))
                            .disabled(locked || layout == &draft)
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.load_layout(&load_name, cx)),
                            ),
                    )
                    .child(
                        Button::new(SharedString::from(format!("delete-layout-{i}")))
                            .ghost()
                            .icon(IconName::Trash)
                            .accessibility_label(format!("Delete {name}"))
                            .tooltip("Delete layout")
                            .disabled(locked)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.confirm = Some(delete.clone());
                                cx.notify();
                            })),
                    ),
            );
        }
        if !showed_delete && let Some(action @ Confirmation::Delete(..)) = &self.confirm {
            section = section.child(self.confirm_layout_action(action, cx));
        }
        section.into_any_element()
    }

    pub(super) fn profiles_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let locked = self.profiles_locked() || self.confirm.is_some();
        let unavailable =
            !self.snapshot.karabiner_installed || self.snapshot.selected_target.is_none();
        let changed = self.keyboard_pending() || self.mouse_pending();
        let already_active = self.snapshot.keyboard_active
            && self.snapshot.state.automatic
            && self.snapshot.suspension.is_none()
            && self.community_name().is_none()
            && (self.snapshot.mouse_active
                || self.draft.mouse == MouseSettings::default()
                || !self.snapshot.mouse_connected())
            && !changed;
        let mut page = div()
            .flex()
            .flex_col()
            .gap_5()
            .child(self.personal_layouts(cx))
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .pt_2()
                    .child(section("Karabiner-Elements", IconName::Layers)),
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
                            .child(self.snapshot.profile_name.clone()),
                    )
                    .child(div().text_color(rgb(MUTED)).child(if unavailable {
                        "Karabiner not installed"
                    } else if self.snapshot.suspension.is_some() {
                        "Automatic layout suspended"
                    } else if self.snapshot.state.applied_profile_id
                        != crate::config::NATIVE_PROFILE_ID
                    {
                        self.community_name().unwrap_or("Community profile")
                    } else if self.snapshot.state.automatic {
                        "Automatic layout on"
                    } else {
                        "Automatic layout off"
                    })),
            );
        if let Some(action @ (Confirmation::Native | Confirmation::Remove)) = &self.confirm {
            page = page.child(self.confirm_layout_action(action, cx));
        } else {
            page = page.child(
                div()
                    .flex()
                    .gap_3()
                    .items_center()
                    .child(if already_active {
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_color(rgb(GOOD))
                            .child(Icon::new(IconName::CircleCheck).size_4())
                            .child("Mac layout active")
                            .into_any_element()
                    } else {
                        Button::new("activate-native")
                            .primary()
                            .label(if changed {
                                "Review both drafts"
                            } else {
                                "Activate Mac layout"
                            })
                            .disabled(locked || unavailable)
                            .icon(IconName::Command)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm = Some(Confirmation::Native);
                                cx.notify();
                            }))
                            .into_any_element()
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("remove-managed")
                            .ghost()
                            .label("Remove Tactpair mappings")
                            .icon(IconName::Trash)
                            .disabled(locked)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm = Some(Confirmation::Remove);
                                cx.notify();
                            })),
                    ),
            );
        }
        page = page.child(
            div().border_t_1().border_color(rgb(LINE)).pt_3().child(
                Button::new("toggle-community")
                    .ghost()
                    .icon(if self.show_community {
                        IconName::ChevronDown
                    } else {
                        IconName::ArrowRight
                    })
                    .label("Keychron K6 community profiles")
                    .toggled(self.show_community)
                    .disabled(locked)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_community = !this.show_community;
                        cx.notify();
                    })),
            ),
        );
        if self.show_community {
            let mut rows = div().flex().flex_col().gap_1();
            for &(id, label, file) in COMMUNITY_PROFILES {
                if let Some(action @ Confirmation::Community(selected, _, _)) = &self.confirm
                    && *selected == id
                {
                    rows = rows.child(self.confirm_layout_action(action, cx));
                } else {
                    rows = rows.child(row(
                        label,
                        Button::new(id)
                            .label("Review")
                            .accessibility_label(format!("Review {label}"))
                            .disabled(locked || unavailable)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.confirm = Some(Confirmation::Community(id, label, file));
                                cx.notify();
                            }))
                            .into_any_element(),
                    ));
                }
            }
            page = page.child(rows);
        }
        page.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{COMMUNITY_PROFILES, Command, Confirmation, Layout, Settings};

    #[test]
    fn personal_layout_summary_counts_keys_and_non_default_mouse_buttons() {
        let mut draft = Settings::default();
        draft.mouse.button4_action = super::MouseButtonAction::Copy;
        assert_eq!(
            super::layout_summary(&Layout::capture(&draft)),
            "9 keys   ·   1 mouse button"
        );
    }

    #[test]
    fn delete_confirmation_keeps_the_reviewed_snapshot() {
        let mut draft = Settings::default();
        let saved = Layout::capture(&draft);
        let action = Confirmation::Delete("Work".to_owned(), saved.clone());
        draft.keyboard.left_alt_as_command = false;
        let (
            Command::EditLayout {
                name,
                layout,
                delete,
            },
            _,
        ) = action.command(&draft)
        else {
            panic!("Expected a local layout deletion")
        };
        assert_eq!(name, "Work");
        assert!(delete);
        assert_eq!(layout, saved);
        assert_ne!(layout, Layout::capture(&draft));
    }

    #[test]
    fn each_community_review_dispatches_only_its_own_catalog_entry() {
        for &(id, title, file) in COMMUNITY_PROFILES {
            let action = Confirmation::Community(id, title, file);
            let (
                Command::Community {
                    id: key,
                    title: label,
                    file: path,
                },
                _,
            ) = action.command(&Settings::default())
            else {
                panic!("Expected a community profile")
            };
            assert_eq!(
                (key.as_str(), label.as_str(), path.as_str()),
                (id, title, file)
            );
        }
    }
}
