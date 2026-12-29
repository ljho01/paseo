//! What the Electron app keeps, as its own files say it: the storage of its page, and the few files
//! of its main process.

use super::{leveldb, read_file};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// The packaged app loads its page from here (`APP_SCHEME` in `packages/desktop/src/main.ts`).
const ORIGIN: &str = "paseo://app";
/// Chromium names a zoom level by the host alone.
const HOST: &str = "app";
/// One step of Electron's zoom level.
const ZOOM_STEP: f64 = 1.2;

pub type Storage = BTreeMap<String, String>;

/// The `localStorage` of the app's page. `None` when it never had one.
pub fn app_storage(profile: &Path) -> Result<Option<Storage>, String> {
    Ok(local_storage(profile, |origin| origin == ORIGIN)?.and_then(|mut all| all.remove(ORIGIN)))
}

/// The `localStorage` of every origin that is `wanted`, in a profile or in the folder of a partition.
pub fn local_storage(
    folder: &Path,
    wanted: impl Fn(&str) -> bool,
) -> Result<Option<BTreeMap<String, Storage>>, String> {
    let database = folder.join("Local Storage/leveldb");
    let exists = database.join("CURRENT").try_exists();
    if !exists.map_err(|error| format!("{}: {error}", database.display()))? {
        return Ok(None);
    }
    let entries = leveldb::read(&database, |key| {
        split_key(key).is_some_and(|(origin, _)| wanted(origin))
    })?;
    let mut storages: BTreeMap<String, Storage> = BTreeMap::new();
    for (key, value) in &entries {
        let Some((origin, key)) = split_key(key) else {
            continue;
        };
        let (Some(key), Some(value)) = (text(key), text(value)) else {
            return Err("an entry of the page's storage is not text".into());
        };
        storages
            .entry(origin.into())
            .or_default()
            .insert(key, value);
    }
    Ok(Some(storages))
}

/// `_<origin>`, a zero, and the key.
fn split_key(key: &[u8]) -> Option<(&str, &[u8])> {
    let key = key.strip_prefix(b"_")?;
    let end = key.iter().position(|byte| *byte == 0)?;
    Some((std::str::from_utf8(&key[..end]).ok()?, &key[end + 1..]))
}

/// Chromium stores a string as Latin-1 when it can and as UTF-16 when it cannot, and says which.
fn text(stored: &[u8]) -> Option<String> {
    match stored.split_first()? {
        (0, wide) if wide.len() % 2 == 0 => {
            let units: Vec<u16> = wide
                .chunks_exact(2)
                .map(|unit| u16::from_le_bytes([unit[0], unit[1]]))
                .collect();
            Some(String::from_utf16_lossy(&units))
        }
        (1, latin) => Some(latin.iter().map(|byte| char::from(*byte)).collect()),
        _ => None,
    }
}

/// A file of the main process, if it is there and is JSON. The app starts without a damaged one, as
/// Electron does.
pub fn json(profile: &Path, name: &str) -> Option<Value> {
    serde_json::from_slice(&read_file(&profile.join(name)).ok()??).ok()
}

/// How much the page is enlarged, `None` when it is not.
pub fn zoom_factor(profile: &Path) -> Option<f64> {
    let preferences = json(profile, "Preferences")?;
    let partitions = preferences["partition"]["per_host_zoom_levels"].as_object()?;
    partitions.values().find_map(|hosts| {
        let level = &hosts[HOST];
        let level = level.as_f64().or_else(|| level["zoom_level"].as_f64())?;
        Some(ZOOM_STEP.powf(level))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_has_an_origin_and_strings_come_in_two_widths() {
        let key = b"_paseo://app\0\x01paseo-drafts";
        assert_eq!(
            split_key(key),
            Some(("paseo://app", &b"\x01paseo-drafts"[..]))
        );
        assert_eq!(split_key(b"META:paseo://app"), None);
        assert_eq!(split_key(b"VERSION"), None);

        assert_eq!(text(b"\x01caf\xe9").as_deref(), Some("caf\u{e9}"));
        let wide = "\u{d55c}\u{ae00} \u{1f600}";
        let bytes: Vec<u8> = wide.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(text(&[&[0], &bytes[..]].concat()).as_deref(), Some(wide));
        assert_eq!(text(b"\x01").as_deref(), Some(""));
        assert_eq!(text(b"\x00a"), None);
        assert_eq!(text(b"\x02a"), None);
        assert_eq!(text(b""), None);
    }

    #[test]
    fn the_zoom_of_the_app_is_a_power_of_its_level() {
        let profile = tempfile::tempdir().unwrap();
        let write = |text: &str| std::fs::write(profile.path().join("Preferences"), text).unwrap();
        assert_eq!(zoom_factor(profile.path()), None);
        write(r#"{"partition":{"per_host_zoom_levels":{"1":{"example.com":3,"app":1}}}}"#);
        assert_eq!(zoom_factor(profile.path()), Some(1.2));
        write(r#"{"partition":{"per_host_zoom_levels":{"1":{"app":{"zoom_level":2}}}}}"#);
        assert!((zoom_factor(profile.path()).unwrap() - 1.44).abs() < 1e-9);
        write(r#"{"partition":{}}"#);
        assert_eq!(zoom_factor(profile.path()), None);
        write("{");
        assert_eq!(zoom_factor(profile.path()), None);
    }
}
