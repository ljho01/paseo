//! What the built-in browser of the Electron app keeps for its profiles: the cookies that keep a
//! person signed in, and the `localStorage` of the sites. A partition is read when its first page
//! opens, which costs an app without browser tabs nothing and takes the newest sign-ins.
//!
//! Electron encrypts cookies only when a fuse says so, and Paseo's builds leave it off. A cookie
//! that is encrypted stays behind: its key is in the Keychain, which would ask the user.

use super::{profile, read_file, source};
use crate::services::{logs, paths};
use rn_gpui_browser::{Contents, Cookie, SameSite, Site};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The partitions that no page has used yet.
pub const FILE: &str = "browser-partitions.json";
const DEFAULT: &str = "paseo-browser";
const NAMED: &str = "paseo-profile-";

/// The profiles that `profile` has data of, under the names both apps give them.
///
/// The partitions of pages on another host are left out. Their data belongs to that host's
/// development servers.
pub fn partitions(profile: &Path) -> Vec<String> {
    let Ok(folders) = std::fs::read_dir(profile.join("Partitions")) else {
        return Vec::new();
    };
    let mut partitions: Vec<String> = folders
        .flatten()
        .filter_map(|folder| folder.file_name().into_string().ok())
        .filter(|name| name == DEFAULT || name.starts_with(NAMED))
        .map(|name| format!("persist:{name}"))
        .collect();
    partitions.sort();
    partitions
}

/// What `partition` starts with, asked once by the browser and answered once for each partition.
pub fn contents(partition: &str) -> Option<Contents> {
    let name = partition.strip_prefix("persist:")?;
    let source = source::allowed(&source::Run::current()?).ok()??;
    if !take(&paths::app_data().join(FILE), partition) {
        return None;
    }
    let folder = source.profile.join("Partitions").join(name);
    let cookies = cookies(&folder, &paths::app_data()).unwrap_or_else(|error| {
        logs::write("error", &format!("[migration] No cookies: {error}"));
        Vec::new()
    });
    let sites = sites(&folder).unwrap_or_else(|error| {
        logs::write(
            "error",
            &format!("[migration] No storage of sites: {error}"),
        );
        Vec::new()
    });
    let (count, storages) = (cookies.len(), sites.len());
    let message = format!("[migration] A browser profile starts with {count} cookies and the storage of {storages} sites");
    logs::write("info", &message);
    Some(Contents { cookies, sites })
}

/// Takes `partition` off the list. It is off before anything is read, because a second attempt
/// would replace what the person did since the first.
fn take(list: &Path, partition: &str) -> bool {
    let waiting: Option<Vec<String>> = (|| serde_json::from_slice(&read_file(list).ok()??).ok())();
    let Some(mut waiting) = waiting else {
        return false;
    };
    let before = waiting.len();
    waiting.retain(|name| name != partition);
    if waiting.len() == before {
        return false;
    }
    if waiting.is_empty() {
        return std::fs::remove_file(list).is_ok();
    }
    paths::write_atomically(list, &Value::from(waiting).to_string(), 0o600).is_ok()
}

/// The `localStorage` of each site, without those of frames in other sites' pages.
fn sites(folder: &Path) -> Result<Vec<Site>, String> {
    let is_site = |origin: &str| {
        !origin.contains('^') && (origin.starts_with("https://") || origin.starts_with("http://"))
    };
    let storages = profile::local_storage(folder, is_site)?.unwrap_or_default();
    let site = |(origin, storage): (String, profile::Storage)| Site {
        origin,
        storage: serde_json::json!(Vec::from_iter(storage)).to_string(),
    };
    Ok(storages.into_iter().map(site).collect())
}

const DATABASE: &str = "Cookies";
/// The database, and what SQLite writes beside it.
const COOKIE_FILES: [&str; 3] = [DATABASE, "Cookies-journal", "Cookies-wal"];
const ATTEMPTS: usize = 20;
const PAUSE: Duration = Duration::from_millis(50);

/// Reads the cookies from a copy in `scratch`: opening the database itself would lock it.
fn cookies(folder: &Path, scratch: &Path) -> Result<Vec<Cookie>, String> {
    use std::os::unix::fs::DirBuilderExt;
    // Always the same name, so that a copy left by an app that ended here does not stay.
    let copy = scratch.join("electron-cookies");
    let _ = std::fs::remove_dir_all(&copy);
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&copy)
        .map_err(|error| error.to_string())?;
    let cookies = copy_cookies(folder, &copy).and_then(|found| match found {
        true => read_cookies(&copy.join(DATABASE)).map_err(|error| error.to_string()),
        false => Ok(Vec::new()),
    });
    let _ = std::fs::remove_dir_all(&copy);
    cookies
}

/// Copies the files as they are between two transactions, and answers whether there are any.
fn copy_cookies(from: &Path, to: &Path) -> Result<bool, String> {
    let state = || {
        COOKIE_FILES.map(|name| {
            let file = std::fs::metadata(from.join(name)).ok()?;
            Some((file.len(), file.modified().ok()?))
        })
    };
    for _ in 0..ATTEMPTS {
        let before = state();
        if before[0].is_none() {
            return Ok(false);
        }
        let copied = COOKIE_FILES.iter().try_for_each(|name| {
            let target: PathBuf = to.join(name);
            match read_file(&from.join(name))? {
                Some(bytes) => std::fs::write(target, bytes),
                None if target.exists() => std::fs::remove_file(target),
                None => Ok(()),
            }
        });
        copied.map_err(|error| error.to_string())?;
        if state() == before {
            return Ok(true);
        }
        std::thread::sleep(PAUSE);
    }
    Err("they changed during every attempt to read them".into())
}

/// Leaves out what ends with the browser, what belongs to a frame in another site's page, and what
/// is encrypted.
fn read_cookies(database: &Path) -> rusqlite::Result<Vec<Cookie>> {
    const QUERY: &str = "SELECT host_key, name, value, path, expires_utc, is_secure, is_httponly, \
         samesite FROM cookies \
         WHERE is_persistent AND top_frame_site_key = '' AND length(encrypted_value) = 0";
    let database = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let mut statement = database.prepare(QUERY)?;
    let cookies = statement.query_map([], |row| {
        Ok(Cookie {
            domain: row.get(0)?,
            name: row.get(1)?,
            value: row.get(2)?,
            path: row.get(3)?,
            expires: unix_seconds(row.get(4)?),
            secure: row.get(5)?,
            http_only: row.get(6)?,
            same_site: match row.get(7)? {
                1 => Some(SameSite::Lax),
                2 => Some(SameSite::Strict),
                _ => None,
            },
        })
    })?;
    cookies.collect()
}

/// Chromium counts microseconds since 1601.
fn unix_seconds(chromium: i64) -> f64 {
    const FROM_1601_TO_1970: f64 = 11_644_473_600.0;
    chromium as f64 / 1e6 - FROM_1601_TO_1970
}

#[cfg(test)]
mod tests {
    use super::super::leveldb::testing;
    use super::*;

    const SCHEMA: &str = "CREATE TABLE cookies(host_key TEXT, top_frame_site_key TEXT, name TEXT, \
        value TEXT, encrypted_value BLOB, path TEXT, expires_utc INTEGER, is_secure INTEGER, \
        is_httponly INTEGER, is_persistent INTEGER, samesite INTEGER)";
    /// The first of January 2030.
    const EXPIRES: i64 = 13_537_929_600_000_000;

    fn database(folder: &Path) -> Connection {
        let database = Connection::open(folder.join(DATABASE)).unwrap();
        database.execute_batch(SCHEMA).unwrap();
        let insert =
            |host: &str, top: &str, name: &str, encrypted: &[u8], kept: bool, site: i32| {
                database
                .execute(
                    "INSERT INTO cookies VALUES (?1, ?2, ?3, 'value', ?4, '/', ?5, 1, 0, ?6, ?7)",
                    (host, top, name, encrypted, EXPIRES, kept, site),
                )
                .unwrap();
            };
        insert(".example.com", "", "kept", b"", true, 1);
        insert("example.com", "", "ends", b"", false, 1);
        insert("example.com", "https://other.com", "framed", b"", true, 0);
        insert("example.com", "", "encrypted", b"v10secret", true, 2);
        insert("example.com", "", "none", b"", true, 0);
        database
    }

    #[test]
    fn cookies_that_last_are_read_and_nothing_stays_behind() {
        let folder = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        assert!(cookies(folder.path(), scratch.path()).unwrap().is_empty());
        drop(database(folder.path()));
        let before = std::fs::read(folder.path().join(DATABASE)).unwrap();
        let cookies = cookies(folder.path(), scratch.path()).unwrap();
        let names: Vec<_> = cookies.iter().map(|cookie| cookie.name.as_str()).collect();
        assert_eq!(names, ["kept", "none"]);
        let [kept, none] = &cookies[..] else { panic!() };
        assert_eq!(
            (kept.domain.as_str(), kept.value.as_str()),
            (".example.com", "value")
        );
        assert_eq!(kept.expires, 1_893_456_000.0);
        assert!(kept.secure && !kept.http_only);
        assert_eq!(
            (kept.same_site, none.same_site),
            (Some(SameSite::Lax), None)
        );

        assert_eq!(std::fs::read(folder.path().join(DATABASE)).unwrap(), before);
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
        assert_eq!(std::fs::read_dir(scratch.path()).unwrap().count(), 0);
    }

    #[test]
    fn an_open_transaction_is_not_read() {
        let folder = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        for mode in ["TRUNCATE", "WAL"] {
            let folder = folder.path().join(mode);
            std::fs::create_dir(&folder).unwrap();
            let writer = database(&folder);
            writer.pragma_update(None, "journal_mode", mode).unwrap();
            // Without room in its cache, SQLite writes pages before the transaction ends.
            writer.pragma_update(None, "cache_size", 1).unwrap();
            writer.execute_batch("BEGIN; DELETE FROM cookies").unwrap();
            let many = "INSERT INTO cookies (host_key, top_frame_site_key, name, value, \
                encrypted_value, path, expires_utc, is_secure, is_httponly, is_persistent, samesite) \
                WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000) \
                SELECT 'example.com', '', 'n' || i, 'v', x'', '/', 1, 0, 0, 1, 0 FROM n";
            writer.execute_batch(many).unwrap();
            assert_eq!(cookies(&folder, scratch.path()).unwrap().len(), 2, "{mode}");
            writer.execute_batch("COMMIT").unwrap();
            assert_eq!(
                cookies(&folder, scratch.path()).unwrap().len(),
                5000,
                "{mode}"
            );
        }
    }

    #[test]
    fn a_partition_is_taken_once() {
        let profile = tempfile::tempdir().unwrap();
        for name in [
            "paseo-browser",
            "paseo-profile-work",
            "paseo-browser-host-0123",
            "other",
        ] {
            std::fs::create_dir_all(profile.path().join("Partitions").join(name)).unwrap();
        }
        let partitions = partitions(profile.path());
        assert_eq!(
            partitions,
            ["persist:paseo-browser", "persist:paseo-profile-work"]
        );

        let list = profile.path().join(FILE);
        assert!(!take(&list, "persist:paseo-browser"));
        std::fs::write(&list, Value::from(partitions).to_string()).unwrap();
        assert!(!take(&list, "persist:paseo-profile-new"));
        assert!(take(&list, "persist:paseo-browser"));
        assert!(!take(&list, "persist:paseo-browser"));
        assert!(take(&list, "persist:paseo-profile-work"));
        assert!(!list.exists());
    }

    #[test]
    fn a_site_has_its_own_storage_and_not_that_of_frames() {
        let folder = tempfile::tempdir().unwrap();
        assert!(sites(folder.path()).unwrap().is_empty());
        testing::database(
            &folder.path().join("Local Storage/leveldb"),
            &[
                (b"_https://a.com\0\x01name", b"\x01caf\xe9 \"x\""),
                (b"_https://a.com\0\x01other", b"\x01"),
                (b"_https://ads.com/^0https://a.com\0\x01id", b"\x01"),
                (b"_chrome://version\0\x01id", b"\x01"),
            ],
        );
        let sites = sites(folder.path()).unwrap();
        assert_eq!(sites.len(), 1);
        assert_eq!(sites[0].origin, "https://a.com");
        assert_eq!(sites[0].storage, r#"[["name","café \"x\""],["other",""]]"#);
    }
}
