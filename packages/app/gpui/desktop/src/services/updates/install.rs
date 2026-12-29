//! Downloading an update, checking it, and putting it in the place of the running app.
//!
//! The new app is unpacked and checked in the cache folder. One system call then exchanges it with
//! the old one, so there is an app at every moment, and one that fails to be replaced is untouched.

use super::release::{is_newer, Release};
use super::state::Progress;
use crate::services::{launch, paths};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use sha2::{Digest, Sha512};
use std::ffi::{CString, OsStr};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, Body};

const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);
const IDENTIFIER: &str = "CFBundleIdentifier";
const VERSION: &str = "CFBundleShortVersionString";
const LARGEST_FEED: u64 = 1024 * 1024;

fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let config = Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_recv_body(Some(Duration::from_secs(60)))
            .tls_config(
                TlsConfig::builder()
                    .root_certs(RootCerts::PlatformVerifier)
                    .build(),
            );
        Agent::new_with_config(config.build())
    })
}

/// The text of the feed, or nothing when the server has none.
pub fn fetch_feed(url: &str) -> Result<Option<String>, String> {
    let mut response = agent().get(url).call().map_err(|error| error.to_string())?;
    match response.status().as_u16() {
        404 => Ok(None),
        200..=299 => response
            .body_mut()
            .with_config()
            .limit(LARGEST_FEED)
            .read_to_string()
            .map(Some)
            .map_err(|error| error.to_string()),
        status => Err(format!(
            "Update check failed (HTTP {status}). Try again later."
        )),
    }
}

/// Where the archive of a release is. A name alone is next to the feed.
pub fn archive_url(feed: &str, url: &str) -> Result<String, String> {
    let folder = format!("{}/", feed.trim_end_matches('/'));
    if url.starts_with("https://") || url.starts_with(&folder) {
        Ok(url.into())
    } else if !url.is_empty() && !url.contains([':', '/']) {
        Ok(format!("{folder}{url}"))
    } else {
        Err(format!(
            "The update has an address that is not allowed: {url}"
        ))
    }
}

/// Writes the archive of `release` to `file` and checks its size and its hash.
fn download(
    release: &Release,
    mut body: Body,
    file: &Path,
    report: &dyn Fn(Progress),
) -> Result<(), String> {
    let mut reader = body.as_reader().take(release.size + 1);
    let mut output = std::fs::File::create(file).map_err(|error| error.to_string())?;
    let mut hash = Sha512::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut transferred = 0;
    let started = Instant::now();
    let mut reported = started;
    loop {
        let count = reader
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        output
            .write_all(&buffer[..count])
            .map_err(|error| error.to_string())?;
        hash.update(&buffer[..count]);
        transferred += count as u64;
        if reported.elapsed() >= PROGRESS_INTERVAL || transferred == release.size {
            reported = Instant::now();
            report(Progress {
                transferred,
                total: release.size,
                bytes_per_second: transferred as f64 / started.elapsed().as_secs_f64().max(0.001),
            });
        }
    }
    if transferred != release.size {
        return Err(format!(
            "The download has {transferred} bytes and not {}.",
            release.size
        ));
    }
    if STANDARD.encode(hash.finalize()) != release.sha512 {
        return Err("The download does not have the checksum of the release.".into());
    }
    Ok(())
}

fn run(program: &str, arguments: &[&OsStr], failure: &str) -> Result<String, String> {
    let output = Command::new(program)
        .args(arguments)
        .output()
        .map_err(|error| format!("{failure}: {error}"))?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr);
        return Err(format!("{failure}: {}", reason.trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// A value of an app's `Info.plist`.
pub fn info(app: &Path, key: &str) -> Option<String> {
    let file = app.join("Contents/Info.plist");
    let arguments = ["-extract", key, "raw", "-o", "-"].map(OsStr::new);
    let text = run(
        "/usr/bin/plutil",
        &[&arguments[..], &[file.as_os_str()]].concat(),
        "Info.plist",
    );
    text.ok().map(|text| text.trim().to_string())
}

/// The team that signed the app, which an app signed ad hoc does not have.
fn team(app: &Path) -> Option<String> {
    let output = Command::new("/usr/bin/codesign")
        .args(["-d", "--verbose=2"])
        .arg(app)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stderr);
    let team = text
        .lines()
        .find_map(|line| line.strip_prefix("TeamIdentifier="))?;
    (team != "not set").then(|| team.to_string())
}

/// Whether `update` may take the place of `app`: the same app in the version of the feed, whole,
/// and from the team that signed this one.
pub fn check(update: &Path, app: &Path, release: &Release) -> Result<(), String> {
    let version = info(update, VERSION).unwrap_or_default();
    if info(update, IDENTIFIER) != info(app, IDENTIFIER) {
        return Err("The update is another app.".into());
    }
    let current = info(app, VERSION).unwrap_or_default();
    if version != release.version || !is_newer(&version, &current) {
        return Err(format!("The update has version {version}."));
    }
    let mut arguments = vec!["--verify", "--deep", "--strict"];
    let requirement = team(app).map(|team| {
        format!("-R=anchor apple generic and certificate leaf[subject.OU] = \"{team}\"")
    });
    arguments.extend(requirement.as_deref());
    let mut arguments: Vec<&OsStr> = arguments.into_iter().map(OsStr::new).collect();
    arguments.push(update.as_os_str());
    run(
        "/usr/bin/codesign",
        &arguments,
        "The signature of the update is not valid",
    )?;
    Ok(())
}

/// Whether the app can be replaced where it is. A disk image and a folder of another user cannot.
pub fn check_place(app: &Path) -> Result<(), String> {
    let folder = app.parent().unwrap_or(app);
    let writable = [folder, app].iter().all(|path| {
        CString::new(path.as_os_str().as_bytes())
            // SAFETY: a valid string that `access` only reads.
            .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::W_OK) } == 0)
    });
    if writable {
        return Ok(());
    }
    Err(format!(
        "The app cannot be replaced in {}. Move it to the Applications folder and try again.",
        folder.display()
    ))
}

/// Not indexed, so that macOS never offers the copies in it for the app's links.
fn folder() -> PathBuf {
    paths::app_caches().join("updates.noindex")
}

/// Downloads `release` and answers where its app is, checked and unpacked. An app that an earlier
/// session prepared is taken as it is.
pub fn prepare(
    url: &str,
    release: &Release,
    app: &Path,
    report: &dyn Fn(Progress),
) -> Result<PathBuf, String> {
    check_place(app)?;
    let folder = folder();
    let name = format!("{:x}", Sha512::digest(release.sha512.as_bytes()));
    let ready = folder.join(&name[..16]);
    if let Ok(update) = only_app(&ready) {
        if check(&update, app, release).is_ok() {
            return Ok(update);
        }
    }
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let prepared = (|| {
        let response = agent().get(url).call().map_err(|error| error.to_string())?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(format!("The download answered HTTP {status}."));
        }
        let archive = folder.join("download.zip");
        download(release, response.into_body(), &archive, report)?;
        let unpacked = folder.join("unpacked");
        let arguments = [
            OsStr::new("-x"),
            OsStr::new("-k"),
            archive.as_os_str(),
            unpacked.as_os_str(),
        ];
        run(
            "/usr/bin/ditto",
            &arguments,
            "The update could not be unpacked",
        )?;
        let _ = std::fs::remove_file(&archive);
        check(&only_app(&unpacked)?, app, release)?;
        std::fs::rename(&unpacked, &ready).map_err(|error| error.to_string())?;
        only_app(&ready)
    })();
    if prepared.is_err() {
        discard();
    }
    prepared
}

fn discard() {
    let _ = std::fs::remove_dir_all(folder());
}

/// Removes what an update left behind, unless it is an app newer than `version`.
pub fn discard_older(version: &str) {
    let folders = std::fs::read_dir(folder()).into_iter().flatten().flatten();
    let is_newer =
        |app: PathBuf| info(&app, VERSION).is_some_and(|candidate| is_newer(&candidate, version));
    if !folders
        .filter_map(|folder| only_app(&folder.path()).ok())
        .any(is_newer)
    {
        discard();
    }
}

fn only_app(folder: &Path) -> Result<PathBuf, String> {
    let entries = std::fs::read_dir(folder).map_err(|error| error.to_string())?;
    entries
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|extension| extension == "app"))
        .ok_or_else(|| "The update contains no app.".into())
}

/// Exchanges the two apps. Afterwards the old one is where the update was.
pub fn exchange(update: &Path, app: &Path) -> Result<(), String> {
    let error = match swap(update, app) {
        Ok(()) => return Ok(()),
        Err(error) if error.raw_os_error() == Some(libc::EXDEV) => {
            // The app is on another disk than the cache. A copy next to it can be exchanged.
            let copy = app.with_extension("app.update");
            let arguments = [update.as_os_str(), copy.as_os_str()];
            let exchanged = run(
                "/usr/bin/ditto",
                &arguments,
                "The update could not be copied",
            )
            .and_then(|_| swap(&copy, app).map_err(|error| error.to_string()));
            let _ = std::fs::remove_dir_all(&copy);
            return exchanged;
        }
        Err(error) => error,
    };
    Err(format!("The app could not be replaced: {error}"))
}

fn swap(one: &Path, other: &Path) -> std::io::Result<()> {
    let one = CString::new(one.as_os_str().as_bytes())?;
    let other = CString::new(other.as_os_str().as_bytes())?;
    // SAFETY: two valid strings that the call only reads.
    match unsafe { libc::renamex_np(one.as_ptr(), other.as_ptr(), libc::RENAME_SWAP) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

/// Removes the old app once this process has ended, and starts the new one when `restart` says so.
pub fn after_exit(app: &Path, restart: bool) -> Result<(), String> {
    const SCRIPT: &str = "while kill -0 \"$1\" 2>/dev/null; do sleep 0.1; done; rm -rf \"$2\"; \
                          shift 2; [ $# -eq 0 ] || exec \"$@\"";
    let start = if restart {
        launch::start_command(app)
    } else {
        Vec::new()
    };
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", SCRIPT, "sh", &std::process::id().to_string()])
        .arg(folder())
        .args(start);
    // SAFETY: `setsid` may be called between `fork` and `exec`.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    command.spawn().map(drop).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn app(folder: &Path, name: &str, identifier: &str, version: &str) -> PathBuf {
        let app = folder.join(name);
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::copy("/usr/bin/true", app.join("Contents/MacOS/app")).unwrap();
        let plist = format!(
            "<plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>app</string>\
             <key>{IDENTIFIER}</key><string>{identifier}</string>\
             <key>{VERSION}</key><string>{version}</string></dict></plist>"
        );
        std::fs::write(app.join("Contents/Info.plist"), plist).unwrap();
        let arguments = ["--force", "--sign", "-"].map(OsStr::new);
        let arguments = [&arguments[..], &[app.as_os_str()]].concat();
        run("/usr/bin/codesign", &arguments, "sign").unwrap();
        app
    }

    fn release(version: &str) -> Release {
        Release {
            version: version.into(),
            ..Release::default()
        }
    }

    #[test]
    fn only_a_newer_whole_version_of_the_same_app_is_accepted() {
        let folder = tempfile::tempdir().unwrap();
        let current = app(folder.path(), "Paseo.app", "sh.paseo.test", "1.0.0");
        let check_as = |update: &Path, version: &str| check(update, &current, &release(version));

        let update = app(folder.path(), "New.app", "sh.paseo.test", "1.1.0");
        assert_eq!(check_as(&update, "1.1.0"), Ok(()));
        assert!(check_as(&update, "1.2.0")
            .unwrap_err()
            .contains("has version 1.1.0"));
        let older = app(folder.path(), "Old.app", "sh.paseo.test", "0.9.0");
        assert!(check_as(&older, "0.9.0")
            .unwrap_err()
            .contains("has version 0.9.0"));
        let other = app(folder.path(), "Other.app", "sh.paseo.other", "1.1.0");
        assert!(check_as(&other, "1.1.0")
            .unwrap_err()
            .contains("another app"));

        std::fs::write(update.join("Contents/added"), "").unwrap();
        assert!(check_as(&update, "1.1.0")
            .unwrap_err()
            .contains("signature"));
    }

    #[test]
    fn a_download_has_the_size_and_the_checksum_of_the_release() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("archive");
        let mut release = Release {
            size: 5,
            sha512: STANDARD.encode(Sha512::digest(b"Paseo")),
            ..Release::default()
        };
        let reports = Mutex::new(Vec::new());
        let get = |release: &Release, body: &str| {
            let body = Body::builder().data(body.to_string());
            download(release, body, &file, &|progress| {
                reports.lock().unwrap().push(progress.transferred);
            })
        };
        assert_eq!(get(&release, "Paseo"), Ok(()));
        assert_eq!(std::fs::read(&file).unwrap(), b"Paseo");
        assert_eq!(*reports.lock().unwrap(), [5]);
        assert!(get(&release, "paseo").unwrap_err().contains("checksum"));
        assert!(get(&release, "Pas")
            .unwrap_err()
            .contains("3 bytes and not 5"));
        release.size = 4;
        assert!(get(&release, "Paseo and more")
            .unwrap_err()
            .contains("5 bytes and not 4"));
    }

    #[test]
    fn an_archive_is_next_to_the_feed_or_on_the_web() {
        let feed = "http://127.0.0.1:1/feed/";
        let next = Ok("http://127.0.0.1:1/feed/Paseo%20GPUI.zip".to_string());
        assert_eq!(archive_url(feed, "Paseo%20GPUI.zip"), next);
        assert_eq!(
            archive_url(feed, "http://127.0.0.1:1/feed/Paseo%20GPUI.zip"),
            next
        );
        assert!(archive_url(feed, "https://example.com/a.zip").is_ok());
        for refused in [
            "",
            "../a.zip",
            "/a.zip",
            "http://example.com/a.zip",
            "file:///a.zip",
        ] {
            assert!(archive_url(feed, refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn a_replacement_happens_whole_or_not_at_all() {
        let folder = tempfile::tempdir().unwrap();
        let [current, update] = ["Paseo.app", "update/Paseo.app"].map(|name| {
            let app = folder.path().join(name);
            std::fs::create_dir_all(&app).unwrap();
            std::fs::write(app.join("name"), name).unwrap();
            app
        });
        let name = |app: &Path| std::fs::read_to_string(app.join("name")).unwrap();
        assert!(exchange(&folder.path().join("missing.app"), &current).is_err());
        assert_eq!(name(&current), "Paseo.app");
        exchange(&update, &current).unwrap();
        assert_eq!(name(&current), "update/Paseo.app");
        assert_eq!(name(&update), "Paseo.app");
    }

    #[test]
    fn an_app_in_a_folder_of_another_user_is_not_replaced() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(check_place(folder.path()), Ok(()));
        let place = Path::new("/usr/bin/Paseo.app");
        assert!(check_place(place).unwrap_err().contains("in /usr/bin"));
    }
}
