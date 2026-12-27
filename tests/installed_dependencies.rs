use mac_peripheral_studio::{
    config::{KeyboardSettings, MouseButtonAction, MouseSettings},
    karabiner, native,
};

#[test]
#[ignore = "Uses the locally installed Karabiner CLI; configuration is never changed"]
fn generated_rules_pass_the_installed_karabiner_validator() {
    native::lint_rules(&karabiner::keyboard_rules(&KeyboardSettings::default())).unwrap();
    for action in [
        MouseButtonAction::Unchanged,
        MouseButtonAction::BrowserBack,
        MouseButtonAction::BrowserForward,
        MouseButtonAction::DesktopLeft,
        MouseButtonAction::DesktopRight,
        MouseButtonAction::MissionControl,
        MouseButtonAction::Copy,
        MouseButtonAction::Paste,
    ] {
        native::lint_rules(&karabiner::mouse_rules(&MouseSettings {
            button4_action: action,
            button5_action: action,
            middle_button_action: action,
        }))
        .unwrap();
    }
}

#[test]
#[ignore = "Fetches public community profiles and validates them; does not activate them"]
fn community_catalog_is_downloadable_and_safe() {
    for file in [
        "keychron-k6-shortcuts.json",
        "keychron_k6_better_escape.json",
        "keychron_k6_escapemods.json",
        "keychron_k6_remap_page_down_page_up.json",
        "keychron_k6_useful_escape_caps_lock.json",
        "keychron-k6-spanish-accents.json",
        "keychron-k6-es-latam.json",
        "duhl-k6-pro-remaps.json",
    ] {
        let document = native::download_profile(file).unwrap_or_else(|e| panic!("{file}: {e:#}"));
        karabiner::validate_community(&document).unwrap_or_else(|e| panic!("{file}: {e:#}"));
        native::lint_rules(document["rules"].as_array().unwrap())
            .unwrap_or_else(|e| panic!("{file}: {e:#}"));
    }
}
