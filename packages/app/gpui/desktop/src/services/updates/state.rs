//! What is known about an update, and the steps from finding it to having it ready.
//!
//! The rules and the texts are the ones of `app-update-service.ts` in the Electron shell.

use super::pacing::Pacing;
use super::release::{is_newer, is_next_patch, Channel, Release};
use crate::services::logs;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Intent {
    Automatic,
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Automatic,
    Notify,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    pub transferred: u64,
    pub total: u64,
    pub bytes_per_second: f64,
}

/// The world outside of the rules.
pub trait Source: Send + Sync {
    fn now(&self) -> u64;
    fn mode(&self) -> Mode;
    /// The position of this install in the rollout of a version.
    fn bucket(&self, version: &str) -> f64;
    fn runs_on(&self, release: &Release) -> bool;
    /// The newest release of the channel, or nothing when none was published.
    fn latest(&self, channel: Channel) -> Result<Option<Release>, String>;
    /// Downloads and checks the app of the release and answers where it is.
    fn prepare(&self, release: &Release, report: &dyn Fn(Progress)) -> Result<PathBuf, String>;
    /// The download in progress, or null.
    fn show_progress(&self, progress: Value);
}

#[derive(Default)]
struct State {
    channel: Option<Channel>,
    known: Option<Release>,
    /// Version and place of an app that is ready to install.
    staged: Option<(String, PathBuf)>,
    /// The newest release seen in an unbroken run of paced releases since the staged one became
    /// ready.
    chain_head: Option<String>,
    downloading: Option<String>,
    /// Version and reason of a download that failed.
    failed: Option<(String, String)>,
}

impl State {
    fn is_staged(&self, version: &str) -> bool {
        self.staged
            .as_ref()
            .is_some_and(|staged| staged.0 == version)
    }

    fn stage(&mut self, staged: Option<(String, PathBuf)>) {
        self.chain_head = staged.as_ref().map(|staged| staged.0.clone());
        self.staged = staged;
    }

    fn forget(&mut self) {
        self.known = None;
        self.failed = None;
        self.stage(None);
    }

    fn failure_of(&self, version: &str) -> Option<&str> {
        let failed = self.failed.as_ref().filter(|failed| failed.0 == version);
        failed.map(|failed| failed.1.as_str())
    }

    /// The release that follows a staged one does not replace it, so an install that is slow to
    /// restart does not download every release. This holds only for a run of paced releases seen
    /// one after the other: a missed one may have been the fix for the staged one.
    fn holds_against(&self, release: &Release, channel: Channel) -> bool {
        let (Some((staged, _)), Some(head)) = (&self.staged, &self.chain_head) else {
            return false;
        };
        let is_known = self
            .known
            .as_ref()
            .is_some_and(|known| known.version == *staged);
        is_known
            && release.version != *staged
            && release.is_paced(channel)
            && (release.version == *head || is_next_patch(head, &release.version))
    }
}

pub struct Updates {
    current: String,
    source: Box<dyn Source>,
    pacing: Pacing,
    /// Held by a check, so that one runs at a time.
    checking: Mutex<()>,
    state: Mutex<State>,
    downloaded: Condvar,
}

/// The answer of a check, in the words of `AppUpdateCheckResult`.
fn answer(
    current: &str,
    release: Option<&Release>,
    ready: bool,
    busy: bool,
    error: Option<&str>,
) -> Value {
    json!({
        "hasUpdate": release.is_some(),
        "readyToInstall": ready,
        "downloading": busy,
        "currentVersion": current,
        "latestVersion": release.map_or(current, |release| &release.version),
        "body": release.and_then(|release| release.release_notes.as_ref()),
        "date": release.and_then(|release| release.release_date.as_ref()),
        "errorMessage": error,
    })
}

pub fn no_update(current: &str, error: Option<&str>) -> Value {
    answer(current, None, false, false, error)
}

pub fn not_installed(current: &str, message: &str, error: Option<&str>) -> Value {
    let mut result = json!({ "installed": false, "version": current, "message": message });
    if let Some(error) = error {
        result["errorMessage"] = error.into();
    }
    result
}

enum Preparation {
    Ready(PathBuf),
    /// The release feed named a newer one in the meantime.
    Superseded,
    TimedOut,
}

fn log(level: &str, message: &str) {
    logs::write(level, &format!("[auto-updater] {message}"));
}

impl Updates {
    pub fn new(current: String, source: Box<dyn Source>, pacing: Pacing) -> Arc<Self> {
        Arc::new(Self {
            current,
            source,
            pacing,
            checking: Mutex::default(),
            state: Mutex::default(),
            downloaded: Condvar::new(),
        })
    }

    pub fn staged_version(&self) -> Option<String> {
        let state = self.state.lock().unwrap();
        state.staged.as_ref().map(|staged| staged.0.clone())
    }

    /// A check the user or the app's own timer asked for. The ones of the timer read the feed of
    /// the stable channel at most once per interval, and answer from what is known in between.
    pub fn check(self: &Arc<Self>, channel: Channel, intent: Intent) -> Value {
        self.run_check(channel, intent, None, true)
    }

    fn run_check(
        self: &Arc<Self>,
        channel: Channel,
        intent: Intent,
        download: Option<bool>,
        spaced: bool,
    ) -> Value {
        let _one_at_a_time = self.checking.lock().unwrap();
        let details = format!("{} {channel:?} {intent:?}", self.current);
        log("info", &format!("check started: {details}"));
        let paced = spaced && intent == Intent::Automatic && channel == Channel::Stable;
        let mode = self.source.mode();
        if intent == Intent::Automatic && mode == Mode::Off {
            return no_update(&self.current, None);
        }
        let downloads = download.unwrap_or(mode == Mode::Automatic);
        let is_due = !paced || self.pacing.is_check_due(self.source.now());
        if !is_due && !self.must_check_now(channel, downloads) {
            return self.known();
        }
        {
            let mut state = self.state.lock().unwrap();
            if intent == Intent::Manual {
                state.failed = None;
            }
            if state.channel != Some(channel) {
                state.forget();
                state.channel = Some(channel);
            }
        }
        let latest = match self.source.latest(channel) {
            Ok(latest) => latest,
            Err(error) => {
                log("error", &format!("Failed to check for updates: {error}"));
                return no_update(&self.current, Some(&error));
            }
        };
        // A check that failed or found no feed runs again at the next opportunity.
        if paced && latest.is_some() {
            self.pacing.record_check(self.source.now());
        }
        // Saved during the check, the setting still decides.
        let mode = self.source.mode();
        if intent == Intent::Automatic && mode == Mode::Off {
            return no_update(&self.current, None);
        }
        let Some(latest) = latest else {
            self.state.lock().unwrap().forget();
            return no_update(&self.current, None);
        };
        let result = if self.takes(&latest, channel, intent) {
            self.available(latest, download.unwrap_or(mode == Mode::Automatic))
        } else {
            self.unavailable(&latest, channel, intent)
        };
        log("info", &format!("check completed: {details} {result}"));
        result
    }

    /// Reasons to read the feed before the next check is due: another channel makes the known
    /// update stale, and an update that should be downloading starts again with a check.
    fn must_check_now(&self, channel: Channel, downloads: bool) -> bool {
        let state = self.state.lock().unwrap();
        let unprepared = state.known.as_ref().is_some_and(|known| {
            !state.is_staged(&known.version) && state.downloading.as_ref() != Some(&known.version)
        });
        state.channel.is_some_and(|known| known != channel) || (downloads && unprepared)
    }

    /// Whether this check may take the release. Nothing about the pacing stops a manual one.
    fn takes(&self, release: &Release, channel: Channel, intent: Intent) -> bool {
        if !is_newer(&release.version, &self.current) || !self.source.runs_on(release) {
            return false;
        }
        if intent == Intent::Manual || !release.is_paced(channel) {
            return true;
        }
        let now = self.source.now();
        !self.state.lock().unwrap().holds_against(release, channel)
            && !self.pacing.is_in_cooldown(now)
            && release.is_rolled_out(channel, now, self.source.bucket(&release.version))
    }

    /// What is known about an update without asking the feed.
    fn known(&self) -> Value {
        self.answer_of(&self.state.lock().unwrap())
    }

    fn answer_of(&self, state: &State) -> Value {
        let Some(known) = &state.known else {
            return no_update(&self.current, None);
        };
        let ready = state.is_staged(&known.version);
        let error = state.failure_of(&known.version);
        let busy = !ready && state.downloading.as_ref() == Some(&known.version);
        answer(&self.current, Some(known), ready, busy, error)
    }

    fn available(self: &Arc<Self>, release: Release, downloads: bool) -> Value {
        let mut state = self.state.lock().unwrap();
        if state.known.as_ref().map(|known| &known.version) != Some(&release.version) {
            log("info", &format!("update available: {}", release.version));
        }
        if !state.is_staged(&release.version) {
            state.stage(None);
        }
        state.known = Some(release.clone());
        if downloads && !state.is_staged(&release.version) && state.downloading.is_none() {
            self.download(&mut state, release);
        }
        let mut result = self.answer_of(&state);
        if !result["errorMessage"].is_null() {
            // The failure of the last download stays visible while the next one runs.
            result["downloading"] = false.into();
        }
        result
    }

    /// The feed names a release that this check may not take. An update taken earlier stays when
    /// the feed still names it, or when it is staged and holds against the one named now.
    fn unavailable(&self, release: &Release, channel: Channel, intent: Intent) -> Value {
        let mut state = self.state.lock().unwrap();
        let names_known = state
            .known
            .as_ref()
            .is_some_and(|known| known.version == release.version);
        if names_known {
            return self.answer_of(&state);
        }
        if intent == Intent::Automatic && state.holds_against(release, channel) {
            state.chain_head = Some(release.version.clone());
            return self.answer_of(&state);
        }
        state.forget();
        no_update(&self.current, None)
    }

    /// One download runs at a time. A release found in the meantime waits for its end.
    fn download(self: &Arc<Self>, state: &mut State, release: Release) {
        log("info", &format!("download requested: {}", release.version));
        state.downloading = Some(release.version.clone());
        let updates = self.clone();
        std::thread::spawn(move || {
            let version = &release.version;
            let prepared = updates.source.prepare(&release, &|progress| {
                let percent = 100.0 * progress.transferred as f64 / progress.total.max(1) as f64;
                updates.source.show_progress(json!({
                    "version": version,
                    "percent": percent.min(100.0),
                    "transferred": progress.transferred,
                    "total": progress.total,
                    "bytesPerSecond": progress.bytes_per_second,
                }));
            });
            let mut state = updates.state.lock().unwrap();
            state.downloading = None;
            match prepared {
                Ok(app) => {
                    log("info", &format!("update downloaded: {version}"));
                    if state.failure_of(version).is_some() {
                        state.failed = None;
                    }
                    // A channel that changed during the download has forgotten the release.
                    if state
                        .known
                        .as_ref()
                        .is_some_and(|known| known.channel == release.channel)
                    {
                        state.stage(Some((version.clone(), app)));
                    }
                }
                Err(error) => {
                    log("error", &format!("Failed to download {version}: {error}"));
                    state.failed = Some((version.clone(), error));
                }
            }
            updates.source.show_progress(Value::Null);
            updates.downloaded.notify_all();
        });
    }

    /// Waits until the app of `version` is ready, and downloads it when nothing does.
    fn prepared(
        self: &Arc<Self>,
        version: &str,
        end: Option<Instant>,
    ) -> Result<Preparation, String> {
        let mut state = self.state.lock().unwrap();
        state.failed = None;
        loop {
            if let Some((_, app)) = state.staged.as_ref().filter(|staged| staged.0 == version) {
                if app.exists() {
                    return Ok(Preparation::Ready(app.clone()));
                }
                state.stage(None);
            }
            if let Some(error) = state.failure_of(version) {
                return Err(error.to_string());
            }
            let known = state.known.clone().filter(|known| known.version == version);
            let Some(known) = known else {
                return Ok(Preparation::Superseded);
            };
            if state.downloading.is_none() {
                self.download(&mut state, known);
            }
            state = match end {
                None => self.downloaded.wait(state).unwrap(),
                Some(end) => {
                    let left = end.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Ok(Preparation::TimedOut);
                    }
                    self.downloaded.wait_timeout(state, left).unwrap().0
                }
            };
        }
    }

    /// Installs the newest release for the user who asked for it. `replace` puts the app at the
    /// path it gets in the place of this one and ends this one.
    pub fn install(
        self: &Arc<Self>,
        channel: Channel,
        replace: impl FnOnce(&Release, &std::path::Path) -> Result<(), String>,
    ) -> Value {
        let current = self.current.as_str();
        let check = self.run_check(channel, Intent::Manual, Some(false), false);
        if check["hasUpdate"] != true {
            let error = check["errorMessage"].as_str();
            return not_installed(current, error.unwrap_or("No update available."), error);
        }
        let known = self.state.lock().unwrap().known.clone();
        let Some(release) = known else {
            return not_installed(
                current,
                "No update available. Check for updates first.",
                None,
            );
        };
        let installed = match self.prepared(&release.version, None) {
            Ok(Preparation::Ready(app)) => replace(&release, &app),
            Ok(_) => {
                let message = "A newer update was found and will be installed later.";
                return not_installed(current, message, None);
            }
            Err(error) => Err(error),
        };
        match installed {
            Ok(()) => json!({
                "installed": true,
                "version": release.version,
                "message": "Update downloaded. The app will restart shortly.",
            }),
            Err(error) => {
                log(
                    "error",
                    &format!("Failed to download/install update: {error}"),
                );
                not_installed(current, &format!("Update failed: {error}"), Some(&error))
            }
        }
    }

    /// The update to install while the app ends, when there is one and the user wants that. The
    /// feed has to name it still, however recently the app last checked.
    pub fn for_quit(
        self: &Arc<Self>,
        channel: Channel,
        end: Instant,
    ) -> Option<(Release, PathBuf)> {
        if self.state.lock().unwrap().staged.is_none() || self.source.mode() != Mode::Automatic {
            return None;
        }
        let check = self.run_check(channel, Intent::Automatic, None, false);
        if check["hasUpdate"] != true {
            return None;
        }
        let release = self.state.lock().unwrap().known.clone()?;
        match self.prepared(&release.version, Some(end)) {
            Ok(Preparation::Ready(app)) if Instant::now() < end => Some((release, app)),
            Ok(_) => {
                log(
                    "info",
                    "Update validation timed out. The update will be installed later.",
                );
                None
            }
            Err(error) => {
                log(
                    "error",
                    &format!("Failed to download/install update: {error}"),
                );
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    const HOUR: u64 = 60 * 60 * 1000;
    const START: u64 = 1_767_225_600_000;

    struct World {
        now: AtomicU64,
        mode: Mutex<Mode>,
        feed: Mutex<Result<Option<Release>, String>>,
        reads: AtomicU64,
        /// What the downloads end with, in their order. A missing one waits.
        downloads: Mutex<Vec<Result<(), String>>>,
        started: Mutex<Vec<String>>,
        folder: tempfile::TempDir,
    }

    struct Test {
        world: Arc<World>,
        updates: Arc<Updates>,
    }

    impl Source for Arc<World> {
        fn now(&self) -> u64 {
            self.now.load(Ordering::SeqCst)
        }
        fn mode(&self) -> Mode {
            *self.mode.lock().unwrap()
        }
        fn bucket(&self, _: &str) -> f64 {
            0.5
        }
        fn runs_on(&self, release: &Release) -> bool {
            release.runs_on("15.0")
        }
        fn latest(&self, _: Channel) -> Result<Option<Release>, String> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            self.feed.lock().unwrap().clone()
        }
        fn prepare(&self, release: &Release, _: &dyn Fn(Progress)) -> Result<PathBuf, String> {
            self.started.lock().unwrap().push(release.version.clone());
            loop {
                if let Some(result) = self.downloads.lock().unwrap().pop() {
                    return result.map(|()| self.folder.path().to_path_buf());
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        fn show_progress(&self, _: Value) {}
    }

    fn release(version: &str) -> Release {
        Release {
            version: version.into(),
            channel: "stable".into(),
            release_notes: Some("Notes".into()),
            ..Release::default()
        }
    }

    fn paced(version: &str) -> Release {
        Release {
            release_date: Some("2026-01-01T00:00:00Z".into()),
            rollout_hours: Some(24.0),
            ..release(version)
        }
    }

    impl Test {
        fn new(mode: Mode, latest: Release) -> Self {
            let world = Arc::new(World {
                now: AtomicU64::new(START + 48 * HOUR),
                mode: Mutex::new(mode),
                feed: Mutex::new(Ok(Some(latest))),
                reads: AtomicU64::new(0),
                downloads: Mutex::default(),
                started: Mutex::default(),
                folder: tempfile::tempdir().unwrap(),
            });
            let file = world.folder.path().join("pacing.json");
            let pacing = Pacing::new(file, "1.0.0", 0);
            let updates = Updates::new("1.0.0".into(), Box::new(world.clone()), pacing);
            Self { world, updates }
        }

        fn publish(&self, latest: Release) {
            *self.world.feed.lock().unwrap() = Ok(Some(latest));
        }

        fn finish_download(&self, result: Result<(), &str>) {
            let result = result.map_err(str::to_string);
            self.world.downloads.lock().unwrap().push(result);
            let end = Instant::now() + Duration::from_secs(10);
            while self.updates.state.lock().unwrap().downloading.is_some() {
                assert!(Instant::now() < end, "the download did not end");
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        fn later(&self, hours: u64) {
            self.world.now.fetch_add(hours * HOUR, Ordering::SeqCst);
        }

        /// What the app shows after a check: version, ready, downloading and error.
        fn check(&self, intent: Intent) -> (Option<String>, bool, bool, Option<String>) {
            let result = self.updates.check(Channel::Stable, intent);
            let text = |name: &str| result[name].as_str().map(str::to_string);
            (
                text("latestVersion").filter(|_| result["hasUpdate"] == true),
                result["readyToInstall"] == true,
                result["downloading"] == true,
                text("errorMessage"),
            )
        }

        fn install(&self, replace: Result<(), &str>) -> Value {
            let replace = replace.map_err(str::to_string);
            let replace = |_: &Release, _: &Path| replace;
            self.updates.install(Channel::Stable, replace)
        }

        fn on_quit(&self) -> Option<String> {
            let end = Instant::now() + Duration::from_millis(200);
            let update = self.updates.for_quit(Channel::Stable, end);
            update.map(|(release, _)| release.version)
        }
    }

    fn shown(
        version: &str,
        ready: bool,
        downloading: bool,
    ) -> (Option<String>, bool, bool, Option<String>) {
        (Some(version.into()), ready, downloading, None)
    }
    const NOTHING: (Option<String>, bool, bool, Option<String>) = (None, false, false, None);

    #[test]
    fn an_automatic_update_is_downloaded_and_then_ready() {
        let test = Test::new(Mode::Automatic, release("1.1.0"));
        assert_eq!(test.check(Intent::Automatic), shown("1.1.0", false, true));
        assert_eq!(test.check(Intent::Automatic), shown("1.1.0", false, true));
        test.finish_download(Ok(()));
        assert_eq!(test.check(Intent::Automatic), shown("1.1.0", true, false));
        assert_eq!(test.updates.staged_version().as_deref(), Some("1.1.0"));
        assert_eq!(*test.world.started.lock().unwrap(), ["1.1.0"]);

        let result = test.updates.check(Channel::Stable, Intent::Manual);
        assert_eq!(
            (&result["body"], &result["currentVersion"]),
            (&json!("Notes"), &json!("1.0.0"))
        );
    }

    #[test]
    fn notify_shows_an_update_and_downloads_nothing() {
        let test = Test::new(Mode::Notify, release("1.1.0"));
        assert_eq!(test.check(Intent::Automatic), shown("1.1.0", false, false));
        assert_eq!(test.check(Intent::Manual), shown("1.1.0", false, false));
        assert!(test.world.started.lock().unwrap().is_empty());
        assert_eq!(test.on_quit(), None);
    }

    #[test]
    fn off_asks_only_when_the_user_does() {
        let test = Test::new(Mode::Off, release("1.1.0"));
        assert_eq!(test.check(Intent::Automatic), NOTHING);
        assert_eq!(test.world.reads.load(Ordering::SeqCst), 0);
        assert_eq!(test.check(Intent::Manual), shown("1.1.0", false, false));
    }

    #[test]
    fn versions_that_are_no_update_are_not_offered() {
        let test = Test::new(Mode::Notify, release("1.0.0"));
        assert_eq!(test.check(Intent::Manual), NOTHING);
        test.publish(release("0.9.0"));
        assert_eq!(test.check(Intent::Manual), NOTHING);
        test.publish(Release {
            minimum_system_version: Some("26.0".into()),
            ..release("1.1.0")
        });
        assert_eq!(test.check(Intent::Manual), NOTHING);
        *test.world.feed.lock().unwrap() = Ok(None);
        assert_eq!(test.check(Intent::Manual), NOTHING);
        assert_eq!(test.install(Ok(()))["message"], "No update available.");
    }

    #[test]
    fn the_timer_reads_the_stable_feed_every_six_hours() {
        let test = Test::new(Mode::Notify, release("1.0.0"));
        let reads = || test.world.reads.load(Ordering::SeqCst);
        *test.world.feed.lock().unwrap() = Err("offline".into());
        let error = test.check(Intent::Automatic).3;
        assert_eq!(error.as_deref(), Some("offline"));
        test.publish(release("1.1.0"));
        test.check(Intent::Automatic);
        assert_eq!(reads(), 2, "a check that failed runs again at once");
        test.publish(release("1.2.0"));
        assert_eq!(test.check(Intent::Automatic), shown("1.1.0", false, false));
        assert_eq!(reads(), 2);
        test.later(6);
        assert_eq!(test.check(Intent::Automatic), shown("1.2.0", false, false));
        test.updates.check(Channel::Nightly, Intent::Automatic);
        test.updates.check(Channel::Nightly, Intent::Automatic);
        assert_eq!(reads(), 5, "nightly has no interval");
    }

    #[test]
    fn a_failed_download_is_shown_and_tried_again() {
        let test = Test::new(Mode::Automatic, release("1.1.0"));
        test.check(Intent::Automatic);
        test.finish_download(Err("no space"));
        let failed = (Some("1.1.0".into()), false, false, Some("no space".into()));
        assert_eq!(test.check(Intent::Automatic), failed);
        test.finish_download(Ok(()));
        assert_eq!(test.world.started.lock().unwrap().len(), 2);
        assert_eq!(test.check(Intent::Automatic), shown("1.1.0", true, false));
    }

    #[test]
    fn a_paced_release_waits_for_its_rollout_and_never_for_the_user() {
        let test = Test::new(Mode::Notify, paced("1.1.0"));
        test.world.now.store(START + 8 * HOUR, Ordering::SeqCst);
        assert_eq!(test.check(Intent::Automatic), NOTHING);
        assert_eq!(test.check(Intent::Manual), shown("1.1.0", false, false));
        assert_eq!(test.check(Intent::Automatic), shown("1.1.0", false, false));
    }

    #[test]
    fn a_staged_update_holds_against_a_run_of_paced_releases() {
        let test = Test::new(Mode::Automatic, paced("1.1.0"));
        test.check(Intent::Automatic);
        test.finish_download(Ok(()));
        for next in ["1.1.1", "1.1.1", "1.1.2"] {
            test.publish(paced(next));
            test.later(6);
            assert_eq!(
                test.check(Intent::Automatic),
                shown("1.1.0", true, false),
                "{next}"
            );
        }
        assert_eq!(test.on_quit().as_deref(), Some("1.1.0"));

        test.publish(paced("1.1.4"));
        test.later(6);
        assert_eq!(
            test.check(Intent::Automatic),
            shown("1.1.4", false, true),
            "one was missed"
        );
        test.finish_download(Ok(()));
        test.publish(release("1.1.5"));
        test.later(6);
        assert_eq!(
            test.check(Intent::Automatic),
            shown("1.1.5", false, true),
            "an emergency"
        );
        test.finish_download(Ok(()));
    }

    #[test]
    fn an_install_downloads_what_is_missing() {
        let test = Test::new(Mode::Notify, release("1.1.0"));
        test.world.downloads.lock().unwrap().push(Ok(()));
        let result = test.install(Ok(()));
        assert_eq!(
            result,
            json!({
                "installed": true,
                "version": "1.1.0",
                "message": "Update downloaded. The app will restart shortly.",
            })
        );
        let result = test.install(Err("no permission"));
        assert_eq!(
            result,
            json!({
                "installed": false,
                "version": "1.0.0",
                "message": "Update failed: no permission",
                "errorMessage": "no permission",
            })
        );
        assert_eq!(test.world.started.lock().unwrap().len(), 1);
    }

    #[test]
    fn an_install_waits_for_an_older_download_and_gets_the_newer_one() {
        let test = Test::new(Mode::Automatic, release("1.1.0"));
        test.check(Intent::Automatic);
        test.publish(release("1.2.0"));
        test.world
            .downloads
            .lock()
            .unwrap()
            .extend([Ok(()), Ok(())]);
        assert_eq!(test.install(Ok(()))["version"], "1.2.0");
        assert_eq!(*test.world.started.lock().unwrap(), ["1.1.0", "1.2.0"]);
    }

    #[test]
    fn quitting_installs_only_what_the_feed_still_names() {
        let test = Test::new(Mode::Automatic, release("1.1.0"));
        assert_eq!(test.on_quit(), None, "nothing is downloaded");
        test.check(Intent::Automatic);
        test.finish_download(Ok(()));
        assert_eq!(test.on_quit().as_deref(), Some("1.1.0"));
        *test.world.mode.lock().unwrap() = Mode::Notify;
        assert_eq!(test.on_quit(), None);
        *test.world.mode.lock().unwrap() = Mode::Automatic;

        test.publish(release("1.2.0"));
        assert_eq!(test.on_quit(), None, "the newer one is not there in time");
        test.finish_download(Ok(()));
        *test.world.feed.lock().unwrap() = Err("offline".into());
        assert_eq!(test.on_quit(), None);
        *test.world.feed.lock().unwrap() = Ok(None);
        assert_eq!(test.on_quit(), None, "it was withdrawn");
    }
}
