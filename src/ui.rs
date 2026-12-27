mod diagnostics;
mod keyboard;
mod lighting;
mod mouse;
mod overview;
mod profiles;
mod updates;
use crate::config::Layout;
use crate::{
    config::{
        HomeEndAction, KeyboardSettings, MouseButtonAction, MouseSettings, PrintScreenAction,
        Settings,
    },
    engine::{Command, EngineHandle, EngineSnapshot, Event},
    native,
    packets::{LightingConfig, RgbMode},
};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{
    Disableable, Icon,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
    slider::SliderState,
    switch::Switch,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
pub(crate) use overview::{install_navigation, navigation_menu};
use std::time::Duration;

const ACCENT: u32 = 0xa8bfff;
const WARM: u32 = 0xffb478;
const GOOD: u32 = 0x83e1b8;
const RAIL: u32 = 0x161e32;
const MUTED: u32 = 0xb0bdd3;
const LINE: u32 = 0x33415d;
const BASE: u32 = 0x111622;
const SURFACE: u32 = 0x1c263d;
const TEXT: u32 = 0xf3f5fc;
const WARN: u32 = 0xffca82;
const ERROR: u32 = 0xff989e;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Devices,
    Keyboard,
    Mouse,
    Lighting,
    Profiles,
    Diagnostics,
    Firmware,
    Settings,
}
impl Page {
    pub const ALL: [Self; 8] = [
        Self::Devices,
        Self::Keyboard,
        Self::Mouse,
        Self::Lighting,
        Self::Profiles,
        Self::Diagnostics,
        Self::Firmware,
        Self::Settings,
    ];
    pub fn title(self) -> &'static str {
        match self {
            Self::Devices => "Devices",
            Self::Keyboard => "Keyboard",
            Self::Mouse => "Mouse",
            Self::Lighting => "Lighting",
            Self::Profiles => "Profiles",
            Self::Diagnostics => "Diagnostics",
            Self::Firmware => "Firmware",
            Self::Settings => "Settings",
        }
    }
    fn icon(self) -> IconName {
        match self {
            Self::Devices => IconName::LayoutDashboard,
            Self::Keyboard => IconName::Keyboard,
            Self::Mouse => IconName::Mouse,
            Self::Lighting => IconName::Sun,
            Self::Profiles => IconName::Layers,
            Self::Diagnostics => IconName::Activity,
            Self::Firmware => IconName::Cpu,
            Self::Settings => IconName::Settings,
        }
    }
}

fn command_overdue(elapsed: Duration) -> bool {
    elapsed >= Duration::from_secs(30)
}

pub struct Studio {
    pub page: Page,
    engine: EngineHandle,
    snapshot: EngineSnapshot,
    draft: Settings,
    lighting: LightingConfig,
    light_mask: Option<std::sync::Arc<RenderImage>>,
    debounce: u8,
    debounce_edited: bool,
    firmware_baseline: Option<(u64, String)>,
    loaded: bool,
    busy: bool,
    service_failed: bool,
    pending_since: Option<std::time::Instant>,
    status: String,
    error: Option<String>,
    activity: Vec<(String, bool)>,
    brightness: Entity<SliderState>,
    colors: [Entity<SliderState>; 3],
    input_test: diagnostics::InputTest,
    layout_name: Entity<InputState>,
    confirm: Option<profiles::Confirmation>,
    before_load: Option<(Layout, Layout)>,
    show_community: bool,
    clear_layout_name: bool,
    test_focus: FocusHandle,
    key_count: usize,
    click_count: usize,
    shortcut_seen: String,
    _subscriptions: Vec<Subscription>,
    scroll: ScrollHandle,
    _poll: Task<()>,
}

impl Studio {
    pub fn new(engine: EngineHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let brightness = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(100.)
                .step(1.)
                .default_value(80.)
        });
        let colors = [73., 221., 97.].map(|n| {
            cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(255.)
                    .step(1.)
                    .default_value(n)
            })
        });
        let mut subscriptions = vec![cx.observe(&brightness, |this, slider, cx| {
            let n = slider.read(cx).value().start().round() as u8;
            if this.lighting.brightness != n {
                this.lighting.brightness = n;
                cx.notify();
            }
        })];
        for (index, slider) in colors.iter().enumerate() {
            subscriptions.push(cx.observe(slider, move |this, slider, cx| {
                let n = slider.read(cx).value().start().round() as u8;
                let channel = match index {
                    0 => &mut this.lighting.red,
                    1 => &mut this.lighting.green,
                    _ => &mut this.lighting.blue,
                };
                if *channel != n {
                    *channel = n;
                    cx.notify();
                }
            }));
        }
        let layout_name = cx.new(|cx| InputState::new(window, cx).placeholder("Layout name"));
        subscriptions.push(cx.subscribe(
            &layout_name,
            |this, _, event: &gpui_kit::component::input::InputEvent, cx| {
                if matches!(
                    event,
                    gpui_kit::component::input::InputEvent::PressEnter { .. }
                ) && this.page == Page::Profiles
                {
                    this.save_layout(cx);
                }
                cx.notify();
            },
        ));
        let poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                if this.update(cx, |view, cx| {
                    let mut changed = false;
                    loop { match view.engine.events.try_recv() {
                        Ok(event) => { view.accept(event,cx); changed=true; }
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => { if !view.service_failed { view.service_failed=true; view.accept(Event::Error("Device service stopped unexpectedly. Restart the app.".into()),cx);changed=true; } break; }
                    } }
                    if view.busy && view.pending_since.is_some_and(|began| command_overdue(began.elapsed())) {
                        view.service_failed = true;
                        view.accept(Event::Error("Device service exceeded 30 seconds. Further actions are blocked; a hardware write may be unverified. Restart the app and read the device before applying again.".into()),cx);
                        changed = true;
                    }
                    if changed { cx.notify(); }
                }).is_err() { break; }
            }
        });
        Self {
            page: Page::Devices,
            engine,
            snapshot: EngineSnapshot::default(),
            draft: Settings::default(),
            lighting: LightingConfig::default(),
            light_mask: lighting::light_mask(cx),
            debounce: 8,
            debounce_edited: false,
            firmware_baseline: None,
            loaded: false,
            busy: true,
            service_failed: false,
            pending_since: Some(std::time::Instant::now()),
            status: "Reading devices and saved settings".into(),
            error: None,
            activity: vec![],
            brightness,
            colors,
            input_test: Default::default(),
            layout_name,
            confirm: None,
            before_load: None,
            show_community: false,
            clear_layout_name: false,
            test_focus: cx.focus_handle(),
            key_count: 0,
            click_count: 0,
            shortcut_seen: "No shortcut yet".into(),
            _subscriptions: subscriptions,
            scroll: ScrollHandle::default(),
            _poll: poll,
        }
    }

    fn accept(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Snapshot(snapshot) => self.update_snapshot(*snapshot, cx),
            Event::Complete { snapshot, message } => {
                if message.starts_with("Debounce verified:")
                    || message.starts_with("Preview debounce applied")
                {
                    self.debounce_edited = false;
                }
                self.clear_layout_name = snapshot.state.personal_layouts.len()
                    > self.snapshot.state.personal_layouts.len();
                self.update_snapshot(*snapshot, cx);
                self.busy = false;
                self.pending_since = None;
                self.status = message.clone();
                self.activity.insert(0, (message, false));
                self.activity.truncate(30);
            }
            Event::Error(message) => {
                self.busy = false;
                self.pending_since = None;
                self.error = Some(message.clone());
                self.status = "Action failed".into();
                self.activity.insert(0, (message, true));
                self.activity.truncate(30);
            }
        }
    }

    fn update_snapshot(&mut self, snapshot: EngineSnapshot, cx: &mut Context<Self>) {
        if !self.loaded {
            self.draft = snapshot.state.settings.clone();
            self.lighting = crate::engine::lighting_from_hardware(&self.draft.hardware);
            self.debounce = self.draft.hardware["debounce"]
                .as_u64()
                .unwrap_or(8)
                .clamp(4, 16) as u8;
            self.brightness.update(cx, |slider, cx| {
                *slider = SliderState::new()
                    .min(0.)
                    .max(100.)
                    .step(1.)
                    .default_value(self.lighting.brightness as f32);
                cx.notify();
            });
            for (slider, n) in
                self.colors
                    .iter()
                    .zip([self.lighting.red, self.lighting.green, self.lighting.blue])
            {
                slider.update(cx, |slider, cx| {
                    *slider = SliderState::new()
                        .min(0.)
                        .max(255.)
                        .step(1.)
                        .default_value(n as f32);
                    cx.notify();
                });
            }
            self.loaded = true;
            self.busy = false;
            if self.error.is_none() {
                self.status = "Ready".into();
            }
        }
        if self.snapshot.mouse_target() != snapshot.mouse_target() {
            self.debounce_edited = false;
        }
        if self.snapshot.selected_target != snapshot.selected_target {
            self.confirm = None;
        }
        if let Some(mouse) = &snapshot.mouse
            && !self.debounce_edited
        {
            self.debounce = mouse.debounce_ms;
        }
        if self.firmware_baseline.is_none()
            && let (Some(id), Some(mouse)) = (snapshot.mouse_endpoint(), snapshot.mouse.as_ref())
            && snapshot.mouse_writable()
        {
            self.firmware_baseline = Some((id, mouse.firmware.clone()));
        }
        self.snapshot = snapshot;
    }

    fn send(&mut self, command: Command, status: &str, cx: &mut Context<Self>) {
        if self.service_failed {
            self.error.get_or_insert_with(|| {
                "Device service stopped unexpectedly. Restart the app.".into()
            });
            cx.notify();
            return;
        }
        if self.busy {
            return;
        }
        if let Err(error) = self
            .engine
            .commands
            .send((command, self.snapshot.selected_target.clone()))
        {
            self.error = Some(error.to_string());
            self.service_failed = true;
            self.busy = false;
            cx.notify();
            return;
        }
        self.busy = true;
        self.pending_since = Some(std::time::Instant::now());
        self.error = None;
        self.status = status.into();
        cx.notify();
    }

    fn keyboard_pending(&self) -> bool {
        self.draft.keyboard != self.snapshot.state.applied_keyboard
    }
    fn mouse_pending(&self) -> bool {
        self.draft.mouse != self.snapshot.state.applied_mouse
    }

    pub fn navigate(&mut self, page: Page, cx: &mut Context<Self>) {
        self.confirm = None;
        self.page = page;
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    #[cfg(feature = "ui-test")]
    pub fn test_state(&self) -> serde_json::Value {
        serde_json::json!({"page":self.page.title(),"available_firmware":self.snapshot.keyboard_release,"mouse_fw":self.snapshot.mouse.as_ref().map(|m|&m.firmware),"busy":self.busy,"preview":self.snapshot.preview,
            "keyboard_pending":self.keyboard_pending(),"mouse_pending":self.mouse_pending(),
            "draft_left_alt":self.draft.keyboard.left_alt_as_command,"applied_left_alt":self.snapshot.state.applied_keyboard.left_alt_as_command,
            "debounce_draft":self.debounce,"debounce_device":self.snapshot.mouse.as_ref().map(|m|m.debounce_ms),
            "lighting_mode":self.lighting.mode,"brightness":self.lighting.brightness,"automatic":self.snapshot.state.automatic,
            "checks":self.input_test.check_count(), "layouts":self.snapshot.state.personal_layouts.len(),
            "confirming":self.confirm.is_some(),"community":self.community_name(),"draft_back":self.draft.mouse.button4_action, "keyboard_active": self.snapshot.keyboard_active,
            "mouse_active":self.snapshot.mouse_active,"lighting_pending":self.lighting_pending(),
            "login":self.snapshot.login,"keys":self.key_count,"clicks":self.click_count,"shortcut":self.shortcut_seen,"error":self.error,"service_failed":self.service_failed})
    }

    #[cfg(feature = "ui-test")]
    pub fn test_disconnect_service(&mut self) {
        let (sender, receiver) = std::sync::mpsc::channel();
        self.engine.events = receiver;
        drop(sender);
        let _ = self.engine.commands.send((Command::Refresh, None));
    }

    #[cfg(feature = "ui-test")]
    pub fn test_age_pending_command(&mut self, reset: bool) {
        self.busy = !reset;
        self.service_failed = false;
        self.error = None;
        self.pending_since = if reset {
            None
        } else {
            std::time::Instant::now().checked_sub(Duration::from_secs(31))
        };
    }

    fn community_name(&self) -> Option<&'static str> {
        let id = &self.snapshot.state.applied_profile_id;
        if id == crate::config::NATIVE_PROFILE_ID {
            None
        } else {
            Some(
                COMMUNITY_PROFILES
                    .iter()
                    .find(|(key, _, _)| key == id)
                    .map(|(_, label, _)| *label)
                    .unwrap_or("Community profile"),
            )
        }
    }

    fn settings_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.snapshot;
        let locked = self.busy || self.service_failed || !self.loaded;
        let community = self.community_name();
        let review = community.is_some() || s.suspension.is_some();
        let profile_hint = if let Some(name) = community {
            format!("“{name}” is active. Review the Mac layout in Profiles to replace it.")
        } else if s.suspension.is_some() {
            "Review the selected Karabiner profile before resuming automatic layout.".into()
        } else {
            "Switch with the KB65HE connection. Pausing keeps current mappings. Mouse buttons work independently.".into()
        };
        div().flex().flex_col().gap_2().child(section("Startup and layout", IconName::Settings))
            .child(row("Launch at login", Switch::new("login-toggle").accessibility_label("Launch at login").checked(self.snapshot.login == native::LoginStatus::Enabled).disabled(locked || s.login == native::LoginStatus::Unavailable)
                .on_change(cx.listener(|this,enabled,_,cx| this.send(Command::SetLogin(*enabled), "Updating login startup",cx))).into_any_element()))
            .when(s.login==native::LoginStatus::Unavailable,|d|d.child(div().text_color(rgb(WARN)).child("Login items are unavailable.")))
            .when(self.snapshot.login == native::LoginStatus::RequiresApproval, |d| d.child(Button::new("login-settings").label("Open Login Items").icon(IconName::ExternalLink)
                .on_click(|_,_,_| { let _=native::open_url("x-apple.systempreferences:com.apple.LoginItems-Settings.extension"); })))
            .child(row("Automatic Mac layout",if review {
                Button::new("review-profiles").label("Review profiles").icon(IconName::Layers).on_click(cx.listener(|this,_,_,cx|this.navigate(Page::Profiles,cx))).into_any_element()
            } else {
                Switch::new("automatic-toggle").accessibility_label("Automatic Mac layout").checked(s.state.automatic)
                    .disabled(locked || !s.karabiner_installed || s.selected_target.is_none())
                    .on_change(cx.listener(|this,enabled,_,cx| this.send(Command::SetAutomatic(*enabled), "Updating automatic layout",cx))).into_any_element()
            }))
            .child(div().text_color(rgb(MUTED)).text_sm().child(profile_hint))
            .child(div().mt_1().border_t_1().border_color(rgb(LINE)).pt_1().child(section("Karabiner", IconName::Keyboard)))
            .child(row("Karabiner-Elements",badge(if self.snapshot.karabiner_installed {"Installed"} else {"Missing"},if self.snapshot.karabiner_installed {ACCENT} else {WARN})))
            .child(row("Keyboard driver",badge(self.snapshot.keyboard_driver.title(),if self.snapshot.keyboard_driver == native::KeyboardDriverStatus::Active {ACCENT} else {WARN})))

            .child(div().flex().gap_3().child(Button::new("karabiner-settings")
                .label(if s.karabiner_installed {"Karabiner settings"} else {"Get Karabiner-Elements"}).icon(IconName::ExternalLink)
                .on_click(cx.listener(|this,_,_,cx| {
                    let result=if this.snapshot.karabiner_installed {native::open_path(std::path::Path::new("/Applications/Karabiner-Elements.app"))}else{native::open_url("https://karabiner-elements.pqrs.org/")};
                    if result.is_err(){this.error=Some("Could not open Karabiner. Check its installation or your default browser.".into());cx.notify();}
                })))
                .when(s.karabiner_installed && !s.preview, |d|d.child(Button::new("open-config").label("Configuration folder").icon(IconName::Folder)
                    .on_click(cx.listener(|this,_,_,cx| {if native::home().and_then(|home|native::open_path(&home.join(".config/karabiner"))).is_err(){this.error=Some("No Karabiner folder found. Open Karabiner once to set it up.".into());cx.notify();}})))))
            .child(div().border_t_1().border_color(rgb(LINE)).pt_1().child(section("Privacy",IconName::Shield)))
            .child(div().text_color(rgb(MUTED)).child("Layouts stay on this Mac. The input test never saves text. Release checks and community downloads contact GitHub only on request."))
            .child(div().pt_3().child(Button::new("open-updates").label("Firmware and device software").icon(IconName::Cpu)
                .on_click(cx.listener(|this,_,_,cx|this.navigate(Page::Firmware,cx))))).into_any_element()
    }
}

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.clear_layout_name) {
            self.layout_name
                .update(cx, |field, cx| field.set_value("", window, cx));
        }
        let detail = match self.page {
            Page::Devices => self.devices_page(f32::from(window.viewport_size().height), cx),
            Page::Keyboard => self.keyboard_page(cx),
            Page::Mouse => self.mouse_page(cx),
            Page::Lighting => self.lighting_page(cx),
            Page::Profiles => self.profiles_page(cx),
            Page::Diagnostics => self.diagnostics_page(window, cx),
            Page::Firmware => self.firmware_page(cx),
            Page::Settings => self.settings_page(cx),
        };
        div()
            .flex()
            .size_full()
            .bg(rgb(BASE))
            .text_color(rgb(TEXT))
            .text_sm()
            .font_family(".AppleSystemUIFont")
            .child(self.sidebar(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(self.header(cx))
                    .when_some(self.snapshot.suspension.clone(), |d, message| {
                        d.child(
                            div()
                                .px_7()
                                .py_3()
                                .bg(rgb(0x463421))
                                .text_color(rgb(WARN))
                                .child(message),
                        )
                    })
                    .when_some(self.error.clone(), |d, message| {
                        d.child(
                            div()
                                .px_7()
                                .py_3()
                                .flex()
                                .gap_4()
                                .items_start()
                                .bg(rgb(0x482736))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(rgb(ERROR))
                                        .child(message),
                                )
                                .child(
                                    Button::new("dismiss-error")
                                        .ghost()
                                        .icon(IconName::X)
                                        .accessibility_label("Dismiss error")
                                        .tooltip("Dismiss error")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.error = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                    })
                    .child(
                        div()
                            .id("workspace-scroll")
                            .relative()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .flex_1()
                            .min_h_0()
                            .child(
                                div()
                                    .px_7()
                                    .py_5()
                                    .max_w(px(1180.))
                                    .w_full()
                                    .mx_auto()
                                    .child(detail),
                            )
                            .vertical_scrollbar(&self.scroll)
                            .test_support(),
                    )
                    .child(
                        div()
                            .h(px(38.))
                            .flex_shrink_0()
                            .px_7()
                            .flex()
                            .gap_3()
                            .items_center()
                            .border_t_1()
                            .border_color(rgb(LINE))
                            .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(rgb(
                                if self.service_failed || self.error.is_some() {
                                    ERROR
                                } else if self.busy {
                                    WARN
                                } else {
                                    ACCENT
                                },
                            )))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child(if self.service_failed {"Device service stopped. Restart Tactpair and read the device before retrying.".to_string()}else{self.status.clone()}),
                            )
                            .child(div().text_xs().text_color(rgb(MUTED)).child(
                                if self.snapshot.preview {
                                    if self.snapshot.device_preview { "Live readings · Edits are simulated" } else { "Simulated devices · Session only" }
                                } else {
                                    ""
                                },
                            )),
                    ),
            )
    }
}

fn title(name: &str, subtitle: &str) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_2xl()
                .font_weight(FontWeight::SEMIBOLD)
                .child(name.to_owned()),
        )
        .child(div().text_color(rgb(MUTED)).child(subtitle.to_owned()))
        .into_any_element()
}
fn section(name: &str, icon: IconName) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .pt_2()
        .child(Icon::new(icon).size_4().text_color(rgb(ACCENT)))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(name.to_owned()),
        )
        .into_any_element()
}
fn row(label: &str, control: AnyElement) -> AnyElement {
    div()
        .w_full()
        .min_h(px(44.))
        .flex()
        .items_center()
        .justify_between()
        .gap_5()
        .child(div().flex_1().min_w_0().child(label.to_owned()))
        .child(control)
        .into_any_element()
}
fn badge(label: &str, color: u32) -> AnyElement {
    div()
        .text_xs()
        .px_3()
        .py_1()
        .rounded(px(4.))
        .bg(rgb(SURFACE))
        .text_color(rgb(color))
        .child(label.to_owned())
        .into_any_element()
}
fn connection(label: &str, connected: bool) -> AnyElement {
    div()
        .flex()
        .gap_2()
        .items_center()
        .child(
            div()
                .w(px(6.))
                .h(px(6.))
                .rounded_full()
                .bg(rgb(if connected { GOOD } else { MUTED })),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(MUTED))
                .child(if label.is_empty() {
                    if connected {
                        "Connected".into()
                    } else {
                        "Disconnected".into()
                    }
                } else {
                    label.to_owned()
                }),
        )
        .into_any_element()
}
fn metric(label: &str, value: &str) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_xs()
                .text_color(rgb(MUTED))
                .child(label.to_owned()),
        )
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(value.to_owned()),
        )
        .into_any_element()
}
fn mouse_action_title(action: MouseButtonAction) -> &'static str {
    match action {
        MouseButtonAction::Unchanged => "Unchanged",
        MouseButtonAction::BrowserBack => "Back",
        MouseButtonAction::BrowserForward => "Forward",
        MouseButtonAction::DesktopLeft => "Space left",
        MouseButtonAction::DesktopRight => "Space right",
        MouseButtonAction::MissionControl => "Mission Control",
        MouseButtonAction::Copy => "Copy",
        MouseButtonAction::Paste => "Paste",
    }
}

pub const COMMUNITY_PROFILES: &[(&str, &str, &str)] = &[
    (
        "keychron-k6-shortcuts",
        "K6 Shortcuts",
        "keychron-k6-shortcuts.json",
    ),
    (
        "keychron-k6-better-escape",
        "K6 Better Escape",
        "keychron_k6_better_escape.json",
    ),
    (
        "keychron-k6-escape-mods",
        "K6 Escape Mods",
        "keychron_k6_escapemods.json",
    ),
    (
        "keychron-k6-page-keys",
        "K6 Page Keys",
        "keychron_k6_remap_page_down_page_up.json",
    ),
    (
        "keychron-k6-hyper",
        "K6 Escape / Caps Hyper",
        "keychron_k6_useful_escape_caps_lock.json",
    ),
    (
        "keychron-k6-spanish",
        "K6 Spanish",
        "keychron-k6-spanish-accents.json",
    ),
    (
        "keychron-k6-es-latam",
        "K6 es-Latam",
        "keychron-k6-es-latam.json",
    ),
    (
        "keychron-k6-pro",
        "K6 Pro Remaps",
        "duhl-k6-pro-remaps.json",
    ),
];

#[cfg(test)]
mod deadline_tests {
    use super::command_overdue;
    use std::time::Duration;
    #[test]
    fn service_deadline_is_bounded_but_allows_network_validation() {
        assert!(!command_overdue(Duration::from_secs(29)));
        assert!(command_overdue(Duration::from_secs(30)));
        assert!(command_overdue(Duration::from_secs(300)));
    }
}
