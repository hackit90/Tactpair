//! Vendor metadata only. No firmware binaries are fetched or sent to devices.
use anyhow::{Result, anyhow, ensure};
use serde::Deserialize;
use std::io::Read;
use std::process::{Command, Stdio};

pub const KEYBOARD_URL: &str = "https://endgamegear.com/pages/kb65he-downloads";
pub const MOUSE_URL: &str = "https://www.gloriousgaming.com/pages/software";
const RELEASES: &str = "https://api.github.com/repos/EndgameGear/KB65HE/releases";
const MAX_BYTES: usize = 128 * 1024;
const UNAVAILABLE: &str =
    "Could not check the KB65HE release. Try the Endgame Gear downloads page.";
const INVALID: &str = "Could not verify the KB65HE release. Check the Endgame Gear downloads page.";

/// User-initiated lookup for the original KB65HE. Call from a background worker.
pub fn latest_keyboard() -> Result<String> {
    let mut child = Command::new("/usr/bin/curl")
        .args([
            "-q", // Ignore user curl configuration, including headers and redirects.
            "--silent",
            "--fail",
            "--proto",
            "=https",
            "--connect-timeout",
            "4",
            "--max-time",
            "10",
            "--max-filesize",
            &MAX_BYTES.to_string(),
            "--user-agent",
            "Tactpair",
            "--header",
            "Accept: application/vnd.github+json",
            "--write-out",
            "\n%{http_code}",
            &format!("{RELEASES}/latest"),
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| anyhow!(UNAVAILABLE))?;
    // Some system curl versions only enforce --max-filesize with Content-Length.
    // Bound the pipe too, allowing four bytes for the status and one for overflow.
    let mut response = Vec::new();
    let read = child
        .stdout
        .take()
        .expect("piped stdout")
        .take((MAX_BYTES + 5) as u64)
        .read_to_end(&mut response);
    if read.is_err() || response.len() > MAX_BYTES + 4 {
        let _ = child.kill();
        let _ = child.wait();
        return Err(anyhow!(UNAVAILABLE));
    }
    ensure!(child.wait().is_ok_and(|s| s.success()), UNAVAILABLE);
    parse_release(
        response
            .strip_suffix(b"\n200")
            .ok_or_else(|| anyhow!(UNAVAILABLE))?,
    )
}

#[derive(Deserialize)]
struct Release<'a> {
    id: u64,
    url: &'a str,
    html_url: &'a str,
    tag_name: &'a str,
    name: &'a str,
    draft: bool,
    prerelease: bool,
}

fn numeric_version(value: &str) -> bool {
    (2..=4).contains(&value.split('.').count())
        && value
            .split('.')
            .all(|p| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
}

fn parse_release(data: &[u8]) -> Result<String> {
    let r: Release<'_> = serde_json::from_slice(data).map_err(|_| anyhow!(INVALID))?;
    ensure!(
        !r.draft
            && !r.prerelease
            && r.url == format!("{RELEASES}/{}", r.id)
            && r.tag_name.strip_prefix('v').is_some_and(numeric_version)
            && r.html_url
                == format!(
                    "https://github.com/EndgameGear/KB65HE/releases/tag/{}",
                    r.tag_name
                ),
        INVALID
    );
    // The tag is the Windows software version. Only the FW field names the firmware.
    let fw = r
        .name
        .strip_prefix(&format!("SW {} + FW v", r.tag_name))
        .filter(|v| numeric_version(v))
        .ok_or_else(|| anyhow!(INVALID))?;
    Ok(fw.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release() -> serde_json::Value {
        json!({
            "id": 42, "url": format!("{RELEASES}/42"),
            "html_url": "https://github.com/EndgameGear/KB65HE/releases/tag/v1.0.19.06232",
            "name": "SW v1.0.19.06232 + FW v3.28", "tag_name": "v1.0.19.06232",
            "draft": false, "prerelease": false
        })
    }

    #[test]
    fn firmware_is_not_the_software_version() {
        assert_eq!(
            parse_release(release().to_string().as_bytes()).unwrap(),
            "3.28"
        );
    }

    #[test]
    fn rejects_other_devices_unstable_builds_and_ambiguous_titles() {
        for (key, value) in [
            (
                "url",
                json!("https://api.github.com/repos/EndgameGear/KB65HE8K/releases/42"),
            ),
            (
                "html_url",
                json!("https://github.com/other/KB65HE/releases/tag/v1.0.19.06232"),
            ),
            ("tag_name", json!("v1.0/../2")),
            ("draft", json!(true)),
            ("prerelease", json!(true)),
            ("prerelease", json!(null)),
            ("name", json!("SW v1.0.19.06232")),
            ("name", json!("SW v1.0.19.06232 + FW v3.28 beta")),
            ("name", json!("SW v1.0.19.06232 + FW v3..28")),
            ("name", json!("SW v1.0.19.06232 + FW v3.28 + FW v9.9")),
        ] {
            let mut entry = release();
            entry[key] = value;
            assert_eq!(
                parse_release(entry.to_string().as_bytes())
                    .unwrap_err()
                    .to_string(),
                INVALID
            );
        }
    }

    #[test]
    #[ignore = "contacts Endgame Gear's public release metadata on GitHub"]
    fn check_live_keyboard_release() {
        assert!(numeric_version(&latest_keyboard().unwrap()));
    }
}
