//! Device-scoped Karabiner transactions. No HID, process execution, or network I/O.
use crate::config::{
    self, HomeEndAction, KeyboardSettings, MouseButtonAction, MouseIgnoreOwnership, MouseSettings,
    NATIVE_PROFILE_ID, NATIVE_PROFILE_NAME, PrintScreenAction, ProfileOwnership, Settings,
    StateLock, StudioState, SyncTarget,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub const KEYBOARD_VENDOR_ID: u64 = 13159;
pub const KEYBOARD_PRODUCT_ID: u64 = 20517;
pub const MOUSE_VENDOR_ID: u64 = 9610;
pub const MOUSE_PRODUCT_IDS: [u64; 2] = [8229, 8212];
pub const COMMUNITY_PROFILE_IDS: [&str; 8] = [
    "keychron-k6-shortcuts",
    "keychron-k6-better-escape",
    "keychron-k6-escape-mods",
    "keychron-k6-page-keys",
    "keychron-k6-hyper",
    "keychron-k6-spanish",
    "keychron-k6-es-latam",
    "keychron-k6-pro",
];
const MODIFIER_KEYS: [&str; 6] = [
    "left_option",
    "left_command",
    "right_option",
    "right_command",
    "application",
    "grave_accent_and_tilde",
];

#[derive(Debug, Clone)]
pub struct Karabiner {
    pub config_path: PathBuf,
    pub state_path: PathBuf,
}
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub state: StudioState,
    pub selected_profile_name: Option<String>,
    /// An opaque token for the exact profile presented for review, including its position.
    pub selected_target: Option<String>,
    pub managed_profile_installed: bool,
    pub keyboard_layer_active: bool,
    pub mouse_layer_active: bool,
    pub configuration_changed: bool,
    pub sync_suspension_reason: Option<String>,
}
impl Snapshot {
    fn with_connections(mut self, keyboard_connected: bool, mouse_connected: bool) -> Self {
        self.keyboard_layer_active &= keyboard_connected;
        self.mouse_layer_active &= mouse_connected;
        self
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Scope {
    All,
    Keyboard,
    Mouse,
}
struct Activation {
    id: String,
    name: String,
    rules: Vec<Value>,
    keyboard: Option<KeyboardSettings>,
}

impl Karabiner {
    pub fn new(config_path: impl Into<PathBuf>, state_path: impl Into<PathBuf>) -> Self {
        Self {
            config_path: config_path.into(),
            state_path: state_path.into(),
        }
    }
    pub fn snapshot(&self) -> Result<Snapshot> {
        let _lock = StateLock::existing_shared(&self.state_path)?;
        let configuration = read_configuration(&self.config_path)?;
        let state = self.load()?;
        snapshot(&configuration, state, false, None)
    }
    /// Physical activity needs caller-supplied discovery; snapshot() alone reports installed layers.
    pub fn snapshot_with_connections(
        &self,
        keyboard_connected: bool,
        mouse_connected: bool,
    ) -> Result<Snapshot> {
        Ok(self
            .snapshot()?
            .with_connections(keyboard_connected, mouse_connected))
    }
    fn load(&self) -> Result<StudioState> {
        config::load_state(
            &self.state_path,
            &self.config_path,
            config::infer_legacy_path(&self.state_path).as_deref(),
        )
    }
    fn begin(&self) -> Result<(StateLock, Value, StudioState)> {
        self.begin_for(None)
    }
    fn begin_for(&self, expected: Option<&str>) -> Result<(StateLock, Value, StudioState)> {
        let lock = StateLock::acquire(&self.state_path)?;
        let original = read_configuration(&self.config_path)?;
        if let Some(expected) = expected {
            let profiles = original["profiles"]
                .as_array()
                .map_or(&[][..], Vec::as_slice);
            ensure!(
                selected_target(profiles) == expected,
                "The selected Karabiner profile changed. Review it before applying changes."
            );
        }
        // Recovery only finalizes Studio state. commit() rechecks the original
        // configuration and state for external edits made while we hold the lock.
        recover_journal(&self.config_path, &self.state_path, true)?;
        let state = self.load()?;
        Ok((lock, original, state))
    }
    pub fn edit_layout(
        &self,
        name: &str,
        layout: &config::Layout,
        delete: bool,
    ) -> Result<Snapshot> {
        let (_lock, original, state) = self.begin()?;
        let mut next = state.clone();
        next.edit_layout(name, layout, delete)?;
        self.finish(&original, original.clone(), &state, next)
    }

    pub fn save_settings(&self, settings: Settings) -> Result<Snapshot> {
        let (_lock, original, state) = self.begin()?;
        let mut next = state.clone();
        next.settings = settings;
        let changed = self.commit(&original, &original, &state, &next)?;
        snapshot(&original, next, changed, None)
    }
    /// Merge only supplied hardware fields into the latest state, not stale UI drafts.
    pub fn save_hardware(&self, patch: &Value) -> Result<Snapshot> {
        let patch = patch
            .as_object()
            .context("Hardware settings patch must be an object")?;
        let (_lock, original, state) = self.begin()?;
        let mut next = state.clone();
        let hardware = next
            .settings
            .hardware
            .as_object_mut()
            .context("Stored hardware settings must be an object")?;
        for (key, value) in patch {
            hardware.insert(key.clone(), value.clone());
        }
        self.finish(&original, original.clone(), &state, next)
    }
    pub fn apply_keyboard(
        &self,
        draft: &KeyboardSettings,
        keyboard_connected: bool,
    ) -> Result<Snapshot> {
        self.apply_keyboard_for(draft, keyboard_connected, None)
    }
    pub fn apply_keyboard_checked(
        &self,
        draft: &KeyboardSettings,
        keyboard_connected: bool,
        expected: &str,
    ) -> Result<Snapshot> {
        self.apply_keyboard_for(draft, keyboard_connected, Some(expected))
    }
    fn apply_keyboard_for(
        &self,
        draft: &KeyboardSettings,
        keyboard_connected: bool,
        expected: Option<&str>,
    ) -> Result<Snapshot> {
        let (_lock, original, state) = self.begin_for(expected)?;
        ensure!(
            state.applied_profile_id == NATIVE_PROFILE_ID,
            "Activate the native Mac Layout profile before applying keyboard mappings"
        );
        let mut next = state.clone();
        next.applied_keyboard = draft.clone();
        next.settings.keyboard = draft.clone();
        next.keyboard_layer_enabled = true;
        next.selected_profile_id = NATIVE_PROFILE_ID.into();
        let active = native(draft, &state.applied_mouse, keyboard_connected, false);
        let configuration = write_profile(
            &original,
            &state,
            &mut next,
            Some(&active),
            Scope::Keyboard,
            false,
            false,
        )?;
        self.finish(&original, configuration, &state, next)
    }
    pub fn apply_mouse(&self, draft: &MouseSettings, mouse_connected: bool) -> Result<Snapshot> {
        self.apply_mouse_for(draft, mouse_connected, None)
    }
    pub fn apply_mouse_checked(
        &self,
        draft: &MouseSettings,
        mouse_connected: bool,
        expected: &str,
    ) -> Result<Snapshot> {
        self.apply_mouse_for(draft, mouse_connected, Some(expected))
    }
    fn apply_mouse_for(
        &self,
        draft: &MouseSettings,
        mouse_connected: bool,
        expected: Option<&str>,
    ) -> Result<Snapshot> {
        let (_lock, original, state) = self.begin_for(expected)?;
        ensure!(
            state.applied_profile_id == NATIVE_PROFILE_ID,
            "Activate the native Mac Layout profile before applying mouse mappings"
        );
        let mut next = state.clone();
        next.applied_mouse = draft.clone();
        next.settings.mouse = draft.clone();
        next.selected_profile_id = NATIVE_PROFILE_ID.into();
        let active = native(&state.applied_keyboard, draft, false, mouse_connected);
        let configuration = write_profile(
            &original,
            &state,
            &mut next,
            Some(&active),
            Scope::Mouse,
            false,
            false,
        )?;
        self.finish(&original, configuration, &state, next)
    }
    pub fn activate_native(
        &self,
        keyboard: &KeyboardSettings,
        mouse: &MouseSettings,
        keyboard_connected: bool,
        mouse_connected: bool,
    ) -> Result<Snapshot> {
        self.activate_native_for(keyboard, mouse, keyboard_connected, mouse_connected, None)
    }
    pub fn activate_native_checked(
        &self,
        keyboard: &KeyboardSettings,
        mouse: &MouseSettings,
        keyboard_connected: bool,
        mouse_connected: bool,
        expected: &str,
    ) -> Result<Snapshot> {
        self.activate_native_for(
            keyboard,
            mouse,
            keyboard_connected,
            mouse_connected,
            Some(expected),
        )
    }
    fn activate_native_for(
        &self,
        keyboard: &KeyboardSettings,
        mouse: &MouseSettings,
        keyboard_connected: bool,
        mouse_connected: bool,
        expected: Option<&str>,
    ) -> Result<Snapshot> {
        let (_lock, original, state) = self.begin_for(expected)?;
        let mut next = state.clone();
        next.applied_keyboard = keyboard.clone();
        next.applied_mouse = mouse.clone();
        next.settings.keyboard = keyboard.clone();
        next.settings.mouse = mouse.clone();
        next.applied_profile_id = NATIVE_PROFILE_ID.into();
        next.selected_profile_id = NATIVE_PROFILE_ID.into();
        next.keyboard_layer_enabled = true;
        next.automatic = true;
        let active = native(keyboard, mouse, keyboard_connected, mouse_connected);
        let configuration = write_profile(
            &original,
            &state,
            &mut next,
            Some(&active),
            Scope::All,
            false,
            false,
        )?;
        self.finish(&original, configuration, &state, next)
    }
    /// The caller supplies downloaded JSON. This module never downloads or executes it.
    pub fn activate_community(&self, id: &str, name: &str, document: &Value) -> Result<Snapshot> {
        self.activate_community_for(id, name, document, None)
    }
    pub fn activate_community_checked(
        &self,
        id: &str,
        name: &str,
        document: &Value,
        expected: &str,
    ) -> Result<Snapshot> {
        self.activate_community_for(id, name, document, Some(expected))
    }
    fn activate_community_for(
        &self,
        id: &str,
        name: &str,
        document: &Value,
        expected: Option<&str>,
    ) -> Result<Snapshot> {
        ensure!(
            COMMUNITY_PROFILE_IDS.contains(&id),
            "Unknown community profile ID"
        );
        validate_community(document)?;
        ensure!(
            !name.is_empty() && name.len() <= 256,
            "Invalid profile name"
        );
        let active = Activation {
            id: id.into(),
            name: document["title"].as_str().unwrap_or(name).into(),
            rules: document["rules"].as_array().unwrap().clone(),
            keyboard: None,
        };
        let (_lock, original, state) = self.begin_for(expected)?;
        let mut next = state.clone();
        next.applied_profile_id = id.into();
        next.selected_profile_id = id.into();
        next.keyboard_layer_enabled = false;
        let configuration = write_profile(
            &original,
            &state,
            &mut next,
            Some(&active),
            Scope::All,
            false,
            false,
        )?;
        self.finish(&original, configuration, &state, next)
    }
    pub fn set_automatic(
        &self,
        enabled: bool,
        keyboard_connected: bool,
        mouse_connected: bool,
    ) -> Result<Snapshot> {
        self.set_automatic_for(enabled, keyboard_connected, mouse_connected, None)
    }
    pub fn set_automatic_checked(
        &self,
        enabled: bool,
        keyboard_connected: bool,
        mouse_connected: bool,
        expected: &str,
    ) -> Result<Snapshot> {
        self.set_automatic_for(enabled, keyboard_connected, mouse_connected, Some(expected))
    }
    fn set_automatic_for(
        &self,
        enabled: bool,
        keyboard_connected: bool,
        mouse_connected: bool,
        expected: Option<&str>,
    ) -> Result<Snapshot> {
        let (_lock, original, state) = self.begin_for(expected)?;
        let mut next = state.clone();
        next.automatic = enabled;
        if !enabled {
            return self.finish(&original, original.clone(), &state, next);
        }
        next.applied_profile_id = NATIVE_PROFILE_ID.into();
        next.selected_profile_id = NATIVE_PROFILE_ID.into();
        next.keyboard_layer_enabled = true;
        let active = native(
            &state.applied_keyboard,
            &state.applied_mouse,
            keyboard_connected,
            mouse_connected,
        );
        let configuration = write_profile(
            &original,
            &state,
            &mut next,
            Some(&active),
            Scope::All,
            false,
            false,
        )?;
        self.finish(&original, configuration, &state, next)
    }
    pub fn reconcile(&self, keyboard_connected: bool, mouse_connected: bool) -> Result<Snapshot> {
        let (_lock, original, state) = self.begin()?;
        if state.applied_profile_id != NATIVE_PROFILE_ID
            || (!state.automatic && mouse_rules(&state.applied_mouse).is_empty())
        {
            return Ok(snapshot(&original, state, false, None)?
                .with_connections(keyboard_connected, mouse_connected));
        }
        let mut next = state.clone();
        let active = native(
            &state.applied_keyboard,
            &state.applied_mouse,
            state.automatic && keyboard_connected && state.keyboard_layer_enabled,
            mouse_connected,
        );
        let scope = if state.automatic {
            Scope::All
        } else {
            Scope::Mouse
        };
        let configuration = match write_profile(
            &original,
            &state,
            &mut next,
            Some(&active),
            scope,
            false,
            true,
        ) {
            Ok(configuration) => configuration,
            Err(error) => {
                return Ok(snapshot(&original, state, false, Some(error.to_string()))?
                    .with_connections(keyboard_connected, mouse_connected));
            }
        };
        Ok(self
            .finish(&original, configuration, &state, next)?
            .with_connections(keyboard_connected, mouse_connected))
    }
    pub fn remove(&self) -> Result<Snapshot> {
        let (_lock, original, state) = self.begin()?;
        // Persist the pause first so an ambiguous restore cannot be undone by monitoring.
        let mut paused = state.clone();
        paused.automatic = false;
        self.commit(&original, &original, &state, &paused)?;
        let mut next = paused.clone();
        next.keyboard_layer_enabled = false;
        next.applied_profile_id = NATIVE_PROFILE_ID.into();
        next.selected_profile_id = NATIVE_PROFILE_ID.into();
        next.sync_target = None;
        let configuration =
            write_profile(&original, &paused, &mut next, None, Scope::All, true, false)?;
        self.finish(&original, configuration, &paused, next)
    }
    fn finish(
        &self,
        original: &Value,
        configuration: Value,
        state: &StudioState,
        next: StudioState,
    ) -> Result<Snapshot> {
        let changed = self.commit(original, &configuration, state, &next)?;
        snapshot(&configuration, next, changed, None)
    }
    fn commit(
        &self,
        original: &Value,
        configuration: &Value,
        old: &StudioState,
        new: &StudioState,
    ) -> Result<bool> {
        let changed = original != configuration;
        if !changed && old == new {
            return Ok(false);
        }
        let config_before = read_optional(&self.config_path)?;
        ensure!(
            parse_config(config_before.as_deref())? == *original,
            "Karabiner configuration changed during the operation"
        );
        let state_before = read_optional(&self.state_path)?;
        if let Some(bytes) = &state_before {
            let latest = config::decode_state(bytes)?;
            ensure!(
                latest == *old,
                "Studio state changed during the operation; existing state preserved"
            );
        }
        // Only the private state file changes when saving a local draft or
        // hardware readback. Atomic replacement gives one durable commit point.
        // The two-file journal is required for changes to Karabiner itself.
        if !changed {
            ensure!(
                read_optional(&self.config_path)? == config_before,
                "Karabiner configuration changed before saving settings"
            );
            ensure!(
                read_optional(&self.state_path)? == state_before,
                "Studio state changed before saving settings"
            );
            config::atomic_json(&self.state_path, new)?;
            return Ok(false);
        }
        let journal = Journal {
            version: 1,
            old_hash: fingerprint(original),
            new_hash: fingerprint(configuration),
            old_config_bytes_hash: bytes_hash(config_before.as_deref()),
            new_config_bytes_hash: bytes_hash(Some(&serde_json::to_vec_pretty(configuration)?)),
            old_state_bytes_hash: bytes_hash(state_before.as_deref()),
            old_state: old.clone(),
            new_state: new.clone(),
        };
        ensure!(
            read_optional(&self.config_path)? == config_before,
            "Karabiner configuration changed before journaling"
        );
        config::atomic_json(&journal_path(&self.state_path), &journal)?;
        let result = (|| -> Result<()> {
            if let Some(bytes) = &config_before {
                let parent = self
                    .config_path
                    .parent()
                    .context("No configuration directory")?;
                let backup =
                    parent.join(format!("karabiner.json.endgame-backup-{}", Uuid::new_v4()));
                let mut file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&backup)?;
                if let Ok(metadata) = fs::metadata(&self.config_path) {
                    file.set_permissions(metadata.permissions())?;
                }
                file.write_all(bytes)?;
                file.sync_all()?;
                File::open(parent)?.sync_all()?;
            }
            ensure!(
                read_optional(&self.config_path)? == config_before,
                "Karabiner configuration changed before commit; recovery journal preserved"
            );
            ensure!(
                read_optional(&self.state_path)? == state_before,
                "Studio state changed before commit; recovery journal preserved"
            );
            config::atomic_json(&self.config_path, configuration)?;
            recover_journal(&self.config_path, &self.state_path, true)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = recover_journal(&self.config_path, &self.state_path, true);
        }
        result?;
        Ok(changed)
    }
}

#[derive(Serialize, Deserialize)]
struct Journal {
    version: u32,
    old_hash: String,
    new_hash: String,
    old_config_bytes_hash: Option<String>,
    new_config_bytes_hash: Option<String>,
    old_state_bytes_hash: Option<String>,
    old_state: StudioState,
    new_state: StudioState,
}
fn journal_path(state: &Path) -> PathBuf {
    state.with_extension("transaction.json")
}
fn read_optional(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(data) => Ok(Some(data)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn bytes_hash(bytes: Option<&[u8]>) -> Option<String> {
    bytes.map(|b| format!("{:x}", Sha256::digest(b)))
}
pub(crate) fn recover_journal(
    config_path: &Path,
    state_path: &Path,
    persist: bool,
) -> Result<Option<StudioState>> {
    let path = journal_path(state_path);
    let Some(bytes) = read_optional(&path)? else {
        return Ok(None);
    };
    let journal: Journal =
        serde_json::from_slice(&bytes).context("Invalid recovery journal; refusing mutation")?;
    ensure!(journal.version == 1, "Unsupported journal version");
    config::validate_state(&journal.old_state)?;
    config::validate_state(&journal.new_state)?;
    let configuration_bytes = read_optional(config_path)?;
    let hash = fingerprint(&parse_config(configuration_bytes.as_deref())?);
    let actual = bytes_hash(configuration_bytes.as_deref());
    let next = if hash == journal.new_hash && actual == journal.new_config_bytes_hash {
        journal.new_state
    } else if hash == journal.old_hash && actual == journal.old_config_bytes_hash {
        journal.old_state
    } else {
        bail!(
            "Interrupted transaction conflicts with current Karabiner configuration; recovery journal preserved"
        );
    };
    let state_bytes = read_optional(state_path)?;
    if bytes_hash(state_bytes.as_deref()) != journal.old_state_bytes_hash {
        let current = config::decode_state(
            state_bytes
                .as_deref()
                .context("Studio state disappeared during recovery")?,
        )?;
        ensure!(
            current == next,
            "Interrupted transaction conflicts with current studio state; recovery journal preserved"
        );
    }
    if persist {
        config::atomic_json(state_path, &next)?;
        fs::remove_file(&path)?;
        File::open(path.parent().unwrap())?.sync_all()?;
    }
    Ok(Some(next))
}
pub(crate) fn read_configuration(path: &Path) -> Result<Value> {
    parse_config(read_optional(path)?.as_deref())
}
fn parse_config(bytes: Option<&[u8]>) -> Result<Value> {
    let value = match bytes {
        Some(bytes) => serde_json::from_slice(bytes).context("Invalid Karabiner JSON")?,
        None => json!({}),
    };
    ensure!(
        value.is_object(),
        "Karabiner configuration must be an object"
    );
    if let Some(profiles) = value.get("profiles") {
        let profiles = object_array(profiles, "profiles")?;
        ensure!(
            profiles
                .iter()
                .filter(|p| p["selected"].as_bool() == Some(true))
                .count()
                <= 1,
            "Ambiguous selected Karabiner profiles"
        );
        for profile in profiles {
            if let Some(selected) = profile.get("selected") {
                ensure!(selected.is_boolean(), "Invalid profile selection");
            }
            if let Some(complex) = profile.get("complex_modifications") {
                ensure!(complex.is_object(), "Invalid complex_modifications");
                if let Some(rules) = complex.get("rules") {
                    object_array(rules, "rules")?;
                }
            }
            if let Some(virtual_type) = profile.get("virtual_hid_keyboard") {
                ensure!(virtual_type.is_object(), "Invalid virtual_hid_keyboard");
            }
            if let Some(devices) = profile.get("devices") {
                for device in object_array(devices, "devices")? {
                    if let Some(ids) = device.get("identifiers") {
                        ensure!(ids.is_object(), "Invalid device identifiers");
                    }
                    if let Some(ignore) = device.get("ignore") {
                        ensure!(ignore.is_boolean(), "Invalid ignore setting");
                    }
                    if let Some(mods) = device.get("simple_modifications") {
                        object_array(mods, "simple_modifications")?;
                    }
                }
            }
        }
    }
    Ok(value)
}
fn object_array<'a>(value: &'a Value, name: &str) -> Result<&'a Vec<Value>> {
    let array = value
        .as_array()
        .with_context(|| format!("Invalid {name} array"))?;
    ensure!(array.iter().all(Value::is_object), "Invalid {name} element");
    Ok(array)
}
fn array(value: &Value, key: &str) -> Vec<Value> {
    value[key].as_array().cloned().unwrap_or_default()
}
fn selected_index(profiles: &[Value]) -> usize {
    profiles
        .iter()
        .position(|p| p["selected"].as_bool() == Some(true))
        .unwrap_or(0)
}
// This is deliberately stricter than profile_identity(), which tracks ownership
// across renames and reorders. An approval expires on either change, on an edit
// inside the selected profile, or when a first profile appears after review.
fn selected_target(profiles: &[Value]) -> String {
    let index = selected_index(profiles);
    fingerprint(&json!([index, profiles.get(index)]))
}
fn rules(profile: &Value) -> Vec<Value> {
    array(&profile["complex_modifications"], "rules")
}
fn modification_key(modification: &Value) -> Option<&str> {
    modification["from"]["key_code"].as_str()
}
fn keyboard_device(device: &Value) -> bool {
    let ids = &device["identifiers"];
    ids["vendor_id"].as_u64() == Some(KEYBOARD_VENDOR_ID)
        && ids["product_id"].as_u64() == Some(KEYBOARD_PRODUCT_ID)
        && ids["is_keyboard"].as_bool() == Some(true)
        && [
            "is_pointing_device",
            "is_consumer",
            "is_game_pad",
            "is_virtual_device",
        ]
        .iter()
        .all(|key| ids[key].as_bool() != Some(true))
}
fn mouse_product(device: &Value) -> Option<u64> {
    let ids = &device["identifiers"];
    let product = ids["product_id"].as_u64()?;
    (ids["vendor_id"].as_u64() == Some(MOUSE_VENDOR_ID)
        && MOUSE_PRODUCT_IDS.contains(&product)
        && ids["is_pointing_device"].as_bool() == Some(true)
        && [
            "is_keyboard",
            "is_consumer",
            "is_game_pad",
            "is_virtual_device",
        ]
        .iter()
        .all(|key| ids[key].as_bool() != Some(true)))
    .then_some(product)
}
fn keyboard_modifications(profile: &Value) -> Result<Vec<Value>> {
    let devices = array(profile, "devices");
    let matches: Vec<_> = devices.iter().filter(|d| keyboard_device(d)).collect();
    ensure!(matches.len() <= 1, "Ambiguous keyboard device ownership");
    Ok(matches
        .first()
        .map(|d| array(d, "simple_modifications"))
        .unwrap_or_default())
}
fn managed_id(rule: &Value) -> Result<Option<&str>> {
    let Some(description) = rule["description"].as_str() else {
        return Ok(None);
    };
    let Some(marker) = ["MacPeripheralStudio", "EndgameGearMacKeys"]
        .iter()
        .find(|marker| {
            description.starts_with(&format!("{marker} ["))
                || description.starts_with(&format!("{marker}:"))
        })
    else {
        return Ok(None);
    };
    if description.starts_with(&format!("{marker}:")) {
        return Ok(Some(NATIVE_PROFILE_ID));
    }
    let rest = &description[marker.len() + 2..];
    let end = rest.find(']').context("Unrecognized managed rule ID")?;
    let id = &rest[..end];
    ensure!(
        id == NATIVE_PROFILE_ID || COMMUNITY_PROFILE_IDS.contains(&id),
        "Unrecognized managed profile ID"
    );
    Ok(Some(id))
}
fn rule_body(rule: &Value) -> Value {
    let mut body = rule.clone();
    body.as_object_mut().unwrap().remove("description");
    body
}

pub fn keyboard_simple_modifications(settings: &KeyboardSettings) -> Vec<Value> {
    [
        (settings.left_alt_as_command, "left_option", "left_command"),
        (
            settings.left_windows_as_option,
            "left_command",
            "left_option",
        ),
        (
            settings.right_alt_as_command,
            "right_option",
            "right_command",
        ),
        (
            settings.right_windows_as_option,
            "right_command",
            "right_option",
        ),
        (settings.menu_as_option, "application", "right_option"),
        (
            settings.iso_angle_bracket_fix,
            "grave_accent_and_tilde",
            "non_us_backslash",
        ),
    ]
    .into_iter()
    .filter(|(enabled, _, _)| *enabled)
    .map(|(_, from, to)| json!({"from":{"key_code":from},"to":[{"key_code":to}]}))
    .collect()
}
fn key_rule(description: &str, from: &str, to: &str, modifiers: &[&str]) -> Value {
    json!({"description":description,"manipulators":[{"type":"basic","from":{"key_code":from,"modifiers":{"optional":["any"]}},
        "to":[{"key_code":to,"modifiers":modifiers}],"conditions":[{"type":"device_if","identifiers":[{
            "vendor_id":KEYBOARD_VENDOR_ID,"product_id":KEYBOARD_PRODUCT_ID,"is_keyboard":true}]}]}]})
}
pub fn keyboard_rules(settings: &KeyboardSettings) -> Vec<Value> {
    let mut rules = vec![];
    match settings.print_screen_action {
        PrintScreenAction::Unchanged => (),
        PrintScreenAction::ScreenshotToolbar => rules.push(key_rule(
            "Print Screen opens macOS screenshot tools",
            "print_screen",
            "5",
            &["left_command", "left_shift"],
        )),
        PrintScreenAction::ScreenshotSelection => rules.push(key_rule(
            "Print Screen captures selected area",
            "print_screen",
            "4",
            &["left_command", "left_shift"],
        )),
        PrintScreenAction::ScreenshotClipboard => rules.push(key_rule(
            "Print Screen copies selected area to clipboard",
            "print_screen",
            "4",
            &["left_command", "left_shift", "left_control"],
        )),
    }
    match settings.home_end_action {
        HomeEndAction::Unchanged => (),
        HomeEndAction::Line => {
            rules.push(key_rule(
                "Home jumps to beginning of line",
                "home",
                "left_arrow",
                &["left_command"],
            ));
            rules.push(key_rule(
                "End jumps to end of line",
                "end",
                "right_arrow",
                &["left_command"],
            ));
        }
        HomeEndAction::Document => {
            rules.push(key_rule(
                "Home jumps to beginning of document",
                "home",
                "up_arrow",
                &["left_command"],
            ));
            rules.push(key_rule(
                "End jumps to end of document",
                "end",
                "down_arrow",
                &["left_command"],
            ));
        }
    }
    rules
}
fn mouse_event(action: MouseButtonAction) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match action {
        MouseButtonAction::Unchanged => return None,
        MouseButtonAction::BrowserBack => ("Back", "open_bracket", "left_command"),
        MouseButtonAction::BrowserForward => ("Forward", "close_bracket", "left_command"),
        MouseButtonAction::DesktopLeft => ("Space Left", "left_arrow", "left_control"),
        MouseButtonAction::DesktopRight => ("Space Right", "right_arrow", "left_control"),
        MouseButtonAction::MissionControl => ("Mission Control", "up_arrow", "left_control"),
        MouseButtonAction::Copy => ("Copy", "c", "left_command"),
        MouseButtonAction::Paste => ("Paste", "v", "left_command"),
    })
}
pub fn mouse_rules(settings: &MouseSettings) -> Vec<Value> {
    [("Mouse button 4","button4",settings.button4_action), ("Mouse button 5","button5",settings.button5_action),
        ("Middle mouse button","button3",settings.middle_button_action)].into_iter().filter_map(|(description,button,action)| {
            let (title,key,modifier) = mouse_event(action)?;
            Some(json!({"description":format!("{description} -> {title}"),"manipulators":[{"type":"basic",
                "from":{"pointing_button":button,"modifiers":{"optional":["any"]}}, "to":[{"key_code":key,"modifiers":[modifier]}],
                "conditions":[{"type":"device_if","identifiers":MOUSE_PRODUCT_IDS.map(|product| json!({
                    "vendor_id":MOUSE_VENDOR_ID,"product_id":product,"is_pointing_device":true}))}]}]}))
        }).collect()
}
fn native(
    keyboard: &KeyboardSettings,
    mouse: &MouseSettings,
    keyboard_on: bool,
    mouse_on: bool,
) -> Activation {
    let mut rules = if keyboard_on {
        keyboard_rules(keyboard)
    } else {
        vec![]
    };
    if mouse_on {
        rules.extend(mouse_rules(mouse));
    }
    Activation {
        id: NATIVE_PROFILE_ID.into(),
        name: NATIVE_PROFILE_NAME.into(),
        rules,
        keyboard: keyboard_on.then(|| keyboard.clone()),
    }
}
fn tagged_rules(active: &Activation) -> Vec<Value> {
    active
        .rules
        .iter()
        .map(|rule| {
            let mut rule = rule.clone();
            rule["description"] = json!(format!(
                "MacPeripheralStudio [{}] {}: {}",
                active.id,
                active.name,
                rule["description"].as_str().unwrap_or("Rule")
            ));
            rule
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum KnownRule {
    Print(PrintScreenAction),
    Home(HomeEndAction),
    End(HomeEndAction),
    Mouse(&'static str, MouseButtonAction),
}
impl KnownRule {
    fn keyboard(&self) -> bool {
        !matches!(self, Self::Mouse(..))
    }
}
fn classify(rule: &Value) -> Result<KnownRule> {
    let body = rule_body(rule);
    let mut keyboard = KeyboardSettings {
        home_end_action: HomeEndAction::Unchanged,
        ..KeyboardSettings::default()
    };
    for action in [
        PrintScreenAction::ScreenshotToolbar,
        PrintScreenAction::ScreenshotSelection,
        PrintScreenAction::ScreenshotClipboard,
    ] {
        keyboard.print_screen_action = action;
        if keyboard_rules(&keyboard)
            .iter()
            .any(|r| rule_body(r) == body)
        {
            return Ok(KnownRule::Print(action));
        }
    }
    keyboard.print_screen_action = PrintScreenAction::Unchanged;
    for action in [HomeEndAction::Line, HomeEndAction::Document] {
        keyboard.home_end_action = action;
        for (index, candidate) in keyboard_rules(&keyboard).iter().enumerate() {
            if rule_body(candidate) == body {
                return Ok(if index == 0 {
                    KnownRule::Home(action)
                } else {
                    KnownRule::End(action)
                });
            }
        }
    }
    for button in ["button4", "button5", "button3"] {
        for action in [
            MouseButtonAction::BrowserBack,
            MouseButtonAction::BrowserForward,
            MouseButtonAction::DesktopLeft,
            MouseButtonAction::DesktopRight,
            MouseButtonAction::MissionControl,
            MouseButtonAction::Copy,
            MouseButtonAction::Paste,
        ] {
            let mut mouse = MouseSettings::default();
            match button {
                "button4" => mouse.button4_action = action,
                "button5" => mouse.button5_action = action,
                _ => mouse.middle_button_action = action,
            }
            if mouse_rules(&mouse).iter().any(|r| rule_body(r) == body) {
                return Ok(KnownRule::Mouse(button, action));
            }
        }
    }
    bail!("The installed managed rule cannot be safely recognized; configuration preserved")
}
pub(crate) fn recover_installed(state: &mut StudioState, configuration: &Value) -> Result<()> {
    let profiles = array(configuration, "profiles");
    let Some(profile) = profiles.get(selected_index(&profiles)) else {
        return Ok(());
    };
    let mut ids = HashSet::new();
    let mut actions = Vec::new();
    for rule in rules(profile) {
        if let Some(id) = managed_id(&rule)? {
            ids.insert(id.to_owned());
            if id == NATIVE_PROFILE_ID {
                actions.push(classify(&rule)?);
            } else {
                validate_community(&json!({"rules":[rule]}))?;
            }
        }
    }
    ensure!(
        ids.len() <= 1,
        "Mixed managed profiles cannot be recovered safely"
    );
    if let Some(id) = ids
        .iter()
        .next()
        .filter(|id| id.as_str() != NATIVE_PROFILE_ID)
    {
        state.applied_profile_id = id.clone();
        state.keyboard_layer_enabled = false;
        return Ok(());
    }
    let modifications = keyboard_modifications(profile)?;
    let defaults = keyboard_simple_modifications(&KeyboardSettings::default());
    let mut enabled = vec![];
    for expected in &defaults {
        let candidates: Vec<_> = modifications
            .iter()
            .filter(|m| modification_key(m) == modification_key(expected))
            .collect();
        let matches = candidates.iter().filter(|m| **m == expected).count();
        ensure!(
            matches <= 1 && (matches == 0 || candidates.len() == 1),
            "Ambiguous installed keyboard mapping"
        );
        enabled.push(matches == 1);
    }
    if ids.is_empty() && !enabled.contains(&true) {
        return Ok(());
    }
    let mut keyboard = KeyboardSettings {
        left_alt_as_command: enabled[0],
        left_windows_as_option: enabled[1],
        right_alt_as_command: enabled[2],
        right_windows_as_option: enabled[3],
        menu_as_option: enabled[4],
        iso_angle_bracket_fix: enabled[5],
        print_screen_action: PrintScreenAction::Unchanged,
        home_end_action: HomeEndAction::Unchanged,
    };
    let mut mouse = MouseSettings::default();
    let mut home = None;
    let mut end = None;
    let mut seen = BTreeMap::new();
    for action in &actions {
        let (key, value) = match action {
            KnownRule::Print(value) => {
                keyboard.print_screen_action = *value;
                ("print", format!("{value:?}"))
            }
            KnownRule::Home(value) => {
                home = Some(*value);
                ("home", format!("{value:?}"))
            }
            KnownRule::End(value) => {
                end = Some(*value);
                ("end", format!("{value:?}"))
            }
            KnownRule::Mouse(button, value) => {
                match *button {
                    "button4" => mouse.button4_action = *value,
                    "button5" => mouse.button5_action = *value,
                    _ => mouse.middle_button_action = *value,
                };
                (*button, format!("{value:?}"))
            }
        };
        if let Some(previous) = seen.insert(key, value.clone()) {
            ensure!(previous == value, "Conflicting managed rule actions");
        }
    }
    ensure!(home == end, "Incomplete or conflicting Home/End rules");
    keyboard.home_end_action = home.unwrap_or(HomeEndAction::Unchanged);
    state.applied_keyboard = keyboard;
    state.applied_mouse = mouse;
    state.keyboard_layer_enabled =
        enabled.contains(&true) || actions.iter().any(KnownRule::keyboard);
    Ok(())
}

fn canonical(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<_, _> =
                map.iter().map(|(k, v)| (k.clone(), canonical(v))).collect();
            json!(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        _ => value.clone(),
    }
}
fn fingerprint(value: &Value) -> String {
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&canonical(value)).unwrap())
    )
}
/// Foundation's sorted pretty JSON format is part of Swift v3 ownership/journal hashes.
pub(crate) fn swift_fingerprint(value: &Value) -> String {
    fn foundation_double(number: f64) -> String {
        let formatted = format!("{number:.16e}");
        let (mantissa, exponent) = formatted.split_once('e').unwrap();
        let exponent: i32 = exponent.parse().unwrap();
        let sign = if mantissa.starts_with('-') { "-" } else { "" };
        let digits = mantissa.trim_start_matches('-').replace('.', "");
        let digits = digits.trim_end_matches('0');
        if digits.is_empty() {
            return format!("{sign}0");
        }
        if !(-4..17).contains(&exponent) {
            let fraction = if digits.len() > 1 {
                format!(".{}", &digits[1..])
            } else {
                String::new()
            };
            return format!("{sign}{}{fraction}e{exponent:+03}", &digits[..1]);
        }
        let position = exponent + 1;
        if position <= 0 {
            format!("{sign}0.{}{}", "0".repeat((-position) as usize), digits)
        } else if position as usize >= digits.len() {
            format!(
                "{sign}{}{}",
                digits,
                "0".repeat(position as usize - digits.len())
            )
        } else {
            format!(
                "{sign}{}.{}",
                &digits[..position as usize],
                &digits[position as usize..]
            )
        }
    }
    fn write(value: &Value, indent: usize, result: &mut String) {
        let pad = " ".repeat(indent);
        let child = " ".repeat(indent + 2);
        match value {
            Value::Object(items) => {
                result.push_str("{\n");
                let sorted: BTreeMap<_, _> = items.iter().collect();
                if items.is_empty() {
                    result.push('\n');
                }
                for (index, (key, value)) in sorted.into_iter().enumerate() {
                    if index > 0 {
                        result.push_str(",\n");
                    }
                    result.push_str(&child);
                    result.push_str(&serde_json::to_string(key).unwrap().replace('/', "\\/"));
                    result.push_str(" : ");
                    write(value, indent + 2, result);
                }
                if !items.is_empty() {
                    result.push('\n');
                }
                result.push_str(&pad);
                result.push('}');
            }
            Value::Array(items) => {
                result.push_str("[\n");
                if items.is_empty() {
                    result.push('\n');
                }
                for (index, value) in items.iter().enumerate() {
                    if index > 0 {
                        result.push_str(",\n");
                    }
                    result.push_str(&child);
                    write(value, indent + 2, result);
                }
                if !items.is_empty() {
                    result.push('\n');
                }
                result.push_str(&pad);
                result.push(']');
            }
            Value::Number(number) if number.is_f64() => {
                result.push_str(&foundation_double(number.as_f64().unwrap()))
            }
            _ => result.push_str(&serde_json::to_string(value).unwrap().replace('/', "\\/")),
        }
    }
    let mut result = String::new();
    write(value, 0, &mut result);
    format!("{:x}", Sha256::digest(result.as_bytes()))
}
fn hash_matches(hash: &str, value: &Value) -> bool {
    hash == fingerprint(value) || hash == swift_fingerprint(value)
}
fn profile_identity(profile: &Value) -> Value {
    let mut profile = profile.clone();
    let object = profile.as_object_mut().unwrap();
    object.remove("name");
    object.remove("selected");
    profile
}
fn installed_signature(profile: &Value, record: &ProfileOwnership, legacy: bool) -> Result<Value> {
    let keys: HashSet<_> = record
        .installed_modifications
        .iter()
        .filter_map(modification_key)
        .collect();
    let modifications: Vec<_> = keyboard_modifications(profile)?
        .into_iter()
        .filter(|m| modification_key(m).is_some_and(|k| keys.contains(k)))
        .collect();
    let virtual_type = if record.installed_virtual_type.is_some() {
        profile["virtual_hid_keyboard"]["keyboard_type_v2"].as_str()
    } else {
        None
    };
    let keyboard = json!({"simple_modifications":modifications,"virtual_type":virtual_type});
    if record.mouse_ignores.is_empty() {
        return Ok(keyboard);
    }
    let mut mice = Vec::new();
    let devices = array(profile, "devices");
    for owned in &record.mouse_ignores {
        let matches: Vec<_> = devices
            .iter()
            .filter(|d| mouse_product(d) == Some(owned.product_id))
            .collect();
        ensure!(matches.len() <= 1, "Ambiguous mouse device ownership");
        mice.push(
            json!({"product_id":owned.product_id,"ignore":matches.first().map(|d| &d["ignore"])}),
        );
    }
    Ok(
        json!({"keyboard":if legacy { swift_fingerprint(&keyboard) } else { fingerprint(&keyboard) },"mouse":mice}),
    )
}
fn resolve_ownership(profiles: &[Value], state: &StudioState) -> Result<BTreeMap<usize, Uuid>> {
    let mut resolved = BTreeMap::new();
    for record in &state.ownership {
        let mut matches = vec![];
        if let Some(hash) = &record.profile_fingerprint {
            matches = profiles
                .iter()
                .enumerate()
                .filter(|(_, p)| hash_matches(hash, &profile_identity(p)))
                .map(|(i, _)| i)
                .collect();
        }
        if matches.is_empty() {
            let expected = record.installed_fingerprint.clone().unwrap_or_else(|| fingerprint(&json!({
                "simple_modifications":record.installed_modifications,"virtual_type":record.installed_virtual_type})));
            for (index, profile) in profiles.iter().enumerate() {
                let signature = installed_signature(profile, record, false)?;
                let legacy = installed_signature(profile, record, true)?;
                if hash_matches(&expected, &signature) || expected == swift_fingerprint(&legacy) {
                    matches.push(index);
                }
            }
        }
        if matches.is_empty() {
            matches = profiles
                .iter()
                .enumerate()
                .filter(|(_, p)| p["name"].as_str() == Some(&record.name))
                .map(|(i, _)| i)
                .collect();
        }
        ensure!(
            matches.len() == 1 && !resolved.contains_key(&matches[0]),
            "Managed settings cannot be uniquely matched to a Karabiner profile; configuration preserved"
        );
        resolved.insert(matches[0], record.id);
    }
    Ok(resolved)
}
fn automatic_target(
    profiles: &[Value],
    state: &StudioState,
    resolved: &BTreeMap<usize, Uuid>,
) -> Result<Option<usize>> {
    if let Some(target) = &state.sync_target {
        let mut matches: Vec<_> = profiles
            .iter()
            .enumerate()
            .filter(|(_, p)| hash_matches(&target.fingerprint, &profile_identity(p)))
            .map(|(i, _)| i)
            .collect();
        if matches.is_empty()
            && let Some(id) = target.ownership_id
        {
            matches = resolved
                .iter()
                .filter(|(_, found)| **found == id)
                .map(|(i, _)| *i)
                .collect();
        }
        if matches.is_empty() {
            matches = profiles
                .iter()
                .enumerate()
                .filter(|(_, p)| p["name"].as_str() == Some(&target.name))
                .map(|(i, _)| i)
                .collect();
        }
        ensure!(
            matches.len() == 1,
            "Automatic profile binding is ambiguous; configuration preserved"
        );
        return Ok(Some(matches[0]));
    }
    let mut candidates: HashSet<_> = resolved.keys().copied().collect();
    for (index, profile) in profiles.iter().enumerate() {
        for rule in rules(profile) {
            if managed_id(&rule)? == Some(state.applied_profile_id.as_str()) {
                candidates.insert(index);
            }
        }
    }
    ensure!(
        candidates.len() <= 1,
        "Automatic profile binding is ambiguous; configuration preserved"
    );
    Ok(candidates.into_iter().next())
}

fn write_profile(
    original: &Value,
    state: &StudioState,
    next: &mut StudioState,
    active: Option<&Activation>,
    scope: Scope,
    all_profiles: bool,
    automatic: bool,
) -> Result<Value> {
    let mut configuration = original.clone();
    let mut profiles = array(original, "profiles");
    if profiles.is_empty() {
        if automatic {
            return Ok(configuration);
        }
        if active.is_none() {
            ensure!(
                state.ownership.is_empty(),
                "Missing profiles with outstanding restore ownership"
            );
            next.sync_target = None;
            return Ok(configuration);
        }
        profiles.push(json!({"name":"Default profile","selected":true}));
    }
    let selected = selected_index(&profiles);
    let resolved = resolve_ownership(&profiles, state)?;
    if automatic || scope != Scope::All {
        if let Some(target) = automatic_target(&profiles, state, &resolved)? {
            ensure!(
                target == selected,
                "The selected Karabiner profile changed; explicitly activate the intended profile to continue"
            );
        } else if automatic {
            return Ok(configuration);
        }
    }
    for (index, profile) in profiles
        .iter_mut()
        .enumerate()
        .filter(|(i, _)| all_profiles || *i == selected)
    {
        let mut retained = vec![];
        let mut had_keyboard_rules = false;
        for rule in rules(profile) {
            let Some(id) = managed_id(&rule)? else {
                retained.push(rule);
                continue;
            };
            if id == NATIVE_PROFILE_ID {
                let known = classify(&rule)?;
                had_keyboard_rules |= known.keyboard();
                if scope != Scope::All
                    && ((scope == Scope::Mouse && known.keyboard())
                        || (scope == Scope::Keyboard && !known.keyboard()))
                {
                    retained.push(rule);
                }
            } else {
                validate_community(&json!({"rules":[rule.clone()]}))?;
                if scope != Scope::All {
                    retained.push(rule);
                }
            }
        }
        let active = if all_profiles { None } else { active };
        let mut incoming = active.map(tagged_rules).unwrap_or_default();
        incoming.extend(retained);
        // Preserve exact legacy descriptions and order on semantic no-op reconciliation.
        let existing = rules(profile);
        if same_rule_set(&existing, &incoming)? {
            incoming = existing;
        }
        if profile.get("complex_modifications").is_some() || !incoming.is_empty() {
            if profile.get("complex_modifications").is_none() {
                profile["complex_modifications"] = json!({});
            }
            profile["complex_modifications"]["rules"] = json!(incoming);
        }
        merge_devices(
            profile,
            index,
            resolved.get(&index).copied(),
            had_keyboard_rules,
            active,
            scope,
            &mut next.ownership,
        )?;
    }
    next.sync_target = if all_profiles {
        None
    } else {
        Some(SyncTarget {
            name: profiles[selected]["name"].as_str().unwrap_or("").into(),
            fingerprint: fingerprint(&profile_identity(&profiles[selected])),
            ownership_id: next
                .ownership
                .iter()
                .find(|r| r.index == selected)
                .map(|r| r.id),
        })
    };
    configuration["profiles"] = json!(profiles);
    Ok(configuration)
}
fn same_rule_set(existing: &[Value], incoming: &[Value]) -> Result<bool> {
    if existing.len() != incoming.len() {
        return Ok(false);
    }
    let normalized = |rule: &Value| -> Result<String> {
        let mut body = rule.clone();
        if let Some(id) = managed_id(rule)? {
            body.as_object_mut().unwrap().remove("description");
            body["studio_profile_id"] = json!(id);
        }
        Ok(fingerprint(&body))
    };
    let mut old = existing
        .iter()
        .map(normalized)
        .collect::<Result<Vec<_>>>()?;
    let mut new = incoming
        .iter()
        .map(normalized)
        .collect::<Result<Vec<_>>>()?;
    old.sort();
    new.sort();
    Ok(old == new)
}
fn merge_devices(
    profile: &mut Value,
    index: usize,
    id: Option<Uuid>,
    had_keyboard_rules: bool,
    active: Option<&Activation>,
    scope: Scope,
    records: &mut Vec<ProfileOwnership>,
) -> Result<()> {
    let record_index = id.and_then(|id| records.iter().position(|r| r.id == id));
    let wanted_keyboard = active.and_then(|a| a.keyboard.as_ref());
    let mut devices = array(profile, "devices");
    let current_mods = keyboard_modifications(profile)?;
    let device_index = devices.iter().position(keyboard_device);
    let current_type = profile["virtual_hid_keyboard"]
        .get("keyboard_type_v2")
        .cloned();
    let legacy_defaults = keyboard_simple_modifications(&KeyboardSettings::default());
    let legacy_installed: Vec<_> =
        if scope != Scope::Mouse && had_keyboard_rules && record_index.is_none() {
            current_mods
                .iter()
                .filter(|m| legacy_defaults.contains(m))
                .cloned()
                .collect()
        } else {
            vec![]
        };
    let previous = record_index
        .map(|i| records[i].installed_modifications.clone())
        .unwrap_or_else(|| legacy_installed.clone());
    let enables_mouse = active.is_some_and(|a| {
        a.id == NATIVE_PROFILE_ID
            && a.rules.iter().any(|r| {
                r["manipulators"].as_array().is_some_and(|ms| {
                    ms.iter()
                        .any(|m| m["from"].get("pointing_button").is_some())
                })
            })
    });
    if record_index.is_none()
        && wanted_keyboard.is_none()
        && legacy_installed.is_empty()
        && !enables_mouse
    {
        return Ok(());
    }
    let mut record = record_index
        .map(|i| records[i].clone())
        .unwrap_or_else(|| ProfileOwnership {
            id: Uuid::new_v4(),
            index,
            name: profile["name"].as_str().unwrap_or("").into(),
            original_modifications: current_mods
                .iter()
                .filter(|m| {
                    modification_key(m).is_some_and(|k| MODIFIER_KEYS.contains(&k))
                        && !previous.contains(m)
                })
                .cloned()
                .collect(),
            installed_modifications: previous.clone(),
            original_virtual_type: current_type.clone(),
            installed_virtual_type: if legacy_installed.is_empty() {
                None
            } else {
                current_type
                    .as_ref()
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            },
            created_device: false,
            profile_fingerprint: None,
            installed_fingerprint: None,
            mouse_ignores: vec![],
        });
    if scope != Scope::Mouse
        && (wanted_keyboard.is_some()
            || !previous.is_empty()
            || record.installed_virtual_type.is_some())
    {
        let mut originals = record.original_modifications.clone();
        for installed in &previous {
            let key = modification_key(installed);
            if !current_mods.iter().any(|m| modification_key(m) == key) {
                originals.retain(|m| modification_key(m) != key);
            }
        }
        let unowned: Vec<_> = current_mods
            .into_iter()
            .filter(|m| !previous.contains(m))
            .collect();
        for modification in &unowned {
            if modification_key(modification).is_some_and(|k| MODIFIER_KEYS.contains(&k))
                && !originals.contains(modification)
            {
                originals.retain(|m| modification_key(m) != modification_key(modification));
                originals.push(modification.clone());
            }
        }
        let incoming = wanted_keyboard
            .map(keyboard_simple_modifications)
            .unwrap_or_default();
        let incoming_keys: HashSet<_> = incoming.iter().filter_map(modification_key).collect();
        let mut modifications: Vec<_> = unowned
            .into_iter()
            .filter(|m| !modification_key(m).is_some_and(|k| incoming_keys.contains(k)))
            .collect();
        for modification in &originals {
            // External deletion/replacement of an installed mapping releases that key on restore.
            let key = modification_key(modification);
            let installed = previous.iter().find(|m| modification_key(m) == key);
            let still_installed = installed.is_some_and(|m| {
                keyboard_modifications(profile)
                    .unwrap_or_default()
                    .contains(m)
            });
            let external_same_key = modifications.iter().any(|m| modification_key(m) == key);
            if !key.is_some_and(|k| incoming_keys.contains(k))
                && !modifications.contains(modification)
                && !external_same_key
                && (installed.is_none() || still_installed)
            {
                modifications.push(modification.clone());
            }
        }
        modifications.extend(incoming.clone());
        if let Some(device_index) = device_index {
            let mut device = devices[device_index].clone();
            if modifications.is_empty() {
                device
                    .as_object_mut()
                    .unwrap()
                    .remove("simple_modifications");
            } else {
                device["simple_modifications"] = json!(modifications);
            }
            let default_created = record.created_device
                && wanted_keyboard.is_none()
                && modifications.is_empty()
                && device.as_object().unwrap().keys().all(|k| {
                    ["identifiers", "ignore", "manipulate_caps_lock_led"].contains(&k.as_str())
                })
                && device["ignore"].as_bool() != Some(true)
                && device["manipulate_caps_lock_led"].as_bool() != Some(false);
            if default_created {
                devices.remove(device_index);
            } else {
                devices[device_index] = device;
            }
        } else if wanted_keyboard.is_some() && !incoming.is_empty() {
            devices.push(json!({"identifiers":{"vendor_id":KEYBOARD_VENDOR_ID,"product_id":KEYBOARD_PRODUCT_ID,"is_keyboard":true},
                "ignore":false,"manipulate_caps_lock_led":true,"simple_modifications":incoming}));
            record.created_device = true;
        }
        if profile.get("devices").is_some() || !devices.is_empty() {
            profile["devices"] = json!(devices);
        }
        if wanted_keyboard.is_some() {
            if record.installed_virtual_type.is_none()
                || current_type.as_ref().and_then(Value::as_str)
                    != record.installed_virtual_type.as_deref()
            {
                record.original_virtual_type = current_type.clone();
            }
            if profile.get("virtual_hid_keyboard").is_none() {
                profile["virtual_hid_keyboard"] = json!({});
            }
            profile["virtual_hid_keyboard"]["keyboard_type_v2"] = json!("iso");
        } else if record.installed_virtual_type.is_some()
            && current_type.as_ref().and_then(Value::as_str)
                == record.installed_virtual_type.as_deref()
        {
            if let Some(original) = &record.original_virtual_type {
                profile["virtual_hid_keyboard"]["keyboard_type_v2"] = original.clone();
            } else {
                profile["virtual_hid_keyboard"]
                    .as_object_mut()
                    .unwrap()
                    .remove("keyboard_type_v2");
            }
            if profile["virtual_hid_keyboard"]
                .as_object()
                .is_some_and(|m| m.is_empty())
            {
                profile
                    .as_object_mut()
                    .unwrap()
                    .remove("virtual_hid_keyboard");
            }
        }
        record.original_modifications = originals;
        record.installed_modifications = incoming;
        record.installed_virtual_type = wanted_keyboard.map(|_| "iso".into());
        if record.installed_modifications.is_empty() && record.installed_virtual_type.is_none() {
            record.original_modifications.clear();
            record.created_device = false;
        }
    } else if record_index.is_none() {
        record.original_modifications.clear();
    }
    if scope != Scope::Keyboard {
        record.mouse_ignores = merge_mouse_ignores(profile, enables_mouse, &record.mouse_ignores)?;
    }
    if record.installed_modifications.is_empty()
        && record.installed_virtual_type.is_none()
        && record.mouse_ignores.is_empty()
    {
        if let Some(index) = record_index {
            records.remove(index);
        }
    } else {
        record.index = index;
        record.name = profile["name"].as_str().unwrap_or("").into();
        record.profile_fingerprint = Some(fingerprint(&profile_identity(profile)));
        record.installed_fingerprint =
            Some(fingerprint(&installed_signature(profile, &record, false)?));
        if let Some(index) = record_index {
            records[index] = record;
        } else {
            records.push(record);
        }
    }
    Ok(())
}
fn merge_mouse_ignores(
    profile: &mut Value,
    enabled: bool,
    ownership: &[MouseIgnoreOwnership],
) -> Result<Vec<MouseIgnoreOwnership>> {
    let mut devices = array(profile, "devices");
    let mut next = vec![];
    for product in MOUSE_PRODUCT_IDS {
        let matches: Vec<_> = devices
            .iter()
            .enumerate()
            .filter(|(_, d)| mouse_product(d) == Some(product))
            .map(|(i, _)| i)
            .collect();
        ensure!(
            matches.len() <= 1,
            "Ambiguous Glorious pointing-device ownership"
        );
        let existing = ownership.iter().find(|o| o.product_id == product);
        if let Some(index) = matches.first().copied() {
            let device = &mut devices[index];
            let current = device["ignore"].as_bool();
            if enabled {
                let mut record = existing.cloned().unwrap_or(MouseIgnoreOwnership {
                    product_id: product,
                    original_ignore: current,
                    created_device: false,
                });
                if existing.is_some() && current != Some(false) {
                    record.original_ignore = current;
                }
                device["ignore"] = json!(false);
                next.push(record);
            } else if let Some(existing) = existing.filter(|_| current == Some(false)) {
                if existing.created_device
                    && device
                        .as_object()
                        .unwrap()
                        .keys()
                        .all(|k| ["identifiers", "ignore"].contains(&k.as_str()))
                {
                    devices.remove(index);
                } else if let Some(original) = existing.original_ignore {
                    device["ignore"] = json!(original);
                } else {
                    device.as_object_mut().unwrap().remove("ignore");
                }
            }
        } else if enabled {
            devices.push(json!({"identifiers":{"vendor_id":MOUSE_VENDOR_ID,"product_id":product,"is_pointing_device":true},"ignore":false}));
            next.push(MouseIgnoreOwnership {
                product_id: product,
                original_ignore: None,
                created_device: true,
            });
        }
    }
    if profile.get("devices").is_some() || !devices.is_empty() {
        profile["devices"] = json!(devices);
    }
    Ok(next)
}

pub fn validate_community(document: &Value) -> Result<()> {
    fn walk(value: &Value, depth: usize) -> Result<()> {
        ensure!(depth <= 64, "Community profile nesting limit exceeded");
        match value {
            Value::Object(object) => {
                for (key, value) in object {
                    ensure!(
                        ![
                            "shell_command",
                            "open_application",
                            "software_function",
                            "mouse_key",
                            "command",
                            "url"
                        ]
                        .contains(&key.as_str()),
                        "Unsafe community profile action: {key}"
                    );
                    walk(value, depth + 1)?;
                }
            }
            Value::Array(values) => {
                for value in values {
                    walk(value, depth + 1)?;
                }
            }
            _ => (),
        }
        Ok(())
    }
    ensure!(
        serde_json::to_vec(document)?.len() <= 2 * 1024 * 1024,
        "Community profile exceeds size limit"
    );
    ensure!(document.is_object(), "Community profile must be an object");
    walk(document, 0)?;
    let rules = object_array(&document["rules"], "community rules")?;
    ensure!(
        !rules.is_empty() && rules.len() <= 512,
        "Community profile rule count is invalid"
    );
    for rule in rules {
        ensure!(
            rule["description"]
                .as_str()
                .is_some_and(|s| !s.is_empty() && s.len() <= 4096),
            "Invalid community rule description"
        );
        let manipulators = object_array(&rule["manipulators"], "manipulators")?;
        ensure!(
            !manipulators.is_empty() && manipulators.len() <= 2048,
            "Invalid manipulator count"
        );
        for manipulator in manipulators {
            ensure!(
                manipulator["type"].as_str() == Some("basic"),
                "Only basic community manipulators are allowed"
            );
            ensure!(
                manipulator["from"].is_object(),
                "Invalid manipulator from event"
            );
            ensure!(
                [
                    "key_code",
                    "consumer_key_code",
                    "pointing_button",
                    "simultaneous",
                    "any"
                ]
                .iter()
                .any(|k| manipulator["from"].get(k).is_some()),
                "Missing input event"
            );
            for key in ["to", "to_if_alone", "to_if_held_down", "to_after_key_up"] {
                if let Some(events) = manipulator.get(key) {
                    let events = object_array(events, key)?;
                    for event in events {
                        ensure!(
                            [
                                "key_code",
                                "consumer_key_code",
                                "pointing_button",
                                "set_variable",
                                "sticky_modifier",
                                "select_input_source"
                            ]
                            .iter()
                            .any(|k| event.get(k).is_some()),
                            "Invalid output event"
                        );
                    }
                }
            }
            if let Some(conditions) = manipulator.get("conditions") {
                object_array(conditions, "conditions")?;
            }
        }
    }
    Ok(())
}
fn snapshot(
    configuration: &Value,
    state: StudioState,
    changed: bool,
    suspension: Option<String>,
) -> Result<Snapshot> {
    let profiles = array(configuration, "profiles");
    let profile = profiles.get(selected_index(&profiles));
    let mut keyboard = false;
    let mut mouse = false;
    let mut managed = false;
    if let Some(profile) = profile {
        for rule in rules(profile) {
            if let Some(id) = managed_id(&rule)? {
                managed = true;
                if id == NATIVE_PROFILE_ID {
                    if classify(&rule)?.keyboard() {
                        keyboard = true;
                    } else {
                        mouse = true;
                    }
                }
            }
        }
        let resolved = resolve_ownership(&profiles, &state);
        if let Ok(resolved) = &resolved
            && let Some(id) = resolved.get(&selected_index(&profiles))
            && let Some(record) = state.ownership.iter().find(|r| r.id == *id)
        {
            let current = keyboard_modifications(profile)?;
            let keys: HashSet<_> = record
                .installed_modifications
                .iter()
                .filter_map(modification_key)
                .collect();
            let relevant: Vec<_> = current
                .iter()
                .filter(|m| modification_key(m).is_some_and(|k| keys.contains(k)))
                .collect();
            let matches = relevant.len() == record.installed_modifications.len()
                && record
                    .installed_modifications
                    .iter()
                    .all(|expected| relevant.contains(&expected))
                && record
                    .installed_virtual_type
                    .as_deref()
                    .is_some_and(|expected| {
                        profile["virtual_hid_keyboard"]["keyboard_type_v2"].as_str()
                            == Some(expected)
                    });
            if matches {
                keyboard = true;
                managed = true;
            }
        }
    }
    let suspension = suspension.or_else(|| {
        let resolved = match resolve_ownership(&profiles,&state) { Ok(resolved) => resolved, Err(e) => return Some(e.to_string()) };
        if state.applied_profile_id == NATIVE_PROFILE_ID && (state.automatic || !mouse_rules(&state.applied_mouse).is_empty()) {
            match automatic_target(&profiles,&state,&resolved) {
                Ok(Some(target)) if target != selected_index(&profiles) => return Some("The selected Karabiner profile changed; explicitly activate the intended profile to continue".into()),
                Err(error) => return Some(error.to_string()), _ => (),
            }
        }
        None
    });
    Ok(Snapshot {
        selected_profile_name: profile.and_then(|p| p["name"].as_str()).map(str::to_owned),
        selected_target: Some(selected_target(&profiles)),
        state,
        managed_profile_installed: managed,
        keyboard_layer_active: keyboard,
        mouse_layer_active: mouse,
        configuration_changed: changed,
        sync_suspension_reason: suspension,
    })
}
