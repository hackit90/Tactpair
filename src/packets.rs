//! Glorious Protocol B, in native IOKit framing (no HIDAPI report-ID prefix).
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

pub const REPORT_SIZE: usize = 64;
// Native IOKit report identity, not a byte to prepend to the Protocol B payload.
pub const REPORT_ID: u32 = 0;
pub type Report = [u8; REPORT_SIZE];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RgbMode {
    Off,
    Static,
    Breathing,
    #[default]
    Spectrum,
    Rainbow,
    Tail,
    Rave,
    Wave,
}

impl RgbMode {
    pub const ALL: [Self; 8] = [
        Self::Off,
        Self::Static,
        Self::Breathing,
        Self::Spectrum,
        Self::Rainbow,
        Self::Tail,
        Self::Rave,
        Self::Wave,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Static => "Static",
            Self::Breathing => "Breathing",
            Self::Spectrum => "Spectrum",
            Self::Rainbow => "Rainbow Wave",
            Self::Tail => "Tail",
            Self::Rave => "Rave",
            Self::Wave => "Wave",
        }
    }

    pub const fn uses_color(self) -> bool {
        matches!(self, Self::Static | Self::Breathing | Self::Rave)
    }

    pub const fn uses_speed(self) -> bool {
        !matches!(self, Self::Off | Self::Static)
    }

    pub const fn protocol_mode(self) -> u8 {
        match self {
            Self::Off => 0x00,
            Self::Rainbow => 0x01,
            Self::Spectrum => 0x02,
            Self::Static => 0x04,
            Self::Breathing => 0x05,
            Self::Tail => 0x06,
            Self::Rave => 0x07,
            Self::Wave => 0x08,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LightingConfig {
    pub mode: RgbMode,
    pub speed: u8,
    pub brightness: u8,
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl Default for LightingConfig {
    fn default() -> Self {
        Self {
            mode: RgbMode::Spectrum,
            speed: 13,
            brightness: 80,
            red: 73,
            green: 221,
            blue: 97,
        }
    }
}

fn require_profile(profile: u8) -> Result<()> {
    ensure!(
        (1..=3).contains(&profile),
        "Invalid Glorious profile {profile}; expected 1 through 3"
    );
    Ok(())
}

pub fn battery_command() -> Report {
    let mut report = [0; REPORT_SIZE];
    report[2] = 0x02;
    report[3] = 0x02;
    report[5] = 0x83;
    report
}

/// This is a version query, not a firmware write or a bootloader command.
pub fn firmware_command(wired: bool) -> Report {
    let mut report = [0; REPORT_SIZE];
    report[2] = if wired { 0x02 } else { 0x00 };
    report[3] = 0x03;
    report[5] = 0x81;
    report
}

pub fn profile_command() -> Report {
    let mut report = [0; REPORT_SIZE];
    report[2] = 0x02;
    report[3] = 0x01;
    report[5] = 0x85;
    report
}

pub fn debounce_read_command(profile: u8) -> Result<Report> {
    require_profile(profile)?;
    let mut report = [0; REPORT_SIZE];
    report[2] = 0x02;
    report[3] = 0x02;
    report[5] = 0x88;
    report[6] = profile;
    Ok(report)
}

/// Writes are bounded to 4..=16 ms; readback can legitimately contain 0..=16.
pub fn debounce_command(milliseconds: u8, profile: u8) -> Result<Report> {
    require_profile(profile)?;
    let mut report = [0; REPORT_SIZE];
    report[2] = 0x02;
    // CORE's legacy ModelOSeries command counts profile and value as two arguments.
    report[3] = 0x02;
    report[5] = 0x08;
    report[6] = profile;
    report[7] = milliseconds.clamp(4, 16);
    Ok(report)
}

pub fn rgb_command(config: &LightingConfig, profile: u8) -> Result<Report> {
    require_profile(profile)?;
    let mut report = [0; REPORT_SIZE];
    report[2] = 0x02;
    report[3] = if config.mode.uses_color() { 0x08 } else { 0x05 };
    report[4] = 0x02;
    report[6] = profile;
    report[7] = 0xFF;
    report[8] = config.mode.protocol_mode();
    if config.mode.uses_speed() {
        let interval = config.speed.clamp(1, 20);
        report[10] = if matches!(config.mode, RgbMode::Rave | RgbMode::Wave) {
            interval * 10
        } else {
            interval
        };
    }
    if config.mode.uses_color() {
        report[11..14].copy_from_slice(&[config.red, config.green, config.blue]);
    } else if config.mode == RgbMode::Spectrum {
        report[11] = 0xFF;
    }
    Ok(report)
}

pub fn brightness_command(percent: u8, wired: bool) -> Report {
    let mut report = [0; REPORT_SIZE];
    report[2] = 0x02;
    report[3] = 0x02;
    report[4] = 0x02;
    report[5] = 0x02;
    report[6] = u8::from(wired);
    // Integer round-to-nearest matches Swift's positive .rounded().
    report[7] = ((u16::from(percent.min(100)) * 255 + 50) / 100) as u8;
    report
}

pub fn validate_response_length(length: usize) -> Result<()> {
    ensure!(
        length == REPORT_SIZE,
        "Invalid Glorious response length {length}; expected 64 native bytes"
    );
    Ok(())
}

fn require_response(response: &[u8], opcode: u8) -> Result<()> {
    validate_response_length(response.len())?;
    ensure!(
        response[0] == 0xA1 && response[5] == opcode,
        "Invalid or stale Glorious response for opcode {opcode:#04x}"
    );
    Ok(())
}

pub fn battery_percent(response: &[u8]) -> Result<u8> {
    require_response(response, 0x83)?;
    ensure!(
        response[7] <= 100,
        "Invalid Glorious battery percentage {}",
        response[7]
    );
    Ok(response[7])
}

pub fn firmware_version(response: &[u8]) -> Result<String> {
    require_response(response, 0x81)?;
    let version = &response[6..10];
    ensure!(
        version.iter().any(|&part| part != 0),
        "Glorious firmware version is empty"
    );
    Ok(format!(
        "{}.{}.{}.{}",
        version[0], version[1], version[2], version[3]
    ))
}

pub fn active_profile(response: &[u8]) -> Result<u8> {
    require_response(response, 0x85)?;
    require_profile(response[6])?;
    Ok(response[6])
}

pub fn debounce(response: &[u8], profile: u8) -> Result<u8> {
    require_profile(profile)?;
    require_response(response, 0x88)?;
    ensure!(
        response[6] == profile && response[7] <= 16,
        "Invalid Glorious debounce response for profile {profile}"
    );
    Ok(response[7])
}

/// Reconstruct every accepted frame, including zero padding and reserved bytes.
pub fn validate_persistent_command(command: &[u8]) -> Result<()> {
    ensure!(
        command.len() == REPORT_SIZE,
        "Persistent commands require 64 native bytes"
    );
    let expected = if command[3..6] == [0x02, 0x02, 0x02] {
        ensure!(
            command[6] <= 1,
            "Brightness selector must be dongle 0 or cable 1"
        );
        let mut expected = brightness_command(0, command[6] == 1);
        expected[7] = command[7];
        expected
    } else {
        require_profile(command[6])?;
        if command[3] == 0x02 && command[5] == 0x08 {
            ensure!(
                (4..=16).contains(&command[7]),
                "Debounce writes require 4 through 16 ms"
            );
            debounce_command(command[7], command[6])?
        } else {
            let mode = RgbMode::ALL
                .into_iter()
                .find(|mode| mode.protocol_mode() == command[8])
                .ok_or_else(|| anyhow::anyhow!("Unsupported Glorious lighting mode"))?;
            let rate = command[10];
            let speed = if !mode.uses_speed() {
                ensure!(rate == 0, "This effect does not accept a speed byte");
                13
            } else if matches!(mode, RgbMode::Rave | RgbMode::Wave) {
                ensure!(
                    (10..=200).contains(&rate) && rate.is_multiple_of(10),
                    "Invalid scaled lighting interval"
                );
                rate / 10
            } else {
                ensure!((1..=20).contains(&rate), "Invalid lighting interval");
                rate
            };
            rgb_command(
                &LightingConfig {
                    mode,
                    speed,
                    red: command[11],
                    green: command[12],
                    blue: command[13],
                    ..LightingConfig::default()
                },
                command[6],
            )?
        }
    };
    ensure!(
        command == expected,
        "Noncanonical Glorious persistent command"
    );
    Ok(())
}

pub fn validate_read_command(command: &[u8]) -> Result<()> {
    ensure!(
        command.len() == REPORT_SIZE,
        "Queries require 64 native bytes"
    );
    if command == battery_command()
        || command == firmware_command(false)
        || command == firmware_command(true)
        || command == profile_command()
    {
        return Ok(());
    }
    if (1..=3).contains(&command[6]) && command == debounce_read_command(command[6])? {
        return Ok(());
    }
    bail!("Not an allowlisted Glorious read query")
}

/// The transport has no unrestricted raw-write entry point.
pub fn validate_command(command: &[u8]) -> Result<()> {
    if validate_read_command(command).is_ok() {
        return Ok(());
    }
    validate_persistent_command(command)
}
