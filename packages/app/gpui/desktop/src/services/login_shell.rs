//! The environment of the user's login shell. An app opened from Finder starts with a bare `PATH`,
//! which has none of the places tools are installed in.
//!
//! The shells, their arguments and the time limits are the ones of `login-shell-env.ts` in the
//! Electron shell.

use super::logs;
use std::collections::HashMap;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub type Environment = HashMap<String, String>;

const PRINT_ARGUMENT: &str = "--paseo-print-environment";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Asks the shell once and remembers the answer. This can take seconds, so call it from a
/// command's thread. When the shell does not answer, the app's own environment stands in.
pub fn environment() -> &'static Environment {
    static ENVIRONMENT: OnceLock<Environment> = OnceLock::new();
    ENVIRONMENT.get_or_init(|| {
        let program = std::env::current_exe().unwrap_or_default();
        resolve(super::locale::inherited_environment(), &program)
    })
}

/// The shell runs this executable to print the environment, because it can be told apart from what
/// start files print. Answers whether this process is that run, which must then end.
pub fn print_if_asked() -> bool {
    let mut arguments = std::env::args().skip(1);
    if arguments.next().as_deref() != Some(PRINT_ARGUMENT) {
        return false;
    }
    let mark = arguments.next().unwrap_or_default();
    let environment: Environment = std::env::vars_os()
        .map(|(name, value)| (lossy(&name), lossy(&value)))
        .collect();
    let json = serde_json::to_string(&environment).unwrap_or_default();
    println!("{mark}{json}{mark}");
    true
}

fn lossy(text: &std::ffi::OsStr) -> String {
    text.to_string_lossy().into_owned()
}

fn resolve(mut own: Environment, program: &Path) -> Environment {
    // They belong to this process and would change how a program behaves that it starts.
    own.retain(|name, _| !name.starts_with("RN_GPUI_"));
    for control in [
        "PASEO_NODE_ENV",
        "PASEO_DESKTOP_MANAGED",
        "PASEO_SUPERVISED",
    ] {
        own.remove(control);
    }
    let shell = system_shell(&own);
    let timeout = time_limit(&own);
    logs::write(
        "info",
        &format!(
            "[login-shell-env] start shell={shell} timeoutMs={} path={}",
            timeout.as_millis(),
            path_of(&own)
        ),
    );
    let started = Instant::now();
    match ask(&shell, &own, program, timeout) {
        Ok((mut answer, kind)) => {
            answer.remove("XDG_RUNTIME_DIR");
            answer.retain(|name, _| !name.starts_with("RN_GPUI_"));
            own.extend(answer);
            logs::write(
                "info",
                &format!(
                    "[login-shell-env] applied attempt={kind} durationMs={} path={}",
                    started.elapsed().as_millis(),
                    path_of(&own)
                ),
            );
        }
        Err(error) => logs::write(
            "warn",
            &format!(
                "[login-shell-env] failed; keeping inherited env shell={shell} durationMs={} {error}",
                started.elapsed().as_millis()
            ),
        ),
    }
    own
}

fn path_of(environment: &Environment) -> &str {
    environment.get("PATH").map_or("", String::as_str)
}

fn time_limit(own: &Environment) -> Duration {
    own.get("PASEO_SHELL_ENV_TIMEOUT_MS")
        .and_then(|text| text.trim().parse().ok())
        .filter(|milliseconds| *milliseconds > 0)
        .map_or(DEFAULT_TIMEOUT, Duration::from_millis)
}

fn system_shell(own: &Environment) -> String {
    if let Some(shell) = own.get("SHELL").filter(|shell| !shell.is_empty()) {
        return shell.clone();
    }
    account_shell()
        .filter(|shell| shell != "/bin/false")
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                "/bin/zsh".into()
            } else {
                "/bin/bash".into()
            }
        })
}

/// The shell the user account names.
fn account_shell() -> Option<String> {
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buffer = vec![0; 16 * 1024];
    let mut found = std::ptr::null_mut();
    // SAFETY: the strings of `entry` live in `buffer`, which outlives them here.
    unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            &mut entry,
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        );
        if found.is_null() || entry.pw_shell.is_null() {
            return None;
        }
        let shell = std::ffi::CStr::from_ptr(entry.pw_shell).to_str().ok()?;
        (!shell.is_empty()).then(|| shell.to_string())
    }
}

struct Attempt {
    kind: &'static str,
    /// The name the shell sees, when it differs from its path.
    name: Option<String>,
    arguments: &'static [&'static str],
}

/// What to run in `shell`, and how. An interactive shell comes first, because many people set
/// `PATH` in the file only that reads.
fn plan(shell: &str, program: &Path, mark: &str) -> (String, Vec<Attempt>) {
    let name = shell.rsplit('/').next().unwrap_or_default();
    let print = format!("'{}' {PRINT_ARGUMENT} {mark}", program.display());
    let attempt = |kind, arguments| Attempt {
        kind,
        name: None,
        arguments,
    };
    let usual = || {
        vec![
            attempt("interactive", &["-i", "-l", "-c"][..]),
            attempt("non-interactive", &["-l", "-c"]),
        ]
    };
    match name {
        "pwsh" | "powershell" | "pwsh-preview" | "powershell-preview" => (
            format!("& {print}"),
            vec![attempt("non-interactive", &["-Login", "-Command"])],
        ),
        "nu" => (format!("^{print}"), usual()),
        "xonsh" => (
            format!(
                "import os, json; print(\"{mark}\" + json.dumps(dict(os.environ)) + \"{mark}\")"
            ),
            usual(),
        ),
        "csh" | "tcsh" => (
            print,
            vec![
                attempt("interactive", &["-ic"]),
                Attempt {
                    kind: "non-interactive",
                    name: Some(format!("-{name}")),
                    arguments: &["-c"],
                },
            ],
        ),
        _ => (print, usual()),
    }
}

/// The first of two attempts gets half of the time, the second what the first left.
fn ask(
    shell: &str,
    own: &Environment,
    program: &Path,
    timeout: Duration,
) -> Result<(Environment, &'static str), String> {
    let mark = format!("paseo{:x}{:x}", std::process::id(), nanoseconds());
    let (command, attempts) = plan(shell, program, &mark);
    let started = Instant::now();
    let mut last = String::new();
    for (index, attempt) in attempts.iter().enumerate() {
        let limit = match (attempts.len(), index) {
            (1, _) => timeout,
            (_, 0) => timeout / 2,
            _ => timeout.saturating_sub(started.elapsed()),
        };
        if limit.is_zero() {
            break;
        }
        let answer = output(shell, attempt, &command, own, limit, &mark)
            .and_then(|text| marked_environment(&text, &mark));
        match answer {
            Ok(environment) => return Ok((environment, attempt.kind)),
            Err(error) => {
                logs::write(
                    "warn",
                    &format!(
                        "[login-shell-env] attempt failed shell={shell} attempt={} {error}",
                        attempt.kind
                    ),
                );
                last = error;
            }
        }
    }
    Err(last)
}

fn nanoseconds() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.subsec_nanos())
}

fn marked_environment(text: &str, mark: &str) -> Result<Environment, String> {
    let json = text
        .split_once(mark)
        .and_then(|(_, rest)| rest.split_once(mark))
        .ok_or("reason=marker-missing")?
        .0;
    serde_json::from_str(json).map_err(|error| format!("reason=json-parse {error}"))
}

fn output(
    shell: &str,
    attempt: &Attempt,
    command: &str,
    own: &Environment,
    timeout: Duration,
    mark: &str,
) -> Result<String, String> {
    let mut process = Command::new(shell);
    if let Some(name) = &attempt.name {
        process.arg0(name);
    }
    let mut child = process
        .args(attempt.arguments)
        .arg(command)
        .env_clear()
        .envs(own)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|error| format!("reason=spawn-error {error}"))?;
    let stdout = Output::read(child.stdout.take().expect("stdout is piped"));
    let stderr = Output::read(child.stderr.take().expect("stderr is piped"));
    let Some(status) = wait(&mut child, timeout) else {
        // SAFETY: the group was made for this child, which is not waited for yet.
        unsafe { libc::killpg(child.id() as libc::pid_t, libc::SIGKILL) };
        let _ = child.wait();
        return Err("reason=timeout".into());
    };
    if !status.success() {
        let stderr = stderr.when(|_| false);
        let stderr: String = stderr.trim().chars().take(2000).collect();
        return Err(format!("reason=failed {status} stderr={stderr}"));
    }
    Ok(stdout.when(|text| text.matches(mark).count() > 1))
}

/// The end of a program, or none when it needs longer.
pub fn wait(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => return None,
        }
    }
}

pub fn read_in_background(
    mut source: impl Read + Send + 'static,
) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = source.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// What a program printed so far. A start file can leave a program running that keeps the pipe
/// open, so its end says nothing.
struct Output {
    bytes: Arc<Mutex<Vec<u8>>>,
    reader: std::thread::JoinHandle<()>,
}

impl Output {
    fn read(mut source: impl Read + Send + 'static) -> Self {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let shared = bytes.clone();
        let reader = std::thread::spawn(move || {
            let mut chunk = [0; 16 * 1024];
            while let Ok(count @ 1..) = source.read(&mut chunk) {
                shared.lock().unwrap().extend_from_slice(&chunk[..count]);
            }
        });
        Self { bytes, reader }
    }

    /// The text once it is `complete` or the pipe closed, or what is there after a moment.
    fn when(&self, complete: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            let closed = self.reader.is_finished();
            let text = String::from_utf8_lossy(&self.bytes.lock().unwrap()).into_owned();
            if closed || complete(&text) || Instant::now() > deadline {
                return text;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn script(folder: &Path, name: &str, text: &str) -> PathBuf {
        let path = folder.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{text}\n")).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(&path, mode).unwrap();
        path
    }

    /// Stands in for the app: prints two variables as the app prints all of them.
    fn printer(folder: &Path) -> PathBuf {
        script(
            folder,
            "printer",
            r#"printf '%s{"GREETING":"%s","PATH":"%s"}%s\n' "$2" "$GREETING" "$PATH" "$2""#,
        )
    }

    fn own(home: &Path, shell: &Path) -> Environment {
        Environment::from([
            ("HOME".into(), home.display().to_string()),
            ("PATH".into(), "/usr/bin:/bin".into()),
            ("SHELL".into(), shell.display().to_string()),
            ("KEPT".into(), "yes".into()),
            ("RN_GPUI_APP_ID".into(), "app".into()),
            ("PASEO_DESKTOP_MANAGED".into(), "1".into()),
        ])
    }

    #[test]
    fn adds_what_the_login_shell_exports() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(
            home.path().join(".profile"),
            "echo welcome\nsleep 3 &\nexport GREETING=hello\nexport PATH=/tools:$PATH\n",
        )
        .unwrap();
        let environment = resolve(
            own(home.path(), Path::new("/bin/sh")),
            &printer(home.path()),
        );
        assert_eq!(environment["GREETING"], "hello");
        assert!(environment["PATH"].starts_with("/tools:"));
        assert_eq!(environment["KEPT"], "yes");
        assert!(!environment.contains_key("RN_GPUI_APP_ID"));
        assert!(!environment.contains_key("PASEO_DESKTOP_MANAGED"));
    }

    #[test]
    fn a_shell_that_fails_when_interactive_is_asked_again() {
        let home = tempfile::tempdir().unwrap();
        let shell = script(
            home.path(),
            "shell",
            r#"[ "$1" = -i ] && exit 3; shift; exec /bin/sh "$@""#,
        );
        let (environment, kind) = ask(
            shell.to_str().unwrap(),
            &own(home.path(), &shell),
            &printer(home.path()),
            Duration::from_secs(10),
        )
        .unwrap();
        assert_eq!(kind, "non-interactive");
        assert_eq!(environment["PATH"], "/usr/bin:/bin");
    }

    #[test]
    fn a_shell_that_hangs_costs_the_time_limit_and_nothing_else() {
        let home = tempfile::tempdir().unwrap();
        let shell = script(home.path(), "shell", "sleep 60");
        let mut inherited = own(home.path(), &shell);
        inherited.insert("PASEO_SHELL_ENV_TIMEOUT_MS".into(), "400".into());
        let started = Instant::now();
        let environment = resolve(inherited, Path::new("/nowhere"));
        assert!(started.elapsed() < Duration::from_secs(3));
        assert_eq!(environment["PATH"], "/usr/bin:/bin");
    }

    #[test]
    fn the_time_limit_and_the_shell_have_fallbacks() {
        let limit = |text: &str| {
            time_limit(&Environment::from([(
                "PASEO_SHELL_ENV_TIMEOUT_MS".into(),
                text.into(),
            )]))
        };
        assert_eq!(limit("1500"), Duration::from_millis(1500));
        assert_eq!(limit("0"), DEFAULT_TIMEOUT);
        assert_eq!(limit("soon"), DEFAULT_TIMEOUT);
        assert!(system_shell(&Environment::new()).starts_with('/'));
    }

    #[test]
    fn each_shell_gets_a_command_it_understands() {
        let program = Path::new("/Applications/Paseo.app/Contents/MacOS/Paseo");
        let command = |shell: &str| plan(shell, program, "MARK").0;
        let print = "'/Applications/Paseo.app/Contents/MacOS/Paseo' --paseo-print-environment MARK";
        assert_eq!(command("/bin/zsh"), print);
        assert_eq!(command("/opt/homebrew/bin/nu"), format!("^{print}"));
        assert_eq!(command("/usr/local/bin/pwsh"), format!("& {print}"));
        assert!(command("/usr/bin/xonsh").starts_with("import os, json"));
        let (_, attempts) = plan("/bin/tcsh", program, "MARK");
        assert_eq!(attempts[1].name.as_deref(), Some("-tcsh"));
    }
}
