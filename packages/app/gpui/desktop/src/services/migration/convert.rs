//! What differs between the two apps: how a value of the storage names a file, and how the place and
//! the zoom of the window are kept.

use super::profile;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Files by where they are and where they go.
pub type Copies = BTreeMap<PathBuf, PathBuf>;

/// The value with its attachments in `folder`, and the files to copy there. Electron deletes a file
/// that its own drafts no longer name, so naming the same file is not enough.
///
/// Only the names of the files change. The rest of the text stays as the app wrote it.
pub fn with_attachments(value: String, folder: &Path) -> (String, Copies) {
    const OURS: &str = r#""storageType":"native-file""#;
    const THEIRS: &str = r#""storageType":"desktop-file""#;
    let mut copies = Copies::new();
    if !value.contains(THEIRS) {
        return (value, copies);
    }
    let Ok(parsed) = serde_json::from_str::<Value>(&value) else {
        return (value, copies);
    };
    let mut text = value.replace(THEIRS, OURS);
    let mut keys = Vec::new();
    collect_files(&parsed, &mut keys);
    for key in keys {
        let from = PathBuf::from(key);
        let Some(to) = from.file_name().map(|name| folder.join(name)) else {
            continue;
        };
        let field = |path: &str| format!(r#""storageKey":{}"#, Value::from(path));
        text = text.replace(&field(key), &field(&to.to_string_lossy()));
        copies.insert(from, to);
    }
    (text, copies)
}

fn collect_files<'a>(value: &'a Value, keys: &mut Vec<&'a str>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| collect_files(item, keys)),
        Value::Object(fields) => {
            if value["storageType"] == "desktop-file" {
                keys.extend(value["storageKey"].as_str());
            }
            fields.values().for_each(|field| collect_files(field, keys));
        }
        _ => {}
    }
}

/// The window's place and zoom for `rn-gpui/src/desktop/window_state.rs`, which has a place on a
/// display where Electron has one on the whole desktop.
pub fn window(profile: &Path, display_at: impl Fn(f64, f64) -> Option<Display>) -> Option<Value> {
    let zoom = profile::zoom_factor(profile);
    let stored = profile::json(profile, "window-state.json").unwrap_or_default();
    let number = |name: &str| stored["state"][name].as_f64();
    let size = number("width").zip(number("height"));
    if size.is_none() && zoom.is_none() {
        return None;
    }
    let (width, height) = size.unwrap_or(DEFAULT_SIZE);
    // A window that is on no display opens in the middle of the main one.
    let (x, y) = number("x").zip(number("y")).unwrap_or(NOWHERE);
    let mut window = json!({
        "x": x,
        "y": y,
        "width": width,
        "height": height,
        "isMaximized": stored["state"]["isMaximized"] == true,
        "zoomFactor": zoom.unwrap_or(1.0),
    });
    if let Some(display) = display_at(x + width / 2.0, y + height / 2.0) {
        window["x"] = (x - display.x).into();
        window["y"] = (y - display.y).into();
        window["display"] = display.uuid.into();
    }
    Some(window)
}

const DEFAULT_SIZE: (f64, f64) = (1200.0, 800.0);
const NOWHERE: (f64, f64) = (-100_000.0, -100_000.0);

pub struct Display {
    pub uuid: String,
    pub x: f64,
    pub y: f64,
}

/// The display that shows a point of the desktop.
pub fn display_at(x: f64, y: f64) -> Option<Display> {
    use std::ffi::c_void;
    #[repr(C)]
    struct Pair(f64, f64);
    #[repr(C)]
    struct Rect {
        origin: Pair,
        size: Pair,
    }
    #[repr(C)]
    struct Uuid([u8; 16]);
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGGetDisplaysWithPoint(point: Pair, room: u32, ids: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayBounds(id: u32) -> Rect;
    }
    #[link(name = "ColorSync", kind = "framework")]
    extern "C" {
        fn CGDisplayCreateUUIDFromDisplayID(id: u32) -> *const c_void;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFUUIDGetUUIDBytes(uuid: *const c_void) -> Uuid;
        fn CFRelease(object: *const c_void);
    }
    let (mut id, mut count) = (0, 0);
    // SAFETY: the first call writes one id at most, and the others only take it. The UUID is null
    // or ours to release.
    unsafe {
        let error = CGGetDisplaysWithPoint(Pair(x, y), 1, &mut id, &mut count);
        if error != 0 || count == 0 {
            return None;
        }
        let uuid = CGDisplayCreateUUIDFromDisplayID(id);
        if uuid.is_null() {
            return None;
        }
        let Uuid(bytes) = CFUUIDGetUUIDBytes(uuid);
        CFRelease(uuid);
        let Pair(x, y) = CGDisplayBounds(id).origin;
        Some(Display {
            uuid: hyphenated(&bytes),
            x,
            y,
        })
    }
}

fn hyphenated(uuid: &[u8; 16]) -> String {
    let mut text: String = uuid.iter().map(|byte| format!("{byte:02x}")).collect();
    for dash in [20, 16, 12, 8] {
        text.insert(dash, '-');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_attachment_is_named_where_it_goes_and_the_rest_stays() {
        let value = concat!(
            r#"{"z":1.0,"text":"\"storageType\":\"desktop-file\" /p/한글 \"x\".png","images":["#,
            r#"{"id":"a","storageType":"desktop-file","storageKey":"/p/한글 \"x\".png","fileName":null},"#,
            r#"{"id":"b","storageKey":"/p/b.png","storageType":"desktop-file"},"#,
            r#"{"id":"c","storageType":"daemon-upload","storageKey":"/p/c.png"}],"a":10000000000000000000}"#,
        );
        let (converted, copies) = with_attachments(value.into(), Path::new("/ours"));
        let expected = concat!(
            r#"{"z":1.0,"text":"\"storageType\":\"desktop-file\" /p/한글 \"x\".png","images":["#,
            r#"{"id":"a","storageType":"native-file","storageKey":"/ours/한글 \"x\".png","fileName":null},"#,
            r#"{"id":"b","storageKey":"/ours/b.png","storageType":"native-file"},"#,
            r#"{"id":"c","storageType":"daemon-upload","storageKey":"/p/c.png"}],"a":10000000000000000000}"#,
        );
        assert_eq!(converted, expected);
        let expected = Copies::from([
            ("/p/한글 \"x\".png".into(), "/ours/한글 \"x\".png".into()),
            ("/p/b.png".into(), "/ours/b.png".into()),
        ]);
        assert_eq!(copies, expected);
    }

    #[test]
    fn a_value_without_attachments_is_not_touched() {
        for value in [
            "plain",
            r#"{"a":"desktop-file"}"#,
            r#"{"storageType":"desktop-file""#,
        ] {
            let (converted, copies) = with_attachments(value.into(), Path::new("/ours"));
            assert_eq!((converted.as_str(), copies.len()), (value, 0));
        }
    }

    #[test]
    fn the_window_keeps_its_display_place_and_zoom() {
        let profile = tempfile::tempdir().unwrap();
        let write =
            |name: &str, text: &str| std::fs::write(profile.path().join(name), text).unwrap();
        let second = |x: f64, _: f64| {
            (x < 0.0).then(|| Display {
                uuid: "second".into(),
                x: -1920.0,
                y: 100.0,
            })
        };
        assert_eq!(window(profile.path(), second), None);

        write(
            "Preferences",
            r#"{"partition":{"per_host_zoom_levels":{"1":{"app":1}}}}"#,
        );
        let centered = window(profile.path(), |_, _| None).unwrap();
        assert_eq!(centered["zoomFactor"], 1.2);
        assert_eq!(
            (&centered["width"], &centered["x"]),
            (&json!(1200.0), &json!(-100_000.0))
        );

        write(
            "window-state.json",
            r#"{"version":1,"state":{"x":-1900,"y":150,"width":1000,"height":700,"isMaximized":true}}"#,
        );
        let expected = json!({
            "x": 20.0, "y": 50.0, "width": 1000.0, "height": 700.0,
            "isMaximized": true, "zoomFactor": 1.2, "display": "second",
        });
        assert_eq!(window(profile.path(), second), Some(expected));

        write(
            "window-state.json",
            r#"{"state":{"x":10,"y":20,"width":900,"height":600}}"#,
        );
        let main = window(profile.path(), second).unwrap();
        assert_eq!((&main["x"], &main["display"]), (&json!(10.0), &Value::Null));
    }

    #[test]
    fn a_display_id_reads_like_a_uuid() {
        let uuid: [u8; 16] = std::array::from_fn(|index| index as u8);
        assert_eq!(hyphenated(&uuid), "00010203-0405-0607-0809-0a0b0c0d0e0f");
    }
}
