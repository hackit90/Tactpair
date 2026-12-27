use anyhow::{Context, Result, bail};
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
use objc2_app_kit::{NSMenu, NSMenuItem, NSStatusBar, NSStatusItem};
use objc2_foundation::{NSObject, NSString};
use objc2_service_management::{SMAppService, SMAppServiceStatus};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU8, Ordering},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LoginStatus {
    Enabled,
    #[default]
    Disabled,
    RequiresApproval,
    Unavailable,
}

impl LoginStatus {
    pub fn title(self) -> &'static str {
        match self {
            Self::Enabled => "Enabled",
            Self::Disabled => "Disabled",
            Self::RequiresApproval => "Approval required",
            Self::Unavailable => "Unavailable",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyboardDriverStatus {
    Active,
    InstalledInactive,
    Missing,
    #[default]
    Unknown,
}

impl KeyboardDriverStatus {
    pub fn title(self) -> &'static str {
        match self {
            Self::Active => "Active",
            Self::InstalledInactive => "Installed, inactive",
            Self::Missing => "Missing",
            Self::Unknown => "Unknown",
        }
    }
}

fn parse_keyboard_driver_status(output: &str) -> KeyboardDriverStatus {
    for line in output.lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        if let Some(index) = fields
            .iter()
            .position(|field| *field == "org.pqrs.Karabiner-DriverKit-VirtualHIDDevice")
        {
            return if index == 3
                && fields[..3] == ["*", "*", "G43BCU2T37"]
                && line.ends_with("[activated enabled]")
            {
                KeyboardDriverStatus::Active
            } else {
                KeyboardDriverStatus::InstalledInactive
            };
        }
    }
    KeyboardDriverStatus::Missing
}

pub fn keyboard_driver_status() -> KeyboardDriverStatus {
    let mut command = Command::new("/usr/bin/systemextensionsctl");
    command.arg("list");
    match bounded_output(&mut command, std::time::Duration::from_secs(2)) {
        Ok(output) if output.status.success() => {
            parse_keyboard_driver_status(&String::from_utf8_lossy(&output.stdout))
        }
        _ => KeyboardDriverStatus::Unknown,
    }
}

fn bounded_output(
    command: &mut Command,
    timeout: std::time::Duration,
) -> Result<std::process::Output> {
    let mut child = command
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    let began = std::time::Instant::now();
    while child.try_wait()?.is_none() {
        if began.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Native operation timed out; no configuration was written");
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Ok(child.wait_with_output()?)
}

pub fn login_status() -> LoginStatus {
    objc2::rc::autoreleasepool(|_| unsafe {
        match SMAppService::mainAppService().status() {
            SMAppServiceStatus::Enabled => LoginStatus::Enabled,
            SMAppServiceStatus::RequiresApproval => LoginStatus::RequiresApproval,
            SMAppServiceStatus::NotRegistered | SMAppServiceStatus::NotFound => {
                LoginStatus::Disabled
            }
            _ => LoginStatus::Unavailable,
        }
    })
}

pub fn set_login(enabled: bool) -> Result<LoginStatus> {
    objc2::rc::autoreleasepool(|_| unsafe {
        let service = SMAppService::mainAppService();
        if enabled && service.status() != SMAppServiceStatus::Enabled {
            service
                .registerAndReturnError()
                .map_err(|e| anyhow::anyhow!("{}", e.localizedDescription()))?;
        } else if !enabled && service.status() != SMAppServiceStatus::NotRegistered {
            service
                .unregisterAndReturnError()
                .map_err(|e| anyhow::anyhow!("{}", e.localizedDescription()))?;
        }
        Ok(login_status())
    })
}

pub fn home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .context("Your home directory is unavailable")
}

pub fn open_path(path: &Path) -> Result<()> {
    anyhow::ensure!(path.exists(), "Local item missing");
    Command::new("/usr/bin/open")
        .arg(path)
        .spawn()
        .context("Open local item")?;
    Ok(())
}

pub fn open_url(url: &str) -> Result<()> {
    if !url.starts_with("https://") && !url.starts_with("x-apple.systempreferences:") {
        bail!("Unsupported URL scheme");
    }
    Command::new("/usr/bin/open")
        .arg(url)
        .spawn()
        .context("Open URL")?;
    Ok(())
}

pub fn download_profile(file: &str) -> Result<serde_json::Value> {
    if !file.ends_with(".json")
        || file
            .chars()
            .any(|c| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_' | '.'))
    {
        bail!("Invalid community profile filename");
    }
    let url = format!(
        "https://raw.githubusercontent.com/pqrs-org/KE-complex_modifications/main/public/json/{file}"
    );
    let output = Command::new("/usr/bin/curl")
        .args([
            "-q",
            "--fail",
            "--silent",
            "--show-error",
            "--proto",
            "=https",
            "--max-time",
            "15",
            "--max-filesize",
            "2097152",
            "--user-agent",
            "Tactpair/5",
            &url,
        ])
        .output()
        .context("Fetch community profile")?;
    if !output.status.success() {
        bail!(
            "Community profile download failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    serde_json::from_slice(&output.stdout).context("The community profile is not valid JSON")
}

pub fn lint_rules(rules: &[serde_json::Value]) -> Result<()> {
    use std::io::Write;
    if rules.is_empty() {
        return Ok(());
    }
    let cli =
        Path::new("/Library/Application Support/org.pqrs/Karabiner-Elements/bin/karabiner_cli");
    if !cli.exists() {
        bail!("Install Karabiner-Elements before applying mappings");
    }
    let mut file = tempfile::Builder::new()
        .prefix("mps-lint-")
        .suffix(".json")
        .tempfile()?;
    file.write_all(&serde_json::to_vec(
        &serde_json::json!({"title":"Tactpair","rules":rules}),
    )?)?;
    let mut child = Command::new(cli)
        .arg("--lint-complex-modifications")
        .arg(file.path())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    let start = std::time::Instant::now();
    while child.try_wait()?.is_none() {
        if start.elapsed() > std::time::Duration::from_secs(3) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Karabiner validation timed out; configuration unchanged");
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let output = child.wait_with_output()?;
    let message = String::from_utf8_lossy(&output.stdout);
    let expected = format!("{}: ok", file.path().display());
    anyhow::ensure!(
        output.status.success() && (message.trim() == "ok" || message.trim() == expected),
        "Karabiner rejected these mappings: {} {}",
        message.trim(),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

static TRAY_COMMAND: AtomicU8 = AtomicU8::new(0);

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct TrayTarget;
    impl TrayTarget {
        #[unsafe(method(openStudio:))]
        fn open_studio(&self, _sender: Option<&AnyObject>) {
            TRAY_COMMAND.store(1, Ordering::Release);
        }
        #[unsafe(method(quitStudio:))]
        fn quit_studio(&self, _sender: Option<&AnyObject>) {
            TRAY_COMMAND.store(2, Ordering::Release);
        }
    }
);

pub struct Tray {
    _item: Retained<NSStatusItem>,
    _target: Retained<TrayTarget>,
}

impl Tray {
    pub fn new() -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        unsafe {
            let target: Retained<TrayTarget> = msg_send![TrayTarget::alloc(mtm), init];
            let item = NSStatusBar::systemStatusBar().statusItemWithLength(26.);
            if let Some(button) = item.button(mtm) {
                if let Some(icon) =
                    objc2_app_kit::NSImage::imageWithSystemSymbolName_accessibilityDescription(
                        &NSString::from_str("keyboard"),
                        Some(&NSString::from_str("Tactpair")),
                    )
                {
                    icon.setTemplate(true);
                    button.setImage(Some(&icon));
                } else {
                    button.setTitle(&NSString::from_str("T"));
                }
                button.setToolTip(Some(&NSString::from_str("Tactpair")));
            }
            let menu = NSMenu::new(mtm);
            let open = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str("Open Tactpair"),
                Some(sel!(openStudio:)),
                &NSString::from_str(""),
            );
            open.setTarget(Some(&target));
            menu.addItem(&open);
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            let quit = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str("Quit"),
                Some(sel!(quitStudio:)),
                &NSString::from_str(""),
            );
            quit.setTarget(Some(&target));
            menu.addItem(&quit);
            item.setMenu(Some(&menu));
            Some(Self {
                _item: item,
                _target: target,
            })
        }
    }
}

pub fn tray_command() -> u8 {
    TRAY_COMMAND.swap(0, Ordering::AcqRel)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keyboard_driver_health_requires_exact_active_identity() {
        let active = "*\t*\tG43BCU2T37\torg.pqrs.Karabiner-DriverKit-VirtualHIDDevice (1.8.0/1.8.0)\tVirtual keyboard\t[activated enabled]";
        assert_eq!(
            parse_keyboard_driver_status(active),
            KeyboardDriverStatus::Active
        );
        assert_eq!(
            parse_keyboard_driver_status(
                &active.replace("[activated enabled]", "[waiting for user]")
            ),
            KeyboardDriverStatus::InstalledInactive
        );
        assert_eq!(
            parse_keyboard_driver_status(&active.replace("G43BCU2T37", "OTHERTEAM1")),
            KeyboardDriverStatus::InstalledInactive
        );
        assert_eq!(
            parse_keyboard_driver_status("0 extension(s)"),
            KeyboardDriverStatus::Missing
        );
        assert_eq!(
            parse_keyboard_driver_status(
                &active.replace("VirtualHIDDevice", "VirtualHIDDevice-example")
            ),
            KeyboardDriverStatus::Missing
        );
    }
    #[test]
    fn bounded_native_command_times_out_and_reaps_child() {
        let mut command = Command::new("/bin/sleep");
        command.arg("2");
        let start = std::time::Instant::now();
        assert!(bounded_output(&mut command, std::time::Duration::from_millis(20)).is_err());
        assert!(start.elapsed() < std::time::Duration::from_secs(1));
    }
}
