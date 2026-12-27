//! Registry-only discovery and synchronous Glorious feature-report I/O.
//! Call mouse operations on a worker thread; no input callbacks or TCC probes.
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::Duration;

use crate::packets::{self, LightingConfig, Report, RgbMode};
use anyhow::{Context, Result, ensure};

pub const GLORIOUS_VENDOR_ID: u32 = 0x258A;
pub const GLORIOUS_CABLE_ID: u32 = 0x2014;
pub const GLORIOUS_RECEIVER_ID: u32 = 0x2025;
pub const INTER_PACKET_DELAY: Duration = Duration::from_millis(50);
pub const QUERY_ATTEMPTS: usize = 5;
// Synchronous IOKit cannot be cancelled. These reject late completions, not kernel stalls.
pub const REPORT_COMPLETION_LIMIT: Duration = Duration::from_secs(1);
pub const SESSION_LIMIT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    pub manufacturer: String,
    pub product: String,
    pub vendor_id: u32,
    pub product_id: u32,
    pub usage_page: u32,
    pub usage: u32,
    pub input_size: usize,
    pub output_size: usize,
    pub feature_size: usize,
    pub registry_id: u64,
    pub transport: String,
}

impl Interface {
    pub fn is_glorious_vendor_interface(&self) -> bool {
        self.vendor_id == GLORIOUS_VENDOR_ID
            && matches!(self.product_id, GLORIOUS_CABLE_ID | GLORIOUS_RECEIVER_ID)
            && self.usage_page == 0xFFFF
            && self.usage == 0
            && self.feature_size == packets::REPORT_SIZE
            && self.registry_id != 0
            && self.transport == "USB"
    }

    fn is_same_vendor_endpoint(&self, selected: &Self) -> bool {
        self.is_glorious_vendor_interface()
            && selected.is_glorious_vendor_interface()
            && self.registry_id == selected.registry_id
            && self.product_id == selected.product_id
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MouseSettings {
    pub active_profile: u8,
    pub debounce_ms: u8,
    pub battery_percent: Option<u8>,
    pub firmware: String,
}

/// Deterministic selection, never fallback to a nonvendor HID collection.
pub fn preferred_mouse_interface(interfaces: &[Interface]) -> Option<&Interface> {
    interfaces
        .iter()
        .filter(|info| info.is_glorious_vendor_interface())
        .min_by_key(|info| (info.product_id != GLORIOUS_CABLE_ID, info.registry_id))
}

/// Reads registry properties only; does not create or open an IOHIDDevice.
pub fn enumerate() -> Result<Vec<Interface>> {
    platform::enumerate()
}

/// One registry representative per physical device, using location/USB ancestry.
/// Missing physical identity falls back to the interface ID, never model-name merging.
pub fn detected_physical_devices() -> Result<Vec<Interface>> {
    platform::detected_physical_devices()
}

// Held through the whole session, including waits, reads, and write verification.
static MOUSE_IO: Mutex<()> = Mutex::new(());

fn acquire_mouse_lock(lock: &Mutex<()>) -> Result<MutexGuard<'_, ()>> {
    lock.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => {
            anyhow::anyhow!("Mouse I/O is already in progress; try again after it finishes")
        }
        TryLockError::Poisoned(_) => anyhow::anyhow!("Mouse I/O lock is poisoned"),
    })
}

fn require_unnumbered_features(report_ids: &[u32]) -> Result<()> {
    ensure!(
        !report_ids.is_empty() && report_ids.iter().all(|&id| id == packets::REPORT_ID),
        "Glorious feature descriptor must expose unnumbered report ID 0"
    );
    Ok(())
}

fn open_preferred<T>(
    interfaces: &[Interface],
    expected_id: Option<u64>,
    open: impl FnOnce(&Interface) -> Result<T>,
) -> Result<T> {
    // Select first, then check identity. A newly attached cable must invalidate a
    // pending action for the receiver even if both endpoints are still present.
    let interface = preferred_mouse_interface(interfaces)
        .context("Glorious Model D- Wireless 0xffff/0, feature-64 interface not found")?;
    ensure!(
        expected_id.is_none_or(|id| interface.registry_id == id),
        "Mouse connection changed. Read the mouse again before applying changes."
    );
    open(interface)
}

fn with_mouse<T>(
    expected_id: Option<u64>,
    body: impl FnOnce(&mut platform::Device) -> Result<T>,
) -> Result<T> {
    platform::require_worker()?;
    let _session = acquire_mouse_lock(&MOUSE_IO)?;
    let mut device = open_preferred(&enumerate()?, expected_id, platform::Device::open)?;
    body(&mut device)
}

pub fn read_mouse() -> Result<MouseSettings> {
    with_mouse(None, read_mouse_on)
}

/// Read only if the endpoint in the discovery snapshot is still preferred.
pub fn read_mouse_from(registry_id: u64) -> Result<MouseSettings> {
    with_mouse(Some(registry_id), read_mouse_on)
}

/// Applies a bounded 4..=16 ms value to the queried active profile, then reads it back.
pub fn apply_debounce(milliseconds: u8) -> Result<MouseSettings> {
    with_mouse(None, |device| apply_debounce_on(device, milliseconds))
}

/// Bind the write to the registry entry and onboard profile shown to the user.
pub fn apply_debounce_to(target: (u64, u8), milliseconds: u8) -> Result<MouseSettings> {
    with_mouse(Some(target.0), |device| {
        apply_debounce_checked(device, milliseconds, Some(target.1))
    })
}

/// Returns the targeted profile. There is no supported RGB readback in Protocol B.
pub fn apply_lighting(config: &LightingConfig) -> Result<u8> {
    with_mouse(None, |device| apply_lighting_on(device, config))
}

/// Bind RGB and brightness to the reviewed endpoint and active profile.
pub fn apply_lighting_to(target: (u64, u8), config: &LightingConfig) -> Result<u8> {
    with_mouse(Some(target.0), |device| {
        apply_lighting_checked(device, config, Some(target.1))
    })
}

trait FeatureIo {
    fn set_feature(&mut self, command: &Report) -> Result<()>;
    fn get_feature(&mut self) -> Result<Vec<u8>>;
    fn settle(&mut self);
    fn wired(&self) -> bool;
}

/// Sends once and discards up to five stale/invalid full-length responses.
/// Transport errors and short transfers are never hidden as optional telemetry.
fn query_optional<T>(
    device: &mut impl FeatureIo,
    command: &Report,
    decode: impl Fn(&[u8]) -> Result<T>,
) -> Result<std::result::Result<T, anyhow::Error>> {
    packets::validate_read_command(command)?;
    device.set_feature(command)?;
    let mut last_error = anyhow::anyhow!("Mouse did not answer the query");
    for _ in 0..QUERY_ATTEMPTS {
        device.settle();
        let response = device.get_feature()?;
        packets::validate_response_length(response.len())?;
        match decode(&response) {
            Ok(value) => return Ok(Ok(value)),
            Err(error) => last_error = error,
        }
    }
    Ok(Err(last_error))
}

fn query<T>(
    device: &mut impl FeatureIo,
    command: &Report,
    decode: impl Fn(&[u8]) -> Result<T>,
) -> Result<T> {
    query_optional(device, command, decode)?
}

fn query_profile(device: &mut impl FeatureIo) -> Result<u8> {
    query(device, &packets::profile_command(), packets::active_profile)
}

fn require_same_profile(device: &mut impl FeatureIo, profile: u8) -> Result<()> {
    ensure!(
        query_profile(device)? == profile,
        "The active mouse profile changed during the operation; refresh before trying again"
    );
    Ok(())
}

fn read_auxiliary(device: &mut impl FeatureIo) -> Result<(Option<u8>, String)> {
    // Invalid battery responses are optional, but I/O errors remain errors.
    let battery = query_optional(
        device,
        &packets::battery_command(),
        packets::battery_percent,
    )?
    .ok();
    let firmware_command = packets::firmware_command(device.wired());
    let firmware = query(device, &firmware_command, packets::firmware_version)?;
    Ok((battery, firmware))
}

fn read_mouse_on(device: &mut impl FeatureIo) -> Result<MouseSettings> {
    let profile = query_profile(device)?;
    let debounce_command = packets::debounce_read_command(profile)?;
    let debounce_ms = query(device, &debounce_command, |reply| {
        packets::debounce(reply, profile)
    })?;
    let (battery_percent, firmware) = read_auxiliary(device)?;
    require_same_profile(device, profile)?;
    Ok(MouseSettings {
        active_profile: profile,
        debounce_ms,
        battery_percent,
        firmware,
    })
}

fn write_persistent(device: &mut impl FeatureIo, command: &Report) -> Result<()> {
    packets::validate_persistent_command(command)?;
    device.set_feature(command).context(
        "Persistent mouse write failed; its outcome is unverified. Refresh hardware state before retrying",
    )?;
    device.settle();
    Ok(())
}

fn initial_write_profile(device: &mut impl FeatureIo, expected: Option<u8>) -> Result<u8> {
    let profile = query_profile(device)?;
    if let Some(expected) = expected {
        ensure!(
            profile == expected,
            "Mouse profile changed from {expected} to {profile}. Read the mouse again before applying changes."
        );
    }
    Ok(profile)
}

fn apply_debounce_on(device: &mut impl FeatureIo, milliseconds: u8) -> Result<MouseSettings> {
    apply_debounce_checked(device, milliseconds, None)
}

fn apply_debounce_checked(
    device: &mut impl FeatureIo,
    milliseconds: u8,
    expected_profile: Option<u8>,
) -> Result<MouseSettings> {
    let profile = initial_write_profile(device, expected_profile)?;
    // Read metadata before writing so an unreadable firmware query cannot obscure a write.
    let (battery_percent, firmware) = read_auxiliary(device)?;
    require_same_profile(device, profile)?;
    let command = packets::debounce_command(milliseconds, profile)?;
    write_persistent(device, &command)?;
    let requested = command[7];
    let debounce_command = packets::debounce_read_command(profile)?;
    let debounce_ms = query(device, &debounce_command, |reply| {
        let actual = packets::debounce(reply, profile)?;
        ensure!(
            actual == requested,
            "Debounce was not applied: requested {requested} ms, mouse returned {actual} ms"
        );
        Ok(actual)
    })
    .context("Debounce write was submitted, but readback is unverified; refresh hardware state")?;
    require_same_profile(device, profile)
        .context("Debounce write was submitted, but the active profile could not be verified")?;
    Ok(MouseSettings {
        active_profile: profile,
        debounce_ms,
        battery_percent,
        firmware,
    })
}

fn apply_lighting_on(device: &mut impl FeatureIo, config: &LightingConfig) -> Result<u8> {
    apply_lighting_checked(device, config, None)
}

fn apply_lighting_checked(
    device: &mut impl FeatureIo,
    config: &LightingConfig,
    expected_profile: Option<u8>,
) -> Result<u8> {
    let profile = initial_write_profile(device, expected_profile)?;
    require_same_profile(device, profile)?;
    write_persistent(device, &packets::rgb_command(config, profile)?)?;
    require_same_profile(device, profile)
        .context("RGB write was submitted, but the active profile could not be verified; brightness was not sent")?;
    if config.mode != RgbMode::Off {
        let brightness = packets::brightness_command(config.brightness, device.wired());
        write_persistent(device, &brightness)
            .context("RGB write was submitted, but brightness is unverified")?;
        require_same_profile(device, profile).context(
            "Lighting writes were submitted, but the active profile could not be verified",
        )?;
    }
    Ok(profile)
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::*;
    pub(super) fn enumerate() -> Result<Vec<Interface>> {
        anyhow::bail!("IOKit HID transport is only available on macOS")
    }
    pub(super) fn detected_physical_devices() -> Result<Vec<Interface>> {
        enumerate()
    }
    pub(super) fn require_worker() -> Result<()> {
        Ok(())
    }
    pub(super) struct Device;
    impl Device {
        pub(super) fn open(_: &Interface) -> Result<Self> {
            anyhow::bail!("IOKit HID transport is only available on macOS")
        }
    }
    impl FeatureIo for Device {
        fn set_feature(&mut self, _: &Report) -> Result<()> {
            anyhow::bail!("macOS required")
        }
        fn get_feature(&mut self) -> Result<Vec<u8>> {
            anyhow::bail!("macOS required")
        }
        fn settle(&mut self) {}
        fn wired(&self) -> bool {
            false
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::ffi::{c_char, c_void};
    use std::ptr::{self, NonNull};
    use std::time::Instant;

    type CfRef = *const c_void;
    type HidRef = *mut c_void;
    type IoObject = u32;
    const UTF8: u32 = 0x0800_0100;
    const FEATURE_REPORT: u32 = 2;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(value: CfRef);
        fn CFGetTypeID(value: CfRef) -> usize;
        fn CFNumberGetTypeID() -> usize;
        fn CFNumberGetValue(number: CfRef, number_type: isize, value: *mut c_void) -> u8;
        fn CFStringGetTypeID() -> usize;
        fn CFStringCreateWithCString(
            allocator: CfRef,
            value: *const c_char,
            encoding: u32,
        ) -> CfRef;
        fn CFStringGetLength(string: CfRef) -> isize;
        fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
        fn CFStringGetCString(string: CfRef, buffer: *mut c_char, size: isize, encoding: u32)
        -> u8;
        fn CFDictionaryGetValue(dictionary: CfRef, key: CfRef) -> CfRef;
        fn CFArrayGetTypeID() -> usize;
        fn CFArrayGetCount(array: CfRef) -> isize;
        fn CFArrayGetValueAtIndex(array: CfRef, index: isize) -> CfRef;
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOServiceMatching(name: *const c_char) -> CfRef;
        fn IOServiceGetMatchingServices(port: u32, matching: CfRef, iterator: *mut IoObject)
        -> i32;
        fn IOIteratorNext(iterator: IoObject) -> IoObject;
        fn IOObjectRelease(object: IoObject) -> i32;
        fn IORegistryEntryCreateCFProperties(
            entry: IoObject,
            properties: *mut CfRef,
            allocator: CfRef,
            options: u32,
        ) -> i32;
        fn IORegistryEntryGetRegistryEntryID(entry: IoObject, id: *mut u64) -> i32;
        fn IORegistryEntryInPlane(entry: IoObject, plane: *const c_char) -> u32;
        fn IORegistryEntryGetParentEntry(
            entry: IoObject,
            plane: *const c_char,
            parent: *mut IoObject,
        ) -> i32;
        fn IOObjectConformsTo(object: IoObject, class: *const c_char) -> u32;
        fn IOHIDDeviceCreate(allocator: CfRef, service: IoObject) -> HidRef;
        fn IOHIDDeviceOpen(device: HidRef, options: u32) -> i32;
        fn IOHIDDeviceClose(device: HidRef, options: u32) -> i32;
        fn IOHIDDeviceCopyMatchingElements(device: HidRef, matching: CfRef, options: u32) -> CfRef;
        fn IOHIDElementGetTypeID() -> usize;
        fn IOHIDElementGetType(element: CfRef) -> u32;
        fn IOHIDElementGetReportID(element: CfRef) -> u32;
        fn IOHIDDeviceSetReport(
            device: HidRef,
            report_type: u32,
            report_id: isize,
            bytes: *const u8,
            length: isize,
        ) -> i32;
        fn IOHIDDeviceGetReport(
            device: HidRef,
            report_type: u32,
            report_id: isize,
            bytes: *mut u8,
            length: *mut isize,
        ) -> i32;
    }

    unsafe extern "C" {
        fn pthread_main_np() -> i32;
    }

    fn io_result(result: i32, operation: &str) -> Result<()> {
        let detail = match result as u32 {
            0xe000_02d6 => "HID transport timeout; outcome is unverified",
            0xe000_02c0 | 0xe000_02d7 => "HID device disconnected or offline",
            0xe000_02c1 | 0xe000_02e2 => "HID feature access denied",
            0xe000_02c5 => "HID interface is held exclusively by another client",
            _ => "IOKit operation did not complete successfully",
        };
        ensure!(
            result == 0,
            "{operation} failed (IOReturn 0x{:08x}): {detail}; feature access is independent of Input Monitoring",
            result as u32
        );
        Ok(())
    }

    fn report_result(result: i32, elapsed: Duration, operation: &str) -> Result<()> {
        io_result(result, operation)?;
        ensure!(
            elapsed <= REPORT_COMPLETION_LIMIT,
            "{operation} returned after the {} ms completion limit; outcome is unverified",
            REPORT_COMPLETION_LIMIT.as_millis()
        );
        Ok(())
    }

    // Only owned Create/Copy references enter this guard. Borrowed dictionary values do not.
    struct OwnedCf(NonNull<c_void>);
    impl OwnedCf {
        fn new(value: CfRef) -> Result<Self> {
            NonNull::new(value.cast_mut())
                .map(Self)
                .context("CoreFoundation returned a null reference")
        }
        fn as_ptr(&self) -> CfRef {
            self.0.as_ptr().cast_const()
        }
    }
    impl Drop for OwnedCf {
        fn drop(&mut self) {
            unsafe {
                CFRelease(self.as_ptr());
            }
        }
    }

    struct OwnedIo(IoObject);
    impl Drop for OwnedIo {
        fn drop(&mut self) {
            unsafe {
                IOObjectRelease(self.0);
            }
        }
    }

    fn services() -> Result<OwnedIo> {
        // IOServiceGetMatchingServices consumes its matching dictionary even on failure.
        let matching = unsafe { IOServiceMatching(c"IOHIDDevice".as_ptr()) };
        ensure!(!matching.is_null(), "IOServiceMatching returned null");
        let mut iterator = 0;
        io_result(
            unsafe { IOServiceGetMatchingServices(0, matching, &mut iterator) },
            "IOServiceGetMatchingServices",
        )?;
        ensure!(iterator != 0, "IOKit returned a null iterator");
        Ok(OwnedIo(iterator))
    }

    fn properties(service: IoObject) -> Result<OwnedCf> {
        let mut properties = ptr::null();
        let result =
            unsafe { IORegistryEntryCreateCFProperties(service, &mut properties, ptr::null(), 0) };
        // Release even if IOKit supplies a reference along with an error.
        let owned = if properties.is_null() {
            None
        } else {
            Some(OwnedCf::new(properties)?)
        };
        io_result(result, "IORegistryEntryCreateCFProperties")?;
        owned.context("IOKit returned no registry properties")
    }

    fn property(dictionary: &OwnedCf, key: &std::ffi::CStr) -> Result<CfRef> {
        let key =
            OwnedCf::new(unsafe { CFStringCreateWithCString(ptr::null(), key.as_ptr(), UTF8) })?;
        Ok(unsafe { CFDictionaryGetValue(dictionary.as_ptr(), key.as_ptr()) })
    }

    fn number(dictionary: &OwnedCf, key: &std::ffi::CStr) -> Result<Option<u64>> {
        let value = property(dictionary, key)?;
        if value.is_null() || unsafe { CFGetTypeID(value) != CFNumberGetTypeID() } {
            return Ok(None);
        }
        let mut number = 0_i64;
        // kCFNumberSInt64Type = 4; signed parsing rejects negative registry values.
        let valid = unsafe { CFNumberGetValue(value, 4, (&mut number as *mut i64).cast()) } != 0;
        Ok(if valid {
            u64::try_from(number).ok()
        } else {
            None
        })
    }

    fn string(dictionary: &OwnedCf, key: &std::ffi::CStr) -> Result<String> {
        let value = property(dictionary, key)?;
        if value.is_null() || unsafe { CFGetTypeID(value) != CFStringGetTypeID() } {
            return Ok(String::new());
        }
        let length = unsafe { CFStringGetLength(value) };
        let capacity = unsafe { CFStringGetMaximumSizeForEncoding(length, UTF8) }
            .checked_add(1)
            .context("Invalid CoreFoundation string size")?;
        ensure!(
            (1..=1024 * 1024).contains(&capacity),
            "Registry string is too large"
        );
        let mut buffer = vec![0_u8; capacity as usize];
        ensure!(
            unsafe { CFStringGetCString(value, buffer.as_mut_ptr().cast(), capacity, UTF8) } != 0,
            "Could not decode registry string"
        );
        let end = buffer
            .iter()
            .position(|&byte| byte == 0)
            .context("Unterminated registry string")?;
        Ok(std::str::from_utf8(&buffer[..end])?.to_owned())
    }

    fn info(service: IoObject) -> Result<Interface> {
        let properties = properties(service)?;
        let mut registry_id = 0;
        io_result(
            unsafe { IORegistryEntryGetRegistryEntryID(service, &mut registry_id) },
            "IORegistryEntryGetRegistryEntryID",
        )?;
        let id = |key: &std::ffi::CStr| -> Result<u32> {
            Ok(number(&properties, key)?
                .and_then(|value| u32::try_from(value).ok())
                .unwrap_or(u32::MAX))
        };
        let size = |key: &std::ffi::CStr| -> Result<usize> {
            Ok(number(&properties, key)?
                .and_then(|value| usize::try_from(value).ok())
                .unwrap_or(0))
        };
        Ok(Interface {
            manufacturer: string(&properties, c"Manufacturer")?,
            product: string(&properties, c"Product")?,
            vendor_id: id(c"VendorID")?,
            product_id: id(c"ProductID")?,
            usage_page: id(c"PrimaryUsagePage")?,
            usage: id(c"PrimaryUsage")?,
            input_size: size(c"MaxInputReportSize")?,
            output_size: size(c"MaxOutputReportSize")?,
            feature_size: size(c"MaxFeatureReportSize")?,
            registry_id,
            transport: string(&properties, c"Transport")?,
        })
    }

    pub(super) fn enumerate() -> Result<Vec<Interface>> {
        let iterator = services()?;
        let mut interfaces = Vec::new();
        loop {
            let service = unsafe { IOIteratorNext(iterator.0) };
            if service == 0 {
                break;
            }
            let service = OwnedIo(service);
            interfaces.push(info(service.0)?);
        }
        interfaces.sort_by_key(|info| info.registry_id);
        Ok(interfaces)
    }

    #[derive(PartialEq, Eq, Hash)]
    enum PhysicalId {
        Location(u64),
        Usb(u64),
        Serial(String),
        Interface(u64),
    }

    fn physical_id(service: IoObject, interface: &Interface) -> Result<PhysicalId> {
        let properties = properties(service)?;
        if let Some(location) = number(&properties, c"LocationID")?.filter(|&id| id > 0) {
            return Ok(PhysicalId::Location(location));
        }
        let mut current = service;
        let mut parent_guard: Option<OwnedIo> = None;
        for _ in 0..64 {
            if unsafe {
                IOObjectConformsTo(current, c"IOUSBHostDevice".as_ptr()) != 0
                    || IOObjectConformsTo(current, c"IOUSBDevice".as_ptr()) != 0
            } {
                let mut id = 0;
                if unsafe { IORegistryEntryGetRegistryEntryID(current, &mut id) } == 0 {
                    return Ok(PhysicalId::Usb(id));
                }
                break;
            }
            let mut parent = 0;
            let result = unsafe {
                IORegistryEntryGetParentEntry(current, c"IOService".as_ptr(), &mut parent)
            };
            if result != 0 || parent == 0 {
                break;
            }
            parent_guard = Some(OwnedIo(parent));
            current = parent_guard.as_ref().expect("Owned parent").0;
        }
        drop(parent_guard);
        let serial = string(&properties, c"SerialNumber")?;
        if !serial.is_empty() {
            return Ok(PhysicalId::Serial(serial));
        }
        Ok(PhysicalId::Interface(interface.registry_id))
    }

    pub(super) fn detected_physical_devices() -> Result<Vec<Interface>> {
        let iterator = services()?;
        let mut seen = std::collections::HashSet::new();
        let mut devices = Vec::new();
        loop {
            let service = unsafe { IOIteratorNext(iterator.0) };
            if service == 0 {
                break;
            }
            let service = OwnedIo(service);
            let interface = info(service.0)?;
            let identity = (
                interface.vendor_id,
                interface.product_id,
                interface.transport.clone(),
                physical_id(service.0, &interface)?,
            );
            if seen.insert(identity) {
                devices.push(interface);
            }
        }
        devices.sort_by_key(|info| info.registry_id);
        Ok(devices)
    }

    pub(super) fn require_worker() -> Result<()> {
        ensure!(
            unsafe { pthread_main_np() } == 0,
            "HID report I/O must run off the main thread"
        );
        Ok(())
    }

    pub(super) struct Device {
        device: OwnedCf,
        service: OwnedIo,
        selected: Interface,
        wired: bool,
        last_io: Option<Instant>,
        started: Instant,
        failed: bool,
    }

    impl Device {
        pub(super) fn open(selected: &Interface) -> Result<Self> {
            ensure!(
                selected.is_glorious_vendor_interface(),
                "Refusing to open a non-Glorious vendor collection"
            );
            let iterator = services()?;
            loop {
                let service = unsafe { IOIteratorNext(iterator.0) };
                if service == 0 {
                    break;
                }
                let service = OwnedIo(service);
                let current = info(service.0)?;
                if current.registry_id != selected.registry_id {
                    continue;
                }
                ensure!(
                    current.is_same_vendor_endpoint(selected),
                    "Selected Glorious interface changed before open"
                );
                let started = Instant::now();
                let device = OwnedCf::new(
                    unsafe { IOHIDDeviceCreate(ptr::null(), service.0) }.cast_const(),
                )?;
                io_result(
                    unsafe { IOHIDDeviceOpen(device.0.as_ptr(), 0) },
                    "IOHIDDeviceOpen",
                )?;
                let mut opened = Self {
                    device,
                    service,
                    selected: current.clone(),
                    wired: current.product_id == GLORIOUS_CABLE_ID,
                    last_io: None,
                    started,
                    failed: false,
                };
                opened.validate_feature_descriptor()?;
                opened.prepare_io()?;
                return Ok(opened);
            }
            anyhow::bail!("Selected Glorious interface disconnected before open")
        }

        fn wait_for_slot(&self) {
            if let Some(last_io) = self.last_io
                && let Some(remaining) = INTER_PACKET_DELAY.checked_sub(last_io.elapsed())
            {
                std::thread::sleep(remaining);
            }
        }

        fn validate_feature_descriptor(&self) -> Result<()> {
            let elements = OwnedCf::new(unsafe {
                IOHIDDeviceCopyMatchingElements(self.device.0.as_ptr(), ptr::null(), 0)
            })?;
            ensure!(
                unsafe { CFGetTypeID(elements.as_ptr()) == CFArrayGetTypeID() },
                "Invalid HID element array"
            );
            let count = unsafe { CFArrayGetCount(elements.as_ptr()) };
            ensure!((1..=4096).contains(&count), "Invalid HID element count");
            let mut report_ids = Vec::new();
            for index in 0..count {
                let element = unsafe { CFArrayGetValueAtIndex(elements.as_ptr(), index) };
                ensure!(
                    !element.is_null()
                        && unsafe { CFGetTypeID(element) == IOHIDElementGetTypeID() },
                    "Invalid HID element"
                );
                // kIOHIDElementTypeFeature = 0x101; no input report callbacks or queues.
                if unsafe { IOHIDElementGetType(element) } == 0x101 {
                    report_ids.push(unsafe { IOHIDElementGetReportID(element) });
                }
            }
            require_unnumbered_features(&report_ids)
        }

        fn check_session(&self) -> Result<()> {
            ensure!(
                !self.failed,
                "HID session failed; a fresh operation is required"
            );
            ensure!(
                self.started.elapsed() <= SESSION_LIMIT,
                "HID session exceeded its completion limit; refresh hardware state"
            );
            ensure!(
                unsafe { IORegistryEntryInPlane(self.service.0, c"IOService".as_ptr()) } != 0,
                "Selected Glorious interface disconnected during the operation"
            );
            ensure!(
                info(self.service.0)?.is_same_vendor_endpoint(&self.selected),
                "Selected Glorious interface identity changed during the operation"
            );
            Ok(())
        }

        fn fail_closed<T>(&mut self, result: Result<T>) -> Result<T> {
            if result.is_err() {
                self.failed = true;
            }
            result
        }

        fn prepare_io(&mut self) -> Result<()> {
            self.wait_for_slot();
            let result = self.check_session();
            self.fail_closed(result)
        }

        fn finish_io(&mut self, result: i32, started: Instant, operation: &str) -> Result<()> {
            self.last_io = Some(Instant::now());
            let checked = report_result(result, started.elapsed(), operation)
                .and_then(|()| self.check_session());
            self.fail_closed(checked)
        }
    }

    impl FeatureIo for Device {
        fn set_feature(&mut self, command: &Report) -> Result<()> {
            packets::validate_command(command)?;
            self.prepare_io()?;
            let started = Instant::now();
            let result = unsafe {
                IOHIDDeviceSetReport(
                    self.device.0.as_ptr(),
                    FEATURE_REPORT,
                    packets::REPORT_ID as isize,
                    command.as_ptr(),
                    packets::REPORT_SIZE as isize,
                )
            };
            self.finish_io(result, started, "IOHIDDeviceSetReport")
        }

        fn get_feature(&mut self) -> Result<Vec<u8>> {
            self.prepare_io()?;
            let mut bytes = [0; packets::REPORT_SIZE];
            let mut length = packets::REPORT_SIZE as isize;
            let started = Instant::now();
            let result = unsafe {
                IOHIDDeviceGetReport(
                    self.device.0.as_ptr(),
                    FEATURE_REPORT,
                    packets::REPORT_ID as isize,
                    bytes.as_mut_ptr(),
                    &mut length,
                )
            };
            self.finish_io(result, started, "IOHIDDeviceGetReport")?;
            let checked_length = usize::try_from(length)
                .context("Negative IOKit response length")
                .and_then(packets::validate_response_length);
            self.fail_closed(checked_length)?;
            Ok(bytes.to_vec())
        }

        fn settle(&mut self) {
            self.wait_for_slot();
        }
        fn wired(&self) -> bool {
            self.wired
        }
    }

    impl Drop for Device {
        fn drop(&mut self) {
            self.wait_for_slot();
            unsafe {
                IOHIDDeviceClose(self.device.0.as_ptr(), 0);
            }
            // OwnedCf releases the device after close, including on early errors.
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn late_native_success_and_timeout_are_never_accepted() {
            for operation in ["IOHIDDeviceSetReport", "IOHIDDeviceGetReport"] {
                assert!(report_result(0, REPORT_COMPLETION_LIMIT, operation).is_ok());
                let error = report_result(
                    0,
                    REPORT_COMPLETION_LIMIT + Duration::from_nanos(1),
                    operation,
                )
                .unwrap_err();
                assert!(error.to_string().contains("outcome is unverified"));
                let error =
                    report_result(0xe000_02d6_u32 as i32, Duration::ZERO, operation).unwrap_err();
                assert!(error.to_string().contains("transport timeout"));
                assert!(error.to_string().contains("0xe00002d6"));
            }
        }

        #[test]
        fn native_access_and_disconnect_errors_preserve_their_identity() {
            for (code, detail) in [
                (0xe000_02c0_u32, "disconnected"),
                (0xe000_02d7, "offline"),
                (0xe000_02c1, "access denied"),
                (0xe000_02e2, "access denied"),
                (0xe000_02c5, "exclusively"),
                (0xe000_02bc, "did not complete"),
            ] {
                let error = report_result(code as i32, Duration::ZERO, "IOHIDDeviceGetReport")
                    .unwrap_err()
                    .to_string();
                assert!(error.contains(detail), "{error}");
                assert!(error.contains(&format!("0x{code:08x}")), "{error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[derive(Default)]
    struct MockIo {
        replies: VecDeque<Vec<u8>>,
        writes: Vec<Report>,
        sets: usize,
        gets: usize,
        settles: usize,
        fail_set: bool,
        fail_get: bool,
        fail_set_at: Option<usize>,
        fail_get_at: Option<usize>,
        wired: bool,
    }

    impl FeatureIo for MockIo {
        fn set_feature(&mut self, command: &Report) -> Result<()> {
            packets::validate_command(command)?;
            self.sets += 1;
            ensure!(
                !self.fail_set && self.fail_set_at != Some(self.sets),
                "Mock set failed"
            );
            self.writes.push(*command);
            Ok(())
        }
        fn get_feature(&mut self) -> Result<Vec<u8>> {
            self.gets += 1;
            ensure!(
                !self.fail_get && self.fail_get_at != Some(self.gets),
                "Mock get failed"
            );
            self.replies.pop_front().context("No mock response")
        }
        fn settle(&mut self) {
            self.settles += 1;
        }
        fn wired(&self) -> bool {
            self.wired
        }
    }

    fn reply(opcode: u8, profile: u8, value: u8) -> Vec<u8> {
        let mut reply = vec![0; 64];
        reply[0] = 0xA1;
        reply[5] = opcode;
        reply[6] = profile;
        reply[7] = value;
        if opcode == 0x81 {
            reply[6..10].copy_from_slice(&[0, 3, 8, 1]);
        }
        reply
    }

    fn mock(replies: Vec<Vec<u8>>) -> MockIo {
        MockIo {
            replies: replies.into(),
            wired: true,
            ..MockIo::default()
        }
    }

    #[test]
    fn query_sends_once_and_accepts_fifth_valid_response() {
        let mut io = mock(vec![
            vec![0; 64],
            reply(0x85, 4, 0),
            reply(0x83, 0, 100),
            reply(0x85, 0, 0),
            reply(0x85, 3, 0),
        ]);
        assert_eq!(query_profile(&mut io).unwrap(), 3);
        assert_eq!(io.writes, [packets::profile_command()]);
        assert_eq!((io.gets, io.settles), (5, 5));
    }

    #[test]
    fn query_is_bounded_and_io_errors_are_immediate() {
        let mut io = mock(vec![vec![0; 64]; 6]);
        assert!(query_profile(&mut io).is_err());
        assert_eq!(io.gets, 5);
        assert_eq!(io.replies.len(), 1);
        let mut io = MockIo {
            fail_get: true,
            ..MockIo::default()
        };
        assert!(query_profile(&mut io).is_err());
        assert_eq!(io.gets, 1);
        let mut io = MockIo {
            fail_set: true,
            ..MockIo::default()
        };
        assert!(query_profile(&mut io).is_err());
        assert_eq!(io.gets, 0);
    }

    #[test]
    fn full_settings_use_validated_reads_and_active_profile() {
        let mut io = mock(vec![
            reply(0x85, 2, 0),
            reply(0x88, 2, 10),
            reply(0x83, 0, 100),
            reply(0x81, 0, 0),
            reply(0x85, 2, 0),
        ]);
        let actual = read_mouse_on(&mut io).unwrap();
        assert_eq!(
            actual,
            MouseSettings {
                active_profile: 2,
                debounce_ms: 10,
                battery_percent: Some(100),
                firmware: "0.3.8.1".into()
            }
        );
        assert!(
            io.writes
                .iter()
                .all(|packet| packets::validate_read_command(packet).is_ok())
        );
        assert_eq!(io.writes[1], packets::debounce_read_command(2).unwrap());
        assert_eq!(io.writes[3], packets::firmware_command(true));
        assert_eq!(io.gets, io.settles);
    }

    #[test]
    fn invalid_battery_is_optional_but_io_failures_are_not() {
        let mut replies = vec![reply(0x85, 1, 0), reply(0x88, 1, 10)];
        replies.extend(vec![reply(0x83, 0, 101); 5]);
        replies.extend([reply(0x81, 0, 0), reply(0x85, 1, 0)]);
        let mut io = mock(replies);
        assert_eq!(read_mouse_on(&mut io).unwrap().battery_percent, None);
        assert_eq!(io.gets, 9);
        let mut io = MockIo {
            fail_get: true,
            ..MockIo::default()
        };
        assert!(read_auxiliary(&mut io).is_err());
    }

    #[test]
    fn read_rejects_profile_changes_and_invalid_firmware() {
        let mut io = mock(vec![
            reply(0x85, 1, 0),
            reply(0x88, 1, 10),
            reply(0x83, 0, 100),
            reply(0x81, 0, 0),
            reply(0x85, 2, 0),
        ]);
        assert!(read_mouse_on(&mut io).is_err());
        let mut replies = vec![reply(0x85, 1, 0), reply(0x88, 1, 10), reply(0x83, 0, 100)];
        replies.extend(vec![vec![0; 64]; 5]);
        let mut io = mock(replies);
        assert!(read_mouse_on(&mut io).is_err());
    }

    #[test]
    fn debounce_apply_is_bounded_profiled_and_verified() {
        for (requested, expected) in [(0, 4), (8, 8), (255, 16)] {
            let mut io = mock(vec![
                reply(0x85, 3, 0),
                reply(0x83, 0, 100),
                reply(0x81, 0, 0),
                reply(0x85, 3, 0),
                reply(0x88, 3, expected),
                reply(0x85, 3, 0),
            ]);
            let actual = apply_debounce_on(&mut io, requested).unwrap();
            assert_eq!((actual.active_profile, actual.debounce_ms), (3, expected));
            let persistent: Vec<_> = io
                .writes
                .iter()
                .filter(|packet| packets::validate_persistent_command(*packet).is_ok())
                .collect();
            assert_eq!(
                persistent,
                [&packets::debounce_command(expected, 3).unwrap()]
            );
            assert_eq!(io.settles, io.gets + 1);
        }
    }

    #[test]
    fn debounce_does_not_write_when_profile_changed_before_apply() {
        let mut io = mock(vec![
            reply(0x85, 1, 0),
            reply(0x83, 0, 100),
            reply(0x81, 0, 0),
            reply(0x85, 2, 0),
        ]);
        assert!(apply_debounce_on(&mut io, 8).is_err());
        assert!(
            io.writes
                .iter()
                .all(|packet| packets::validate_persistent_command(packet).is_err())
        );
    }

    #[test]
    fn debounce_mismatch_retries_readback_but_never_rewrites() {
        let mut replies = vec![
            reply(0x85, 2, 0),
            reply(0x83, 0, 100),
            reply(0x81, 0, 0),
            reply(0x85, 2, 0),
        ];
        replies.extend(vec![reply(0x88, 2, 10); 5]);
        let mut io = mock(replies);
        assert!(apply_debounce_on(&mut io, 8).is_err());
        assert_eq!(
            io.writes
                .iter()
                .filter(|packet| packets::validate_persistent_command(*packet).is_ok())
                .count(),
            1
        );
        assert_eq!(io.gets, 9);
    }

    #[test]
    fn lighting_is_profiled_and_brightness_uses_transport_not_profile() {
        for wired in [false, true] {
            let mut io = mock(vec![reply(0x85, 3, 0); 4]);
            io.wired = wired;
            assert_eq!(
                apply_lighting_on(&mut io, &LightingConfig::default()).unwrap(),
                3
            );
            assert_eq!(
                io.writes,
                [
                    packets::profile_command(),
                    packets::profile_command(),
                    packets::rgb_command(&LightingConfig::default(), 3).unwrap(),
                    packets::profile_command(),
                    packets::brightness_command(80, wired),
                    packets::profile_command()
                ]
            );
            assert_eq!(io.settles, io.gets + 2);
        }
    }

    #[test]
    fn off_never_sends_brightness_and_changed_profile_stops_remaining_writes() {
        let off = LightingConfig {
            mode: RgbMode::Off,
            ..LightingConfig::default()
        };
        let mut io = mock(vec![reply(0x85, 2, 0); 3]);
        assert_eq!(apply_lighting_on(&mut io, &off).unwrap(), 2);
        assert_eq!(io.writes.len(), 4);
        assert_eq!(io.writes[2], packets::rgb_command(&off, 2).unwrap());
        let mut io = mock(vec![reply(0x85, 2, 0), reply(0x85, 1, 0)]);
        assert!(apply_lighting_on(&mut io, &LightingConfig::default()).is_err());
        assert_eq!(io.writes, [packets::profile_command(); 2]);
        let mut io = mock(vec![
            reply(0x85, 2, 0),
            reply(0x85, 2, 0),
            reply(0x85, 1, 0),
        ]);
        assert!(apply_lighting_on(&mut io, &LightingConfig::default()).is_err());
        assert_eq!(io.writes.len(), 4);
        assert_eq!(
            io.writes[2],
            packets::rgb_command(&LightingConfig::default(), 2).unwrap()
        );
        assert!(!io.writes.contains(&packets::brightness_command(80, true)));
        let mut io = mock(vec![
            reply(0x85, 2, 0),
            reply(0x85, 2, 0),
            reply(0x85, 2, 0),
            reply(0x85, 1, 0),
        ]);
        assert!(apply_lighting_on(&mut io, &LightingConfig::default()).is_err());
    }

    #[test]
    fn invalid_profile_or_noncanonical_command_cannot_reach_write() {
        let mut io = mock(vec![reply(0x85, 0, 0); 5]);
        assert!(apply_lighting_on(&mut io, &LightingConfig::default()).is_err());
        assert_eq!(io.writes, [packets::profile_command()]);
        let mut io = MockIo::default();
        let mut unsafe_packet = packets::debounce_command(8, 1).unwrap();
        unsafe_packet[5] = 0x75;
        assert!(write_persistent(&mut io, &unsafe_packet).is_err());
        assert!(io.writes.is_empty());
        assert_eq!(io.settles, 0);
    }

    #[test]
    fn busy_mouse_session_is_rejected_and_lock_is_reusable_after_release() {
        let lock = Mutex::new(());
        let session = acquire_mouse_lock(&lock).unwrap();
        let error = acquire_mouse_lock(&lock).unwrap_err();
        assert!(error.to_string().contains("already in progress"));
        drop(session);
        assert!(acquire_mouse_lock(&lock).is_ok());
    }

    #[test]
    fn only_an_unnumbered_feature_descriptor_is_accepted() {
        assert!(require_unnumbered_features(&[0]).is_ok());
        assert!(require_unnumbered_features(&[0; 64]).is_ok());
        assert!(require_unnumbered_features(&[]).is_err());
        for report_id in [1, 2, 0xA1, 0xFF, u32::MAX] {
            assert!(require_unnumbered_features(&[report_id]).is_err());
            assert!(require_unnumbered_features(&[0, report_id]).is_err());
        }
    }

    #[test]
    fn short_battery_transfer_is_fatal_and_cannot_be_hidden_as_optional() {
        for length in [0, 1, 8, 63, 65, 128] {
            let mut io = mock(vec![vec![0; length], reply(0x81, 0, 0)]);
            assert!(read_auxiliary(&mut io).is_err());
            assert_eq!(io.writes, [packets::battery_command()]);
            assert_eq!(io.gets, 1);
            assert_eq!(io.replies.len(), 1);
        }
    }

    #[test]
    fn short_query_reply_is_not_retried_as_a_stale_full_report() {
        let mut io = mock(vec![vec![0; 63], reply(0x85, 1, 0)]);
        assert!(query_profile(&mut io).is_err());
        assert_eq!((io.sets, io.gets), (1, 1));
        assert_eq!(io.replies.len(), 1);
    }

    #[test]
    fn disconnect_during_prewrite_reads_never_reaches_persistent_write() {
        for failed_get in 1..=4 {
            let mut io = mock(vec![
                reply(0x85, 1, 0),
                reply(0x83, 0, 100),
                reply(0x81, 0, 0),
                reply(0x85, 1, 0),
            ]);
            io.fail_get_at = Some(failed_get);
            assert!(apply_debounce_on(&mut io, 8).is_err());
            assert_eq!(io.gets, failed_get);
            assert!(
                io.writes
                    .iter()
                    .all(|packet| packets::validate_read_command(packet).is_ok())
            );
        }
        let mut io = mock(vec![reply(0x85, 1, 0); 2]);
        io.fail_get_at = Some(2);
        assert!(apply_lighting_on(&mut io, &LightingConfig::default()).is_err());
        assert_eq!(io.writes, [packets::profile_command(); 2]);
    }

    #[test]
    fn debounce_disconnect_after_write_reports_unverified_without_rewrite() {
        for failed_get in [5, 6] {
            let mut io = mock(vec![
                reply(0x85, 1, 0),
                reply(0x83, 0, 100),
                reply(0x81, 0, 0),
                reply(0x85, 1, 0),
                reply(0x88, 1, 8),
                reply(0x85, 1, 0),
            ]);
            io.fail_get_at = Some(failed_get);
            let error = apply_debounce_on(&mut io, 8).unwrap_err().to_string();
            assert!(error.contains("write was submitted"), "{error}");
            assert_eq!(io.gets, failed_get);
            assert_eq!(
                io.writes
                    .iter()
                    .filter(|packet| packets::validate_persistent_command(*packet).is_ok())
                    .count(),
                1
            );
        }
    }

    #[test]
    fn failed_persistent_submission_is_never_retried_or_claimed_unchanged() {
        let mut io = mock(vec![
            reply(0x85, 1, 0),
            reply(0x83, 0, 100),
            reply(0x81, 0, 0),
            reply(0x85, 1, 0),
        ]);
        io.fail_set_at = Some(5);
        let error = apply_debounce_on(&mut io, 8).unwrap_err().to_string();
        assert!(error.contains("outcome is unverified"), "{error}");
        assert_eq!((io.sets, io.gets), (5, 4));
    }

    #[test]
    fn failed_brightness_reports_partial_lighting_without_further_io() {
        let mut io = mock(vec![reply(0x85, 2, 0); 3]);
        io.fail_set_at = Some(5);
        let error = apply_lighting_on(&mut io, &LightingConfig::default())
            .unwrap_err()
            .to_string();
        assert!(error.contains("RGB write was submitted"), "{error}");
        assert!(error.contains("brightness is unverified"), "{error}");
        assert_eq!((io.sets, io.gets), (5, 3));
        assert_eq!(
            io.writes
                .iter()
                .filter(|packet| packets::validate_persistent_command(*packet).is_ok())
                .count(),
            1
        );
    }

    #[test]
    fn changed_profile_stops_both_writes_after_only_the_initial_read() {
        let mut debounce = mock(vec![reply(0x85, 2, 0)]);
        let mut lighting = mock(vec![reply(0x85, 2, 0)]);
        let delay_error = apply_debounce_checked(&mut debounce, 8, Some(1)).unwrap_err();
        let rgb_error =
            apply_lighting_checked(&mut lighting, &LightingConfig::default(), Some(1)).unwrap_err();
        for (io, error) in [(debounce, delay_error), (lighting, rgb_error)] {
            assert!(error.to_string().contains("profile changed from 1 to 2"));
            assert_eq!(io.writes, [packets::profile_command()]);
            assert_eq!(io.gets, 1);
        }
    }

    #[test]
    fn matching_target_keeps_packet_order_for_both_operations() {
        let mut delay = mock(vec![
            reply(0x85, 3, 0),
            reply(0x83, 0, 100),
            reply(0x81, 0, 0),
            reply(0x85, 3, 0),
            reply(0x88, 3, 8),
            reply(0x85, 3, 0),
        ]);
        let mut unbound = mock(delay.replies.clone().into());
        let applied = apply_debounce_checked(&mut delay, 8, Some(3)).unwrap();
        assert_eq!(applied, apply_debounce_on(&mut unbound, 8).unwrap());
        assert_eq!(delay.writes, unbound.writes);

        let mut rgb = mock(vec![reply(0x85, 3, 0); 4]);
        let mut unbound = mock(rgb.replies.clone().into());
        let config = LightingConfig::default();
        let applied = apply_lighting_checked(&mut rgb, &config, Some(3)).unwrap();
        assert_eq!(applied, apply_lighting_on(&mut unbound, &config).unwrap());
        assert_eq!(rgb.writes, unbound.writes);
    }

    fn cable() -> Interface {
        Interface {
            manufacturer: "Glorious".into(),
            product: "Model D- Wireless".into(),
            vendor_id: GLORIOUS_VENDOR_ID,
            product_id: GLORIOUS_CABLE_ID,
            usage_page: 0xFFFF,
            usage: 0,
            input_size: 0,
            output_size: 0,
            feature_size: 64,
            registry_id: 42,
            transport: "USB".into(),
        }
    }

    #[test]
    fn changed_preferred_endpoint_never_opens_either_device() {
        let receiver = Interface {
            product_id: GLORIOUS_RECEIVER_ID,
            registry_id: 7,
            ..cable()
        };
        let interfaces = [receiver, cable()];
        for old_id in [7, 21, 0] {
            let result: Result<MockIo> = open_preferred(&interfaces, Some(old_id), |_| {
                panic!("A stale write target must be rejected before opening the HID device")
            });
            assert!(result.is_err());
        }
        let selected = open_preferred(&interfaces, Some(42), |device| Ok(device.registry_id));
        assert_eq!(selected.unwrap(), 42);
    }

    #[test]
    fn endpoint_revalidation_ignores_labels_but_never_retargets_a_device() {
        let selected = cable();
        let mut current = selected.clone();
        current.manufacturer.clear();
        current.product.clear();
        assert!(current.is_same_vendor_endpoint(&selected));
        current.registry_id += 1;
        assert!(!current.is_same_vendor_endpoint(&selected));
        current = selected.clone();
        current.product_id = GLORIOUS_RECEIVER_ID;
        assert!(!current.is_same_vendor_endpoint(&selected));
        current = selected.clone();
        current.transport = "Virtual".into();
        assert!(!current.is_same_vendor_endpoint(&selected));
        current = selected.clone();
        current.feature_size = 65;
        assert!(!current.is_same_vendor_endpoint(&selected));
    }
}
