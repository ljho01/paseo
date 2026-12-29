//! Brings what a person has in the Electron app to the first start of this one: hosts and their
//! keys, settings, shortcuts, layouts, drafts with their files, the window, and the profiles of the
//! built-in browser.
//!
//! The Electron app needs no part in it. This reads its files, which it may have open, and leaves
//! them as they are; both apps can stay installed. What is taken is written in a folder of its own
//! first and moved into place when it is complete. A start in between finds either nothing or the
//! rest to move, so old and new never mix.
//!
//! It happens once. The app's own data is never replaced, except for what a start without the import
//! wrote by itself, and that is set aside.

mod browser;
mod convert;
mod leveldb;
mod profile;
mod snappy;
mod source;

use super::{logs, paths, skill_selection};
use convert::Copies;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use source::{Run, Source};
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Attempts after which the app stays as it is.
const ATTEMPTS: u64 = 3;

/// Keys that belong to one app or its page. With the client id of the other app, a host would take
/// the two for one client and end what the first one follows each time the second one connects. The
/// attachments of the last two come from the hosts again.
const LEFT: &[&str] = &[
    "@paseo:client-id-v1",
    "@paseo:replica-cache",
    "@paseo:route-leave-history:v1",
    "@paseo:workspace-file-cache:v1",
    "@paseo:pinned-upload-attachments:v1",
];

/// Where `src/desktop/browser/host.gpui.ts` has the list that Electron has in a file.
const BROWSER_PROFILES: &str = "browser-profiles";

struct Places {
    /// Says how far the import came.
    record: PathBuf,
    /// What is taken, until it is complete.
    staging: PathBuf,
    /// What the app had written by itself.
    set_aside: PathBuf,
    storage: PathBuf,
    attachments: PathBuf,
    /// Files by their name in `staging`.
    files: Vec<(&'static str, PathBuf)>,
}

const STORAGE: &str = "storage";
const WINDOW: &str = "window.json";
/// Files both apps have in the same format.
const SHARED_FILES: &[&str] = &[
    "desktop-settings.json",
    "external-protocols.json",
    skill_selection::FILE,
];

impl Places {
    fn of_this_app() -> Self {
        let data = paths::app_data();
        let shared = SHARED_FILES.iter().map(|name| (*name, data.join(name)));
        Self {
            record: data.join("electron-import.json"),
            staging: data.join("electron-import"),
            set_aside: data.join("before-electron-import"),
            storage: paths::storage(),
            attachments: paths::attachments(),
            files: shared
                .chain([
                    (browser::FILE, data.join(browser::FILE)),
                    (WINDOW, paths::window_state()),
                ])
                .collect(),
        }
    }

    /// Everything that moves into place, the storage last: with it, the app is no longer empty.
    fn moves(&self) -> impl Iterator<Item = (&'static str, &Path)> {
        let files = self.files.iter().map(|(name, to)| (*name, to.as_path()));
        files.chain([(STORAGE, self.storage.as_path())])
    }
}

/// How far the import came. Without a record it was never tried.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Record {
    /// The attempt with this number began. It failed, or the app ended in the middle of it.
    Begun(u64),
    /// Everything is in the staging folder.
    Ready,
    Done,
    /// There is nothing to take, or the app has data of its own.
    Settled(&'static str),
}

impl Record {
    fn read(path: &Path) -> Result<Option<Self>, String> {
        let Some(text) = read_file(path).map_err(|error| error.to_string())? else {
            return Ok(None);
        };
        let record: Value = serde_json::from_slice(&text).unwrap_or_default();
        Ok(Some(match record["state"].as_str() {
            Some("begun") => Self::Begun(record["attempt"].as_u64().unwrap_or(ATTEMPTS)),
            Some("ready") => Self::Ready,
            Some("done") => Self::Done,
            _ => Self::Settled(""),
        }))
    }

    fn write(self, path: &Path) -> Result<(), String> {
        let record = match self {
            Self::Begun(attempt) => json!({ "state": "begun", "attempt": attempt }),
            Self::Ready => json!({ "state": "ready" }),
            Self::Done => json!({ "state": "done" }),
            Self::Settled(why) => json!({ "state": "settled", "why": why }),
        };
        paths::write_atomically(path, &record.to_string(), 0o600)
            .map_err(|error| format!("{}: {error}", path.display()))
    }

    fn is_over(self) -> bool {
        match self {
            Self::Begun(attempt) => attempt >= ATTEMPTS,
            Self::Ready => false,
            Self::Done | Self::Settled(_) => true,
        }
    }
}

/// Runs before anything reads the app's files.
pub fn import_once() {
    rn_gpui_browser::fill_partitions(browser::contents);
    let Some(run) = Run::current() else { return };
    let started = Instant::now();
    let places = Places::of_this_app();
    let (level, message) = match import(&run, &places) {
        Ok(None) => return,
        Ok(Some(message)) => ("info", message),
        Err(error) => {
            // Until this app ends, no other start may move files under it.
            std::mem::forget(share(&places.record));
            ("error", error)
        }
    };
    let time = started.elapsed().as_millis();
    logs::write(level, &format!("[migration] {message} ({time} ms)"));
}

/// Answers with what there is to say about it, which never names a value or a key.
fn import(run: &Run, places: &Places) -> Result<Option<String>, String> {
    if Record::read(&places.record)?.is_some_and(Record::is_over) {
        return Ok(None);
    }
    let Some(source) = source::allowed(run)? else {
        return Ok(None);
    };
    if source::overlaps(&places.record, &source.profile) {
        return Err("This app keeps its data in the folder of the Electron app".into());
    }
    let lock = lock(&places.record).map_err(|error| error.to_string())?;
    let record = Record::read(&places.record)?;
    if record.is_some_and(Record::is_over) {
        return Ok(None);
    }
    if lock.is_none() {
        return Err("The app is running without its import".into());
    }
    let settle = |why: &'static str| {
        let _ = std::fs::remove_dir_all(&places.staging);
        Record::Settled(why).write(&places.record)?;
        Ok(Some(format!("Nothing to import: {why}")))
    };
    let is_ready = record == Some(Record::Ready);
    let has_moved = is_ready && !places.staging.join(STORAGE).exists();
    if !has_moved && !is_untouched(places) {
        return settle("this app has data of its own");
    }
    if is_ready {
        commit(places)?;
        let message = "Finished the import that an earlier start began";
        return Ok(Some(message.into()));
    }
    let attempt = match record {
        Some(Record::Begun(attempt)) => attempt + 1,
        _ => 1,
    };
    // Before anything is read, so that an attempt that ends the app counts too.
    Record::Begun(attempt).write(&places.record)?;
    let taken = catch_unwind(AssertUnwindSafe(|| take(&source, places)));
    match taken.unwrap_or_else(|_| Err("the import panicked".into())) {
        Ok(None) => settle("the Electron app has no data"),
        Ok(Some(taken)) => Ok(Some(format!("Imported from the Electron app: {taken}"))),
        // The files are complete, so the next start moves the rest.
        Err(error) if Record::read(&places.record) == Ok(Some(Record::Ready)) => Err(error),
        Err(error) => {
            let _ = std::fs::remove_dir_all(&places.staging);
            Err(format!("Attempt {attempt} of {ATTEMPTS} failed: {error}"))
        }
    }
}

fn take(source: &Source, places: &Places) -> Result<Option<String>, String> {
    let taken = stage(source, places)?;
    if taken.is_some() {
        Record::Ready.write(&places.record)?;
        commit(places)?;
    }
    Ok(taken)
}

/// Writes everything this takes to the staging folder, except for attachments, whose names are
/// theirs alone. Answers what it took, or nothing when the Electron app was never used.
fn stage(source: &Source, places: &Places) -> Result<Option<String>, String> {
    let Some(mut storage) = profile::app_storage(&source.profile)? else {
        return Ok(None);
    };
    storage.retain(|key, _| !LEFT.contains(&key.as_str()));
    if let Some(profiles) = profile::json(&source.profile, "browser-profiles.json") {
        storage.insert(BROWSER_PROFILES.into(), profiles.to_string());
    }

    let failed = |error: std::io::Error| format!("The copy could not be written: {error}");
    let _ = std::fs::remove_dir_all(&places.staging);
    let staged_storage = places.staging.join(STORAGE);
    private_folder(&staged_storage).map_err(failed)?;
    let entries = storage.len();
    let mut attachments = Copies::new();
    for (key, value) in storage {
        let (value, copies) = convert::with_attachments(value, &places.attachments);
        attachments.extend(copies);
        // The file `adapters/async-storage.js` reads.
        let name = format!("{:x}.json", Sha256::digest(key.as_bytes()));
        let entry = json!({ "key": key, "value": value }).to_string();
        write(&staged_storage.join(name), entry.as_bytes()).map_err(failed)?;
    }
    let partitions = browser::partitions(&source.profile);
    let shared = SHARED_FILES
        .iter()
        .map(|name| (*name, profile::json(&source.profile, name)));
    let made = [
        (
            browser::FILE,
            (!partitions.is_empty()).then(|| partitions.into()),
        ),
        (
            WINDOW,
            convert::window(&source.profile, convert::display_at),
        ),
    ];
    let mut files = Vec::new();
    for (name, value) in shared.chain(made) {
        if let Some(value) = value {
            write(&places.staging.join(name), value.to_string().as_bytes()).map_err(failed)?;
            files.push(name);
        }
    }
    let wanted = attachments.len();
    let copied = copy_attachments(attachments, source).map_err(failed)?;
    Ok(Some(format!(
        "{entries} entries, {copied} of {wanted} attachments, {}",
        files.join(", ")
    )))
}

/// Copies what lies in the attachment folder of the Paseo home that may be read. The storage names
/// any other path only when it is damaged. A file that cannot be read is a picture that both apps
/// miss.
fn copy_attachments(copies: Copies, source: &Source) -> std::io::Result<usize> {
    let theirs = source
        .paseo_home
        .as_ref()
        .and_then(|home| home.join("desktop-attachments").canonicalize().ok());
    let mut copied = 0;
    for (from, to) in copies {
        let Ok(from) = from.canonicalize() else {
            continue;
        };
        if from.parent() != theirs.as_deref() {
            continue;
        }
        let Ok(Some(contents)) = read_file(&from) else {
            continue;
        };
        private_folder(to.parent().unwrap_or(&to))?;
        // A failed attempt may have left it.
        let _ = std::fs::remove_file(&to);
        write(&to, &contents)?;
        copied += 1;
    }
    Ok(copied)
}

/// Moves what is staged into place. It can be repeated: what has moved is no longer staged.
fn commit(places: &Places) -> Result<(), String> {
    for (name, to) in places.moves() {
        let staged = places.staging.join(name);
        if !staged.exists() {
            continue;
        }
        put(&staged, to, &places.set_aside.join(name))
            .map_err(|error| format!("{name} could not be moved into place: {error}"))?;
    }
    Record::Done.write(&places.record)?;
    let _ = std::fs::remove_dir_all(&places.staging);
    Ok(())
}

fn put(staged: &Path, to: &Path, aside: &Path) -> std::io::Result<()> {
    let folder = |path: &Path| private_folder(path.parent().unwrap_or(path));
    if to.exists() {
        folder(aside)?;
        let _ = std::fs::remove_dir_all(aside);
        std::fs::rename(to, aside)?;
    }
    folder(to)?;
    std::fs::rename(staged, to)
}

/// How long after it made its storage the app may write its first settings.
const FIRST_SETTINGS: Duration = Duration::from_secs(60);

/// Entries that a first start writes by itself, or that only say how the app was looked at.
const OWN_ENTRIES: &[&str] = &[
    "@paseo/provider-snapshot",
    "@paseo:client-id-v1",
    "@paseo:host-device-keypair",
    "@paseo:legacy-favorites-to-agent-profiles:",
    "@paseo:project-icon-cache",
    "@paseo:settings-migrations",
    "panel-state",
    "paseo:orphaned-workspace-drafts-swept",
    "sidebar-project-workspace-order",
    "sidebar-view",
    "usage-summary-lines",
];

/// Whether the app has nothing that a person made with it. An app that started without its import
/// has a storage, but only with what it writes by itself.
fn is_untouched(places: &Places) -> bool {
    let first_start = match places
        .storage
        .metadata()
        .and_then(|folder| folder.created())
    {
        Ok(first_start) => first_start,
        Err(error) => return error.kind() == ErrorKind::NotFound,
    };
    let Ok(entries) = std::fs::read_dir(&places.storage) else {
        return false;
    };
    let mut files = entries.flatten().map(|entry| entry.path()).filter(|path| {
        path.extension()
            .is_some_and(|extension| extension == "json")
    });
    files.all(|path| is_own_entry(&path, first_start + FIRST_SETTINGS).unwrap_or(false))
}

fn is_own_entry(path: &Path, settings_until: SystemTime) -> Option<bool> {
    let entry: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let key = entry["key"].as_str()?;
    let value: Value = serde_json::from_str(entry["value"].as_str()?).unwrap_or_default();
    let is_empty = |value: &Value| value.as_object().is_some_and(|fields| fields.is_empty());
    Some(match key {
        "@paseo:app-settings" => path.metadata().ok()?.modified().ok()? <= settings_until,
        "@paseo:daemon-registry" => value.as_array()?.iter().all(is_this_computer),
        "paseo-drafts" => {
            is_empty(&value["state"]["drafts"]) && value["state"]["createModalDraft"].is_null()
        }
        "workspace-layout-state" => is_empty(&value["state"]["layoutByWorkspace"]),
        _ => OWN_ENTRIES.iter().any(|own| key.starts_with(own)),
    })
}

/// Whether the host is the daemon of this computer, which joins the list by itself.
fn is_this_computer(host: &Value) -> bool {
    let is_local = |connection: &Value| match connection["type"].as_str() {
        Some("directSocket") => true,
        Some("directTcp") => connection["endpoint"]
            .as_str()
            .is_some_and(|endpoint| endpoint.starts_with("localhost:")),
        _ => false,
    };
    host["connections"]
        .as_array()
        .is_some_and(|connections| connections.iter().all(is_local))
}

/// Holds the folder of `path` until it is dropped. Waits while another start does, which would
/// otherwise go on with a storage that is still empty. Answers nothing when others `share` it.
fn lock(path: &Path) -> std::io::Result<Option<File>> {
    private_folder(path.parent().unwrap_or(path))?;
    for _ in 0..2 {
        let folder = File::open(path.parent().unwrap_or(path))?;
        match flock(&folder, libc::LOCK_EX | libc::LOCK_NB) {
            Ok(()) => return Ok(Some(folder)),
            Err(error) if error.kind() == ErrorKind::WouldBlock => share(path)?,
            Err(error) => return Err(error),
        };
    }
    Ok(None)
}

/// Keeps others from holding the folder of `path` until it is dropped. Waits while one does.
fn share(path: &Path) -> std::io::Result<File> {
    let folder = File::open(path.parent().unwrap_or(path))?;
    flock(&folder, libc::LOCK_SH)?;
    Ok(folder)
}

fn flock(file: &File, operation: i32) -> std::io::Result<()> {
    // SAFETY: the file is open.
    match unsafe { libc::flock(file.as_raw_fd(), operation) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

/// Makes a folder that only this user can look into. One that exists stays as it is.
fn private_folder(path: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

/// The bytes of a file, or nothing when there is no such file.
fn read_file(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match File::open(path) {
        Ok(mut file) => {
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).map(|_| Some(bytes))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Writes a file only this user can read, and waits until it is on the disk: the record that says
/// the files are complete must not get there before them.
fn write(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(contents)?;
    // SAFETY: the file is open. `sync_all` would flush the whole disk for each file.
    match unsafe { libc::fsync(file.as_raw_fd()) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

#[cfg(test)]
mod tests;
