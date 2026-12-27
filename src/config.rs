//! Persistent drafts and migrated restore metadata. Loading is strictly read-only.
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub const NATIVE_PROFILE_ID: &str = "endgame-kb65he-mac-layout";
pub const NATIVE_PROFILE_NAME: &str = "Mac Peripheral Studio - Mac Layout";
pub const STATE_RELATIVE_PATH: &str =
    "Library/Application Support/org.tactpair.studio/studio-v4.json";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PrintScreenAction {
    Unchanged,
    #[default]
    ScreenshotToolbar,
    ScreenshotSelection,
    ScreenshotClipboard,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HomeEndAction {
    Unchanged,
    #[default]
    Line,
    Document,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MouseButtonAction {
    #[default]
    Unchanged,
    BrowserBack,
    BrowserForward,
    DesktopLeft,
    DesktopRight,
    MissionControl,
    Copy,
    Paste,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyboardSettings {
    pub left_alt_as_command: bool,
    pub left_windows_as_option: bool,
    pub right_alt_as_command: bool,
    pub right_windows_as_option: bool,
    pub menu_as_option: bool,
    pub iso_angle_bracket_fix: bool,
    pub print_screen_action: PrintScreenAction,
    pub home_end_action: HomeEndAction,
}
impl Default for KeyboardSettings {
    fn default() -> Self {
        Self {
            left_alt_as_command: true,
            left_windows_as_option: true,
            right_alt_as_command: true,
            right_windows_as_option: true,
            menu_as_option: true,
            iso_angle_bracket_fix: true,
            print_screen_action: PrintScreenAction::default(),
            home_end_action: HomeEndAction::default(),
        }
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MouseSettings {
    pub button4_action: MouseButtonAction,
    pub button5_action: MouseButtonAction,
    pub middle_button_action: MouseButtonAction,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub keyboard: KeyboardSettings,
    pub mouse: MouseSettings,
    /// Packet/UI workers may persist their settings without involving Karabiner.
    pub hardware: Value,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            keyboard: KeyboardSettings::default(),
            mouse: MouseSettings::default(),
            hardware: json!({"actuation":1.0,"rapidTrigger":false,"socd":false,"dpi":1600,"pollingRate":"hz1000",
            "rgbMode":"staticColor","rgbSpeed":13,"debounce":8,"red":73,"green":221,"blue":97,"brightness":80}),
            extra: BTreeMap::new(),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MouseIgnoreOwnership {
    pub product_id: u64,
    pub original_ignore: Option<bool>,
    pub created_device: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileOwnership {
    pub id: Uuid,
    pub index: usize,
    pub name: String,
    pub original_modifications: Vec<Value>,
    pub installed_modifications: Vec<Value>,
    pub original_virtual_type: Option<Value>,
    pub installed_virtual_type: Option<String>,
    pub created_device: bool,
    pub profile_fingerprint: Option<String>,
    pub installed_fingerprint: Option<String>,
    #[serde(default)]
    pub mouse_ignores: Vec<MouseIgnoreOwnership>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncTarget {
    pub name: String,
    pub fingerprint: String,
    pub ownership_id: Option<Uuid>,
}
/// Only remapping drafts belong to a personal layout. Hardware, login and
/// Karabiner ownership must never be restored as a side effect of loading one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub keyboard: KeyboardSettings,
    pub mouse: MouseSettings,
}

impl Layout {
    pub fn capture(draft: &Settings) -> Self {
        Self {
            keyboard: draft.keyboard.clone(),
            mouse: draft.mouse.clone(),
        }
    }

    pub fn load_into(&self, draft: &mut Settings) {
        draft.keyboard.clone_from(&self.keyboard);
        draft.mouse.clone_from(&self.mouse);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StudioState {
    pub version: u32,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub personal_layouts: BTreeMap<String, Layout>,
    pub settings: Settings,
    pub applied_keyboard: KeyboardSettings,
    pub applied_mouse: MouseSettings,
    pub automatic: bool,
    pub applied_profile_id: String,
    pub selected_profile_id: String,
    pub keyboard_layer_enabled: bool,
    pub ownership: Vec<ProfileOwnership>,
    pub sync_target: Option<SyncTarget>,
    pub verified_capabilities: Vec<String>,
    pub migrated_legacy: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
impl Default for StudioState {
    fn default() -> Self {
        Self {
            version: 4,
            personal_layouts: BTreeMap::new(),
            settings: Settings::default(),
            applied_keyboard: KeyboardSettings::default(),
            applied_mouse: MouseSettings::default(),
            automatic: true,
            applied_profile_id: NATIVE_PROFILE_ID.into(),
            selected_profile_id: NATIVE_PROFILE_ID.into(),
            keyboard_layer_enabled: false,
            ownership: vec![],
            sync_target: None,
            verified_capabilities: vec![],
            migrated_legacy: false,
            extra: BTreeMap::new(),
        }
    }
}

impl StudioState {
    /// Refuse accidental replacement and deletion of a layout that changed on disk.
    pub fn edit_layout(&mut self, name: &str, layout: &Layout, delete: bool) -> Result<()> {
        let name = name.trim();
        ensure!(
            !name.is_empty() && name.chars().count() <= 32 && !name.chars().any(char::is_control),
            "Use a layout name of 1 to 32 characters."
        );
        if delete {
            ensure!(
                self.personal_layouts.get(name) == Some(layout),
                "Layout changed. Refresh before deleting it."
            );
            self.personal_layouts.remove(name);
        } else {
            ensure!(
                self.personal_layouts.len() < 32,
                "Delete a layout before adding another. You can keep up to 32."
            );
            ensure!(
                !self
                    .personal_layouts
                    .keys()
                    .any(|key| key.to_lowercase() == name.to_lowercase()),
                "That name is taken. Choose another name."
            );
            self.personal_layouts
                .insert(name.to_string(), layout.clone());
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Store {
    pub path: PathBuf,
    pub state: StudioState,
    loaded_settings: Settings,
}
impl Store {
    pub fn load(home: impl AsRef<Path>) -> Result<Self> {
        let home = home.as_ref();
        let path = home.join(STATE_RELATIVE_PATH);
        let _lock = StateLock::existing_shared(&path)?;
        let state = load_state(
            &path,
            &home.join(".config/karabiner/karabiner.json"),
            Some(&home.join("Library/Preferences/org.tactpair.studio.plist")),
        )?;
        let loaded_settings = state.settings.clone();
        Ok(Self {
            path,
            state,
            loaded_settings,
        })
    }
    /// Merge only draft settings into the latest state; never overwrite applied ownership.
    pub fn save_settings(&mut self, settings: Settings) -> Result<()> {
        let config = infer_config_path(&self.path).context(
            "Cannot infer home for this store; use Karabiner::save_settings for custom paths",
        )?;
        let _lock = StateLock::acquire(&self.path)?;
        crate::karabiner::recover_journal(&config, &self.path, true)?;
        let mut current = load_state(
            &self.path,
            &config,
            infer_legacy_path(&self.path).as_deref(),
        )?;
        let mut merged = serde_json::to_value(&current.settings)?;
        merge_changed(
            &mut merged,
            &serde_json::to_value(&self.loaded_settings)?,
            &serde_json::to_value(settings)?,
        );
        current.settings = serde_json::from_value(merged)?;
        atomic_json(&self.path, &current)?;
        self.loaded_settings = current.settings.clone();
        self.state = current;
        Ok(())
    }
    pub fn save(&mut self) -> Result<()> {
        self.save_settings(self.state.settings.clone())
    }
}

/// Merge fields edited in this Store instance, preserving concurrent changes elsewhere.
fn merge_changed(current: &mut Value, baseline: &Value, edited: &Value) {
    if baseline == edited {
        return;
    }
    if let (Some(current), Some(baseline), Some(edited)) = (
        current.as_object_mut(),
        baseline.as_object(),
        edited.as_object(),
    ) {
        for key in baseline
            .keys()
            .chain(edited.keys())
            .collect::<std::collections::BTreeSet<_>>()
        {
            match (baseline.get(key), edited.get(key)) {
                (Some(old), Some(new)) if old != new => {
                    merge_changed(current.entry(key.clone()).or_insert(Value::Null), old, new);
                }
                (None, Some(new)) => {
                    current.insert(key.clone(), new.clone());
                }
                (Some(_), None) => {
                    current.remove(key);
                }
                _ => (),
            }
        }
    } else {
        *current = edited.clone();
    }
}

pub(crate) fn infer_config_path(state: &Path) -> Option<PathBuf> {
    let home = infer_home(state)?;
    Some(home.join(".config/karabiner/karabiner.json"))
}
fn infer_home(state: &Path) -> Option<&Path> {
    if state.file_name()? != "studio-v4.json"
        || state.parent()?.file_name()? != "org.tactpair.studio"
    {
        return None;
    }
    let support = state.parent()?.parent()?;
    if support.file_name()? != "Application Support" || support.parent()?.file_name()? != "Library"
    {
        return None;
    }
    support.parent()?.parent()
}
pub(crate) fn infer_legacy_path(state: &Path) -> Option<PathBuf> {
    Some(infer_home(state)?.join("Library/Preferences/org.tactpair.studio.plist"))
}

pub(crate) fn load_state(path: &Path, config: &Path, legacy: Option<&Path>) -> Result<StudioState> {
    if let Some(recovered) = crate::karabiner::recover_journal(config, path, false)? {
        return Ok(recovered);
    }
    if path.exists() {
        return decode_state(&fs::read(path)?);
    }
    let mut state = StudioState::default();
    let mut has_applied = false;
    if let Some(legacy) = legacy.filter(|p| p.exists()) {
        let plist = plist::Value::from_file(legacy)
            .context("Cannot read legacy preferences; migration is blocked")?;
        let values = plist
            .as_dictionary()
            .context("Legacy preferences must be a dictionary")?;
        state = import_legacy(values)?;
        has_applied = values.contains_key("lastAppliedMappingConfiguration");
        let journal = legacy.parent().and_then(|p| p.parent()).map(|library| {
            library.join("Application Support/org.tactpair.studio/karabiner-transaction.json")
        });
        if let Some(journal) = journal.filter(|p| p.exists()) {
            let journal: Value = serde_json::from_slice(&fs::read(journal)?)?;
            let configuration = crate::karabiner::read_configuration(config)?;
            let hash = crate::karabiner::swift_fingerprint(&configuration);
            let recovered = if journal["newHash"].as_str() == Some(&hash) {
                &journal["newState"]
            } else if journal["oldHash"].as_str() == Some(&hash) {
                &journal["oldState"]
            } else {
                bail!(
                    "Interrupted legacy transaction conflicts with current configuration; journal preserved"
                );
            };
            apply_legacy_transaction(&mut state, recovered)?;
            has_applied = !recovered["appliedMappings"].is_null();
        }
    }
    if !has_applied {
        crate::karabiner::recover_installed(
            &mut state,
            &crate::karabiner::read_configuration(config)?,
        )?;
    }
    validate_state(&state)?;
    Ok(state)
}

pub(crate) fn decode_state(bytes: &[u8]) -> Result<StudioState> {
    let object: Value = serde_json::from_slice(bytes)
        .context("Invalid studio-v4 state; refusing to discard restore ownership")?;
    for key in [
        "version",
        "ownership",
        "applied_keyboard",
        "applied_mouse",
        "sync_target",
        "automatic",
        "applied_profile_id",
        "keyboard_layer_enabled",
    ] {
        ensure!(
            object.get(key).is_some(),
            "Studio state is missing {key}; refusing to discard restore metadata"
        );
    }
    let state: StudioState = serde_json::from_value(object)?;
    validate_state(&state)?;
    Ok(state)
}
pub(crate) fn validate_state(state: &StudioState) -> Result<()> {
    ensure!(state.version == 4, "Unsupported studio state version");
    let mut ids = std::collections::HashSet::new();
    for record in &state.ownership {
        ensure!(ids.insert(record.id), "Duplicate restore ownership ID");
        ensure!(
            record
                .original_modifications
                .iter()
                .chain(&record.installed_modifications)
                .all(Value::is_object),
            "Invalid restore modifications"
        );
        let mut mice = std::collections::HashSet::new();
        ensure!(
            record
                .mouse_ignores
                .iter()
                .all(|m| [8229, 8212].contains(&m.product_id) && mice.insert(m.product_id)),
            "Invalid mouse restore ownership"
        );
    }
    Ok(())
}

fn decode_data(value: &plist::Value) -> Result<Value> {
    let bytes = match value {
        plist::Value::Data(bytes) => bytes.clone(),
        plist::Value::String(s) => STANDARD
            .decode(s)
            .context("Invalid base64 legacy preference")?,
        _ => bail!("Expected legacy plist Data or base64 JSON"),
    };
    serde_json::from_slice(&bytes).context("Invalid JSON in legacy preference")
}
fn embedded_json(value: &Value) -> Result<Value> {
    if let Some(s) = value.as_str() {
        Ok(serde_json::from_slice(
            &STANDARD
                .decode(s)
                .context("Invalid legacy ownership base64")?,
        )?)
    } else if let Some(array) = value
        .as_array()
        .filter(|a| a.iter().all(|v| v.as_u64().is_some_and(|n| n < 256)))
    {
        let bytes: Vec<u8> = array.iter().map(|v| v.as_u64().unwrap() as u8).collect();
        Ok(serde_json::from_slice(&bytes)?)
    } else {
        bail!("Invalid legacy ownership Data encoding")
    }
}
fn import_ownership(value: &Value) -> Result<Vec<ProfileOwnership>> {
    let mut records = Vec::new();
    for item in value
        .as_array()
        .context("Legacy ownership must be an array")?
    {
        let original = embedded_json(&item["originalModifications"])?;
        let installed = embedded_json(&item["installedModifications"])?;
        let installed_virtual_type = item["installedVirtualType"].as_str().map(str::to_owned);
        let mice = item["mouseIgnores"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|m| -> Result<_> {
                        Ok(MouseIgnoreOwnership {
                            product_id: m["productID"]
                                .as_u64()
                                .context("Invalid legacy mouse product")?,
                            original_ignore: if m["originalIgnore"].is_null() {
                                None
                            } else {
                                Some(
                                    m["originalIgnore"]
                                        .as_bool()
                                        .context("Invalid legacy ignore value")?,
                                )
                            },
                            created_device: m["createdDevice"]
                                .as_bool()
                                .context("Invalid createdDevice")?,
                        })
                    })
                    .collect::<Result<Vec<_>>>()
            })
            .transpose()?
            .unwrap_or_default();
        let original = original
            .as_array()
            .context("Invalid original modifications")?
            .clone();
        let installed = installed
            .as_array()
            .context("Invalid installed modifications")?
            .clone();
        if installed.is_empty() && installed_virtual_type.is_none() && mice.is_empty() {
            continue;
        }
        records.push(ProfileOwnership {
            id: match item["id"].as_str() {
                Some(id) => Uuid::parse_str(id)?,
                None => Uuid::new_v4(),
            },
            index: item["index"].as_u64().context("Invalid ownership index")? as usize,
            name: item["name"]
                .as_str()
                .context("Invalid ownership name")?
                .into(),
            original_modifications: original,
            installed_modifications: installed,
            original_virtual_type: if item["originalVirtualType"].is_null() {
                None
            } else {
                Some(embedded_json(&item["originalVirtualType"])?)
            },
            installed_virtual_type,
            created_device: item["createdDevice"]
                .as_bool()
                .context("Invalid createdDevice")?,
            profile_fingerprint: item["profileFingerprint"].as_str().map(str::to_owned),
            installed_fingerprint: item["installedFingerprint"].as_str().map(str::to_owned),
            mouse_ignores: mice,
        });
    }
    Ok(records)
}
fn import_target(value: &Value) -> Result<SyncTarget> {
    Ok(SyncTarget {
        name: value["name"]
            .as_str()
            .context("Invalid automatic target name")?
            .into(),
        fingerprint: value["fingerprint"]
            .as_str()
            .context("Invalid automatic target fingerprint")?
            .into(),
        ownership_id: value["ownershipID"]
            .as_str()
            .map(Uuid::parse_str)
            .transpose()?,
    })
}
fn import_mappings(value: &Value) -> Result<(KeyboardSettings, MouseSettings)> {
    ensure!(value.is_object(), "Invalid legacy mappings");
    let mut k = KeyboardSettings::default();
    let mut m = MouseSettings::default();
    macro_rules! boolean {
        ($field:ident,$key:literal) => {
            if let Some(v) = value.get($key) {
                k.$field = v.as_bool().context(concat!("Invalid mapping ", $key))?;
            }
        };
    }
    boolean!(left_alt_as_command, "leftAltAsCommand");
    boolean!(left_windows_as_option, "leftWindowsAsOption");
    boolean!(right_alt_as_command, "rightAltAsCommand");
    boolean!(right_windows_as_option, "rightWindowsAsOption");
    boolean!(menu_as_option, "menuAsOption");
    boolean!(iso_angle_bracket_fix, "isoAngleBracketFix");
    if let Some(v) = value.get("printScreenAction") {
        k.print_screen_action = serde_json::from_value(v.clone())?;
    }
    if let Some(v) = value.get("homeEndAction") {
        k.home_end_action = serde_json::from_value(v.clone())?;
    }
    if let Some(v) = value.get("mouseButton4Action") {
        m.button4_action = serde_json::from_value(v.clone())?;
    }
    if let Some(v) = value.get("mouseButton5Action") {
        m.button5_action = serde_json::from_value(v.clone())?;
    }
    if let Some(v) = value.get("mouseMiddleButtonAction") {
        m.middle_button_action = serde_json::from_value(v.clone())?;
    }
    Ok((k, m))
}
fn apply_legacy_transaction(state: &mut StudioState, tx: &Value) -> Result<()> {
    state.ownership = import_ownership(&tx["ownership"])?;
    if !tx["appliedMappings"].is_null() {
        (state.applied_keyboard, state.applied_mouse) = import_mappings(&tx["appliedMappings"])?;
    }
    if let Some(id) = tx["appliedProfileID"].as_str() {
        state.applied_profile_id = id.into();
    }
    if let Some(v) = tx["keyboardLayerEnabled"].as_bool() {
        state.keyboard_layer_enabled = v;
    }
    if let Some(v) = tx["automatic"].as_bool() {
        state.automatic = v;
    }
    state.sync_target = if tx["syncTarget"].is_null() {
        None
    } else {
        Some(import_target(&tx["syncTarget"])?)
    };
    Ok(())
}
fn import_legacy(values: &plist::Dictionary) -> Result<StudioState> {
    let mut state = StudioState {
        migrated_legacy: true,
        ..StudioState::default()
    };
    let mut mappings = serde_json::Map::new();
    for (key, value) in values {
        let field = match key.as_str() {
            "keyboard.leftAltAsCommand" => Some("leftAltAsCommand"),
            "keyboard.leftWindowsAsOption" => Some("leftWindowsAsOption"),
            "keyboard.rightAltAsCommand" => Some("rightAltAsCommand"),
            "keyboard.rightWindowsAsOption" => Some("rightWindowsAsOption"),
            "keyboard.menuAsOption" => Some("menuAsOption"),
            "keyboard.isoAngleBracketFix" => Some("isoAngleBracketFix"),
            "keyboard.printScreenAction" => Some("printScreenAction"),
            "keyboard.homeEndAction" => Some("homeEndAction"),
            "mouse.button4Action" => Some("mouseButton4Action"),
            "mouse.button5Action" => Some("mouseButton5Action"),
            "mouse.middleButtonAction" => Some("mouseMiddleButtonAction"),
            _ => None,
        };
        if let Some(field) = field {
            mappings.insert(field.into(), plist_scalar(value)?);
        }
        let hardware = match key.as_str() {
            "keyboard.desiredActuation" => Some("actuation"),
            "keyboard.desiredRapidTrigger" => Some("rapidTrigger"),
            "keyboard.desiredSOCD" => Some("socd"),
            "mouse.desiredDPI" => Some("dpi"),
            "mouse.desiredPollingRate" => Some("pollingRate"),
            "mouse.desiredRGBMode" => Some("rgbMode"),
            "mouse.desiredRGBSpeed" => Some("rgbSpeed"),
            "mouse.desiredDebounce" => Some("debounce"),
            "mouse.desiredRGBRed" => Some("red"),
            "mouse.desiredRGBGreen" => Some("green"),
            "mouse.desiredRGBBlue" => Some("blue"),
            "mouse.desiredBrightness" => Some("brightness"),
            _ => None,
        };
        if let Some(field) = hardware {
            state.settings.hardware[field] = plist_scalar(value)?;
        }
    }
    (state.settings.keyboard, state.settings.mouse) = import_mappings(&Value::Object(mappings))?;
    if let Some(value) = values.get("autoActivateMacLayout") {
        state.automatic = value
            .as_boolean()
            .context("Invalid legacy automatic setting")?;
    }
    if let Some(value) = values.get("selectedProfileID") {
        state.selected_profile_id = value
            .as_string()
            .context("Invalid selected profile")?
            .into();
    }
    if let Some(value) = values.get("lastAppliedProfileID") {
        state.applied_profile_id = value.as_string().context("Invalid applied profile")?.into();
    }
    if let Some(value) = values.get("lastAppliedKeyboardLayerEnabled") {
        state.keyboard_layer_enabled = value.as_boolean().context("Invalid keyboard layer")?;
    }
    if let Some(value) = values.get("lastAppliedMappingConfiguration") {
        (state.applied_keyboard, state.applied_mouse) = import_mappings(&decode_data(value)?)?;
        if !values.contains_key("lastAppliedKeyboardLayerEnabled") {
            state.keyboard_layer_enabled = true;
        }
    }
    if let Some(value) = values.get("karabinerManagedSettingsOwnership.v1") {
        state.ownership = import_ownership(&decode_data(value)?)?;
    }
    if let Some(value) = values.get("karabinerAutomaticProfileTarget.v1") {
        state.sync_target = Some(import_target(&decode_data(value)?)?);
    }
    if let Some(value) = values.get("verifiedCapabilities") {
        state.verified_capabilities = value
            .as_array()
            .context("Invalid capability list")?
            .iter()
            .map(|v| Ok(v.as_string().context("Invalid capability")?.into()))
            .collect::<Result<_>>()?;
    }
    Ok(state)
}
fn plist_scalar(value: &plist::Value) -> Result<Value> {
    Ok(match value {
        plist::Value::Boolean(b) => json!(b),
        plist::Value::String(s) => json!(s),
        plist::Value::Integer(i) => {
            if let Some(n) = i.as_signed() {
                json!(n)
            } else {
                json!(i.as_unsigned())
            }
        }
        plist::Value::Real(n) => {
            ensure!(n.is_finite(), "Invalid nonfinite legacy setting");
            json!(n)
        }
        _ => bail!("Invalid legacy setting type"),
    })
}

pub(crate) struct StateLock {
    _file: File,
}
impl Drop for StateLock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self._file);
    }
}
impl StateLock {
    pub(crate) fn existing_shared(path: &Path) -> Result<Option<Self>> {
        let file = match File::open(path.with_extension("lock")) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        bounded_lock(&file, false, std::time::Duration::from_secs(2))?;
        Ok(Some(Self { _file: file }))
    }
    pub(crate) fn acquire(path: &Path) -> Result<Self> {
        let parent = path.parent().context("State path has no directory")?;
        fs::create_dir_all(parent)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.with_extension("lock"))?;
        bounded_lock(&file, true, std::time::Duration::from_secs(2))?;
        Ok(Self { _file: file })
    }
}
fn bounded_lock(file: &File, exclusive: bool, timeout: std::time::Duration) -> Result<()> {
    let started = std::time::Instant::now();
    loop {
        let result = if exclusive {
            FileExt::try_lock_exclusive(file)
        } else {
            FileExt::try_lock_shared(file)
        };
        match result {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                ensure!(
                    started.elapsed() < timeout,
                    "Configuration is busy in another process; no changes were written. Retry shortly."
                );
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

pub(crate) fn atomic_json(path: &Path, value: &impl Serialize) -> Result<()> {
    atomic_write(path, &serde_json::to_vec_pretty(value)?)
}
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("Path has no parent")?;
    fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(".studio-{}.tmp", Uuid::new_v4()));
    let result = (|| -> Result<()> {
        #[cfg(unix)]
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&temporary)?;
        file.write_all(bytes)?;
        if let Ok(metadata) = fs::metadata(path) {
            file.set_permissions(metadata.permissions())?;
        }
        file.sync_all()?;
        fs::rename(&temporary, path)?;
        File::open(parent)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod lock_tests {
    use super::*;
    #[test]
    fn foreign_lock_times_out_without_writing_and_recovers_after_release() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("state.lock");
        fs::write(&path, b"unchanged").unwrap();
        let owner = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        owner.lock_exclusive().unwrap();
        let contender = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        for exclusive in [true, false] {
            let began = std::time::Instant::now();
            let error = bounded_lock(&contender, exclusive, std::time::Duration::from_millis(20))
                .unwrap_err();
            assert!(error.to_string().contains("no changes"));
            assert!(began.elapsed() < std::time::Duration::from_secs(1));
        }
        assert_eq!(fs::read(&path).unwrap(), b"unchanged");
        drop(owner);
        bounded_lock(&contender, true, std::time::Duration::from_millis(20)).unwrap();
    }
}
