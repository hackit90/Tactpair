#![allow(dead_code)]
#[path = "../src/config.rs"]
mod config;
#[path = "../src/karabiner.rs"]
mod karabiner;

use config::{
    HomeEndAction, KeyboardSettings, MouseButtonAction, MouseSettings, NATIVE_PROFILE_ID,
    PrintScreenAction, STATE_RELATIVE_PATH, Store,
};
use karabiner::Karabiner;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

struct Fixture {
    home: TempDir,
    config: PathBuf,
    state: PathBuf,
    engine: Karabiner,
}
impl Fixture {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let config = home.path().join(".config/karabiner/karabiner.json");
        let state = home.path().join(STATE_RELATIVE_PATH);
        fs::create_dir_all(config.parent().unwrap()).unwrap();
        fs::write(&config, serde_json::to_vec_pretty(&baseline()).unwrap()).unwrap();
        let engine = Karabiner::new(&config, &state);
        Self {
            home,
            config,
            state,
            engine,
        }
    }
    fn read(&self) -> Value {
        serde_json::from_slice(&fs::read(&self.config).unwrap()).unwrap()
    }
    fn write(&self, value: &Value) {
        fs::write(&self.config, serde_json::to_vec_pretty(value).unwrap()).unwrap();
    }
    fn plist(&self) -> PathBuf {
        self.home
            .path()
            .join("Library/Preferences/org.tactpair.studio.plist")
    }
    fn backups(&self) -> usize {
        fs::read_dir(self.config.parent().unwrap())
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains("endgame-backup")
            })
            .count()
    }
    fn activate(&self) {
        self.engine
            .activate_native(
                &KeyboardSettings::default(),
                &MouseSettings::default(),
                true,
                true,
            )
            .unwrap();
    }
}
fn modification(from: &str, to: &str) -> Value {
    json!({"from":{"key_code":from},"to":[{"key_code":to}]})
}
fn baseline() -> Value {
    json!({"global":{"show_in_menu_bar":false},"custom_root":{"untouched":true},"profiles":[{
        "name":"Personal","selected":true,"fn_function_keys":[{"custom":true}],"simple_modifications":[modification("a","b")],
        "virtual_hid_keyboard":{"keyboard_type_v2":"jis","country_code":99},
        "complex_modifications":{"parameters":{"basic.to_if_alone_timeout_milliseconds":321},"rules":[{
            "description":"User caps lock","manipulators":[{"type":"basic","from":{"key_code":"caps_lock"},"to":[{"key_code":"escape"}]}]}]},
        "devices":[{"identifiers":{"vendor_id":13159,"product_id":20517,"is_keyboard":true},"ignore":false,
            "manipulate_caps_lock_led":false,"custom":"retained","simple_modifications":[modification("caps_lock","f19"),modification("left_option","f18")]},
            {"identifiers":{"vendor_id":1234,"product_id":4567,"is_keyboard":true},"ignore":true},
            {"identifiers":{"vendor_id":9610,"product_id":8229,"is_pointing_device":true},"ignore":true,"custom_mouse":"retained"},
            {"identifiers":{"vendor_id":9610,"product_id":8212,"is_keyboard":true},"ignore":true}]},
        {"name":"Foreign","selected":false,"devices":[],"complex_modifications":{"rules":[]}}]})
}
fn keyboard(profile: &Value) -> &Value {
    profile["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["identifiers"]["is_keyboard"] == true && d["identifiers"]["vendor_id"] == 13159)
        .unwrap()
}
fn pointing(profile: &Value, product: u64) -> Option<&Value> {
    profile["devices"].as_array()?.iter().find(|d| {
        d["identifiers"]["is_pointing_device"] == true && d["identifiers"]["product_id"] == product
    })
}
fn mouse_mapped() -> MouseSettings {
    MouseSettings {
        button4_action: MouseButtonAction::BrowserBack,
        button5_action: MouseButtonAction::BrowserForward,
        middle_button_action: MouseButtonAction::MissionControl,
    }
}

#[test]
fn load_and_snapshot_are_read_only() {
    let fixture = Fixture::new();
    let before = fs::read(&fixture.config).unwrap();
    let store = Store::load(fixture.home.path()).unwrap();
    assert!(!store.state.keyboard_layer_enabled);
    fixture.engine.snapshot().unwrap();
    assert!(!fixture.state.exists());
    assert_eq!(fixture.backups(), 0);
    assert_eq!(fs::read(&fixture.config).unwrap(), before);
}
#[test]
fn preservation_disconnect_reconnect_and_backup() {
    let fixture = Fixture::new();
    let before = fixture.read();
    let original_bytes = fs::read(&fixture.config).unwrap();
    let installed = fixture
        .engine
        .activate_native(&KeyboardSettings::default(), &mouse_mapped(), true, true)
        .unwrap();
    assert!(installed.keyboard_layer_active && installed.mouse_layer_active);
    assert!(installed.configuration_changed);
    let current = fixture.read();
    assert_eq!(current["global"], before["global"]);
    assert_eq!(current["custom_root"], before["custom_root"]);
    assert_eq!(current["profiles"][1], before["profiles"][1]);
    for key in ["simple_modifications", "fn_function_keys"] {
        assert_eq!(current["profiles"][0][key], before["profiles"][0][key]);
    }
    assert_eq!(keyboard(&current["profiles"][0])["custom"], "retained");
    assert_eq!(
        current["profiles"][0]["complex_modifications"]["parameters"],
        before["profiles"][0]["complex_modifications"]["parameters"]
    );
    let backups: Vec<_> = fs::read_dir(fixture.config.parent().unwrap())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().contains("endgame-backup"))
        .collect();
    assert_eq!(fs::read(backups[0].path()).unwrap(), original_bytes);
    let disconnect = fixture.engine.reconcile(false, true).unwrap();
    assert!(!disconnect.keyboard_layer_active && disconnect.mouse_layer_active);
    let restored = fixture.read();
    assert_eq!(
        keyboard(&restored["profiles"][0]),
        keyboard(&before["profiles"][0])
    );
    assert_eq!(
        restored["profiles"][0]["virtual_hid_keyboard"],
        before["profiles"][0]["virtual_hid_keyboard"]
    );
    assert!(
        fixture
            .engine
            .reconcile(true, true)
            .unwrap()
            .keyboard_layer_active
    );
    fixture.engine.reconcile(false, false).unwrap();
    let restored = fixture.read();
    assert_eq!(restored["profiles"][0], before["profiles"][0]);
    assert!(
        fixture
            .engine
            .reconcile(true, true)
            .unwrap()
            .keyboard_layer_active
    );
}
#[test]
fn scoped_applies_never_commit_other_device_drafts() {
    let fixture = Fixture::new();
    fixture.activate();
    let mut draft = fixture.engine.snapshot().unwrap().state.settings;
    draft.keyboard.left_alt_as_command = false;
    draft.keyboard.print_screen_action = PrintScreenAction::ScreenshotClipboard;
    draft.mouse = mouse_mapped();
    fixture.engine.save_settings(draft.clone()).unwrap();
    let before_keyboard = keyboard(&fixture.read()["profiles"][0]).clone();
    let mouse = fixture.engine.apply_mouse(&draft.mouse, true).unwrap();
    assert_eq!(mouse.state.applied_keyboard, KeyboardSettings::default());
    assert_eq!(keyboard(&fixture.read()["profiles"][0]), &before_keyboard);
    assert_eq!(mouse.state.settings.keyboard, draft.keyboard);
    let current_mouse_rules: Vec<_> =
        fixture.read()["profiles"][0]["complex_modifications"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| {
                r["manipulators"][0]["from"]
                    .get("pointing_button")
                    .is_some()
            })
            .cloned()
            .collect();
    let mut settings = mouse.state.settings;
    settings.mouse.button4_action = MouseButtonAction::Paste;
    fixture.engine.save_settings(settings).unwrap();
    let keyboard = fixture
        .engine
        .apply_keyboard(&draft.keyboard, true)
        .unwrap();
    assert_eq!(keyboard.state.applied_mouse, mouse_mapped());
    assert_eq!(
        keyboard.state.settings.mouse.button4_action,
        MouseButtonAction::Paste
    );
    let rules: Vec<_> = fixture.read()["profiles"][0]["complex_modifications"]["rules"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| {
            r["manipulators"][0]["from"]
                .get("pointing_button")
                .is_some()
        })
        .cloned()
        .collect();
    assert_eq!(rules, current_mouse_rules);
    let bytes = fs::read(&fixture.config).unwrap();
    assert!(
        !fixture
            .engine
            .reconcile(true, true)
            .unwrap()
            .configuration_changed
    );
    assert_eq!(fs::read(&fixture.config).unwrap(), bytes);
}
#[test]
fn mouse_ignore_is_owned_only_for_nondefault_mappings() {
    let fixture = Fixture::new();
    let original = fixture.read();
    fixture.activate();
    let current = fixture.read();
    assert_eq!(
        pointing(&current["profiles"][0], 8229).unwrap()["ignore"],
        true
    );
    assert!(pointing(&current["profiles"][0], 8212).is_none());
    fixture.engine.apply_mouse(&mouse_mapped(), true).unwrap();
    let current = fixture.read();
    assert_eq!(
        pointing(&current["profiles"][0], 8229).unwrap()["ignore"],
        false
    );
    assert_eq!(
        pointing(&current["profiles"][0], 8212).unwrap()["ignore"],
        false
    );
    assert_eq!(
        current["profiles"][0]["devices"][3],
        original["profiles"][0]["devices"][3]
    );
    fixture
        .engine
        .apply_mouse(&MouseSettings::default(), true)
        .unwrap();
    let current = fixture.read();
    assert_eq!(
        current["profiles"][0]["devices"],
        fixture_after_keyboard_only(&fixture, &original)
    );
    assert_eq!(
        pointing(&current["profiles"][0], 8229),
        pointing(&original["profiles"][0], 8229)
    );
    assert!(pointing(&current["profiles"][0], 8212).is_none());
}
fn fixture_after_keyboard_only(fixture: &Fixture, original: &Value) -> Value {
    let mut devices = original["profiles"][0]["devices"].clone();
    devices[0] = keyboard(&fixture.read()["profiles"][0]).clone();
    devices
}
#[test]
fn concurrent_external_edits_survive_restore() {
    let fixture = Fixture::new();
    fixture
        .engine
        .activate_native(&KeyboardSettings::default(), &mouse_mapped(), true, true)
        .unwrap();
    let mut edited = fixture.read();
    let profile = &mut edited["profiles"][0];
    profile["virtual_hid_keyboard"]["keyboard_type_v2"] = json!("ansi");
    let mods = profile["devices"][0]["simple_modifications"]
        .as_array_mut()
        .unwrap();
    mods.retain(|m| m["from"]["key_code"] != "left_option");
    mods.push(modification("left_option", "f17"));
    profile["devices"][2]["ignore"] = json!(true);
    profile["devices"][2]["new_user_field"] = json!("keep");
    let created = profile["devices"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|d| {
            d["identifiers"]["product_id"] == 8212 && d["identifiers"]["is_pointing_device"] == true
        })
        .unwrap();
    created["user_setting"] = json!(9);
    edited["profiles"].as_array_mut().unwrap().swap(0, 1);
    fixture.write(&edited);
    let result = fixture.engine.remove().unwrap();
    assert!(!result.state.automatic);
    let current = fixture.read();
    assert_eq!(
        current["profiles"][1]["virtual_hid_keyboard"]["keyboard_type_v2"],
        "ansi"
    );
    assert!(
        keyboard(&current["profiles"][1])["simple_modifications"]
            .as_array()
            .unwrap()
            .contains(&modification("left_option", "f17"))
    );
    assert_eq!(
        pointing(&current["profiles"][1], 8229).unwrap()["ignore"],
        true
    );
    assert_eq!(
        pointing(&current["profiles"][1], 8212).unwrap()["user_setting"],
        9
    );
    assert!(
        pointing(&current["profiles"][1], 8212)
            .unwrap()
            .get("ignore")
            .is_none()
    );
}
#[test]
fn renamed_reordered_profiles_preserve_binding() {
    let fixture = Fixture::new();
    fixture.activate();
    let mut current = fixture.read();
    current["profiles"][0]["name"] = json!("New Name");
    current["profiles"].as_array_mut().unwrap().swap(0, 1);
    fixture.write(&current);
    let result = fixture.engine.reconcile(false, false).unwrap();
    assert!(result.configuration_changed);
    assert_eq!(result.selected_profile_name.as_deref(), Some("New Name"));
    assert_eq!(
        keyboard(&fixture.read()["profiles"][1]),
        keyboard(&baseline()["profiles"][0])
    );
}
#[test]
fn foreign_selected_profile_suspends_automatic_and_scoped_applies() {
    let fixture = Fixture::new();
    fixture.activate();
    let mut current = fixture.read();
    current["profiles"][0]["selected"] = json!(false);
    current["profiles"][1]["selected"] = json!(true);
    fixture.write(&current);
    let bytes = fs::read(&fixture.config).unwrap();
    let result = fixture.engine.reconcile(false, false).unwrap();
    assert!(result.sync_suspension_reason.is_some());
    assert!(!result.configuration_changed);
    assert_eq!(result.selected_profile_name.as_deref(), Some("Foreign"));
    assert!(fixture.engine.apply_mouse(&mouse_mapped(), true).is_err());
    assert!(
        fixture
            .engine
            .apply_keyboard(&KeyboardSettings::default(), true)
            .is_err()
    );
    assert_eq!(fs::read(&fixture.config).unwrap(), bytes);
    assert!(
        fixture
            .engine
            .activate_native(
                &KeyboardSettings::default(),
                &MouseSettings::default(),
                true,
                true
            )
            .unwrap()
            .keyboard_layer_active
    );
}
#[test]
fn duplicate_profile_and_device_ambiguity_fails_closed() {
    let fixture = Fixture::new();
    fixture.activate();
    let mut current = fixture.read();
    let mut duplicate = current["profiles"][0].clone();
    duplicate["selected"] = json!(false);
    duplicate["name"] = json!("Duplicate");
    current["profiles"].as_array_mut().unwrap().push(duplicate);
    fixture.write(&current);
    let bytes = fs::read(&fixture.config).unwrap();
    assert!(
        fixture
            .engine
            .reconcile(false, false)
            .unwrap()
            .sync_suspension_reason
            .is_some()
    );
    assert!(fixture.engine.remove().is_err());
    assert_eq!(fs::read(&fixture.config).unwrap(), bytes);
    assert!(!fixture.engine.snapshot().unwrap().state.automatic);
    let fixture = Fixture::new();
    let mut current = fixture.read();
    let duplicate = current["profiles"][0]["devices"][0].clone();
    current["profiles"][0]["devices"]
        .as_array_mut()
        .unwrap()
        .push(duplicate);
    fixture.write(&current);
    let bytes = fs::read(&fixture.config).unwrap();
    assert!(
        fixture
            .engine
            .activate_native(
                &KeyboardSettings::default(),
                &MouseSettings::default(),
                true,
                true
            )
            .is_err()
    );
    assert_eq!(fs::read(&fixture.config).unwrap(), bytes);
}
#[test]
fn no_op_reconcile_preserves_bytes_metadata_and_backup_count() {
    let fixture = Fixture::new();
    fixture.activate();
    let before = fs::read(&fixture.config).unwrap();
    let modified = fs::metadata(&fixture.config).unwrap().modified().unwrap();
    let count = fixture.backups();
    for _ in 0..4 {
        assert!(
            !fixture
                .engine
                .reconcile(true, true)
                .unwrap()
                .configuration_changed
        );
    }
    assert_eq!(before, fs::read(&fixture.config).unwrap());
    assert_eq!(
        modified,
        fs::metadata(&fixture.config).unwrap().modified().unwrap()
    );
    assert_eq!(count, fixture.backups());
}
#[test]
fn community_activation_pause_and_native_resume_are_safe() {
    let fixture = Fixture::new();
    fixture
        .engine
        .activate_native(&KeyboardSettings::default(), &mouse_mapped(), true, true)
        .unwrap();
    let document = json!({"title":"K6 test","rules":[{"description":"Escape","manipulators":[{"type":"basic","from":{"key_code":"caps_lock"},"to":[{"key_code":"escape"}]}]}]});
    let result = fixture
        .engine
        .activate_community("keychron-k6-shortcuts", "Keychron K6 Shortcuts", &document)
        .unwrap();
    assert_eq!(result.state.applied_profile_id, "keychron-k6-shortcuts");
    assert!(!result.keyboard_layer_active);
    assert_eq!(
        pointing(&fixture.read()["profiles"][0], 8229).unwrap()["ignore"],
        true
    );
    let bytes = fs::read(&fixture.config).unwrap();
    assert!(
        !fixture
            .engine
            .reconcile(true, true)
            .unwrap()
            .configuration_changed
    );
    assert!(fixture.engine.apply_mouse(&mouse_mapped(), true).is_err());
    assert_eq!(fs::read(&fixture.config).unwrap(), bytes);
    fixture.engine.set_automatic(false, true, true).unwrap();
    assert_eq!(fs::read(&fixture.config).unwrap(), bytes);
    let result = fixture.engine.set_automatic(true, true, true).unwrap();
    assert_eq!(result.state.applied_profile_id, NATIVE_PROFILE_ID);
    assert_eq!(result.state.applied_mouse, mouse_mapped());
    assert!(result.keyboard_layer_active && result.mouse_layer_active);
    for field in [
        "shell_command",
        "open_application",
        "software_function",
        "mouse_key",
    ] {
        let mut unsafe_doc = document.clone();
        unsafe_doc["rules"][0]["manipulators"][0]["to"][0][field] = json!("blocked");
        let bytes = fs::read(&fixture.config).unwrap();
        assert!(
            fixture
                .engine
                .activate_community("keychron-k6-shortcuts", "K6", &unsafe_doc)
                .is_err()
        );
        assert_eq!(fs::read(&fixture.config).unwrap(), bytes);
    }
}
#[test]
fn hardware_patch_preserves_other_drafts_and_applied_ownership() {
    let fixture = Fixture::new();
    fixture.activate();
    let mut settings = fixture.engine.snapshot().unwrap().state.settings;
    settings.keyboard.menu_as_option = false;
    settings.mouse = mouse_mapped();
    fixture.engine.save_settings(settings.clone()).unwrap();
    let state = fixture.engine.snapshot().unwrap().state;
    let result = fixture
        .engine
        .save_hardware(&json!({"debounce":10,"rgbMode":"off"}))
        .unwrap();
    assert_eq!(result.state.settings.keyboard, settings.keyboard);
    assert_eq!(result.state.settings.mouse, settings.mouse);
    assert_eq!(result.state.applied_keyboard, state.applied_keyboard);
    assert_eq!(result.state.ownership, state.ownership);
    assert_eq!(result.state.settings.hardware["debounce"], 10);
    assert_eq!(result.state.settings.hardware["brightness"], 80);
}
#[test]
fn concurrent_engine_instances_serialize_and_merge_hardware_updates() {
    let fixture = Fixture::new();
    fixture.activate();
    let handles: Vec<_> = (0..12)
        .map(|index| {
            let engine = fixture.engine.clone();
            std::thread::spawn(move || {
                engine
                    .save_hardware(&json!({format!("field{index}"):index}))
                    .unwrap();
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    let settings = fixture.engine.snapshot().unwrap().state.settings;
    for index in 0..12 {
        assert_eq!(settings.hardware[format!("field{index}")], index);
    }
}

fn data(value: &Value) -> plist::Value {
    plist::Value::Data(serde_json::to_vec(value).unwrap())
}
fn base64_json(value: &Value) -> String {
    use base64::{Engine, engine::general_purpose::STANDARD};
    STANDARD.encode(serde_json::to_vec(value).unwrap())
}
fn write_plist(path: &Path, values: plist::Dictionary, binary: bool) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let plist = plist::Value::Dictionary(values);
    if binary {
        plist.to_file_binary(path).unwrap();
    } else {
        plist.to_file_xml(path).unwrap();
    }
}
fn legacy_mappings() -> Value {
    json!({"leftAltAsCommand":true,"leftWindowsAsOption":true,"rightAltAsCommand":true,"rightWindowsAsOption":true,
    "menuAsOption":true,"isoAngleBracketFix":true,"printScreenAction":"screenshotToolbar","homeEndAction":"line",
    "mouseButton4Action":"browserBack","mouseButton5Action":"browserForward","mouseMiddleButtonAction":"missionControl"})
}
#[test]
fn binary_and_xml_legacy_migration_preserves_restore_ownership_and_drafts() {
    for binary in [false, true] {
        let fixture = Fixture::new();
        let original = fixture.read();
        let mut installed = original.clone();
        let mut rules = karabiner::keyboard_rules(&KeyboardSettings::default());
        rules.extend(karabiner::mouse_rules(&mouse_mapped()));
        for rule in &mut rules {
            rule["description"] = json!(format!(
                "EndgameGearMacKeys [{}] Old Layout: {}",
                NATIVE_PROFILE_ID,
                rule["description"].as_str().unwrap()
            ));
        }
        rules.push(original["profiles"][0]["complex_modifications"]["rules"][0].clone());
        installed["profiles"][0]["complex_modifications"]["rules"] = json!(rules);
        let mut mods = vec![modification("caps_lock", "f19")];
        mods.extend(karabiner::keyboard_simple_modifications(
            &KeyboardSettings::default(),
        ));
        installed["profiles"][0]["devices"][0]["simple_modifications"] = json!(mods);
        installed["profiles"][0]["devices"][2]["ignore"] = json!(false);
        installed["profiles"][0]["devices"].as_array_mut().unwrap().push(json!({"identifiers":{"vendor_id":9610,"product_id":8212,"is_pointing_device":true},"ignore":false}));
        installed["profiles"][0]["virtual_hid_keyboard"]["keyboard_type_v2"] = json!("iso");
        fixture.write(&installed);
        let mut identity = installed["profiles"][0].clone();
        identity.as_object_mut().unwrap().remove("name");
        identity.as_object_mut().unwrap().remove("selected");
        let ownership_id = uuid::Uuid::new_v4().to_string().to_uppercase();
        let ownership = json!([{"index":0,"name":"Personal","id":ownership_id,"originalModifications":base64_json(&json!([modification("left_option","f18")])),
            "installedModifications":base64_json(&json!(karabiner::keyboard_simple_modifications(&KeyboardSettings::default()))),
            "originalVirtualType":base64_json(&json!("jis")),"installedVirtualType":"iso","createdDevice":false,
            "profileFingerprint":karabiner::swift_fingerprint(&identity),
            "mouseIgnores":[{"productID":8229,"originalIgnore":true,"createdDevice":false},{"productID":8212,"createdDevice":true}]}]);
        let mut values = plist::Dictionary::new();
        values.insert(
            "lastAppliedMappingConfiguration".into(),
            data(&legacy_mappings()),
        );
        values.insert(
            "lastAppliedProfileID".into(),
            plist::Value::String(NATIVE_PROFILE_ID.into()),
        );
        values.insert(
            "karabinerManagedSettingsOwnership.v1".into(),
            if binary {
                data(&ownership)
            } else {
                plist::Value::String(base64_json(&ownership))
            },
        );
        values.insert("karabinerAutomaticProfileTarget.v1".into(),data(&json!({"name":"Personal","fingerprint":karabiner::swift_fingerprint(&identity),"ownershipID":ownership_id})));
        values.insert(
            "keyboard.leftAltAsCommand".into(),
            plist::Value::Boolean(false),
        );
        values.insert(
            "mouse.button4Action".into(),
            plist::Value::String("paste".into()),
        );
        values.insert(
            "mouse.desiredDebounce".into(),
            plist::Value::Integer(10.into()),
        );
        values.insert(
            "mouse.desiredRGBMode".into(),
            plist::Value::String("off".into()),
        );
        write_plist(&fixture.plist(), values, binary);
        let plist_bytes = fs::read(fixture.plist()).unwrap();
        let config_bytes = fs::read(&fixture.config).unwrap();
        let state = Store::load(fixture.home.path()).unwrap().state;
        assert!(!state.settings.keyboard.left_alt_as_command);
        assert!(state.applied_keyboard.left_alt_as_command);
        assert_eq!(
            state.settings.mouse.button4_action,
            MouseButtonAction::Paste
        );
        assert_eq!(state.applied_mouse, mouse_mapped());
        assert_eq!(state.settings.hardware["debounce"], 10);
        assert!(state.migrated_legacy);
        assert_eq!(state.ownership[0].original_virtual_type, Some(json!("jis")));
        assert_eq!(fs::read(&fixture.config).unwrap(), config_bytes);
        assert!(!fixture.state.exists());
        assert!(
            !fixture
                .engine
                .reconcile(true, true)
                .unwrap()
                .configuration_changed
        );
        assert_eq!(fs::read(&fixture.config).unwrap(), config_bytes);
        fixture.engine.remove().unwrap();
        let restored = fixture.read();
        assert_eq!(restored["profiles"][0], original["profiles"][0]);
        assert_eq!(fs::read(fixture.plist()).unwrap(), plist_bytes);
    }
}
#[test]
fn migration_recovers_installed_actions_not_unsaved_plist_drafts() {
    let fixture = Fixture::new();
    let applied = KeyboardSettings {
        print_screen_action: PrintScreenAction::ScreenshotSelection,
        home_end_action: HomeEndAction::Document,
        ..KeyboardSettings::default()
    };
    let mut current = fixture.read();
    let mut rules = karabiner::keyboard_rules(&applied);
    for rule in &mut rules {
        rule["description"] = json!(format!(
            "MacPeripheralStudio: {}",
            rule["description"].as_str().unwrap()
        ));
    }
    current["profiles"][0]["complex_modifications"]["rules"] = json!(rules);
    current["profiles"][0]["devices"][0]["simple_modifications"] =
        json!(karabiner::keyboard_simple_modifications(&applied));
    fixture.write(&current);
    let mut values = plist::Dictionary::new();
    values.insert(
        "keyboard.printScreenAction".into(),
        plist::Value::String("unchanged".into()),
    );
    values.insert(
        "keyboard.homeEndAction".into(),
        plist::Value::String("line".into()),
    );
    write_plist(&fixture.plist(), values, true);
    let state = Store::load(fixture.home.path()).unwrap().state;
    assert_eq!(state.applied_keyboard, applied);
    assert_eq!(
        state.settings.keyboard.print_screen_action,
        PrintScreenAction::Unchanged
    );
    assert!(state.keyboard_layer_enabled);
}
#[test]
fn malformed_legacy_ownership_and_unknown_managed_rules_fail_closed() {
    let fixture = Fixture::new();
    let mut values = plist::Dictionary::new();
    values.insert(
        "karabinerManagedSettingsOwnership.v1".into(),
        plist::Value::Data(b"invalid".to_vec()),
    );
    write_plist(&fixture.plist(), values, true);
    assert!(Store::load(fixture.home.path()).is_err());
    assert!(
        fixture
            .engine
            .apply_mouse(&MouseSettings::default(), true)
            .is_err()
    );
    let fixture = Fixture::new();
    let mut current = fixture.read();
    current["profiles"][0]["complex_modifications"]["rules"][0]["description"] =
        json!("MacPeripheralStudio: Foreign changed body");
    fixture.write(&current);
    let before = fs::read(&fixture.config).unwrap();
    assert!(
        fixture
            .engine
            .activate_native(
                &KeyboardSettings::default(),
                &MouseSettings::default(),
                true,
                true
            )
            .is_err()
    );
    assert_eq!(fs::read(&fixture.config).unwrap(), before);
}

#[test]
fn swift_foundation_fingerprint_matches_independent_reference() {
    // Generated with Foundation JSONSerialization + CryptoKit, not the Rust formatter.
    let value =
        json!({"a":{"s":"https://foo/a","b":[1,2]},"empty":[],"emptyObject":{},"none":null});
    assert_eq!(
        karabiner::swift_fingerprint(&value),
        "605d7bae6408b267cf9a524a0579b2455ee87ff4831924e71d9f5483579b1642"
    );
}
fn hash(value: &Value) -> String {
    fn sort(value: &mut Value) {
        match value {
            Value::Object(map) => {
                map.sort_keys();
                for value in map.values_mut() {
                    sort(value);
                }
            }
            Value::Array(items) => {
                for value in items {
                    sort(value);
                }
            }
            _ => (),
        }
    }
    let mut value = value.clone();
    sort(&mut value);
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(serde_json::to_vec(&value).unwrap()))
}
fn raw_hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}
#[test]
fn journal_recovery_chooses_disk_state_without_read_side_effects() {
    for committed in [false, true] {
        let fixture = Fixture::new();
        fixture.activate();
        let old = fixture.engine.snapshot().unwrap().state;
        let old_config = fixture.read();
        let old_bytes = fs::read(&fixture.config).unwrap();
        let state_bytes = fs::read(&fixture.state).unwrap();
        let mut new = old.clone();
        new.automatic = false;
        let mut new_config = old_config.clone();
        new_config["global"]["transaction_test"] = json!(true);
        let new_bytes = serde_json::to_vec_pretty(&new_config).unwrap();
        let journal_path = fixture.state.with_extension("transaction.json");
        let journal = json!({"version":1,"old_hash":hash(&old_config),"new_hash":hash(&new_config),
            "old_config_bytes_hash":raw_hash(&old_bytes),"new_config_bytes_hash":raw_hash(&new_bytes),
            "old_state_bytes_hash":raw_hash(&state_bytes),"old_state":old,"new_state":new});
        fs::write(&journal_path, serde_json::to_vec(&journal).unwrap()).unwrap();
        if committed {
            fs::write(&fixture.config, &new_bytes).unwrap();
        }
        let expected = if committed { &new } else { &old };
        assert_eq!(fixture.engine.snapshot().unwrap().state, *expected);
        assert!(journal_path.exists());
        assert_eq!(fs::read(&fixture.state).unwrap(), state_bytes);
        fixture
            .engine
            .save_hardware(&json!({"recovery_test":true}))
            .unwrap();
        assert!(!journal_path.exists());
        assert_eq!(
            fixture.engine.snapshot().unwrap().state.automatic,
            expected.automatic
        );
        assert_eq!(
            fixture.read(),
            if committed { new_config } else { old_config }
        );
    }
}
#[test]
fn conflicting_journal_preserves_configuration_state_and_evidence() {
    let fixture = Fixture::new();
    fixture.activate();
    let state = fixture.engine.snapshot().unwrap().state;
    let config = fixture.read();
    let config_bytes = fs::read(&fixture.config).unwrap();
    let state_bytes = fs::read(&fixture.state).unwrap();
    let path = fixture.state.with_extension("transaction.json");
    let journal = json!({"version":1,"old_hash":hash(&config),"new_hash":"not-current","old_config_bytes_hash":raw_hash(&config_bytes),
        "new_config_bytes_hash":"not-current","old_state_bytes_hash":raw_hash(&state_bytes),"old_state":state,"new_state":state});
    fs::write(&path, serde_json::to_vec(&journal).unwrap()).unwrap();
    let journal_bytes = fs::read(&path).unwrap();
    let mut edited = config;
    edited["foreign_external_edit"] = json!(true);
    fixture.write(&edited);
    let edited_bytes = fs::read(&fixture.config).unwrap();
    assert!(fixture.engine.reconcile(false, false).is_err());
    assert!(fixture.engine.remove().is_err());
    assert_eq!(fs::read(&fixture.config).unwrap(), edited_bytes);
    assert_eq!(fs::read(&fixture.state).unwrap(), state_bytes);
    assert_eq!(fs::read(&path).unwrap(), journal_bytes);
}
#[test]
fn state_only_journal_recovery_prefers_new_state() {
    let fixture = Fixture::new();
    fixture.activate();
    let old = fixture.engine.snapshot().unwrap().state;
    let mut new = old.clone();
    new.automatic = false;
    let config = fixture.read();
    let config_bytes = fs::read(&fixture.config).unwrap();
    let state_bytes = fs::read(&fixture.state).unwrap();
    let path = fixture.state.with_extension("transaction.json");
    fs::write(&path,serde_json::to_vec(&json!({"version":1,"old_hash":hash(&config),"new_hash":hash(&config),
        "old_config_bytes_hash":raw_hash(&config_bytes),"new_config_bytes_hash":raw_hash(&config_bytes),
        "old_state_bytes_hash":raw_hash(&state_bytes),"old_state":old,"new_state":new})).unwrap()).unwrap();
    assert!(!fixture.engine.snapshot().unwrap().state.automatic);
    fixture
        .engine
        .save_hardware(&json!({"debounce":10}))
        .unwrap();
    assert!(!path.exists());
    assert_eq!(fs::read(&fixture.config).unwrap(), config_bytes);
}
#[test]
fn unexpected_state_edit_during_recovery_blocks_writes() {
    let fixture = Fixture::new();
    fixture.activate();
    let old = fixture.engine.snapshot().unwrap().state;
    let mut new = old.clone();
    new.automatic = false;
    let config = fixture.read();
    let config_bytes = fs::read(&fixture.config).unwrap();
    let state_bytes = fs::read(&fixture.state).unwrap();
    let path = fixture.state.with_extension("transaction.json");
    fs::write(&path,serde_json::to_vec(&json!({"version":1,"old_hash":hash(&config),"new_hash":hash(&config),
        "old_config_bytes_hash":raw_hash(&config_bytes),"new_config_bytes_hash":raw_hash(&config_bytes),
        "old_state_bytes_hash":raw_hash(&state_bytes),"old_state":old,"new_state":new})).unwrap()).unwrap();
    let mut changed_state = old.clone();
    changed_state.settings.mouse.button4_action = MouseButtonAction::Paste;
    fs::write(
        &fixture.state,
        serde_json::to_vec_pretty(&changed_state).unwrap(),
    )
    .unwrap();
    let edited_bytes = fs::read(&fixture.state).unwrap();
    assert!(
        fixture
            .engine
            .save_hardware(&json!({"debounce":12}))
            .is_err()
    );
    assert_eq!(fs::read(&fixture.state).unwrap(), edited_bytes);
    assert!(path.exists());
}
#[test]
fn legacy_interrupted_journal_is_imported_without_mutating_v3_files() {
    let fixture = Fixture::new();
    let values = plist::Dictionary::new();
    write_plist(&fixture.plist(), values, true);
    let journal_path = fixture
        .state
        .parent()
        .unwrap()
        .join("karabiner-transaction.json");
    fs::create_dir_all(journal_path.parent().unwrap()).unwrap();
    let tx = json!({"ownership":[],"appliedMappings":legacy_mappings(),"appliedProfileID":NATIVE_PROFILE_ID,
        "keyboardLayerEnabled":true,"automatic":false});
    let hash = karabiner::swift_fingerprint(&fixture.read());
    let bytes = serde_json::to_vec(
        &json!({"oldHash":"old-other-hash","newHash":hash,"oldState":tx,"newState":tx}),
    )
    .unwrap();
    fs::write(&journal_path, &bytes).unwrap();
    let plist_bytes = fs::read(fixture.plist()).unwrap();
    let state = Store::load(fixture.home.path()).unwrap().state;
    assert!(!state.automatic);
    assert_eq!(state.applied_mouse, mouse_mapped());
    fixture
        .engine
        .save_hardware(&json!({"debounce":12}))
        .unwrap();
    assert_eq!(fs::read(&journal_path).unwrap(), bytes);
    assert_eq!(fs::read(fixture.plist()).unwrap(), plist_bytes);
}
#[test]
fn all_owned_identity_evidence_changed_requires_explicit_resolution() {
    let fixture = Fixture::new();
    fixture.activate();
    let mut edited = fixture.read();
    edited["profiles"][0]["name"] = json!("Renamed and externally replaced");
    edited["profiles"][0]["virtual_hid_keyboard"]["keyboard_type_v2"] = json!("ansi");
    edited["profiles"][0]["devices"][0]["simple_modifications"] =
        json!([modification("left_option", "f17")]);
    fixture.write(&edited);
    let bytes = fs::read(&fixture.config).unwrap();
    assert!(
        fixture
            .engine
            .reconcile(false, false)
            .unwrap()
            .sync_suspension_reason
            .is_some()
    );
    assert!(fixture.engine.remove().is_err());
    assert_eq!(fs::read(&fixture.config).unwrap(), bytes);
}
#[test]
fn legacy_float_hash_matches_foundation_reference() {
    let value =
        json!({"zero":0.0,"one":1.0,"tiny":1e-7,"big":1e20,"slash":"a/b","unicode":"Gr\u{fc}sse"});
    assert_eq!(
        karabiner::swift_fingerprint(&value),
        "247f8aaad5be5327da8f15d1e6c76066767fd5cf9e752ca9fd9173c9df5b6457"
    );
}
#[test]
fn malformed_state_does_not_discard_ownership() {
    let fixture = Fixture::new();
    fixture.activate();
    let mut state: Value = serde_json::from_slice(&fs::read(&fixture.state).unwrap()).unwrap();
    state.as_object_mut().unwrap().remove("ownership");
    fs::write(&fixture.state, serde_json::to_vec(&state).unwrap()).unwrap();
    let config_bytes = fs::read(&fixture.config).unwrap();
    assert!(
        fixture
            .engine
            .activate_native(
                &KeyboardSettings::default(),
                &MouseSettings::default(),
                true,
                true
            )
            .is_err()
    );
    assert_eq!(fs::read(&fixture.config).unwrap(), config_bytes);
}
#[test]
fn legacy_iso_without_original_is_never_guessed_as_ansi() {
    for connected_first in [false, true] {
        let fixture = Fixture::new();
        let mut current = fixture.read();
        current["profiles"][0]["virtual_hid_keyboard"]["keyboard_type_v2"] = json!("iso");
        let mut rules = karabiner::keyboard_rules(&KeyboardSettings::default());
        for rule in &mut rules {
            rule["description"] = json!(format!(
                "EndgameGearMacKeys: {}",
                rule["description"].as_str().unwrap()
            ));
        }
        rules.push(current["profiles"][0]["complex_modifications"]["rules"][0].clone());
        current["profiles"][0]["complex_modifications"]["rules"] = json!(rules);
        let mut mods = vec![modification("caps_lock", "f19")];
        mods.extend(karabiner::keyboard_simple_modifications(
            &KeyboardSettings::default(),
        ));
        current["profiles"][0]["devices"][0]["simple_modifications"] = json!(mods);
        fixture.write(&current);
        fixture.engine.reconcile(connected_first, false).unwrap();
        fixture.engine.reconcile(false, false).unwrap();
        assert_eq!(
            fixture.read()["profiles"][0]["virtual_hid_keyboard"]["keyboard_type_v2"],
            "iso"
        );
        assert_eq!(
            keyboard(&fixture.read()["profiles"][0])["simple_modifications"],
            json!([modification("caps_lock", "f19")])
        );
    }
}
#[test]
fn missing_original_virtual_type_is_restored_and_other_virtual_settings_survive() {
    let fixture = Fixture::new();
    let mut original = fixture.read();
    original["profiles"][0]["virtual_hid_keyboard"]
        .as_object_mut()
        .unwrap()
        .remove("keyboard_type_v2");
    fixture.write(&original);
    fixture.activate();
    fixture.engine.reconcile(false, false).unwrap();
    assert_eq!(
        fixture.read()["profiles"][0]["virtual_hid_keyboard"],
        original["profiles"][0]["virtual_hid_keyboard"]
    );
}
#[test]
fn restored_modifier_deletion_is_not_resurrected_on_mouse_refresh_or_restart() {
    let fixture = Fixture::new();
    fixture
        .engine
        .activate_native(&KeyboardSettings::default(), &mouse_mapped(), true, true)
        .unwrap();
    fixture.engine.reconcile(false, true).unwrap();
    let mut edited = fixture.read();
    edited["profiles"][0]["devices"][0]["simple_modifications"]
        .as_array_mut()
        .unwrap()
        .retain(|m| m["from"]["key_code"] != "left_option");
    fixture.write(&edited);
    let bytes = fs::read(&fixture.config).unwrap();
    assert!(
        !fixture
            .engine
            .reconcile(false, true)
            .unwrap()
            .configuration_changed
    );
    let fresh = Karabiner::new(&fixture.config, &fixture.state);
    assert!(!fresh.reconcile(false, true).unwrap().configuration_changed);
    assert_eq!(fs::read(&fixture.config).unwrap(), bytes);
}
#[test]
fn paused_keyboard_still_reconciles_mouse_disconnect_without_touching_keyboard() {
    let fixture = Fixture::new();
    fixture
        .engine
        .activate_native(&KeyboardSettings::default(), &mouse_mapped(), true, true)
        .unwrap();
    fixture.engine.set_automatic(false, true, true).unwrap();
    let original_keyboard = keyboard(&fixture.read()["profiles"][0]).clone();
    let virtual_type = fixture.read()["profiles"][0]["virtual_hid_keyboard"].clone();
    let result = fixture.engine.reconcile(false, false).unwrap();
    assert!(result.configuration_changed);
    assert!(!result.mouse_layer_active);
    assert!(!result.keyboard_layer_active);
    assert_eq!(keyboard(&fixture.read()["profiles"][0]), &original_keyboard);
    assert_eq!(
        fixture.read()["profiles"][0]["virtual_hid_keyboard"],
        virtual_type
    );
    assert_eq!(
        pointing(&fixture.read()["profiles"][0], 8229).unwrap()["ignore"],
        true
    );
    assert!(
        fixture
            .engine
            .reconcile(false, true)
            .unwrap()
            .mouse_layer_active
    );
}
#[test]
fn external_deletion_of_owned_mapping_is_respected_on_restore() {
    let fixture = Fixture::new();
    fixture.activate();
    let mut edited = fixture.read();
    edited["profiles"][0]["devices"][0]["simple_modifications"]
        .as_array_mut()
        .unwrap()
        .retain(|m| m["from"]["key_code"] != "left_option");
    fixture.write(&edited);
    fixture.engine.remove().unwrap();
    assert!(
        !keyboard(&fixture.read()["profiles"][0])["simple_modifications"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["from"]["key_code"] == "left_option")
    );
}
#[test]
fn store_save_merges_drafts_without_reverting_engine_applied_state() {
    let fixture = Fixture::new();
    let mut stale = Store::load(fixture.home.path()).unwrap();
    fixture
        .engine
        .activate_native(&KeyboardSettings::default(), &mouse_mapped(), true, true)
        .unwrap();
    stale.state.settings.keyboard.menu_as_option = false;
    stale.save().unwrap();
    let current = fixture.engine.snapshot().unwrap().state;
    assert_eq!(current.applied_mouse, mouse_mapped());
    assert!(!current.ownership.is_empty());
    assert!(!current.settings.keyboard.menu_as_option);
}

#[test]
fn stale_store_saves_preserve_concurrent_drafts_and_hardware() {
    let fixture = Fixture::new();
    fixture.activate();
    let mut first = Store::load(fixture.home.path()).unwrap();
    let mut second = Store::load(fixture.home.path()).unwrap();
    first.state.settings.keyboard.menu_as_option = false;
    second.state.settings.mouse = mouse_mapped();
    second.save().unwrap();
    fixture
        .engine
        .save_hardware(&json!({"debounce":12}))
        .unwrap();
    first.save().unwrap();
    let state = fixture.engine.snapshot().unwrap().state;
    assert!(!state.settings.keyboard.menu_as_option);
    assert_eq!(state.settings.mouse, mouse_mapped());
    assert_eq!(state.settings.hardware["debounce"], 12);
    assert_eq!(state.applied_mouse, MouseSettings::default());
}

#[test]
fn read_only_snapshot_with_discovery_does_not_report_disconnected_layers_active() {
    let fixture = Fixture::new();
    fixture
        .engine
        .activate_native(&KeyboardSettings::default(), &mouse_mapped(), true, true)
        .unwrap();
    let before = fs::read(&fixture.config).unwrap();
    let snapshot = fixture
        .engine
        .snapshot_with_connections(false, false)
        .unwrap();
    assert!(!snapshot.keyboard_layer_active && !snapshot.mouse_layer_active);
    assert!(snapshot.managed_profile_installed);
    assert_eq!(fs::read(&fixture.config).unwrap(), before);
    let connected = fixture
        .engine
        .snapshot_with_connections(true, true)
        .unwrap();
    assert!(connected.keyboard_layer_active && connected.mouse_layer_active);
}
#[test]
fn unrelated_mouse_drift_does_not_hide_simple_only_owned_keyboard_layer() {
    let fixture = Fixture::new();
    let keyboard = KeyboardSettings {
        print_screen_action: PrintScreenAction::Unchanged,
        home_end_action: HomeEndAction::Unchanged,
        ..KeyboardSettings::default()
    };
    fixture
        .engine
        .activate_native(&keyboard, &mouse_mapped(), true, true)
        .unwrap();
    let mut edited = fixture.read();
    edited["profiles"][0]["devices"][2]["ignore"] = json!(true);
    fixture.write(&edited);
    assert!(
        fixture
            .engine
            .snapshot_with_connections(true, true)
            .unwrap()
            .keyboard_layer_active
    );
    assert!(
        !fixture
            .engine
            .snapshot_with_connections(false, true)
            .unwrap()
            .keyboard_layer_active
    );
}
#[test]
fn overwritten_foreign_settings_are_remembered_before_next_overlay() {
    let fixture = Fixture::new();
    fixture
        .engine
        .activate_native(&KeyboardSettings::default(), &mouse_mapped(), true, true)
        .unwrap();
    let mut edited = fixture.read();
    let modifiers = edited["profiles"][0]["devices"][0]["simple_modifications"]
        .as_array_mut()
        .unwrap();
    modifiers.retain(|m| m["from"]["key_code"] != "left_option");
    modifiers.push(modification("left_option", "f17"));
    edited["profiles"][0]["virtual_hid_keyboard"]["keyboard_type_v2"] = json!("ansi");
    edited["profiles"][0]["devices"][2]
        .as_object_mut()
        .unwrap()
        .remove("ignore");
    fixture.write(&edited);
    fixture.engine.reconcile(true, true).unwrap();
    fixture.engine.remove().unwrap();
    let current = fixture.read();
    assert_eq!(
        current["profiles"][0]["virtual_hid_keyboard"]["keyboard_type_v2"],
        "ansi"
    );
    assert!(
        keyboard(&current["profiles"][0])["simple_modifications"]
            .as_array()
            .unwrap()
            .contains(&modification("left_option", "f17"))
    );
    assert!(
        !keyboard(&current["profiles"][0])["simple_modifications"]
            .as_array()
            .unwrap()
            .contains(&modification("left_option", "f18"))
    );
    assert!(
        pointing(&current["profiles"][0], 8229)
            .unwrap()
            .get("ignore")
            .is_none()
    );
}

#[test]
fn deleted_owned_mapping_is_not_resurrected_after_automatic_overlay_and_restore() {
    let fixture = Fixture::new();
    fixture.activate();
    let mut edited = fixture.read();
    edited["profiles"][0]["devices"][0]["simple_modifications"]
        .as_array_mut()
        .unwrap()
        .retain(|m| m["from"]["key_code"] != "left_option");
    fixture.write(&edited);
    fixture.engine.reconcile(true, true).unwrap();
    fixture.engine.remove().unwrap();
    assert!(
        !keyboard(&fixture.read()["profiles"][0])["simple_modifications"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["from"]["key_code"] == "left_option")
    );
}

#[test]
fn removal_survives_discovery_and_reconnect_with_mouse_drafts() {
    let fixture = Fixture::new();
    fixture
        .engine
        .activate_native(&KeyboardSettings::default(), &mouse_mapped(), true, true)
        .unwrap();
    fixture.engine.remove().unwrap();
    let restored = fs::read(&fixture.config).unwrap();
    let restarted = Karabiner::new(&fixture.config, &fixture.state);
    for connected in [true, false, true] {
        let s = restarted.reconcile(connected, connected).unwrap();
        assert!(!s.mouse_layer_active && !s.keyboard_layer_active);
        assert_eq!(fs::read(&fixture.config).unwrap(), restored);
        assert_eq!(s.state.settings.mouse, mouse_mapped());
    }
    assert!(
        restarted
            .set_automatic(true, true, true)
            .unwrap()
            .mouse_layer_active
    );
}

#[test]
fn named_layouts_roundtrip_without_touching_karabiner_or_hardware() {
    let fixture = Fixture::new();
    fixture.activate();
    let before = fixture.engine.snapshot().unwrap();
    let config = fs::read(&fixture.config).unwrap();
    let backups = fixture.backups();
    let mut saved = config::Layout::capture(&before.state.settings);
    saved.keyboard.menu_as_option = false;
    saved.mouse = mouse_mapped();
    for name in ["", "   ", "Bad\nName", &"x".repeat(33)] {
        assert!(fixture.engine.edit_layout(name, &saved, false).is_err());
    }
    fixture
        .engine
        .edit_layout("  Büro  ", &saved, false)
        .unwrap();
    let fresh = Karabiner::new(&fixture.config, &fixture.state);
    let mut after = fresh.snapshot().unwrap().state;
    let layout = after.personal_layouts.remove("Büro").unwrap();
    assert_eq!(layout, saved);
    assert_eq!(after, before.state);
    let mut draft = after.settings.clone();
    layout.load_into(&mut draft);
    assert_eq!(draft.hardware, after.settings.hardware);
    assert_eq!(draft.mouse, mouse_mapped());
    assert!(!draft.keyboard.menu_as_option);
    assert!(fresh.edit_layout("BÜRO", &saved, false).is_err());
    assert!(
        fresh
            .edit_layout("Büro", &config::Layout::capture(&after.settings), true)
            .is_err()
    );
    fresh.edit_layout("Büro", &saved, true).unwrap();
    assert_eq!(fresh.snapshot().unwrap().state, before.state);
    assert_eq!(fixture.backups(), backups);
    assert_eq!(fs::read(&fixture.config).unwrap(), config);
}

#[test]
fn checked_changes_reject_a_swap_between_identical_named_profiles_without_writing() {
    let fixture = Fixture::new();
    // Once selected, either profile has identical contents. The reviewed index matters.
    let mut current = json!({"profiles": [
        {"name":"Work", "selected":true},
        {"name":"Work", "selected":false}
    ]});
    fixture.write(&current);
    let expected = fixture.engine.snapshot().unwrap().selected_target.unwrap();
    current["profiles"].as_array_mut().unwrap().swap(0, 1);
    fixture.write(&current);
    let before = fs::read(&fixture.config).unwrap();
    let doc = json!({"title":"K6","rules":[{"description":"Escape","manipulators":[
        {"type":"basic","from":{"key_code":"caps_lock"},"to":[{"key_code":"escape"}]}
    ]}]});
    let keys = KeyboardSettings::default();
    let mouse = mouse_mapped();
    let engine = &fixture.engine;
    for result in [
        engine.activate_native_checked(&keys, &mouse, true, true, &expected),
        engine.activate_community_checked("keychron-k6-shortcuts", "K6", &doc, &expected),
        engine.set_automatic_checked(true, true, true, &expected),
        engine.apply_keyboard_checked(&keys, true, &expected),
        engine.apply_mouse_checked(&mouse, true, &expected),
    ] {
        let error = result.unwrap_err().to_string();
        assert!(
            error.contains("selected Karabiner profile changed"),
            "{error}"
        );
    }
    assert_eq!(fs::read(&fixture.config).unwrap(), before);
    assert!(!fixture.state.exists());
    assert_eq!(fixture.backups(), 0);
}

#[test]
fn checked_changes_reject_edits_to_the_reviewed_profile_but_preserve_unrelated_edits() {
    let fixture = Fixture::new();
    fixture.activate();
    let expected = fixture.engine.snapshot().unwrap().selected_target.unwrap();
    let mut edited = fixture.read();
    edited["profiles"][0]["virtual_hid_keyboard"]["country_code"] = json!(11);
    fixture.write(&edited);
    let before = fs::read(&fixture.config).unwrap();
    let state = fs::read(&fixture.state).unwrap();
    let backups = fixture.backups();
    assert!(
        fixture
            .engine
            .apply_mouse_checked(&mouse_mapped(), true, &expected)
            .is_err()
    );
    assert_eq!(fs::read(&fixture.config).unwrap(), before);
    assert_eq!(fs::read(&fixture.state).unwrap(), state);
    assert_eq!(fixture.backups(), backups);

    let refreshed = fixture.engine.snapshot().unwrap().selected_target.unwrap();
    assert_ne!(refreshed, expected);
    edited["profiles"][1]["name"] = json!("Other work");
    fixture.write(&edited);
    let applied = fixture
        .engine
        .apply_mouse_checked(&mouse_mapped(), true, &refreshed)
        .unwrap();
    assert!(applied.mouse_layer_active);
    let after = fixture.read();
    assert_eq!(after["profiles"][1], edited["profiles"][1]);
    assert_eq!(
        after["profiles"][0]["virtual_hid_keyboard"]["country_code"],
        11
    );
}

#[test]
fn approval_to_create_the_first_profile_cannot_retarget_an_existing_profile() {
    let fixture = Fixture::new();
    fixture.write(&json!({"profiles":[]}));
    let expected = fixture.engine.snapshot().unwrap().selected_target.unwrap();
    let activate = || {
        fixture.engine.activate_native_checked(
            &KeyboardSettings::default(),
            &mouse_mapped(),
            true,
            true,
            &expected,
        )
    };
    fixture.write(&json!({"profiles":[{"name":"External"}]}));
    let before = fs::read(&fixture.config).unwrap();
    assert!(activate().is_err());
    assert_eq!(fs::read(&fixture.config).unwrap(), before);
    assert!(!fixture.state.exists());
    assert_eq!(fixture.backups(), 0);

    fixture.write(&json!({}));
    let created = activate().unwrap();
    assert_eq!(
        created.selected_profile_name.as_deref(),
        Some("Default profile")
    );
    assert_ne!(created.selected_target.as_deref(), Some(expected.as_str()));
    assert!(created.keyboard_layer_active && created.mouse_layer_active);
}

#[test]
fn removing_a_community_profile_returns_to_paused_native_drafts() {
    let fixture = Fixture::new();
    fixture
        .engine
        .activate_native(&KeyboardSettings::default(), &mouse_mapped(), true, true)
        .unwrap();
    let document = json!({"title":"K6","rules":[{"description":"Escape","manipulators":[{"type":"basic","from":{"key_code":"caps_lock"},"to":[{"key_code":"escape"}]}]}]});
    fixture
        .engine
        .activate_community("keychron-k6-shortcuts", "K6", &document)
        .unwrap();
    fixture.engine.remove().unwrap();
    let restored = fs::read(&fixture.config).unwrap();
    let s = fixture.engine.reconcile(true, true).unwrap();
    assert_eq!(s.state.applied_profile_id, NATIVE_PROFILE_ID);
    assert_eq!(s.state.selected_profile_id, NATIVE_PROFILE_ID);
    assert!(!s.state.automatic && !s.keyboard_layer_active && !s.mouse_layer_active);
    assert_eq!(s.state.settings.mouse, mouse_mapped());
    assert_eq!(fs::read(&fixture.config).unwrap(), restored);
}
