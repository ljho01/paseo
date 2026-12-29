//! Updates of a packaged app: finding, downloading and installing them, and the settings page's
//! questions about them. Names, answers and texts are the ones of the Electron shell.
//!
//! The address of the feed and the keys that sign it come from `desktop/release.json`. They are
//! part of the program, so nothing on the computer can point the app at another feed.

mod install;
mod pacing;
mod release;
mod state;

use super::commands::Commands;
use super::{app_info, daemon, logs, paths, quit, settings};
use base64::Engine;
use pacing::Pacing;
use release::{Channel, Release};
use rn_gpui_module::HostId;
use serde_json::{json, Value};
use state::{Intent, Mode, Progress, Source, Updates};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

pub const COMMANDS: Commands = &[
    ("check_app_update", |args| {
        let intent = match args["intent"].as_str() {
            Some("manual") => Intent::Manual,
            _ => Intent::Automatic,
        };
        Ok(match updates() {
            Some(updates) => updates.check(channel(args), intent),
            None => state::no_update(&app_info::version().unwrap_or_default(), None),
        })
    }),
    ("install_app_update", |args| {
        let Some(updates) = updates() else {
            let message = "Auto-update is not available in development mode.";
            let version = app_info::version().unwrap_or_default();
            return Ok(state::not_installed(&version, message, None));
        };
        Ok(updates.install(channel(args), replace_and_restart))
    }),
    // The Electron shell adds the files of its installer. Here everything is in the app's log.
    ("desktop_update_diagnostics", |_| {
        Ok(json!({
            "platform": "darwin",
            "currentVersion": app_info::version(),
            "targetVersion": updates().and_then(|updates| updates.staged_version()),
            "state": null,
            "stdout": null,
            "stderr": null,
        }))
    }),
];

/// Longer than a check of the feed takes, and short enough for a logout.
pub const QUIT_LIMIT: Duration = Duration::from_secs(5);

/// The page names the channel it shows. A setting that was only just changed may not be saved yet.
fn channel(args: &Value) -> Channel {
    let saved = || Channel::parse(&settings::all().ok()?["releaseChannel"]);
    Channel::parse(&args["releaseChannel"])
        .or_else(saved)
        .unwrap_or(Channel::Stable)
}

type Listener = Box<dyn Fn(String) + Send>;
static LISTENERS: Mutex<BTreeMap<HostId, Listener>> = Mutex::new(BTreeMap::new());

/// Tells the `listener` of a window about downloads, as JSON.
pub fn listen(window: HostId, listener: impl Fn(String) + Send + 'static) {
    let mut listeners = LISTENERS.lock().unwrap();
    listeners.insert(window, Box::new(listener));
}

/// The window has closed.
pub fn forget(window: HostId) {
    LISTENERS.lock().unwrap().remove(&window);
}

/// Notes the running version, so that the start after an update begins the pause before the next,
/// and removes a downloaded app that is not newer.
pub fn prepare() {
    if updates().is_some() {
        install::discard_older(&app_info::version().unwrap_or_default());
    }
}

/// Nothing in a development build, which has no bundle to replace.
fn updates() -> Option<&'static Arc<Updates>> {
    static UPDATES: OnceLock<Option<Arc<Updates>>> = OnceLock::new();
    let updates = UPDATES.get_or_init(|| {
        let app = paths::app_bundle(&std::env::current_exe().ok()?)?.to_path_buf();
        let version = app_info::version()?;
        let feed = Feed {
            app,
            install: install_id(&paths::app_data().join(".updaterId")),
        };
        let pacing = Pacing::new(
            paths::app_data().join("app-update-pacing.json"),
            &version,
            feed.now(),
        );
        Some(Updates::new(version, Box::new(feed), pacing))
    });
    updates.as_ref()
}

/// A random name for this install, which places it in the rollout of a release.
fn install_id(path: &Path) -> String {
    let stored = std::fs::read_to_string(path).unwrap_or_default();
    if stored.trim().len() == 36 {
        return stored.trim().into();
    }
    let id = app_info::uuid();
    if let Err(error) = paths::write_atomically(path, &id, 0o644) {
        logs::write(
            "warn",
            &format!("[auto-updater] Couldn't write out staging user ID: {error}"),
        );
    }
    id
}

/// `desktop/release.json`, as the app was built with it.
fn release_config() -> &'static Value {
    static CONFIG: OnceLock<Value> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let config = include_str!(env!("PASEO_GPUI_RELEASE_CONFIG"));
        serde_json::from_str(config).expect("build.rs has read it")
    })
}

struct Feed {
    app: PathBuf,
    install: String,
}

impl Source for Feed {
    fn now(&self) -> u64 {
        let elapsed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        elapsed.map_or(0, |elapsed| elapsed.as_millis() as u64)
    }

    fn mode(&self) -> Mode {
        match settings::all().map(|settings| settings["updates"]["mode"].clone()) {
            Ok(mode) if mode == "off" => Mode::Off,
            Ok(mode) if mode == "notify" => Mode::Notify,
            _ => Mode::Automatic,
        }
    }

    fn bucket(&self, version: &str) -> f64 {
        release::bucket(&self.install, version)
    }

    fn runs_on(&self, release: &Release) -> bool {
        let host = app_info::host();
        host["osVersion"]
            .as_str()
            .is_none_or(|system| release.runs_on(system))
    }

    fn latest(&self, channel: Channel) -> Result<Option<Release>, String> {
        let config = &release_config()["updates"];
        let Some(feed) = config["feedUrl"].as_str() else {
            return Ok(None);
        };
        let keys: Vec<Vec<u8>> = config["publicKeys"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|key| {
                let key = key.as_str()?;
                base64::engine::general_purpose::STANDARD.decode(key).ok()
            })
            .collect();
        let name = config["channels"][channel.name()]
            .as_str()
            .unwrap_or(channel.name());
        let url = format!(
            "{}/{name}-macos-{}.json",
            feed.trim_end_matches('/'),
            arch()
        );
        let Some(text) = install::fetch_feed(&url)? else {
            return Ok(None);
        };
        let mut release = release::read(&text, &keys)?;
        if release.identifier != env!("RN_GPUI_APP_ID") || release.channel != channel.name() {
            return Err("The update feed is for another app or channel.".into());
        }
        release.url = install::archive_url(feed, &release.url)?;
        Ok(Some(release))
    }

    fn prepare(&self, release: &Release, report: &dyn Fn(Progress)) -> Result<PathBuf, String> {
        install::prepare(&release.url, release, &self.app, report)
    }

    fn show_progress(&self, progress: Value) {
        for listener in LISTENERS.lock().unwrap().values() {
            listener(progress.to_string());
        }
    }
}

fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        _ => "x64",
    }
}

fn own_bundle() -> Result<PathBuf, String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let bundle = paths::app_bundle(&executable).ok_or("The app is not packaged.")?;
    Ok(bundle.to_path_buf())
}

/// Everything that can fail is done while the old app and its daemon still run.
fn replace_and_restart(release: &Release, update: &Path) -> Result<(), String> {
    let app = own_bundle()?;
    install::check_place(&app)?;
    install::check(update, &app, release)?;
    daemon::stop_for_update()?;
    if let Err(error) = replace(&app, update, release, true) {
        daemon::start_again();
        return Err(error);
    }
    quit::quit();
    Ok(())
}

/// Installs a downloaded update while the app ends, when the user wants updates to be automatic.
pub fn install_on_quit() {
    let end = Instant::now() + QUIT_LIMIT;
    let Some(updates) = updates().filter(|_| !REPLACED.load(Ordering::SeqCst)) else {
        return;
    };
    let Some((release, update)) = updates.for_quit(channel(&Value::Null), end) else {
        return;
    };
    let installed = own_bundle().and_then(|app| {
        install::check_place(&app)?;
        install::check(&update, &app, &release)?;
        if Instant::now() > end {
            return Err("there was not enough time".into());
        }
        replace(&app, &update, &release, false)
    });
    if let Err(error) = installed {
        logs::write(
            "error",
            &format!("[auto-updater] Failed to install the update on quit: {error}"),
        );
    }
}

/// The app that runs was replaced already, so it has nothing to install when it quits.
static REPLACED: AtomicBool = AtomicBool::new(false);

/// Puts the update in the app's place, or leaves the app as it was.
fn replace(app: &Path, update: &Path, release: &Release, restart: bool) -> Result<(), String> {
    install::exchange(update, app)?;
    if let Err(error) = install::after_exit(app, restart) {
        install::exchange(update, app)?;
        return Err(error);
    }
    REPLACED.store(true, Ordering::SeqCst);
    let details = json!({ "targetVersion": release.version, "restart": restart });
    logs::write("info", &format!("[auto-updater] installed {details}"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The app's diagnostic takes a file it is not told about for a broken answer.
    #[test]
    fn diagnostics_say_that_there_are_no_installer_files() {
        let command = COMMANDS
            .iter()
            .find(|(name, _)| *name == "desktop_update_diagnostics");
        let answer = command.expect("the command exists").1(&Value::Null).unwrap();
        for file in ["state", "stdout", "stderr"] {
            assert_eq!(answer.get(file), Some(&Value::Null), "{file}");
        }
    }
}
