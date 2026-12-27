use crate::{
    config::{self, KeyboardSettings, MouseSettings, Settings, StudioState},
    hid,
    karabiner::Karabiner,
    native,
    packets::{LightingConfig, RgbMode},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

#[derive(Clone, Debug, Default)]
pub struct EngineSnapshot {
    pub state: StudioState,
    pub profile_name: String,
    pub selected_target: Option<String>,
    pub keyboard_active: bool,
    pub mouse_active: bool,
    pub suspension: Option<String>,
    pub interfaces: Vec<hid::Interface>,
    pub mouse: Option<hid::MouseSettings>,
    pub mouse_error: Option<String>,
    pub login: native::LoginStatus,
    pub karabiner_installed: bool,
    pub keyboard_driver: native::KeyboardDriverStatus,
    pub preview: bool,
    pub device_preview: bool,
    pub keyboard_release: Option<String>,
}

impl EngineSnapshot {
    pub fn keyboard_connected(&self) -> bool {
        self.interfaces
            .iter()
            .any(|i| i.vendor_id == 13159 && i.product_id == 20517)
    }
    pub fn mouse_connected(&self) -> bool {
        self.interfaces.iter().any(|i| {
            i.vendor_id == hid::GLORIOUS_VENDOR_ID
                && matches!(
                    i.product_id,
                    hid::GLORIOUS_CABLE_ID | hid::GLORIOUS_RECEIVER_ID
                )
        })
    }
    pub fn mouse_endpoint(&self) -> Option<u64> {
        hid::preferred_mouse_interface(&self.interfaces).map(|device| device.registry_id)
    }
    pub fn mouse_target(&self) -> Option<(u64, u8)> {
        Some((self.mouse_endpoint()?, self.mouse.as_ref()?.active_profile))
    }
    pub fn mouse_writable(&self) -> bool {
        hid::preferred_mouse_interface(&self.interfaces).is_some()
            && self.mouse.is_some()
            && self.mouse_error.is_none()
    }
}

pub enum Command {
    CheckKeyboardFirmware,
    Refresh,
    ReadMouse,
    ApplyKeyboard(KeyboardSettings),
    ApplyMouse(MouseSettings),
    Debounce(Option<(u64, u8)>, u8),
    Lighting(Option<(u64, u8)>, LightingConfig),
    SaveLighting(LightingConfig),
    ActivateNative(Settings),
    RemoveMappings,
    EditLayout {
        name: String,
        layout: config::Layout,
        delete: bool,
    },
    Community {
        id: String,
        title: String,
        file: String,
    },
    SetLogin(bool),
    SetAutomatic(bool),
}
pub enum Event {
    Snapshot(Box<EngineSnapshot>),
    Complete {
        snapshot: Box<EngineSnapshot>,
        message: String,
    },
    Error(String),
}
pub struct EngineHandle {
    pub commands: Sender<(Command, Option<String>)>,
    pub events: Receiver<Event>,
}

struct Engine {
    mappings: Karabiner,
    snapshot: EngineSnapshot,
    preview: bool,
}

impl EngineHandle {
    pub fn start(home: PathBuf, preview: bool) -> Self {
        Self::launch(home, preview, false)
    }
    /// Read the connected devices on demand. All edits remain in memory.
    pub fn device_preview(home: PathBuf) -> Self {
        Self::launch(home, true, true)
    }
    fn launch(home: PathBuf, preview: bool, device_preview: bool) -> Self {
        let (commands, requests) = mpsc::channel::<(Command, Option<String>)>();
        let (responses, events) = mpsc::channel();
        thread::Builder::new()
            .name("peripheral-io".into())
            .spawn(move || {
                let state_path = home.join(config::STATE_RELATIVE_PATH);
                let mut engine = Engine {
                    mappings: Karabiner::new(
                        home.join(".config/karabiner/karabiner.json"),
                        state_path,
                    ),
                    snapshot: EngineSnapshot {
                        preview,
                        device_preview,
                        ..Default::default()
                    },
                    preview,
                };
                if preview && !device_preview {
                    engine.snapshot = preview_snapshot();
                } else if let Err(error) = engine.refresh(!preview) {
                    let _ = responses.send(Event::Error(format!("{error:#}")));
                }
                let _ = responses.send(Event::Snapshot(Box::new(engine.snapshot.clone())));
                loop {
                    match requests.recv_timeout(Duration::from_secs(5)) {
                        Ok((command, target)) => {
                            let hardware_write =
                                matches!(command, Command::Debounce(..) | Command::Lighting(..));
                            match engine.execute(command, target.as_deref()) {
                                Ok(message) => {
                                    if responses
                                        .send(Event::Complete {
                                            snapshot: Box::new(engine.snapshot.clone()),
                                            message,
                                        })
                                        .is_err()
                                    {
                                        break;
                                    }
                                }
                                Err(error) => {
                                    if hardware_write {
                                        engine.snapshot.mouse_error = Some(format!("{error:#}"));
                                    }
                                    // Refresh on failure without another write or a stale success indication.
                                    let _ = engine.refresh(false);
                                    let _ = responses
                                        .send(Event::Snapshot(Box::new(engine.snapshot.clone())));
                                    if responses.send(Event::Error(format!("{error:#}"))).is_err() {
                                        break;
                                    }
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) if !preview => {
                            if let Err(error) = engine.refresh(true)
                                && responses.send(Event::Error(format!("{error:#}"))).is_err()
                            {
                                break;
                            }
                            if responses
                                .send(Event::Snapshot(Box::new(engine.snapshot.clone())))
                                .is_err()
                            {
                                break;
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .expect("Start the peripheral worker");
        Self { commands, events }
    }
}

impl Engine {
    fn refresh(&mut self, reconcile: bool) -> Result<()> {
        if self.preview && !self.snapshot.device_preview {
            return Ok(());
        }
        let previous_target = self.snapshot.mouse_endpoint();
        self.snapshot.interfaces = hid::enumerate()?;
        // The list is limited to supported devices; no input events are collected.
        self.snapshot.interfaces.retain(|i| {
            (i.vendor_id == 13159 && i.product_id == 20517)
                || i.vendor_id == hid::GLORIOUS_VENDOR_ID
        });
        let keep_preview = self.snapshot.device_preview && self.snapshot.selected_target.is_some();
        if !keep_preview {
            self.snapshot.login = native::login_status();
        }
        self.snapshot.karabiner_installed = PathBuf::from(
            "/Library/Application Support/org.pqrs/Karabiner-Elements/bin/karabiner_cli",
        )
        .exists();
        self.snapshot.keyboard_driver = native::keyboard_driver_status();
        if !self.snapshot.mouse_connected() {
            self.snapshot.mouse = None;
            self.snapshot.mouse_error = None;
        } else if previous_target != self.snapshot.mouse_endpoint() {
            self.read_mouse();
        }
        // Refreshing a live preview may update hardware, never discard in-memory edits.
        if keep_preview {
            return Ok(());
        }
        // A clean installation must not adopt a pre-existing keyboard profile
        // until a user has saved Tactpair state. Recover interrupted writes first.
        let has_state = self.mappings.state_path.exists()
            || self
                .mappings
                .state_path
                .with_extension("transaction.json")
                .exists();
        let mappings = if reconcile && !self.preview && has_state {
            self.mappings.reconcile(
                self.snapshot.keyboard_connected(),
                self.snapshot.mouse_connected(),
            )?
        } else {
            self.mappings.snapshot_with_connections(
                self.snapshot.keyboard_connected(),
                self.snapshot.mouse_connected(),
            )?
        };
        self.snapshot.selected_target = mappings.selected_target;
        self.snapshot.state = mappings.state;
        self.snapshot.profile_name = mappings
            .selected_profile_name
            .unwrap_or_else(|| "No selected profile".into());
        self.snapshot.keyboard_active = mappings.keyboard_layer_active
            && self.snapshot.karabiner_installed
            && self.snapshot.keyboard_driver == native::KeyboardDriverStatus::Active;
        self.snapshot.mouse_active = mappings.mouse_layer_active
            && self.snapshot.karabiner_installed
            && self.snapshot.keyboard_driver == native::KeyboardDriverStatus::Active;
        self.snapshot.suspension = mappings.sync_suspension_reason;
        Ok(())
    }
    fn read_mouse(&mut self) {
        match self
            .snapshot
            .mouse_endpoint()
            .context("No supported mouse interface.")
            .and_then(hid::read_mouse_from)
        {
            Ok(settings) => {
                self.snapshot.mouse = Some(settings);
                self.snapshot.mouse_error = None;
            }
            Err(error) => {
                self.snapshot.mouse = None;
                self.snapshot.mouse_error = Some(format!("{error:#}"));
            }
        }
    }
    fn checked_target(&self, target: Option<(u64, u8)>) -> Result<(u64, u8)> {
        ensure!(
            self.snapshot.mouse_writable() && self.snapshot.mouse_target() == target,
            "The mouse or profile changed. Read the mouse again before applying."
        );
        target.context("Read the mouse before applying changes.")
    }

    fn execute(&mut self, command: Command, target: Option<&str>) -> Result<String> {
        let reviewed = || target.context("Refresh the Karabiner profile before applying changes.");
        if matches!(command, Command::SetAutomatic(true)) {
            ensure!(
                self.snapshot.state.applied_profile_id == config::NATIVE_PROFILE_ID
                    && self.snapshot.suspension.is_none(),
                "Review the selected profile in Profiles before enabling automatic layout."
            );
        }
        if let Command::Debounce(target, _) | Command::Lighting(target, _) = &command {
            self.checked_target(*target)?;
        }
        if matches!(command, Command::CheckKeyboardFirmware) {
            self.snapshot.keyboard_release = None;
            let version = if self.preview && !self.snapshot.device_preview {
                "3.28".to_string()
            } else {
                crate::firmware::latest_keyboard()?
            };
            self.snapshot.keyboard_release = Some(version);
            return Ok(if self.preview && !self.snapshot.device_preview {
                "Sample release loaded"
            } else {
                "Endgame Gear release checked"
            }
            .into());
        }
        if self.preview {
            if self.snapshot.device_preview
                && matches!(command, Command::Refresh | Command::ReadMouse)
            {
                let previous = self.snapshot.mouse_endpoint();
                self.refresh(false)?;
                if previous.is_some() && previous == self.snapshot.mouse_endpoint() {
                    self.read_mouse();
                }
                if matches!(command, Command::ReadMouse) {
                    ensure!(
                        self.snapshot.mouse_writable(),
                        "Cannot read the mouse. Connect it by USB and try again."
                    );
                }
                return Ok("Live device data refreshed. Preview changes stay local.".into());
            }
            return self.execute_preview(command);
        }
        let message = match command {
            Command::CheckKeyboardFirmware => unreachable!(),
            Command::Refresh => {
                let previous_target = self.snapshot.mouse_endpoint();
                self.refresh(false)?;
                if self.snapshot.mouse_connected()
                    && previous_target == self.snapshot.mouse_endpoint()
                {
                    self.read_mouse();
                }
                if self.snapshot.mouse_connected() && self.snapshot.mouse_error.is_some() {
                    return Ok("Devices refreshed. Could not read the mouse.".into());
                }
                return Ok("Devices refreshed".into());
            }
            Command::ReadMouse => {
                self.read_mouse();
                ensure!(
                    self.snapshot.mouse.is_some(),
                    "{}",
                    self.snapshot
                        .mouse_error
                        .as_deref()
                        .unwrap_or("Mouse not connected")
                );
                "Mouse settings read from the device".into()
            }
            Command::ApplyKeyboard(settings) => {
                native::lint_rules(&crate::karabiner::keyboard_rules(&settings))?;
                self.mappings.apply_keyboard_checked(
                    &settings,
                    self.snapshot.keyboard_connected(),
                    reviewed()?,
                )?;
                "Keyboard mappings applied".into()
            }
            Command::ApplyMouse(settings) => {
                native::lint_rules(&crate::karabiner::mouse_rules(&settings))?;
                self.mappings.apply_mouse_checked(
                    &settings,
                    self.snapshot.mouse_connected(),
                    reviewed()?,
                )?;
                "Mouse mappings applied".into()
            }
            Command::ActivateNative(settings) => {
                let mut rules = crate::karabiner::keyboard_rules(&settings.keyboard);
                rules.extend(crate::karabiner::mouse_rules(&settings.mouse));
                native::lint_rules(&rules)?;
                self.mappings.activate_native_checked(
                    &settings.keyboard,
                    &settings.mouse,
                    self.snapshot.keyboard_connected(),
                    self.snapshot.mouse_connected(),
                    reviewed()?,
                )?;
                "Mac Layout profile activated".into()
            }
            Command::EditLayout {
                name,
                layout,
                delete,
            } => {
                self.mappings.edit_layout(&name, &layout, delete)?;
                if delete {
                    "Layout deleted"
                } else {
                    "Layout saved on this Mac"
                }
                .into()
            }
            Command::RemoveMappings => {
                self.mappings.remove()?;
                "Managed mappings removed; automatic layout paused".into()
            }
            Command::SetAutomatic(enabled) => {
                self.mappings.set_automatic_checked(
                    enabled,
                    self.snapshot.keyboard_connected(),
                    self.snapshot.mouse_connected(),
                    reviewed()?,
                )?;
                if enabled {
                    "Automatic layout enabled"
                } else {
                    "Automatic layout paused"
                }
                .into()
            }
            Command::Community { id, title, file } => {
                let document = native::download_profile(&file)?;
                crate::karabiner::validate_community(&document)?;
                native::lint_rules(
                    document["rules"]
                        .as_array()
                        .context("Missing community rules")?,
                )?;
                self.mappings
                    .activate_community_checked(&id, &title, &document, reviewed()?)?;
                format!("{title} activated")
            }
            Command::SetLogin(enabled) => {
                self.snapshot.login = native::set_login(enabled)?;
                format!("Start at login: {}", self.snapshot.login.title())
            }
            Command::Debounce(target, value) => {
                let settings = hid::apply_debounce_to(target.context("Missing target")?, value)?;
                self.snapshot.mouse = Some(settings);
                self.snapshot.mouse_error = None;
                self.mappings
                    .save_hardware(&json!({"debounce":value}))
                    .context(
                        "The device verified the debounce write, but saving local settings failed",
                    )?;
                format!("Debounce verified: {value} ms")
            }
            Command::Lighting(target, settings) => {
                let profile = hid::apply_lighting_to(target.context("Missing target")?, &settings)?;
                self.mappings
                    .save_hardware(&lighting_patch(&settings))
                    .context(
                        "Lighting was sent to the device, but saving the local draft failed",
                    )?;
                format!("Lighting sent to profile {profile}; visual confirmation required")
            }
            Command::SaveLighting(settings) => {
                self.mappings.save_hardware(&lighting_patch(&settings))?;
                "Lighting draft saved locally; device unchanged".into()
            }
        };
        self.refresh(false)?;
        Ok(message)
    }
    fn execute_preview(&mut self, command: Command) -> Result<String> {
        let status = match &command {
            Command::Refresh | Command::ReadMouse => "Simulated devices refreshed",
            Command::Debounce(..) => "Preview debounce applied to the simulated mouse",
            Command::EditLayout { delete: false, .. } => "Layout saved for this preview session",
            Command::EditLayout { delete: true, .. } => "Layout deleted from this preview",
            Command::Lighting(..) => "Lighting preview updated",
            Command::SaveLighting(_) => "Lighting saved for this preview session",
            _ => "Preview updated",
        };
        if matches!(
            command,
            Command::ApplyMouse(_) | Command::ActivateNative(_) | Command::SetAutomatic(true)
        ) {
            let mouse = match &command {
                Command::ApplyMouse(m) => m,
                Command::ActivateNative(s) => &s.mouse,
                _ => &self.snapshot.state.applied_mouse,
            };
            self.snapshot.mouse_active = !crate::karabiner::mouse_rules(mouse).is_empty();
        }
        match command {
            Command::ApplyKeyboard(settings) => {
                self.snapshot.keyboard_active = true;
                self.snapshot.state.keyboard_layer_enabled = true;
                self.snapshot.state.applied_keyboard = settings.clone();
                self.snapshot.state.settings.keyboard = settings;
            }
            Command::ApplyMouse(settings) => {
                self.snapshot.state.applied_mouse = settings.clone();
                self.snapshot.state.settings.mouse = settings;
            }
            Command::ActivateNative(settings) => {
                self.snapshot.state.automatic = true;
                self.snapshot.state.selected_profile_id = config::NATIVE_PROFILE_ID.into();
                self.snapshot.state.applied_profile_id = config::NATIVE_PROFILE_ID.into();
                self.snapshot.state.keyboard_layer_enabled = true;
                self.snapshot.state.settings.keyboard = settings.keyboard.clone();
                self.snapshot.state.settings.mouse = settings.mouse.clone();
                self.snapshot.state.applied_keyboard = settings.keyboard;
                self.snapshot.state.applied_mouse = settings.mouse;
                self.snapshot.keyboard_active = true;
            }
            Command::EditLayout {
                name,
                layout,
                delete,
            } => {
                self.snapshot.state.edit_layout(&name, &layout, delete)?;
            }
            Command::RemoveMappings => {
                self.snapshot.state.applied_profile_id = config::NATIVE_PROFILE_ID.into();
                self.snapshot.state.selected_profile_id = config::NATIVE_PROFILE_ID.into();
                self.snapshot.state.keyboard_layer_enabled = false;
                self.snapshot.keyboard_active = false;
                self.snapshot.mouse_active = false;
                self.snapshot.state.automatic = false;
            }
            Command::SetAutomatic(enabled) => {
                self.snapshot.state.automatic = enabled;
                if enabled {
                    self.snapshot.state.applied_profile_id = config::NATIVE_PROFILE_ID.into();
                    self.snapshot.keyboard_active = true;
                    self.snapshot.state.keyboard_layer_enabled = true;
                }
            }
            Command::SetLogin(enabled) => {
                self.snapshot.login = if enabled {
                    native::LoginStatus::Enabled
                } else {
                    native::LoginStatus::Disabled
                }
            }
            Command::Debounce(_, value) => {
                ensure!((4..=16).contains(&value), "Debounce out of range");
                self.snapshot
                    .mouse
                    .as_mut()
                    .context("No preview mouse")?
                    .debounce_ms = value;
            }
            Command::SaveLighting(settings) | Command::Lighting(_, settings) => {
                let patch = lighting_patch(&settings);
                for (key, value) in patch.as_object().unwrap() {
                    self.snapshot.state.settings.hardware[key] = value.clone();
                }
            }
            Command::Community { id, .. } => {
                self.snapshot.state.selected_profile_id = id.clone();
                self.snapshot.state.applied_profile_id = id;
                self.snapshot.state.keyboard_layer_enabled = false;
                self.snapshot.keyboard_active = false;
                self.snapshot.mouse_active = false;
            }
            Command::Refresh | Command::ReadMouse | Command::CheckKeyboardFirmware => {}
        }
        Ok(status.into())
    }
}

pub fn lighting_patch(settings: &LightingConfig) -> Value {
    let mode = match settings.mode {
        RgbMode::Off => "off",
        RgbMode::Static => "staticColor",
        RgbMode::Breathing => "breathing",
        RgbMode::Spectrum => "spectrum",
        RgbMode::Rainbow => "rainbow",
        RgbMode::Tail => "tail",
        RgbMode::Rave => "rave",
        RgbMode::Wave => "wave",
    };
    json!({"rgbMode":mode,"rgbSpeed":settings.speed,"brightness":settings.brightness,"red":settings.red,"green":settings.green,"blue":settings.blue})
}

pub fn lighting_from_hardware(value: &Value) -> LightingConfig {
    let bounded = |key: &str, default: u8, max: u8| {
        value[key]
            .as_u64()
            .unwrap_or(default as u64)
            .min(max as u64) as u8
    };
    LightingConfig {
        mode: match value["rgbMode"].as_str() {
            Some("off") => RgbMode::Off,
            Some("staticColor" | "static") => RgbMode::Static,
            Some("breathing") => RgbMode::Breathing,
            Some("rainbow") => RgbMode::Rainbow,
            Some("tail") => RgbMode::Tail,
            Some("rave") => RgbMode::Rave,
            Some("wave") => RgbMode::Wave,
            _ => RgbMode::Spectrum,
        },
        speed: bounded("rgbSpeed", 13, 20).max(1),
        brightness: bounded("brightness", 80, 100),
        red: bounded("red", 73, 255),
        green: bounded("green", 221, 255),
        blue: bounded("blue", 97, 255),
    }
}

fn preview_snapshot() -> EngineSnapshot {
    let state = StudioState {
        keyboard_layer_enabled: true,
        ..Default::default()
    };
    let interface =
        |vendor_id, product_id, product: &str, usage_page, usage, feature_size| hid::Interface {
            manufacturer: product.split(' ').next().unwrap().into(),
            product: product.into(),
            vendor_id,
            product_id,
            usage_page,
            usage,
            input_size: 8,
            output_size: 0,
            feature_size,
            registry_id: 1,
            transport: "USB".into(),
        };
    EngineSnapshot {
        state,
        profile_name: "Default profile".into(),
        selected_target: Some("preview".into()),
        keyboard_active: true,
        mouse_active: false,
        suspension: None,
        interfaces: vec![
            interface(13159, 20517, "Endgame Gear KB65HE", 1, 6, 0),
            interface(9610, 8212, "Glorious Model D- Wireless", 65535, 0, 64),
        ],
        mouse: Some(hid::MouseSettings {
            active_profile: 1,
            debounce_ms: 10,
            battery_percent: Some(100),
            firmware: "0.3.8.1".into(),
        }),
        mouse_error: None,
        login: native::LoginStatus::Enabled,
        karabiner_installed: true,
        keyboard_driver: native::KeyboardDriverStatus::Active,
        preview: true,
        device_preview: false,
        keyboard_release: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lighting_roundtrip_preserves_every_mode() {
        for mode in RgbMode::ALL {
            let config = LightingConfig {
                mode,
                ..Default::default()
            };
            assert_eq!(lighting_from_hardware(&lighting_patch(&config)), config);
        }
    }
    #[test]
    fn lighting_bounds_untrusted_migration() {
        let config = lighting_from_hardware(&json!({"rgbSpeed":999,"brightness":999,"red":999}));
        assert_eq!(config.speed, 20);
        assert_eq!(config.brightness, 100);
        assert_eq!(config.red, 255);
    }
    #[test]
    fn device_preview_routes_all_edits_to_memory() {
        let root = tempfile::tempdir().unwrap();
        let mut e = Engine {
            preview: true,
            snapshot: preview_snapshot(),
            mappings: Karabiner::new(
                root.path().join("karabiner.json"),
                root.path().join("studio-v4.json"),
            ),
        };
        e.snapshot.device_preview = true;
        let target = e.snapshot.mouse_target();
        e.execute(Command::Debounce(target, 9), None).unwrap();
        assert_eq!(e.snapshot.mouse.as_ref().unwrap().debounce_ms, 9);
        e.execute(Command::SetLogin(false), None).unwrap();
        e.execute(Command::SetAutomatic(false), None).unwrap();
        e.execute(Command::ApplyMouse(MouseSettings::default()), None)
            .unwrap();
        e.execute(Command::ApplyKeyboard(KeyboardSettings::default()), None)
            .unwrap();
        e.execute(Command::SaveLighting(LightingConfig::default()), None)
            .unwrap();
        e.execute(Command::RemoveMappings, None).unwrap();
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    }
    #[test]
    fn preview_does_not_touch_user_files() {
        let home = tempfile::tempdir().unwrap();
        let engine = EngineHandle::start(home.path().into(), true);
        assert!(matches!(
            engine.events.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::Snapshot(_)
        ));
        engine
            .commands
            .send((Command::Debounce(Some((1, 1)), 8), None))
            .unwrap();
        assert!(matches!(
            engine.events.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::Complete { .. }
        ));
        assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 0);
    }
    #[test]
    fn hardware_apply_requires_the_exact_interface_and_successful_read() {
        let mut snapshot = preview_snapshot();
        assert!(snapshot.mouse_writable());
        snapshot.mouse_error = Some("Access denied".into());
        assert!(!snapshot.mouse_writable());
        snapshot.mouse_error = None;
        snapshot.mouse = None;
        assert!(!snapshot.mouse_writable());
        snapshot = preview_snapshot();
        snapshot.interfaces[1].feature_size = 63;
        assert!(!snapshot.mouse_writable());
    }
}
