//! What the Electron shell's preload script knows about the computer before the app runs.

use super::commands::Commands;
use serde_json::{json, Value};

pub const COMMANDS: Commands = &[("desktop_get_runtime_info", |_| {
    Ok(json!({
        "appVersion": version(),
        "runningUnderARM64Translation": sysctl(c"sysctl.proc_translated").is_some_and(|value| value == [1, 0, 0, 0]),
    }))
})];

/// The version in the `Info.plist` of a packaged app.
pub fn version() -> Option<String> {
    use objc2_foundation::{ns_string, NSBundle, NSString};
    let key = ns_string!("CFBundleShortVersionString");
    let version = NSBundle::mainBundle().objectForInfoDictionaryKey(key)?;
    let version = version.downcast::<NSString>().ok()?;
    Some(version.to_string())
}

pub fn host() -> Value {
    json!({
        "deviceName": computer_name(),
        "osVersion": sysctl_text(c"kern.osproductversion"),
    })
}

pub fn random<const COUNT: usize>() -> [u8; COUNT] {
    use std::io::Read;
    let mut bytes = [0; COUNT];
    let _ = std::fs::File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut bytes));
    bytes
}

pub fn uuid() -> String {
    let bytes: [u8; 16] = random();
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-4{}-8{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[13..16],
        &hex[17..20],
        &hex[20..]
    )
}

/// The host name without its Bonjour domain, as the Electron shell names the device.
fn computer_name() -> String {
    let name = sysctl_text(c"kern.hostname").unwrap_or_default();
    match name.strip_suffix(".local").unwrap_or(&name).trim() {
        "" => "Desktop".into(),
        name => name.chars().take(120).collect(),
    }
}

fn sysctl_text(name: &std::ffi::CStr) -> Option<String> {
    let text = String::from_utf8(sysctl(name)?).ok()?;
    Some(text.trim_end_matches('\0').to_string())
}

fn sysctl(name: &std::ffi::CStr) -> Option<Vec<u8>> {
    let mut size = 0;
    // SAFETY: the first call only asks for the size, and the second writes at most that much.
    unsafe {
        let read = |buffer: *mut std::ffi::c_void, size: &mut usize| {
            libc::sysctlbyname(name.as_ptr(), buffer, size, std::ptr::null_mut(), 0) == 0
        };
        if !read(std::ptr::null_mut(), &mut size) {
            return None;
        }
        let mut value = vec![0; size];
        read(value.as_mut_ptr().cast(), &mut size).then(|| {
            value.truncate(size);
            value
        })
    }
}
