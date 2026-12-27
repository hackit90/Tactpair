use super::*;
use gpui_kit::component::{Theme, button::ButtonCustomVariant};
use std::sync::{Arc, LazyLock};

actions!(
    studio,
    [
        Devices,
        Keyboard,
        Mouse,
        Lighting,
        Profiles,
        Diagnostics,
        Firmware,
        SettingsPage,
        RefreshDevices
    ]
);

fn change_page(page: Page, cx: &mut App) {
    let Some(studio) = cx.try_global::<crate::StudioApp>() else {
        return;
    };
    let view = studio.view.clone();
    view.update(cx, |this, cx| this.navigate(page, cx));
    cx.defer(crate::show_studio);
}

pub(crate) fn install_navigation(cx: &mut App) {
    Theme::update(cx, |theme| {
        let c = &mut theme.colors;
        c.background = rgb(BASE).into();
        c.foreground = rgb(TEXT).into();
        c.muted_foreground = rgb(MUTED).into();
        c.border = rgb(LINE).into();
        c.input = rgb(0x405174).into();
        c.popover = rgb(SURFACE).into();
        c.popover_foreground = rgb(TEXT).into();
        c.button = rgb(0x293853).into();
        c.button_hover = rgb(0x354869).into();
        c.button_active = rgb(0x42587c).into();
        c.button_foreground = rgb(TEXT).into();
        c.button_primary = rgb(WARM).into();
        c.button_primary_hover = rgb(0xffc495).into();
        c.button_primary_active = rgb(0xf2a468).into();
        c.button_primary_foreground = rgb(0x161c2a).into();
        c.primary = rgb(ACCENT).into();
        c.primary_hover = rgb(0xc1d2ff).into();
        c.primary_active = rgb(0x88a8f6).into();
        c.primary_foreground = rgb(BASE).into();
        c.accent = rgb(0x2a3a59).into();
        c.accent_foreground = rgb(TEXT).into();
        c.ring = rgb(ACCENT).into();
    });
    cx.on_action(|_: &Devices, cx| change_page(Page::Devices, cx));
    cx.on_action(|_: &Keyboard, cx| change_page(Page::Keyboard, cx));
    cx.on_action(|_: &Mouse, cx| change_page(Page::Mouse, cx));
    cx.on_action(|_: &Lighting, cx| change_page(Page::Lighting, cx));
    cx.on_action(|_: &Profiles, cx| change_page(Page::Profiles, cx));
    cx.on_action(|_: &Diagnostics, cx| change_page(Page::Diagnostics, cx));
    cx.on_action(|_: &Firmware, cx| change_page(Page::Firmware, cx));
    cx.on_action(|_: &SettingsPage, cx| change_page(Page::Settings, cx));
    cx.on_action(|_: &RefreshDevices, cx| {
        if let Some(studio) = cx.try_global::<crate::StudioApp>() {
            let view = studio.view.clone();
            view.update(cx, |this, cx| {
                this.send(Command::Refresh, "Refreshing devices", cx)
            });
        }
    });
    cx.bind_keys([
        KeyBinding::new("cmd-1", Devices, None),
        KeyBinding::new("cmd-2", Keyboard, None),
        KeyBinding::new("cmd-3", Mouse, None),
        KeyBinding::new("cmd-4", Lighting, None),
        KeyBinding::new("cmd-5", Profiles, None),
        KeyBinding::new("cmd-6", Diagnostics, None),
        KeyBinding::new("cmd-7", Firmware, None),
        KeyBinding::new("cmd-,", SettingsPage, None),
        KeyBinding::new("cmd-r", RefreshDevices, None),
    ]);
}

pub(crate) fn navigation_menu() -> Menu {
    Menu {
        name: "View".into(),
        disabled: false,
        items: vec![
            MenuItem::action("Devices", Devices),
            MenuItem::action("Keyboard", Keyboard),
            MenuItem::action("Mouse", Mouse),
            MenuItem::action("Lighting", Lighting),
            MenuItem::action("Profiles", Profiles),
            MenuItem::action("Diagnostics", Diagnostics),
            MenuItem::action("Firmware", Firmware),
            MenuItem::separator(),
            MenuItem::action("Refresh Devices", RefreshDevices),
            MenuItem::action("Settings…", SettingsPage),
        ],
    }
}

// Vector legends keep the Swiss QWERTZ illustration independent of installed fonts.
fn legend(row: usize, column: usize) -> Option<&'static str> {
    let c = [" 1234567890", " QWERTZUIOP", " ASDFGHJKL", "  YXCVBNM", ""][row]
        .as_bytes()
        .get(column)?;
    Some(match c {
        b'1' => "M2 3L6 0V13M2 13H10",
        b'2' => "M0 3Q2 -2 7 0T7 7L0 13H10",
        b'3' => "M0 0H9L4 6Q10 5 10 10T0 12",
        b'4' => "M8 13V0L0 9H10",
        b'5' => "M9 0H1V6Q10 3 10 9T0 12",
        b'6' => "M7 0Q0 3 0 9A5 4 0 1 0 1 7",
        b'7' => "M0 0H10L3 13",
        b'8' => "M5 6C-2 6 0 0 5 0C10 0 12 6 5 6C-2 6 -1 13 5 13C11 13 12 6 5 6",
        b'9' => "M3 13Q10 10 10 4A5 4 0 1 0 9 6",
        b'0' => "M0 6Q0 0 5 0T10 6T5 13T0 6Z",
        b'A' => "M0 13L5 0L10 13M2 9H8",
        b'B' => "M0 0V13H6C12 13 11 6 6 6H0M5 6C11 6 11 0 5 0H0",
        b'C' => "M10 2Q0 -4 0 6T10 11",
        b'D' => "M0 0V13H4Q10 13 10 6T4 0Z",
        b'E' => "M10 0H0V13H10M0 6H8",
        b'F' => "M10 0H0V13M0 6H8",
        b'G' => "M10 2Q0 -4 0 6T10 12V7H6",
        b'H' => "M0 0V13M10 0V13M0 6H10",
        b'I' => "M5 0V13M2 0H8M2 13H8",
        b'J' => "M9 0V9Q9 13 5 13T0 10",
        b'K' => "M0 0V13M10 0L0 8M4 5L10 13",
        b'L' => "M0 0V13H9",
        b'M' => "M0 13V0L5 8L10 0V13",
        b'N' => "M0 13V0L10 13V0",
        b'O' => "M0 6Q0 0 5 0T10 6T5 13T0 6Z",
        b'P' => "M0 13V0H6C12 0 12 7 6 7H0",
        b'Q' => "M0 6Q0 0 5 0T10 6T5 13T0 6ZM6 9L11 14",
        b'R' => "M0 13V0H6C12 0 12 7 6 7H0M5 7L10 13",
        b'S' => "M9 1C0 -3 -3 5 5 6S10 16 0 12",
        b'T' => "M0 0H10M5 0V13",
        b'U' => "M0 0V8Q0 13 5 13T10 8V0",
        b'V' => "M0 0L5 13L10 0",
        b'W' => "M-1 0L2 13L5 5L8 13L11 0",
        b'X' => "M0 0L10 13M0 13L10 0",
        b'Y' => "M0 0L5 7L10 0M5 7V13",
        b'Z' => "M0 0H10L0 13H10",
        _ => return None,
    })
}

fn keyboard_image() -> Arc<Image> {
    // A 65% Swiss layout. Draw key shapes at native proportions even at narrow widths.
    use std::fmt::Write as _;
    let mut svg = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 668 240" width="1336" height="480">
    <defs>
      <linearGradient id="cap" x2="0" y2="1"><stop stop-color="#7d90bd"/><stop offset="1" stop-color="#536386"/></linearGradient>
      <linearGradient id="mod" x2="0" y2="1"><stop stop-color="#ffd4ad"/><stop offset="1" stop-color="#ffa565"/></linearGradient>
      <linearGradient id="case" x2="0" y2="1"><stop stop-color="#9fb8ed"/><stop offset=".08" stop-color="#475d89"/><stop offset=".94" stop-color="#253353"/><stop offset="1" stop-color="#5b6b8f"/></linearGradient>
    </defs>
    <rect x="2" y="12" width="664" height="224" rx="15" fill="#0e1115"/>
    <rect x="2" y="5" width="664" height="224" rx="15" fill="url(#case)" stroke="#7b858c" stroke-width="1.5"/>
    <rect x="11" y="14" width="646" height="206" rx="8" fill="#151b2c"/>
    "##,
    );
    for (r, units) in [
        vec![4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 8, 4],
        vec![6, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 6, 4],
        vec![7, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 5, 4],
        vec![5, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 7, 4, 4],
        vec![5, 5, 5, 25, 4, 4, 4, 4, 4, 4],
    ]
    .iter()
    .enumerate()
    {
        let mut x = 16;
        let y = 18 + r * 40;
        for (i, u) in units.iter().enumerate() {
            let w = u * 10 - 4;
            let accent = matches!((r, i), (4, 1 | 2 | 4 | 5 | 6) | (3, 1));
            let cap = if accent { "mod" } else { "cap" };
            let ink = if accent { "#693921" } else { "#ebf2ff" };
            let rim = if accent { "#ffdfbc" } else { "#91a3ca" };
            let bottom = if accent { "#9f5839" } else { "#262e39" };
            write!(svg,r##"<g transform="translate({x} {y})"><rect width="{w}" height="37" rx="5" fill="{bottom}"/><rect y=".5" x="1.5" width="{}" height="31" rx="4" fill="url(#{cap})" stroke="{rim}" stroke-width="1.2"/>"##,w-3).unwrap();
            if r == 4 && i == 3 {
                svg.push_str(r##"<path d="M100 26h46" stroke="#89959d" stroke-width="1.3"/>"##);
            } else if (r == 3 && i == 13) || (r == 4 && i >= 7) {
                let a = match i {
                    7 => -90,
                    8 => 180,
                    9 => 90,
                    _ => 0,
                };
                write!(svg,r##"<path d="M13 18l5-5 5 5" fill="none" stroke="{ink}" stroke-width="2" transform="rotate({a},18,16)"/>"##).unwrap();
            } else if let Some(path) = legend(r, i) {
                write!(svg,r##"<path d="{path}" transform="translate(13,9)" fill="none" stroke="{ink}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"##).unwrap();
            } else {
                let width = if w > 39 { 15 } else { 7 };
                write!(
                    svg,
                    r##"<rect x="7" y="7" width="{width}" height="3" rx="1.5" fill="{ink}"/>"##
                )
                .unwrap();
            }
            svg.push_str("</g>");
            x += u * 10;
        }
    }
    svg.push_str("</svg>");
    Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
}

static MARK: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Svg,
        include_bytes!("../../Resources/Mark.svg").to_vec(),
    ))
});
static KEYS: LazyLock<Arc<Image>> = LazyLock::new(keyboard_image);
static MOUSE: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Svg,
        include_bytes!("../../Resources/ModelD.svg").to_vec(),
    ))
});

impl Studio {
    fn pending(&self, page: Page) -> bool {
        self.loaded
            && match page {
                Page::Keyboard => self.keyboard_pending(),
                Page::Mouse => {
                    self.mouse_pending()
                        || (self.debounce_edited
                            && self
                                .snapshot
                                .mouse
                                .as_ref()
                                .is_some_and(|m| m.debounce_ms != self.debounce))
                }
                Page::Lighting => self.lighting_pending(),
                _ => false,
            }
    }
    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut nav = div()
            .flex()
            .flex_col()
            .w(px(203.))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(RAIL))
            .border_r_1()
            .border_color(rgb(LINE))
            .px_3()
            .py_5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_2()
                    .pb_6()
                    .child(
                        img(MARK.clone())
                            .size(px(40.))
                            .object_fit(ObjectFit::Contain),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_xl()
                                    .child("Tactpair"),
                            )
                            .child(div().text_xs().text_color(rgb(MUTED)).child(
                                if self.snapshot.preview {
                                    if self.snapshot.device_preview {
                                        "Live preview".into()
                                    } else {
                                        "Demo".into()
                                    }
                                } else {
                                    format!("Version {}", env!("CARGO_PKG_VERSION"))
                                },
                            )),
                    ),
            );
        for (i, page) in Page::ALL.into_iter().enumerate() {
            let active = page == self.page;
            let pending = self.pending(page);
            let shortcut = if page == Page::Settings {
                "⌘,".to_owned()
            } else {
                format!("⌘{}", i + 1)
            };
            if page == Page::Profiles {
                nav = nav.child(div().my_3().mx_2().h(px(1.)).bg(rgb(LINE)));
            }
            if page == Page::Settings {
                nav = nav.child(div().flex_1());
            }
            let tone = if active { 0xe2eaff } else { 0xc4cfe3 };
            let colors = ButtonCustomVariant::new(cx)
                .color(rgb(if active { 0x2b3d62 } else { RAIL }).into())
                .foreground(rgb(tone).into())
                .hover(rgb(if active { 0x324974 } else { 0x222f49 }).into())
                .active(rgb(0x354b73).into());
            nav = nav.child(
                div().mb_1().child(
                    Button::new(SharedString::from(format!("nav-{}", page.title())))
                        .custom(colors)
                        .when(active, |b| b.bg(rgb(0x31466c)))
                        .w_full()
                        .h(px(39.))
                        .rounded(px(7.))
                        .toggled(active)
                        .accessibility_label(if pending {
                            format!("{}, draft changed", page.title())
                        } else {
                            page.title().to_string()
                        })
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap_3()
                                .text_color(rgb(tone))
                                .child(Icon::new(page.icon()).size_4().text_color(rgb(if active {
                                    WARM
                                } else {
                                    MUTED
                                })))
                                .child(div().flex_1().child(page.title()))
                                .when(pending, |d| {
                                    d.child(div().size(px(6.)).bg(rgb(WARN)).rounded_full())
                                })
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(if active { ACCENT } else { 0x9eacc6 }))
                                        .child(shortcut),
                                ),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.navigate(page, cx))),
                ),
            );
        }
        nav.into_any_element()
    }
    pub(super) fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let drafts = Page::ALL
            .into_iter()
            .filter(|&page| self.pending(page))
            .map(|p| p.title())
            .collect::<Vec<_>>();
        div()
            .h(px(58.))
            .px_7()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_4()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .flex_1()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.page.title()),
            )
            .when(!drafts.is_empty(), |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(rgb(WARN))
                        .child(format!("Draft  ·  {}", drafts.join(", "))),
                )
            })
            .when(self.page != Page::Diagnostics, |d| {
                d.child(
                    Button::new("open-test")
                        .ghost()
                        .label("Input test")
                        .icon(IconName::Activity)
                        .on_click(
                            cx.listener(|this, _, _, cx| this.navigate(Page::Diagnostics, cx)),
                        ),
                )
            })
            .child(
                Button::new("refresh")
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .accessibility_label("Refresh devices")
                    .tooltip("Refresh devices  ⌘R")
                    .disabled(self.busy || self.service_failed)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send(Command::Refresh, "Refreshing devices", cx)
                    })),
            )
            .into_any_element()
    }

    pub(super) fn devices_page(&self, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.snapshot;
        let demo = s.preview && !s.device_preview;
        let card_height = ((height - 264.) / 2.).clamp(207., 288.);
        let keyboard = s.keyboard_connected();
        let (link, readable) = super::mouse::mouse_link(s);
        let mouse = s.mouse.as_ref().filter(|_| readable);
        let layout = if !self.loaded {
            "Reading…"
        } else if !keyboard {
            "Disconnected"
        } else if !s.karabiner_installed {
            "Karabiner missing"
        } else if s.suspension.is_some() {
            "Check profile"
        } else if s.keyboard_driver != native::KeyboardDriverStatus::Active {
            "Check driver"
        } else if s.state.applied_profile_id != crate::config::NATIVE_PROFILE_ID {
            "Community rules"
        } else if s.keyboard_active {
            "Mac layout active"
        } else {
            "Mac layout off"
        };
        let on = s.keyboard_active && s.suspension.is_none() && self.community_name().is_none();
        let k = &s.state.applied_keyboard;
        let modifier = match (k.left_windows_as_option, k.left_alt_as_command) {
            (true, true) => "Win → ⌥    Alt → ⌘",
            (true, false) => "Win → ⌥",
            (false, true) => "Alt → ⌘",
            _ => "Unchanged",
        };
        let battery = mouse
            .and_then(|m| m.battery_percent)
            .map(|p| format!("{p}%"))
            .unwrap_or_else(|| "Not read".into());
        let debounce = mouse
            .map(|m| format!("{} ms", m.debounce_ms))
            .unwrap_or_else(|| "Not read".into());
        let profile = if !self.loaded {
            "Reading…"
        } else if s.profile_name.is_empty() {
            "Unavailable"
        } else {
            &s.profile_name
        };
        let automatic = if s.suspension.is_some() {
            "Suspended"
        } else if s.state.applied_profile_id != crate::config::NATIVE_PROFILE_ID {
            "Community profile"
        } else if s.state.automatic {
            "On"
        } else {
            "Paused"
        };
        let driver_ok =
            s.karabiner_installed && s.keyboard_driver == native::KeyboardDriverStatus::Active;
        let kb_details = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(info("Layout", layout, if on { GOOD } else { TEXT }))
            .child(info(
                "Left modifiers",
                if on { modifier } else { "—" },
                TEXT,
            ));
        let mouse_details = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(info("Battery", &battery, TEXT))
            .child(info("Debounce", &debounce, TEXT));
        let kb_actions = div().flex().gap_2().child(
            Button::new("edit-Endgame Gear")
                .icon(IconName::Keyboard)
                .label("Edit layout")
                .accessibility_label("Edit keyboard layout")
                .on_click(cx.listener(|this, _, _, cx| this.navigate(Page::Keyboard, cx))),
        );
        let mouse_actions = div()
            .flex()
            .gap_2()
            .child(
                Button::new("edit-Glorious")
                    .icon(IconName::Mouse)
                    .label("Edit buttons")
                    .on_click(cx.listener(|this, _, _, cx| this.navigate(Page::Mouse, cx))),
            )
            .child(
                Button::new("open-lighting")
                    .icon(IconName::Sun)
                    .label("Lighting")
                    .on_click(cx.listener(|this, _, _, cx| this.navigate(Page::Lighting, cx))),
            );
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(device(
                true,
                card_height,
                if demo {
                    "Sample"
                } else if keyboard {
                    "USB connected"
                } else {
                    "Disconnected"
                },
                keyboard,
                kb_details,
                kb_actions,
            ))
            .child(device(
                false,
                card_height,
                if demo { "Sample" } else { link },
                readable,
                mouse_details,
                mouse_actions,
            ))
            .when(s.mouse_error.is_some(), |d| {
                d.child(
                    div()
                        .flex()
                        .gap_4()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .text_color(rgb(WARN))
                                .child("Wake or reconnect the mouse, then try again."),
                        )
                        .child(
                            Button::new("retry-mouse")
                                .label("Read mouse")
                                .disabled(self.busy || self.service_failed)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.send(Command::ReadMouse, "Reading mouse", cx)
                                })),
                        ),
                )
            })
            .child(
                div()
                    .mt_1()
                    .flex()
                    .items_center()
                    .gap_5()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child("Karabiner profile"),
                            )
                            .child(
                                div()
                                    .mt_1()
                                    .text_base()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(profile.to_owned()),
                            ),
                    )
                    .child(metric("Auto layout", automatic))
                    .child(if driver_ok {
                        metric("Driver", "Active")
                    } else {
                        Button::new("review-driver")
                            .label(if s.karabiner_installed {
                                "Check driver"
                            } else {
                                "Set up Karabiner"
                            })
                            .icon(IconName::ArrowRight)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.navigate(Page::Settings, cx)),
                            )
                            .into_any_element()
                    })
                    .child(
                        Button::new("open-profiles")
                            .label("Manage profiles")
                            .icon(IconName::Layers)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.navigate(Page::Profiles, cx)),
                            ),
                    ),
            )
            .into_any_element()
    }
}

fn device(
    keyboard: bool,
    card_height: f32,
    link: &'static str,
    connected: bool,
    details: Div,
    actions: Div,
) -> Div {
    let (maker, model, art) = if keyboard {
        ("Endgame Gear", "KB65HE", KEYS.clone())
    } else {
        ("Glorious", "Model D- Wireless", MOUSE.clone())
    };
    div()
        .w_full()
        .flex()
        .rounded(px(16.))
        .overflow_hidden()
        .bg(rgb(SURFACE))
        .child(
            div()
                .w(relative(0.465))
                .flex_shrink_0()
                .min_h(px(card_height))
                .rounded_l(px(16.))
                .relative()
                .bg(rgb(if keyboard { 0x9db5eb } else { 0xf7b987 }))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .px_5()
                        .py_4()
                        .child(
                            img(art)
                                .size_full()
                                .object_fit(ObjectFit::Contain)
                                .when(!connected, |i| i.opacity(0.55)),
                        ),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .px_5()
                .py_4()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(div().text_xs().text_color(rgb(MUTED)).child(maker))
                        .child(connection(link, connected)),
                )
                .child(
                    div()
                        .mt_1()
                        .mb_2()
                        .text_2xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(model),
                )
                .child(div().flex_1().min_h(px(2.)))
                .child(details)
                .child(div().flex_1().min_h(px(12.)))
                .child(actions),
        )
}
fn info(label: &'static str, value: &str, color: u32) -> Div {
    div()
        .flex()
        .h(px(26.))
        .justify_between()
        .items_center()
        .gap_2()
        .child(div().text_color(rgb(MUTED)).child(label))
        .child(
            div()
                .text_color(rgb(color))
                .font_weight(FontWeight::MEDIUM)
                .child(value.to_owned()),
        )
}
