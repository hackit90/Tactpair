#[allow(dead_code)]
#[path = "../src/packets.rs"]
mod packets;

use packets::*;

fn golden(prefix: &[u8]) -> Report {
    let mut report = [0; REPORT_SIZE];
    report[..prefix.len()].copy_from_slice(prefix);
    report
}

fn response(opcode: u8, value: u8) -> Report {
    let mut reply = [0; REPORT_SIZE];
    reply[0] = 0xA1;
    reply[5] = opcode;
    reply[6] = value;
    reply
}

#[test]
fn default_lighting_and_serde_contract() {
    let config = LightingConfig::default();
    assert_eq!(config.mode, RgbMode::Spectrum);
    assert_eq!((config.speed, config.brightness), (13, 80));
    assert_eq!((config.red, config.green, config.blue), (73, 221, 97));
    assert_eq!(
        serde_json::from_str::<LightingConfig>("{}").unwrap(),
        config
    );
    for mode in RgbMode::ALL {
        let encoded = serde_json::to_string(&mode).unwrap();
        assert_eq!(serde_json::from_str::<RgbMode>(&encoded).unwrap(), mode);
        assert!(!mode.title().is_empty());
        assert_eq!(
            mode.uses_color(),
            matches!(mode, RgbMode::Static | RgbMode::Breathing | RgbMode::Rave)
        );
        assert_eq!(
            mode.uses_speed(),
            !matches!(mode, RgbMode::Off | RgbMode::Static)
        );
    }
    assert!(serde_json::from_str::<RgbMode>("\"dfu\"").is_err());
}

#[test]
fn read_queries_are_exact_native_frames() {
    assert_eq!(REPORT_ID, 0);
    assert_eq!(battery_command(), golden(&[0, 0, 2, 2, 0, 0x83]));
    assert_eq!(firmware_command(false), golden(&[0, 0, 0, 3, 0, 0x81]));
    assert_eq!(firmware_command(true), golden(&[0, 0, 2, 3, 0, 0x81]));
    assert_eq!(profile_command(), golden(&[0, 0, 2, 1, 0, 0x85]));
    for profile in 1..=3 {
        assert_eq!(
            debounce_read_command(profile).unwrap(),
            golden(&[0, 0, 2, 2, 0, 0x88, profile])
        );
    }
    for query in [
        battery_command(),
        firmware_command(false),
        firmware_command(true),
        profile_command(),
        debounce_read_command(2).unwrap(),
    ] {
        validate_read_command(&query).unwrap();
        validate_command(&query).unwrap();
        assert!(validate_persistent_command(&query).is_err());
    }
}

#[test]
fn independent_rgb_golden_packets_for_all_profiles() {
    let fixtures = [
        (RgbMode::Off, vec![0, 0, 2, 5, 2, 0, 1, 255, 0]),
        (
            RgbMode::Static,
            vec![0, 0, 2, 8, 2, 0, 1, 255, 4, 0, 0, 73, 221, 97],
        ),
        (
            RgbMode::Breathing,
            vec![0, 0, 2, 8, 2, 0, 1, 255, 5, 0, 13, 73, 221, 97],
        ),
        (
            RgbMode::Spectrum,
            vec![0, 0, 2, 5, 2, 0, 1, 255, 2, 0, 13, 255],
        ),
        (RgbMode::Rainbow, vec![0, 0, 2, 5, 2, 0, 1, 255, 1, 0, 13]),
        (RgbMode::Tail, vec![0, 0, 2, 5, 2, 0, 1, 255, 6, 0, 13]),
        (
            RgbMode::Rave,
            vec![0, 0, 2, 8, 2, 0, 1, 255, 7, 0, 130, 73, 221, 97],
        ),
        (RgbMode::Wave, vec![0, 0, 2, 5, 2, 0, 1, 255, 8, 0, 130]),
    ];
    for (mode, prefix) in fixtures {
        for profile in 1..=3 {
            let mut expected = golden(&prefix);
            expected[6] = profile;
            let config = LightingConfig {
                mode,
                ..LightingConfig::default()
            };
            assert_eq!(rgb_command(&config, profile).unwrap(), expected, "{mode:?}");
            validate_persistent_command(&expected).unwrap();
        }
    }
}

#[test]
fn builders_bound_values_but_never_silently_retarget_profiles() {
    for profile in 0..=u8::MAX {
        for input in [0, 1, 4, 13, 16, 20, 21, 255] {
            if !(1..=3).contains(&profile) {
                assert!(debounce_command(input, profile).is_err());
                assert!(debounce_read_command(profile).is_err());
                assert!(rgb_command(&LightingConfig::default(), profile).is_err());
                continue;
            }
            let expected = golden(&[0, 0, 2, 2, 0, 8, profile, input.clamp(4, 16)]);
            assert_eq!(debounce_command(input, profile).unwrap(), expected);
            validate_persistent_command(&expected).unwrap();
            for mode in RgbMode::ALL {
                let config = LightingConfig {
                    mode,
                    speed: input,
                    red: 0,
                    green: 128,
                    blue: 255,
                    ..LightingConfig::default()
                };
                let packet = rgb_command(&config, profile).unwrap();
                validate_persistent_command(&packet).unwrap();
                let expected_rate = if !mode.uses_speed() {
                    0
                } else if matches!(mode, RgbMode::Rave | RgbMode::Wave) {
                    input.clamp(1, 20) * 10
                } else {
                    input.clamp(1, 20)
                };
                assert_eq!(packet[10], expected_rate);
            }
        }
    }
}

#[test]
fn debounce_length_matches_original_core_legacy_two_argument_command() {
    for profile in 1..=3 {
        for delay in 4..=16 {
            let expected = golden(&[0, 0, 2, 2, 0, 8, profile, delay]);
            assert_eq!(debounce_command(delay, profile).unwrap(), expected);
            validate_persistent_command(&expected).unwrap();
            let mut truncated_header = expected;
            truncated_header[3] = 1;
            assert!(validate_persistent_command(&truncated_header).is_err());
        }
    }
}

#[test]
fn brightness_rounding_and_transport_selector_match_swift() {
    for (percent, raw) in [
        (0, 0),
        (1, 3),
        (20, 51),
        (50, 128),
        (80, 204),
        (99, 252),
        (100, 255),
        (255, 255),
    ] {
        for wired in [false, true] {
            let expected = golden(&[0, 0, 2, 2, 2, 2, u8::from(wired), raw]);
            assert_eq!(brightness_command(percent, wired), expected);
            validate_persistent_command(&expected).unwrap();
        }
    }
    for selector in 0..=255 {
        for raw in 0..=255 {
            let packet = golden(&[0, 0, 2, 2, 2, 2, selector, raw]);
            assert_eq!(validate_persistent_command(&packet).is_ok(), selector <= 1);
        }
    }
}

fn persistent_fixtures() -> Vec<Report> {
    let mut fixtures: Vec<_> = RgbMode::ALL
        .into_iter()
        .map(|mode| {
            rgb_command(
                &LightingConfig {
                    mode,
                    ..LightingConfig::default()
                },
                2,
            )
            .unwrap()
        })
        .collect();
    fixtures.push(debounce_command(8, 2).unwrap());
    fixtures.push(brightness_command(80, true));
    fixtures.push(brightness_command(80, false));
    fixtures
}

#[test]
fn malformed_lengths_and_shifted_hidapi_frames_are_rejected() {
    for packet in persistent_fixtures() {
        for length in (0..=65).filter(|&length| length != 64).chain([128]) {
            let mut resized = packet.to_vec();
            resized.resize(length, 0);
            assert!(validate_command(&resized).is_err());
        }
        let mut prefixed = vec![0];
        prefixed.extend_from_slice(&packet);
        assert!(validate_command(&prefixed).is_err());
        assert!(validate_command(&prefixed[..64]).is_err());
    }
}

#[test]
fn fixed_headers_and_reserved_bytes_cannot_be_mutated() {
    for fixture in persistent_fixtures() {
        let brightness = fixture[5] == 2;
        let debounce = fixture[5] == 8;
        let fixed: &[usize] = if brightness {
            &[2, 3, 4, 5]
        } else if debounce {
            &[2, 3, 5]
        } else {
            &[2, 3, 4, 7]
        };
        for &offset in fixed {
            for value in 0..=255 {
                if value == fixture[offset] {
                    continue;
                }
                let mut packet = fixture;
                packet[offset] = value;
                assert!(
                    validate_persistent_command(&packet).is_err(),
                    "Header {offset}: {value}"
                );
            }
        }
        let mut occupied = if brightness {
            vec![2, 3, 4, 5, 6, 7]
        } else if debounce {
            vec![2, 3, 5, 6, 7]
        } else {
            vec![2, 3, 4, 6, 7, 8, 10]
        };
        if !brightness && !debounce {
            match fixture[8] {
                2 => occupied.push(11),
                4 | 5 | 7 => occupied.extend([11, 12, 13]),
                _ => {}
            }
        }
        for offset in (0..64).filter(|offset| !occupied.contains(offset)) {
            for value in [1, 0x75, 255] {
                let mut packet = fixture;
                packet[offset] = value;
                assert!(
                    validate_persistent_command(&packet).is_err(),
                    "Reserved {offset}: {value}"
                );
            }
        }
    }
}

#[test]
fn raw_profile_debounce_effect_and_speed_allowlists_are_strict() {
    for profile in 0..=255 {
        let mut packet = debounce_command(8, 1).unwrap();
        packet[6] = profile;
        assert_eq!(
            validate_persistent_command(&packet).is_ok(),
            (1..=3).contains(&profile)
        );
    }
    for milliseconds in 0..=255 {
        let mut packet = debounce_command(8, 1).unwrap();
        packet[7] = milliseconds;
        assert_eq!(
            validate_persistent_command(&packet).is_ok(),
            (4..=16).contains(&milliseconds)
        );
    }
    for mode in RgbMode::ALL {
        let config = LightingConfig {
            mode,
            ..LightingConfig::default()
        };
        for rate in 0..=255 {
            let mut packet = rgb_command(&config, 1).unwrap();
            packet[10] = rate;
            let valid = if !mode.uses_speed() {
                rate == 0
            } else if matches!(mode, RgbMode::Rave | RgbMode::Wave) {
                (10..=200).contains(&rate) && rate % 10 == 0
            } else {
                (1..=20).contains(&rate)
            };
            assert_eq!(
                validate_persistent_command(&packet).is_ok(),
                valid,
                "{mode:?}: {rate}"
            );
        }
        for effect in 0..=255 {
            if [0, 1, 2, 4, 5, 6, 7, 8].contains(&effect) {
                continue;
            }
            let mut packet = rgb_command(&config, 1).unwrap();
            packet[8] = effect;
            assert!(validate_persistent_command(&packet).is_err());
        }
    }
}

#[test]
fn spectrum_marker_and_color_channels_are_validated() {
    for marker in 0..=255 {
        let mut packet = rgb_command(&LightingConfig::default(), 1).unwrap();
        packet[11] = marker;
        assert_eq!(validate_persistent_command(&packet).is_ok(), marker == 255);
    }
    for mode in [RgbMode::Static, RgbMode::Breathing, RgbMode::Rave] {
        for offset in 11..=13 {
            for channel in 0..=255 {
                let mut packet = rgb_command(
                    &LightingConfig {
                        mode,
                        ..LightingConfig::default()
                    },
                    3,
                )
                .unwrap();
                packet[offset] = channel;
                validate_persistent_command(&packet).unwrap();
            }
        }
    }
}

#[test]
fn firmware_dfu_legacy_and_unknown_writes_never_enter_transport_allowlist() {
    for opcode in [0x75, 0x80, 0x82, 0x84, 0x86, 0x87, 0x89, 0xFF] {
        let packet = golden(&[0, 0, 2, 1, 0, opcode, 1]);
        assert!(validate_command(&packet).is_err());
    }
    assert!(validate_command(&[0; 64]).is_err());
    assert!(validate_command(&[255; 64]).is_err());
    for packet in [
        battery_command(),
        firmware_command(false),
        firmware_command(true),
        profile_command(),
        debounce_read_command(1).unwrap(),
    ] {
        for offset in 0..64 {
            let mut mutated = packet;
            mutated[offset] ^= 0x75;
            assert!(validate_read_command(&mutated).is_err());
        }
    }
}

#[test]
fn valid_reply_decoding_matches_swift_native_offsets() {
    for percent in 0..=255 {
        let mut reply = response(0x83, 0);
        reply[7] = percent;
        assert_eq!(
            battery_percent(&reply).ok(),
            (percent <= 100).then_some(percent)
        );
    }
    for profile in 0..=255 {
        let reply = response(0x85, profile);
        assert_eq!(
            active_profile(&reply).ok(),
            (1..=3).contains(&profile).then_some(profile)
        );
    }
    for profile in 1..=3 {
        for value in 0..=255 {
            let mut reply = response(0x88, profile);
            reply[7] = value;
            assert_eq!(
                debounce(&reply, profile).ok(),
                (value <= 16).then_some(value)
            );
            assert!(debounce(&reply, if profile == 3 { 1 } else { 3 }).is_err());
        }
    }
    let mut reply = response(0x81, 0);
    reply[6..10].copy_from_slice(&[0, 3, 8, 1]);
    assert_eq!(firmware_version(&reply).unwrap(), "0.3.8.1");
    reply[6..10].fill(0);
    assert!(firmware_version(&reply).is_err());
}

#[test]
fn truncated_echo_shifted_and_unrelated_replies_are_rejected() {
    let firmware = golden(&[0xA1, 0, 0, 0, 0, 0x81, 0, 3, 8, 1]);
    for decoder in [
        battery_percent as fn(&[u8]) -> anyhow::Result<u8>,
        active_profile,
    ] {
        assert!(decoder(&firmware).is_err());
        assert!(decoder(&[0; 64]).is_err());
        assert!(decoder(&battery_command()).is_err());
    }
    for length in (0..=65).filter(|&length| length != 64).chain([128]) {
        let mut reply = firmware.to_vec();
        reply.resize(length, 0);
        assert!(firmware_version(&reply).is_err());
        assert!(active_profile(&reply).is_err());
        assert!(battery_percent(&reply).is_err());
        assert!(debounce(&reply, 1).is_err());
    }
    for status in 0..=255 {
        if status == 0xA1 {
            continue;
        }
        let mut reply = firmware;
        reply[0] = status;
        assert!(firmware_version(&reply).is_err());
    }
    let mut shifted = vec![0];
    shifted.extend(firmware);
    assert!(firmware_version(&shifted).is_err());
    assert!(firmware_version(&shifted[..64]).is_err());
    assert!(debounce(&response(0x88, 1), 0).is_err());
    assert!(debounce(&response(0x88, 1), 4).is_err());
}

#[test]
fn response_length_is_validated_before_optional_value_decoding() {
    for length in (0..=128).chain([usize::MAX]) {
        assert_eq!(validate_response_length(length).is_ok(), length == 64);
    }
}

#[test]
fn reply_opcode_identity_cannot_be_confused_with_the_native_report_id() {
    for opcode in 0..=255 {
        let mut reply = response(opcode, 1);
        reply[7] = 8;
        assert_eq!(active_profile(&reply).is_ok(), opcode == 0x85);
        assert_eq!(battery_percent(&reply).is_ok(), opcode == 0x83);
        assert_eq!(firmware_version(&reply).is_ok(), opcode == 0x81);
        assert_eq!(debounce(&reply, 1).is_ok(), opcode == 0x88);
        reply[0] = REPORT_ID as u8;
        assert!(active_profile(&reply).is_err());
        assert!(battery_percent(&reply).is_err());
        assert!(firmware_version(&reply).is_err());
        assert!(debounce(&reply, 1).is_err());
    }
}
