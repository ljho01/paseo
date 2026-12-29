//! Brings the app back after a crash, as the Electron app reloads a page whose renderer has exited.
//!
//! An uncaught JavaScript error that ends a window starts its JavaScript again in the same process.
//! A crash of the process starts the app again. Either happens at most three times a minute, for
//! each window or for the process, so an app that crashes while it starts does not go on for ever.

use super::{launch, logs, paths};
use rn_gpui_module::HostId;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Instant;

const MAX_RESTARTS: usize = 3;
const RESTART_WINDOW_SECONDS: u64 = 60;

/// What the crashed process tells the one it starts: the signal, then the times of the restarts in
/// the last minute, in seconds since 1970.
const HISTORY_VARIABLE: &str = "PASEO_GPUI_RESTARTS";

const SIGNALS: [libc::c_int; 6] = [
    libc::SIGSEGV,
    libc::SIGBUS,
    libc::SIGILL,
    libc::SIGFPE,
    libc::SIGTRAP,
    libc::SIGABRT,
];

/// Waits until process `$1` is gone, so that the new one finds its locks and ports free, and then
/// runs the rest. A process that hangs while its crash report is written gets ten seconds.
const START_AFTER_EXIT: &CStr = c"i=0; while kill -0 \"$1\" 2>/dev/null && [ $i -lt 100 ]; do \
    sleep 0.1; i=$((i+1)); done; shift; exec \"$@\"";

/// Everything the signal handler needs. It may not allocate, so all of it is made ahead.
struct Plan {
    log: CString,
    arguments: Vec<CString>,
    environment: Vec<CString>,
    history: Vec<u64>,
    attributes: libc::posix_spawnattr_t,
    files: libc::posix_spawn_file_actions_t,
}

// SAFETY: nothing changes the plan once it is made.
unsafe impl Send for Plan {}
unsafe impl Sync for Plan {}

static PLAN: OnceLock<Plan> = OnceLock::new();

/// A crash was handled, or the user quit the app: a crash on the way out must not bring it back.
static ENDING: AtomicBool = AtomicBool::new(false);

/// Call this before other threads start: it reads and changes the environment.
pub fn install() {
    let history = take_history();
    if let Some((signal, times)) = &history {
        logs::write(
            "warn",
            &format!(
                "[recovery] The app crashed ({}); started it again (restart {} in the last minute)",
                signal_name(*signal),
                times.len()
            ),
        );
    }

    react_native_gpui::register_js_ended_handler(restart_javascript);

    react_native_gpui::register_app_init(Arc::new(|cx| {
        cx.on_app_quit(|_| {
            ENDING.store(true, Ordering::SeqCst);
            async {}
        })
        .detach();
    }));

    // A test that crashes the app wants to see it gone, except the test of this.
    let under_test = std::env::var_os("RN_GPUI_TEST_DRIVER").is_some();
    if under_test && std::env::var_os("PASEO_GPUI_RECOVER").is_none() {
        return;
    }
    restart_after_crash(history.map(|(_, times)| times).unwrap_or_default());
}

fn take_history() -> Option<(i32, Vec<u64>)> {
    let history = std::env::var(HISTORY_VARIABLE).ok();
    std::env::remove_var(HISTORY_VARIABLE);
    history.as_deref().and_then(parse_history)
}

fn restart_after_crash(history: Vec<u64>) {
    let Some(plan) = Plan::new(history) else {
        return;
    };
    if PLAN.set(plan).is_ok() {
        for signal in SIGNALS {
            // SAFETY: the action is fully set, and `on_crash` calls only what a handler may.
            unsafe {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = on_crash as extern "C" fn(libc::c_int) as usize;
                action.sa_flags = libc::SA_ONSTACK;
                libc::sigemptyset(&mut action.sa_mask);
                libc::sigaction(signal, &action, std::ptr::null_mut());
            }
        }
    }
}

/// When each window's JavaScript was started again.
static RESTARTS: Mutex<BTreeMap<HostId, Vec<Instant>>> = Mutex::new(BTreeMap::new());

/// The window has closed.
pub fn forget(window: HostId) {
    let mut restarts = RESTARTS.lock().unwrap_or_else(PoisonError::into_inner);
    restarts.remove(&window);
}

fn restart_javascript(window: HostId, message: &str) -> bool {
    // The stack below it is in the log already.
    let message = message.lines().next().unwrap_or_default();
    let mut restarts = RESTARTS.lock().unwrap_or_else(PoisonError::into_inner);
    let restarts = restarts.entry(window).or_default();
    let now = Instant::now();
    restarts.retain(|time| now.duration_since(*time).as_secs() < RESTART_WINDOW_SECONDS);
    if restarts.len() >= MAX_RESTARTS {
        logs::write(
            "error",
            &format!(
                "[recovery] JavaScript ended on an error ({message}); not starting it again after \
                 {} restarts in the last minute",
                restarts.len()
            ),
        );
        return false;
    }
    restarts.push(now);
    logs::write(
        "warn",
        &format!(
            "[recovery] JavaScript ended on an error ({message}); starting it again (restart {} \
             in the last minute)",
            restarts.len()
        ),
    );
    true
}

impl Plan {
    fn new(history: Vec<u64>) -> Option<Self> {
        std::fs::create_dir_all(paths::app_logs()).ok()?;
        let log = paths::app_logs().join("main.log");
        let executable = std::env::current_exe().ok()?;
        let mut arguments = vec![
            c"/bin/sh".to_owned(),
            c"-c".to_owned(),
            START_AFTER_EXIT.to_owned(),
            c"sh".to_owned(),
            CString::new(std::process::id().to_string()).ok()?,
        ];
        match launch::bundle_to_open(&executable) {
            Some(bundle) => arguments.extend([
                c"/usr/bin/open".to_owned(),
                c"-n".to_owned(),
                CString::new(bundle.as_os_str().as_bytes()).ok()?,
                c"--env".to_owned(),
                // Replaced by the history.
                CString::default(),
            ]),
            None => {
                arguments.push(CString::new(executable.as_os_str().as_bytes()).ok()?);
                for argument in std::env::args_os().skip(1) {
                    arguments.push(CString::new(argument.as_bytes()).ok()?);
                }
            }
        }
        let mut environment = Vec::new();
        for (name, value) in std::env::vars_os() {
            let variable = [name.as_bytes(), b"=", value.as_bytes()].concat();
            environment.push(CString::new(variable).ok()?);
        }
        let (attributes, files) = spawn_options();
        Some(Self {
            log: CString::new(log.as_os_str().as_bytes()).ok()?,
            arguments,
            environment,
            history,
            attributes,
            files,
        })
    }
}

/// The new process belongs to no terminal, does not hold on to the crashed one's files and
/// sockets, and does not take over the signal that the handler blocks.
fn spawn_options() -> (libc::posix_spawnattr_t, libc::posix_spawn_file_actions_t) {
    const POSIX_SPAWN_SETSID: libc::c_int = 0x0400;
    let flags =
        libc::POSIX_SPAWN_CLOEXEC_DEFAULT | libc::POSIX_SPAWN_SETSIGMASK | POSIX_SPAWN_SETSID;
    // SAFETY: both are made by their init functions before anything else uses them.
    unsafe {
        let mut attributes = std::mem::zeroed();
        libc::posix_spawnattr_init(&mut attributes);
        libc::posix_spawnattr_setflags(&mut attributes, flags as libc::c_short);
        let mut nothing_blocked = std::mem::zeroed();
        libc::sigemptyset(&mut nothing_blocked);
        libc::posix_spawnattr_setsigmask(&mut attributes, &nothing_blocked);
        let mut files = std::mem::zeroed();
        libc::posix_spawn_file_actions_init(&mut files);
        for standard in 0..3 {
            libc::posix_spawn_file_actions_adddup2(&mut files, standard, standard);
        }
        (attributes, files)
    }
}

fn signal_name(signal: i32) -> &'static str {
    match signal {
        libc::SIGSEGV => "SIGSEGV",
        libc::SIGBUS => "SIGBUS",
        libc::SIGILL => "SIGILL",
        libc::SIGFPE => "SIGFPE",
        libc::SIGTRAP => "SIGTRAP",
        libc::SIGABRT => "SIGABRT",
        _ => "an unknown signal",
    }
}

fn parse_history(text: &str) -> Option<(i32, Vec<u64>)> {
    let (signal, times) = text.split_once(' ')?;
    let times = times.split(' ').map(str::parse).collect::<Result<_, _>>();
    Some((signal.parse().ok()?, times.ok()?))
}

/// The history after one more restart, or nothing when there were too many.
fn next_history<'a>(
    history: &[u64],
    signal: i32,
    now: u64,
    into: &'a mut [u8; 160],
) -> Option<&'a CStr> {
    use std::io::Write;
    let recent = || {
        history
            .iter()
            .filter(move |time| now.saturating_sub(**time) < RESTART_WINDOW_SECONDS)
    };
    if recent().count() >= MAX_RESTARTS {
        return None;
    }
    let mut rest = &mut into[..];
    write!(rest, "{HISTORY_VARIABLE}={signal}").ok()?;
    for time in recent() {
        write!(rest, " {time}").ok()?;
    }
    write!(rest, " {now}\0").ok()?;
    CStr::from_bytes_until_nul(into).ok()
}

/// Runs in the crashed process, on the thread that crashed. Afterwards the signal takes its usual
/// course, so the system writes its crash report.
extern "C" fn on_crash(signal: libc::c_int) {
    // SAFETY: these are functions a signal handler may call, with pointers that `PLAN` keeps valid.
    // `write!` into an array of numbers and texts does not allocate.
    unsafe {
        for signal in SIGNALS {
            libc::signal(signal, libc::SIG_DFL);
        }
        // Blocked until this returns.
        libc::raise(signal);
        let Some(plan) = PLAN.get() else { return };
        if ENDING.swap(true, Ordering::SeqCst) {
            return;
        }
        let mut now: libc::timespec = std::mem::zeroed();
        libc::clock_gettime(libc::CLOCK_REALTIME, &mut now);
        let mut buffer = [0; 160];
        match next_history(&plan.history, signal, now.tv_sec as u64, &mut buffer) {
            Some(history) => start_again(plan, history),
            None => {
                let message = b"[recovery] The app crashed; not starting it again after 3 restarts in the last minute\n";
                let log = libc::open(
                    plan.log.as_ptr(),
                    libc::O_WRONLY | libc::O_APPEND | libc::O_CREAT,
                    0o644,
                );
                libc::write(log, message.as_ptr().cast(), message.len());
                libc::close(log);
            }
        }
    }
}

/// `posix_spawn` and not `fork`, which waits for locks that the crashed thread may hold.
///
/// SAFETY: for a signal handler; `plan` and `history` hold valid strings.
unsafe fn start_again(plan: &Plan, history: &CStr) {
    const LARGEST: usize = 1024;
    let (arguments, environment) = (&plan.arguments, &plan.environment);
    if arguments.len() >= LARGEST || environment.len() + 1 >= LARGEST {
        return;
    }
    let mut argv = [std::ptr::null_mut(); LARGEST];
    for (slot, argument) in argv.iter_mut().zip(arguments) {
        // Only the place for the history is empty.
        *slot = if argument.is_empty() {
            history
        } else {
            argument
        }
        .as_ptr()
        .cast_mut();
    }
    let mut envp = [std::ptr::null_mut(); LARGEST];
    for (slot, variable) in envp.iter_mut().zip(environment) {
        *slot = variable.as_ptr().cast_mut();
    }
    envp[environment.len()] = history.as_ptr().cast_mut();
    let mut process = 0;
    libc::posix_spawn(
        &mut process,
        argv[0],
        &plan.files,
        &plan.attributes,
        argv.as_ptr(),
        envp.as_ptr(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minute_holds_three_restarts() {
        let mut history = Vec::new();
        for (count, now) in [1000, 1010, 1020].into_iter().enumerate() {
            let mut buffer = [0; 160];
            let text = next_history(&history, libc::SIGSEGV, now, &mut buffer).unwrap();
            let text = text.to_str().unwrap().split_once('=').unwrap();
            assert_eq!(text.0, HISTORY_VARIABLE);
            let (signal, times) = parse_history(text.1).unwrap();
            assert_eq!((signal, times.len()), (libc::SIGSEGV, count + 1));
            history = times;
        }
        let mut buffer = [0; 160];
        assert!(next_history(&history, libc::SIGABRT, 1059, &mut buffer).is_none());
        let text = next_history(&history, libc::SIGABRT, 1060, &mut buffer).unwrap();
        assert!(text.to_str().unwrap().ends_with("=6 1010 1020 1060"));
        assert!(parse_history("").is_none());
        assert!(parse_history("11 soon").is_none());
    }

    #[test]
    fn a_crash_starts_the_app_again_three_times() {
        let folder = tempfile::tempdir().unwrap();
        let starts = folder.path().join("starts");
        let crashed = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "services::recovery::tests::an_app_that_crashes"])
            .env("PASEO_TEST_CRASHING_APP", &starts)
            .env("RN_GPUI_APP_DATA_DIR", folder.path())
            .status()
            .unwrap();
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(crashed.signal(), Some(libc::SIGSEGV));

        let app = paths::app_logs();
        let log = folder.path().join("logs").join(app.file_name().unwrap());
        let log = || std::fs::read_to_string(log.join("main.log"));
        let end = Instant::now() + std::time::Duration::from_secs(60);
        while !log().is_ok_and(|log| log.contains("not starting it again after 3")) {
            assert!(
                Instant::now() < end,
                "{:?}",
                std::fs::read_to_string(&starts)
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(std::fs::read_to_string(&starts).unwrap(), "0\n1\n2\n3\n");
    }

    /// Not a test by itself: the process that the one above starts.
    #[test]
    fn an_app_that_crashes() {
        use std::io::Write;
        let Some(starts) = std::env::var_os("PASEO_TEST_CRASHING_APP") else {
            return;
        };
        let history = take_history().map(|(_, times)| times).unwrap_or_default();
        let mut starts = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(starts)
            .unwrap();
        writeln!(starts, "{}", history.len()).unwrap();
        restart_after_crash(history);
        // SAFETY: it is not, and that is the point.
        unsafe { std::ptr::null_mut::<u8>().write_volatile(1) };
    }

    #[test]
    fn the_new_process_starts_when_the_old_one_is_gone() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("started");
        let mut old = std::process::Command::new("sleep")
            .arg("0.5")
            .spawn()
            .unwrap();
        let mut new = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(START_AFTER_EXIT.to_str().unwrap())
            .arg("sh")
            .arg(old.id().to_string())
            .args(["/usr/bin/touch", file.to_str().unwrap()])
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(250));
        assert!(!file.exists());
        old.wait().unwrap();
        assert!(new.wait().unwrap().success());
        assert!(file.exists());
    }
}
