use super::*;
use std::io::{Read, Write};
use std::os::unix::net::UnixListener;

/// Behaves as the supervisor does towards its lock file.
const SUPERVISOR: &str = r#"
lock() {
  printf '{"pid":%s,"startedAt":"%s","hostname":"Mac","uid":501,"listen":%s,"serverId":"srv","desktopManaged":true}' \
    "$1" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$2" > "$PASEO_HOME/paseo.pid"
}
echo "home=$PASEO_HOME managed=$PASEO_DESKTOP_MANAGED listen=$PASEO_LISTEN folder=$(pwd)" > "$PASEO_HOME/seen"
trap 'rm -f "$PASEO_HOME/paseo.pid"; exit 0' TERM
case "$MODE" in
  fails) echo "port in use" > "$PASEO_HOME/daemon.log"; exit 7 ;;
  loses) lock "$OTHER" '"/nowhere"'; exit 1 ;;
esac
lock $$ null
[ "$MODE" = slow ] || lock $$ "\"$PASEO_HOME/daemon.sock\""
while :; do sleep 0.02; done
"#;

struct Fake {
    mode: &'static str,
    other: u32,
    version: &'static str,
    managed: bool,
    /// The commands the CLI was asked to run.
    asked: Arc<Mutex<Vec<String>>>,
    home: PathBuf,
}

impl Daemon for Fake {
    fn command(&self) -> Result<Command, String> {
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", SUPERVISOR])
            .env("MODE", self.mode)
            .env("OTHER", self.other.to_string())
            .env("PASEO_LISTEN", "127.0.0.1:6767");
        Ok(command)
    }

    fn version(&self) -> Option<String> {
        Some(self.version.into())
    }

    fn managed(&self) -> Result<bool, String> {
        Ok(self.managed)
    }

    fn cli(&self, arguments: &[&str]) -> Result<Value, CliError> {
        self.asked.lock().unwrap().push(arguments.join(" "));
        if arguments.contains(&"--keep-terminals") {
            let instance = Instance::read(&self.home).unwrap().unwrap();
            // SAFETY: a supervisor of this test.
            unsafe { libc::kill(instance.identity.pid as libc::pid_t, libc::SIGTERM) };
        }
        Ok(Value::Null)
    }
}

/// A home that both apps use, with every process that a test left in it.
struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    /// One session of an app. Sessions of one app share its data folder.
    fn session(
        &self,
        app: &str,
        change: impl FnOnce(&mut Fake),
    ) -> (Manager, Arc<Mutex<Vec<String>>>) {
        let mut fake = Fake {
            mode: "runs",
            other: 0,
            version: "1.0.0",
            managed: true,
            asked: Arc::default(),
            home: self.path().into(),
        };
        change(&mut fake);
        let asked = fake.asked.clone();
        let record = self.path().join(app).join("daemon-launch.json");
        (
            Manager::new(self.path().into(), record, Box::new(fake)),
            asked,
        )
    }

    fn app(&self) -> Manager {
        self.session("gpui", |_| {}).0
    }

    /// The daemon answers with this version until the end of the test.
    fn report_version(&self, version: &'static str) {
        let listener = UnixListener::bind(self.path().join("daemon.sock")).unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0; 1024]);
                let answer = format!("HTTP/1.1 200 OK\r\n\r\n{{\"version\":\"{version}\"}}");
                let _ = stream.write_all(answer.as_bytes());
            }
        });
    }

    fn running(&self) -> Option<Identity> {
        Instance::read(self.path())
            .unwrap()
            .map(|instance| instance.identity)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        if let Ok(Some(instance)) = Instance::read(self.path()) {
            // SAFETY: a supervisor of this test.
            unsafe { libc::kill(instance.identity.pid as libc::pid_t, libc::SIGKILL) };
        }
    }
}

#[test]
fn starts_a_daemon_of_its_own_and_stops_it_on_quit() {
    let home = Home::new();
    let app = home.app();
    let status = app.start(None).unwrap();
    assert_eq!(status["status"], "running");
    assert_eq!(status["ownedByDesktop"], true);
    let seen = std::fs::read_to_string(home.path().join("seen")).unwrap();
    let folder = home.path().canonicalize().unwrap();
    assert_eq!(
        seen.trim(),
        format!(
            "home={} managed=1 listen= folder={}",
            home.path().display(),
            folder.display()
        )
    );
    assert_eq!(app.start(None).unwrap()["pid"], status["pid"]);
    assert!(app.must_stop_on_quit());
    assert_eq!(app.quit().unwrap()["status"], "stopped");
    assert!(!app.must_stop_on_quit());
    assert_eq!(home.running(), None);
}

#[test]
fn the_daemon_inherits_no_files_of_the_app() {
    let home = Home::new();
    let file = std::fs::File::create(home.path().join("open-in-the-app")).unwrap();
    // SAFETY: the descriptor belongs to `file`.
    unsafe { libc::fcntl(std::os::fd::AsRawFd::as_raw_fd(&file), libc::F_SETFD, 0) };
    let pid = home.app().start(None).unwrap()["pid"].to_string();
    let open = Command::new("/usr/sbin/lsof")
        .args(["-Fn", "-p", &pid])
        .output()
        .unwrap();
    let open = String::from_utf8_lossy(&open.stdout).into_owned();
    assert!(open.contains("/dev/null"), "{open}");
    assert!(!open.contains("open-in-the-app"), "{open}");
}

#[test]
fn leaves_the_daemon_of_the_other_app_alone() {
    let home = Home::new();
    let electron = home.session("electron", |_| {}).0;
    let pid = electron.start(None).unwrap()["pid"].clone();
    let app = home.app();
    let status = app.start(None).unwrap();
    assert_eq!(status["pid"], pid);
    assert_eq!(status["ownedByDesktop"], false);
    assert!(!app.must_stop_on_quit());
    for reason in [
        Reason::Quit,
        Reason::Settings,
        Reason::HostRemove,
        Reason::AppUpdate,
        Reason::VersionMismatch,
        Reason::Manual,
    ] {
        assert_eq!(app.stop(reason, None).unwrap()["pid"], pid, "{reason:?}");
    }
    let refused = app.restart(None).unwrap_err();
    assert!(
        refused.contains("was not launched by this app"),
        "{refused}"
    );
    assert_eq!(app.status()["pid"], pid);
}

#[test]
fn another_version_is_replaced_only_when_the_user_says_so() {
    let home = Home::new();
    home.report_version("0.9.0");
    let electron = home.session("electron", |fake| fake.version = "0.9.0").0;
    electron.start(None).unwrap();
    let (app, asked) = home.session("gpui", |_| {});
    let status = app.start(None).unwrap();
    assert_eq!(status["version"], "0.9.0");
    assert_eq!(status["ownedByDesktop"], false);
    let running = home.running().unwrap();

    let mut other = running.clone();
    other.started_at = "another start".into();
    let refused = app.start(Some(other)).unwrap_err();
    assert!(refused.starts_with("Daemon changed since confirmation"));
    assert_eq!(home.running(), Some(running.clone()));

    let replaced = app.start(Some(running.clone())).unwrap();
    assert_ne!(replaced["pid"], running.pid);
    assert_eq!(replaced["ownedByDesktop"], true);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("--keep-terminals"), "{asked:?}");
    // The daemon Electron launched is gone, and this one is not Electron's to stop.
    assert!(!electron.must_stop_on_quit());
}

#[test]
fn an_update_replaces_the_daemon_an_earlier_session_launched() {
    let home = Home::new();
    home.report_version("0.9.0");
    let before = home.session("gpui", |fake| fake.version = "0.9.0").0;
    let old = before.start(None).unwrap()["pid"].clone();
    let status = home.app().start(None).unwrap();
    assert_ne!(status["pid"], old);
    assert_eq!(status["ownedByDesktop"], true);
}

#[test]
fn after_a_crash_the_next_session_attaches_to_the_daemon() {
    let home = Home::new();
    let pid = home.app().start(None).unwrap()["pid"].clone();
    let next = home.app();
    let status = next.start(None).unwrap();
    assert_eq!(status["pid"], pid);
    assert_eq!(status["ownedByDesktop"], false);
    assert!(!next.must_stop_on_quit());
    // It is still this app's own, so a restart needs no question.
    assert!(next.restart(None).is_ok());
}

#[test]
fn a_daemon_that_took_over_is_not_stopped_on_quit() {
    let home = Home::new();
    let app = home.app();
    app.start(None).unwrap();
    let launched = home.running().unwrap();
    let electron = home.session("electron", |_| {}).0;
    electron.start(Some(launched.clone())).unwrap();
    let running = home.running();
    assert_ne!(running, Some(launched));
    assert!(!app.must_stop_on_quit());
    app.quit().unwrap();
    assert_eq!(home.running(), running);
}

#[test]
fn starts_over_the_lock_of_a_daemon_that_was_killed() {
    let home = Home::new();
    let app = home.app();
    let pid = app.start(None).unwrap()["pid"].as_i64().unwrap();
    // SAFETY: the supervisor of this test.
    unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
    while daemon_status::process_exists(pid as libc::pid_t) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(home.path().join("paseo.pid").exists());
    assert_eq!(app.status()["status"], "stopped");
    let status = app.start(None).unwrap();
    assert_eq!(status["status"], "running");
    assert_ne!(status["pid"], pid);
}

#[test]
fn a_broken_lock_is_reported_and_nothing_starts() {
    let home = Home::new();
    std::fs::write(home.path().join("paseo.pid"), "{}").unwrap();
    let error = home.app().start(None).unwrap_err();
    assert!(error.starts_with("Cannot read daemon state at "), "{error}");
}

#[test]
fn a_failed_start_shows_the_log() {
    let home = Home::new();
    let app = home.session("gpui", |fake| fake.mode = "fails").0;
    let error = app.start(None).unwrap_err();
    assert!(
        error.starts_with("Daemon failed to start (exit 7). Logs: "),
        "{error}"
    );
    assert!(error.contains("port in use"), "{error}");
    assert!(!app.must_stop_on_quit());
}

#[test]
fn a_daemon_that_started_first_wins() {
    let home = Home::new();
    let mut other = Command::new("sleep").arg("30").spawn().unwrap();
    let pid = other.id();
    let app = home
        .session("gpui", |fake| {
            fake.mode = "loses";
            fake.other = pid;
        })
        .0;
    let status = app.start(None).unwrap();
    assert_eq!(status["pid"], pid);
    assert_eq!(status["ownedByDesktop"], false);
    other.kill().unwrap();
    other.wait().unwrap();
}

#[test]
fn quitting_ends_a_daemon_that_is_still_starting() {
    let home = Home::new();
    let app = home.session("gpui", |fake| fake.mode = "slow").0;
    std::thread::scope(|scope| {
        let start = scope.spawn(|| app.start(None));
        while home.running().is_none() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.status()["status"], "starting");
        assert!(app.must_stop_on_quit());
        app.quit().unwrap();
        assert_eq!(start.join().unwrap(), Err("The app is quitting.".into()));
    });
    assert_eq!(home.running(), None);
}

#[test]
fn does_not_start_a_daemon_the_user_manages() {
    let home = Home::new();
    let app = home.session("gpui", |fake| fake.managed = false).0;
    assert_eq!(
        app.start(None),
        Err("Built-in daemon management is disabled.".into())
    );
    assert_eq!(
        app.stop(Reason::Settings, None).unwrap()["status"],
        "stopped"
    );
}

#[test]
fn the_daemon_settings_are_the_ones_the_server_reads() {
    let source = include_str!("../../../../../../server/src/server/config-environment.ts");
    let list = source
        .split_once("DAEMON_SETTING_ENV_KEYS = [")
        .and_then(|(_, rest)| rest.split_once("] as const"))
        .unwrap()
        .0;
    let names: Vec<&str> = list
        .lines()
        .filter_map(|line| line.trim().strip_prefix('"')?.strip_suffix("\","))
        .collect();
    assert_eq!(names, DAEMON_SETTINGS);
}
