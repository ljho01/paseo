//! Keeps the display on while something needs the user to see it, such as a voice conversation.
//! Each user holds the display by a tag of its own window, and it may sleep once every tag is released.

use super::commands::{caller, text, Commands};
use objc2_foundation::NSString;
use rn_gpui_module::HostId;
use serde_json::Value;
use std::sync::{Mutex, MutexGuard};

pub const COMMANDS: Commands = &[
    ("power_keep_display_awake", |args| {
        keep_awake(caller(), text(args, "tag")?).map(|()| Value::Null)
    }),
    ("power_release_display", |args| {
        release(caller(), text(args, "tag")?);
        Ok(Value::Null)
    }),
];

type Held = Vec<(HostId, String, Assertion)>;

static HELD: Mutex<Held> = Mutex::new(Vec::new());

fn held() -> MutexGuard<'static, Held> {
    HELD.lock().unwrap_or_else(|error| error.into_inner())
}

fn keep_awake(window: HostId, tag: &str) -> Result<(), String> {
    let mut held = held();
    if !held
        .iter()
        .any(|(own, holder, _)| *own == window && holder == tag)
    {
        held.push((window, tag.to_owned(), Assertion::new(tag)?));
    }
    Ok(())
}

fn release(window: HostId, tag: &str) {
    held().retain(|(own, holder, _)| *own != window || holder != tag);
}

/// For a window that closes, or whose JavaScript starts over and does not know what it held.
pub fn release_all(window: HostId) {
    held().retain(|(own, ..)| *own != window);
}

/// A power assertion, which `pmset -g assertions` lists by name.
struct Assertion(u32);

impl Assertion {
    fn new(tag: &str) -> Result<Self, String> {
        const LEVEL_ON: u32 = 255;
        let kind = NSString::from_str("PreventUserIdleDisplaySleep");
        let name = NSString::from_str(&format!("Paseo ({tag})"));
        let mut id = 0;
        // SAFETY: `NSString` is bridged to `CFString`, and `id` is written before the call returns.
        let status = unsafe { IOPMAssertionCreateWithName(&kind, LEVEL_ON, &name, &mut id) };
        if status == 0 {
            Ok(Self(id))
        } else {
            Err(format!(
                "The system refused to keep the display on ({status})"
            ))
        }
    }
}

impl Drop for Assertion {
    fn drop(&mut self) {
        // SAFETY: the assertion was created by this process and is released once.
        unsafe { IOPMAssertionRelease(self.0) };
    }
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOPMAssertionCreateWithName(
        kind: &NSString,
        level: u32,
        name: &NSString,
        id: &mut u32,
    ) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asserted(tag: &str) -> bool {
        let output = std::process::Command::new("/usr/bin/pmset")
            .args(["-g", "assertions"])
            .output()
            .expect("pmset runs");
        String::from_utf8_lossy(&output.stdout).lines().any(|line| {
            line.contains(&format!("pid {}(", std::process::id()))
                && line.contains("PreventUserIdleDisplaySleep")
                && line.contains(&format!("Paseo ({tag})"))
        })
    }

    #[test]
    fn the_display_is_held_until_every_tag_is_released() {
        let (window, other) = (HostId::FIRST, HostId::reserve().unwrap());
        keep_awake(window, "one").unwrap();
        keep_awake(window, "one").unwrap();
        keep_awake(window, "two").unwrap();
        assert!(asserted("one") && asserted("two"));
        release(window, "one");
        release(window, "one");
        assert!(!asserted("one") && asserted("two"));
        keep_awake(other, "two").unwrap();
        release_all(window);
        assert!(asserted("two"));
        release_all(other);
        assert!(!asserted("two"));
    }
}
