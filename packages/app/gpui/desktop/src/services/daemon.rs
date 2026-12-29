//! Starts, stops, restarts and watches the daemon of this computer.
//!
//! The rules are the ones of `daemon-manager.ts` in the Electron shell, with one difference: both
//! apps use one home, so a daemon that this app did not launch is left alone. Electron replaces
//! any daemon a desktop app launched when its version differs. Here the user decides about it.

use super::commands::Commands;
use super::daemon_runtime::{self, CliError};
use super::daemon_status::{self, daemon_home, describe, Identity, Instance};
use super::{logs, paths, settings};
use serde_json::{json, Value};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const COMMANDS: Commands = &[
    ("desktop_daemon_status", |_| Ok(manager().status())),
    ("start_desktop_daemon", |args| {
        manager().start(confirmed(&args["replace"]))
    }),
    ("stop_desktop_daemon", |args| {
        manager().stop(Reason::parse(args), confirmed(args))
    }),
    ("restart_desktop_daemon", |args| {
        manager().restart(confirmed(args))
    }),
    ("desktop_daemon_logs", |_| {
        logs::read(&daemon_home().join("daemon.log"), 100)
    }),
    ("cli_daemon_status", |_| {
        let home = daemon_home();
        let home = home.to_string_lossy();
        let text = daemon_runtime::cli_text(&["daemon", "status", "--home", &home]);
        text.map(Value::from).map_err(|error| error.message)
    }),
    ("get_local_daemon_version", |_| {
        let status = manager().status();
        Ok(match (&status["status"], &status["version"]) {
            (state, _) if state != "running" => {
                json!({ "version": null, "error": "Daemon is not running." })
            }
            (_, Value::Null) => json!({
                "version": null,
                "error": "Running daemon did not report a version.",
            }),
            (_, version) => json!({ "version": version, "error": null }),
        })
    }),
];

const START_TIMEOUT: Duration = Duration::from_secs(30);
const STOP_TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(100);

/// What the daemon reads its own settings from. They belong in its config file, so a variable of
/// the user's shell must not override it. The list is `DAEMON_SETTING_ENV_KEYS` of the server.
const DAEMON_SETTINGS: &[&str] = &[
    "MCP_DEBUG",
    "OPENAI_STT_BASE_URL",
    "OPENAI_TTS_BASE_URL",
    "PASEO_ALLOWED_HOSTS",
    "PASEO_APP_BASE_URL",
    "PASEO_CORS_ORIGINS",
    "PASEO_DICTATION_ENABLED",
    "PASEO_DICTATION_LANGUAGE",
    "PASEO_DICTATION_LOCAL_STT_MODEL",
    "PASEO_DICTATION_STT_PROVIDER",
    "PASEO_GIT_CONCURRENCY",
    "PASEO_GIT_MAX_PROCESSES_PER_SECOND",
    "PASEO_GIT_MAX_PROCESS_CONCURRENCY",
    "PASEO_HOSTNAMES",
    "PASEO_LISTEN",
    "PASEO_LOCAL_MODELS_DIR",
    "PASEO_LOG",
    "PASEO_LOG_CONSOLE_FORMAT",
    "PASEO_LOG_CONSOLE_LEVEL",
    "PASEO_LOG_FILE_LEVEL",
    "PASEO_LOG_FILE_PATH",
    "PASEO_LOG_FILE_ROTATE_COUNT",
    "PASEO_LOG_FILE_ROTATE_SIZE",
    "PASEO_LOG_FORMAT",
    "PASEO_LOG_LEVEL",
    "PASEO_LOG_ROTATE_COUNT",
    "PASEO_LOG_ROTATE_SIZE",
    "PASEO_PASSWORD",
    "PASEO_PLUGIN_REGISTRY",
    "PASEO_RELAY_ENABLED",
    "PASEO_RELAY_ENDPOINT",
    "PASEO_RELAY_PUBLIC_ENDPOINT",
    "PASEO_RELAY_PUBLIC_USE_TLS",
    "PASEO_RELAY_USE_TLS",
    "PASEO_SERVICE_PROXY_ENABLED",
    "PASEO_SERVICE_PROXY_LISTEN",
    "PASEO_SERVICE_PROXY_PUBLIC_BASE_URL",
    "PASEO_TRUSTED_PROXIES",
    "PASEO_VOICE_LANGUAGE",
    "PASEO_VOICE_LLM_PROVIDER",
    "PASEO_VOICE_LOCAL_STT_MODEL",
    "PASEO_VOICE_LOCAL_TTS_MODEL",
    "PASEO_VOICE_LOCAL_TTS_SPEAKER_ID",
    "PASEO_VOICE_LOCAL_TTS_SPEED",
    "PASEO_VOICE_MODE_ENABLED",
    "PASEO_VOICE_STT_PROVIDER",
    "PASEO_VOICE_TTS_PROVIDER",
    "PASEO_VOICE_TURN_DETECTION_PROVIDER",
    "PASEO_WEB_UI_DIST_DIR",
    "PASEO_WEB_UI_ENABLED",
    "PORT",
    "STT_CONFIDENCE_THRESHOLD",
    "STT_MODEL",
    "TTS_MODEL",
    "TTS_VOICE",
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Reason {
    Manual,
    Settings,
    HostRemove,
    Quit,
    AppUpdate,
    VersionMismatch,
    Restart,
}

impl Reason {
    fn parse(args: &Value) -> Self {
        match args["reason"].as_str() {
            Some("settings") => Self::Settings,
            Some("host_remove") => Self::HostRemove,
            Some("quit") => Self::Quit,
            Some("app_update") => Self::AppUpdate,
            Some("version_mismatch") => Self::VersionMismatch,
            Some("restart") => Self::Restart,
            _ => Self::Manual,
        }
    }

    /// The daemon this app carries takes over at once, so the terminals can stay for it.
    fn replaces(self) -> bool {
        matches!(self, Self::AppUpdate | Self::VersionMismatch)
    }
}

/// The daemon the user was asked about, when they agreed to end exactly that one.
fn confirmed(args: &Value) -> Option<Identity> {
    Some(Identity {
        pid: args["pid"].as_i64()?,
        started_at: args["startedAt"].as_str()?.to_string(),
    })
}

fn manager() -> &'static Manager {
    static MANAGER: OnceLock<Manager> = OnceLock::new();
    MANAGER.get_or_init(|| {
        Manager::new(
            daemon_home(),
            paths::app_data().join("daemon-launch.json"),
            Box::new(BundledDaemon),
        )
    })
}

/// Gets the slow part of starting a daemon done while the window opens.
pub fn prepare() {
    if manages_daemon() && matches!(Instance::read(&daemon_home()), Ok(None)) {
        super::login_shell::environment();
    }
}

fn manages_daemon() -> bool {
    settings::daemon("manageBuiltInDaemon").unwrap_or(false)
}

/// What to do before the app ends, or nothing when no daemon has to stop.
pub fn quit_work() -> Option<impl FnOnce()> {
    let keep = settings::daemon("keepRunningAfterQuit").unwrap_or_else(|error| {
        log(&format!("failed to read the settings on quit: {error}"));
        true
    });
    (!keep && manager().must_stop_on_quit()).then_some(|| {
        if let Err(error) = manager().quit() {
            log(&format!("failed to stop the daemon on quit: {error}"));
        }
    })
}

/// Stops the daemon that a version of this app launched, before another one takes the app's place.
/// Its terminals stay for the next one.
pub fn stop_for_update() -> Result<(), String> {
    manager().stop(Reason::AppUpdate, None).map(drop)
}

/// Starts the daemon again after an update that failed.
pub fn start_again() {
    if manages_daemon() {
        if let Err(error) = manager().start(None) {
            log(&format!("failed to start the daemon again: {error}"));
        }
    }
}

fn log(message: &str) {
    logs::write("info", &format!("[desktop daemon] {message}"));
}

/// The daemon a manager starts, and what it needs from the settings and the CLI.
trait Daemon: Send + Sync {
    fn command(&self) -> Result<Command, String>;
    fn version(&self) -> Option<String>;
    fn managed(&self) -> Result<bool, String>;
    fn cli(&self, arguments: &[&str]) -> Result<Value, CliError>;
}

struct BundledDaemon;

impl Daemon for BundledDaemon {
    fn command(&self) -> Result<Command, String> {
        let runtime = daemon_runtime::resolve()?;
        let mut command = runtime.command(&runtime.server);
        command.env("PASEO_CLI", &runtime.launcher);
        Ok(command)
    }

    fn version(&self) -> Option<String> {
        daemon_runtime::resolve().ok()?.version()
    }

    fn managed(&self) -> Result<bool, String> {
        settings::daemon("manageBuiltInDaemon")
    }

    fn cli(&self, arguments: &[&str]) -> Result<Value, CliError> {
        daemon_runtime::cli_json(arguments)
    }
}

struct Manager {
    home: PathBuf,
    /// Remembers the last launch over restarts of the app, so an update can replace that daemon.
    record: PathBuf,
    daemon: Box<dyn Daemon>,
    /// The daemon this session of the app launched.
    launched: Mutex<Option<Identity>>,
    /// Held by a start, stop or restart, so that they do not cross.
    operation: Mutex<()>,
    starting: AtomicBool,
    quitting: AtomicBool,
}

impl Manager {
    fn new(home: PathBuf, record: PathBuf, daemon: Box<dyn Daemon>) -> Self {
        Self {
            home,
            record,
            daemon,
            launched: Mutex::new(None),
            operation: Mutex::new(()),
            starting: AtomicBool::new(false),
            quitting: AtomicBool::new(false),
        }
    }

    fn status(&self) -> Value {
        describe(&self.home, |identity| self.launched_now(identity))
    }

    fn launched_now(&self, identity: &Identity) -> bool {
        self.launched.lock().unwrap().as_ref() == Some(identity)
    }

    /// Whether this app launched the daemon, in this session or an earlier one.
    fn launched_ever(&self, identity: &Identity) -> bool {
        self.launched_now(identity)
            || std::fs::read(&self.record)
                .ok()
                .and_then(|record| serde_json::from_slice::<Value>(&record).ok())
                .is_some_and(|record| {
                    record["home"].as_str() == self.home.to_str()
                        && confirmed(&record).as_ref() == Some(identity)
                })
    }

    fn remember(&self, identity: Identity) {
        let record = json!({
            "home": self.home,
            "pid": identity.pid,
            "startedAt": identity.started_at,
        });
        if let Err(error) = paths::write_atomically(&self.record, &format!("{record}\n"), 0o600) {
            log(&format!("failed to remember the launch: {error}"));
        }
        *self.launched.lock().unwrap() = Some(identity);
    }

    /// Starts the daemon, or answers with the one that runs. `replace` names a daemon that the
    /// user agreed to replace although another app launched it.
    fn start(&self, replace: Option<Identity>) -> Result<Value, String> {
        let _operation = self.operation.lock().unwrap();
        if !self.daemon.managed()? {
            return Err("Built-in daemon management is disabled.".into());
        }
        // Nothing starts over a lock that cannot be read. It may belong to a running daemon.
        Instance::read(&self.home)?;
        let current = self.status();
        log(&format!(
            "status before start: {} pid={} version={} managed={}",
            current["status"], current["pid"], current["version"], current["desktopManaged"]
        ));
        if matches!(current["status"].as_str(), Some("running" | "starting")) {
            let identity = confirmed(&current).unwrap_or_else(|| unreachable!("it runs"));
            let outdated = self.launched_ever(&identity) && self.version_differs(&current);
            if !outdated && replace.is_none() {
                return Ok(current);
            }
            log(&format!(
                "replacing daemon {} with version {:?}",
                current["version"],
                self.daemon.version()
            ));
            self.stop_locked(Reason::VersionMismatch, replace)?;
        }
        self.launch()?;
        Ok(self.status())
    }

    fn version_differs(&self, current: &Value) -> bool {
        let normalized = |version: &str| {
            let version = version.trim().trim_start_matches(['v', 'V']).to_string();
            (!version.is_empty()).then_some(version)
        };
        let running = current["version"].as_str().and_then(normalized);
        let own = self.daemon.version().as_deref().and_then(normalized);
        matches!((running, own), (Some(running), Some(own)) if running != own)
    }

    fn launch(&self) -> Result<(), String> {
        self.starting.store(true, Ordering::SeqCst);
        let result = self.launch_and_wait();
        self.starting.store(false, Ordering::SeqCst);
        result
    }

    fn launch_and_wait(&self) -> Result<(), String> {
        if self.quitting.load(Ordering::SeqCst) {
            return Err("The app is quitting.".into());
        }
        let mut command = self.daemon.command()?;
        for name in DAEMON_SETTINGS {
            command.env_remove(name);
        }
        command
            .env_remove("PASEO_HOST")
            .env("PASEO_HOME", &self.home)
            .env("PASEO_DESKTOP_MANAGED", "1")
            // The home always exists. A folder that is deleted later would leave the daemon and
            // everything it starts without a working directory.
            .current_dir(&self.home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // SAFETY: `setsid` and `fcntl` may be called between fork and exec.
        unsafe {
            let descriptors = libc::getdtablesize().min(65_536);
            command.pre_exec(move || {
                // The daemon outlives the app and must not hold its files and sockets. Some system
                // libraries open theirs without saying that they are not for other programs.
                for descriptor in 3..descriptors {
                    libc::fcntl(descriptor, libc::F_SETFD, libc::FD_CLOEXEC);
                }
                libc::setsid();
                Ok(())
            });
        }
        create_private_folder(&self.home).map_err(|error| error.to_string())?;
        daemon_status::release_abandoned_lock(&self.home);
        let child = match command.spawn() {
            Ok(child) => Supervisor::watch(child),
            Err(error) => return Err(self.start_failure(&error.to_string())),
        };
        let result = self.wait_until_ready(&child);
        if result.is_err() {
            child.end();
        }
        result
    }

    /// Waits for the daemon to accept connections. One that needs longer keeps starting, and its
    /// status says so.
    fn wait_until_ready(&self, child: &Supervisor) -> Result<(), String> {
        let deadline = Instant::now() + START_TIMEOUT;
        let mut acquired = false;
        loop {
            // Read before the lock: a supervisor removes its lock when it fails.
            let exit = child.exit();
            let instance = Instance::read(&self.home)?;
            if let Some(instance) = &instance {
                if instance.identity.pid != i64::from(child.pid) {
                    log(&format!(
                        "another daemon started first pid={}",
                        instance.identity.pid
                    ));
                    return Ok(());
                }
                if !acquired {
                    acquired = true;
                    self.remember(instance.identity.clone());
                }
            }
            if let Some(exit) = exit {
                return Err(self.start_failure(&exit));
            }
            if self.quitting.load(Ordering::SeqCst) {
                return Err("The app is quitting.".into());
            }
            let ready = instance.is_some_and(|instance| instance.listen.is_some());
            if ready || Instant::now() > deadline {
                log(&format!("started pid={} ready={ready}", child.pid));
                return Ok(());
            }
            std::thread::sleep(POLL);
        }
    }

    fn start_failure(&self, reason: &str) -> String {
        let path = log_path(&self.home);
        let text = std::fs::read(&path).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        let lines: Vec<&str> = text.split('\n').collect();
        let end = lines[lines.len().saturating_sub(30)..].join("\n");
        format!(
            "Daemon failed to start ({reason}). Logs: {}\n{end}",
            path.display()
        )
    }

    fn stop(&self, reason: Reason, confirmed: Option<Identity>) -> Result<Value, String> {
        let _operation = self.operation.lock().unwrap();
        self.stop_locked(reason, confirmed)?;
        Ok(self.status())
    }

    fn stop_locked(&self, reason: Reason, confirmed: Option<Identity>) -> Result<(), String> {
        let instance = Instance::read(&self.home)?;
        if let Some(confirmed) = &confirmed {
            let asks_the_user = matches!(reason, Reason::Manual | Reason::VersionMismatch);
            let unchanged = instance
                .as_ref()
                .is_some_and(|instance| instance.identity == *confirmed);
            if !asks_the_user || !unchanged {
                return Err(
                    "Daemon changed since confirmation; inspect its current home and PID \
                            before stopping it."
                        .into(),
                );
            }
        }
        let Some(instance) = instance else {
            return Ok(());
        };
        let own = self.launched_now(&instance.identity)
            || (reason.replaces()
                && self.launched_ever(&instance.identity)
                && self.daemon.managed()?);
        if !own && confirmed.is_none() {
            log(&format!(
                "left the daemon of another app running pid={} reason={reason:?}",
                instance.identity.pid
            ));
            return Ok(());
        }
        log(&format!(
            "stopping pid={} reason={reason:?} own={own}",
            instance.identity.pid
        ));
        self.end_instance(&instance, reason.replaces())?;
        *self.launched.lock().unwrap() = None;
        let _ = std::fs::remove_file(&self.record);
        Ok(())
    }

    fn end_instance(&self, instance: &Instance, keep_terminals: bool) -> Result<(), String> {
        let deadline = Instant::now() + STOP_TIMEOUT;
        let pid = instance.identity.pid;
        if keep_terminals && self.ask_to_keep_terminals(instance)? {
            self.wait_for_end(instance, deadline)?;
            return Ok(());
        }
        if pid <= 1 || pid == i64::from(std::process::id()) {
            return Err("Refusing to stop invalid supervisor PID".into());
        }
        // The supervisor closes its terminals before it ends.
        // SAFETY: the lock names this process, and `Instance::read` found it running.
        unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        self.wait_for_end(instance, deadline)?;
        self.close_leftover_terminals();
        Ok(())
    }

    /// Stops the daemon and leaves its terminals for the next one. Answers no when the daemon is
    /// too old to do that; it then runs on.
    fn ask_to_keep_terminals(&self, instance: &Instance) -> Result<bool, String> {
        let Some(listen) = &instance.listen else {
            return Err(format!(
                "PID {} for {} has no listen address, so it cannot be asked to keep its terminals.",
                instance.identity.pid,
                self.home.display()
            ));
        };
        let host = instance.owner_endpoint.as_ref().unwrap_or(listen);
        let arguments = [
            "daemon",
            "stop",
            "--host",
            host,
            "--keep-terminals",
            "--json",
        ];
        match self.daemon.cli(&arguments) {
            Ok(_) => Ok(true),
            Err(error) if error.code() == Some("TERMINALS_KEEP_UNSUPPORTED") => {
                log("this daemon cannot keep its terminals; stopping it and closing them");
                Ok(false)
            }
            Err(error) => Err(error.message),
        }
    }

    fn wait_for_end(&self, instance: &Instance, deadline: Instant) -> Result<(), String> {
        let pid = instance.identity.pid;
        while daemon_status::process_exists(pid as libc::pid_t) {
            if let Some(current) = Instance::read(&self.home)? {
                if current.identity != instance.identity {
                    return Err(format!(
                        "Supervisor changed for {}; stop of PID {pid} was not confirmed.",
                        self.home.display()
                    ));
                }
            }
            if Instant::now() > deadline {
                return Err(format!(
                    "Timed out waiting for supervisor PID {pid} in {} to exit.",
                    self.home.display()
                ));
            }
            std::thread::sleep(POLL);
        }
        daemon_status::release_lock(&self.home, &instance.identity);
        Ok(())
    }

    /// A supervisor that was killed leaves records of terminals that may still run. The CLI knows
    /// how to end those.
    fn close_leftover_terminals(&self) {
        let records = std::fs::read_dir(self.home.join("terminal-worker"))
            .into_iter()
            .flatten()
            .flatten();
        let mut records =
            records.filter(|file| file.path().extension().is_some_and(|e| e == "json"));
        if records.next().is_none() {
            return;
        }
        let home = self.home.to_string_lossy();
        if let Err(error) = self
            .daemon
            .cli(&["daemon", "stop", "--home", &home, "--json"])
        {
            log(&format!("terminals were left running: {}", error.message));
        }
    }

    /// Restarts the daemon's worker under the same supervisor.
    fn restart(&self, confirmed: Option<Identity>) -> Result<Value, String> {
        let _operation = self.operation.lock().unwrap();
        if let Some(instance) = Instance::read(&self.home)? {
            let agreed = confirmed.as_ref() == Some(&instance.identity);
            if !agreed && !self.launched_ever(&instance.identity) {
                return Err(format!(
                    "The daemon with PID {} was not launched by this app, so it was not restarted.",
                    instance.identity.pid
                ));
            }
        }
        let home = self.home.to_string_lossy();
        self.daemon
            .cli(&["daemon", "restart", "--home", &home, "--json"])
            .map_err(|error| error.message)?;
        Ok(self.status())
    }

    fn must_stop_on_quit(&self) -> bool {
        self.starting.load(Ordering::SeqCst)
            || matches!(Instance::read(&self.home), Ok(Some(instance)) if self.launched_now(&instance.identity))
    }

    fn quit(&self) -> Result<Value, String> {
        self.quitting.store(true, Ordering::SeqCst);
        self.stop(Reason::Quit, None)
    }
}

fn create_private_folder(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path)?;
    // Some file systems have no permissions.
    let _ = std::fs::set_permissions(path, PermissionsExt::from_mode(0o700));
    Ok(())
}

/// The daemon's own setting can move its log.
fn log_path(home: &Path) -> PathBuf {
    let configured = std::fs::read_to_string(home.join("config.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).ok())
        .and_then(|config| Some(config["log"]["file"]["path"].as_str()?.to_string()));
    match configured {
        Some(path) if !path.is_empty() => home.join(path),
        _ => home.join("daemon.log"),
    }
}

/// A supervisor this app started. A thread waits for it, because an ended child that nobody waits
/// for still looks like a running process.
struct Supervisor {
    pid: u32,
    exit: Arc<Mutex<Option<String>>>,
}

impl Supervisor {
    fn watch(mut child: Child) -> Self {
        let exit = Arc::new(Mutex::new(None));
        let shared = exit.clone();
        let pid = child.id();
        std::thread::spawn(move || {
            let code = child.wait().ok().and_then(|status| status.code());
            *shared.lock().unwrap() = Some(format!("exit {}", code.unwrap_or(1)));
        });
        Self { pid, exit }
    }

    fn exit(&self) -> Option<String> {
        self.exit.lock().unwrap().clone()
    }

    fn end(&self) {
        // The supervisor ends its worker when asked, and the worker ends without its supervisor.
        for (signal, grace) in [
            (libc::SIGTERM, STOP_TIMEOUT),
            (libc::SIGKILL, Duration::from_secs(3)),
        ] {
            let deadline = Instant::now() + grace;
            {
                // The thread sets the exit after it collected the child, so without one the
                // number still names it.
                let exit = self.exit.lock().unwrap();
                if exit.is_some() {
                    return;
                }
                // SAFETY: see above.
                unsafe { libc::kill(self.pid as libc::pid_t, signal) };
            }
            while self.exit().is_none() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

#[cfg(test)]
mod tests;
