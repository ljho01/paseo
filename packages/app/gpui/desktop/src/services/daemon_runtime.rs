//! The Node binary, the server and the CLI the app runs, and running the CLI.
//!
//! Electron runs both with its own binary. Here Node is a program of its own: a packaged app
//! carries one, a development build takes the one on the user's `PATH`.

use super::login_shell::{self, read_in_background, wait, Environment};
use super::paths;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const CLI_TIMEOUT: Duration = Duration::from_secs(15);

pub struct Runtime {
    pub node: PathBuf,
    /// The daemon's supervisor.
    pub server: PathBuf,
    pub cli: PathBuf,
    /// The `paseo` command the daemon hands to agents.
    pub launcher: PathBuf,
    pub packaged: bool,
}

/// Where a packaged app keeps the runtime, under `Contents/Resources`.
const PACKAGED_NODE: &str = "daemon/bin/node";
const PACKAGED_PACKAGES: &str = "daemon/node_modules/@getpaseo";
const PACKAGED_LAUNCHER: &str = "bin/paseo";

/// The one place that decides which Node and which server the app runs. A development build waits
/// for the login shell here, whose `PATH` names the user's Node.
pub fn resolve() -> Result<Runtime, String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    if let Some(resources) = bundle_resources(&executable) {
        return packaged(&resources);
    }
    development(&own_repository(&executable)?, login_shell::environment())
}

/// The `paseo` command alone. It is there also when no Node is.
pub fn launcher() -> Result<PathBuf, String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    match bundle_resources(&executable) {
        Some(resources) => packaged_launcher(&resources),
        None => development_launcher(&own_repository(&executable)?),
    }
}

fn packaged_launcher(resources: &Path) -> Result<PathBuf, String> {
    existing("Bundled CLI launcher", resources.join(PACKAGED_LAUNCHER))
}

fn development_launcher(repository: &Path) -> Result<PathBuf, String> {
    existing("CLI launcher", repository.join("packages/cli/bin/paseo"))
}

fn own_repository(executable: &Path) -> Result<PathBuf, String> {
    let bundle = std::env::var_os("RN_GPUI_BUNDLE").map(PathBuf::from);
    let found = bundle
        .iter()
        .map(PathBuf::as_path)
        .chain([executable])
        .find_map(repository);
    found.ok_or_else(|| {
        "The app is not packaged, and no Paseo repository is above its JavaScript bundle.".into()
    })
}

fn bundle_resources(executable: &Path) -> Option<PathBuf> {
    Some(paths::app_bundle(executable)?.join("Contents/Resources"))
}

fn packaged(resources: &Path) -> Result<Runtime, String> {
    let packages = resources.join(PACKAGED_PACKAGES);
    Ok(Runtime {
        node: existing("Bundled Node", resources.join(PACKAGED_NODE))?,
        server: existing("Bundled daemon runner", packages.join(SERVER_ENTRY))?,
        cli: existing("Bundled CLI entrypoint", packages.join(CLI_ENTRY))?,
        launcher: packaged_launcher(resources)?,
        packaged: true,
    })
}

const SERVER_ENTRY: &str = "server/dist/scripts/supervisor-entrypoint.js";
const CLI_ENTRY: &str = "cli/dist/index.js";

fn repository(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|folder| folder.join("packages/server/package.json").is_file())
        .map(Path::to_path_buf)
}

fn development(repository: &Path, environment: &Environment) -> Result<Runtime, String> {
    let packages = repository.join("packages");
    Ok(Runtime {
        node: find_program("node", environment)
            .ok_or("Node was not found on the PATH of the login shell.")?,
        server: existing("Daemon runner", packages.join(SERVER_ENTRY))?,
        cli: existing("CLI entrypoint", packages.join(CLI_ENTRY))?,
        launcher: development_launcher(repository)?,
        packaged: false,
    })
}

fn existing(label: &str, path: PathBuf) -> Result<PathBuf, String> {
    if path.is_file() {
        return Ok(path);
    }
    Err(format!("{label} not found at {}", path.display()))
}

pub fn find_program(name: &str, environment: &Environment) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    std::env::split_paths(environment.get("PATH")?)
        .map(|folder| folder.join(name))
        .find(|path| {
            path.metadata()
                .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
        })
}

impl Runtime {
    /// The version of the daemon this app starts, which is also the app's own.
    pub fn version(&self) -> Option<String> {
        let package = self.server.ancestors().nth(3)?.join("package.json");
        let package: Value = serde_json::from_slice(&std::fs::read(package).ok()?).ok()?;
        Some(package["version"].as_str()?.to_string())
    }

    /// Runs `entry` with Node, in the environment of the user's login shell.
    pub fn command(&self, entry: &Path) -> Command {
        let mut environment = login_shell::environment().clone();
        let mode = if self.packaged {
            "production"
        } else {
            "development"
        };
        environment.insert("PASEO_NODE_ENV".into(), mode.into());
        let mut command = Command::new(&self.node);
        if self.packaged {
            command.arg("--disable-warning=DEP0040");
        }
        command.arg(entry).env_clear().envs(environment);
        command
    }
}

#[derive(Debug, PartialEq)]
pub struct CliError {
    pub message: String,
    /// The JSON error a command prints when it fails with `--json`.
    pub error: Option<Value>,
}

impl CliError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            error: None,
        }
    }

    pub fn code(&self) -> Option<&str> {
        self.error.as_ref()?["code"].as_str()
    }
}

pub fn cli_text(arguments: &[&str]) -> Result<String, CliError> {
    let runtime = resolve().map_err(CliError::new)?;
    let mut command = runtime.command(&runtime.cli);
    command.args(arguments);
    run_cli(command, arguments, CLI_TIMEOUT)
}

pub fn cli_json(arguments: &[&str]) -> Result<Value, CliError> {
    parse_output(&cli_text(arguments)?).map_err(CliError::new)
}

/// Node can print a warning before the JSON.
fn parse_output(output: &str) -> Result<Value, String> {
    if output.is_empty() {
        return Err("CLI command did not produce JSON output.".into());
    }
    let start = output.find(['{', '[']).ok_or_else(|| {
        let start: String = output.chars().take(200).collect();
        format!("CLI command output contained no JSON. Output: {start}")
    })?;
    serde_json::from_str(&output[start..])
        .map_err(|error| format!("CLI command returned invalid JSON: {error}"))
}

fn run_cli(
    mut command: Command,
    arguments: &[&str],
    timeout: Duration,
) -> Result<String, CliError> {
    let arguments = arguments.join(" ");
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| CliError::new(error.to_string()))?;
    let stdout = read_in_background(child.stdout.take().expect("stdout is piped"));
    let stderr = read_in_background(child.stderr.take().expect("stderr is piped"));
    let Some(status) = wait(&mut child, timeout) else {
        end(child, Duration::from_secs(2));
        let message = format!(
            "CLI command timed out after {}ms: {arguments}",
            timeout.as_millis()
        );
        super::logs::write("warn", &format!("[desktop external-cli] {message}"));
        return Err(CliError::new(message));
    };
    let stdout = stdout.join().unwrap_or_default().trim().to_string();
    if status.success() {
        return Ok(stdout);
    }
    let stderr = stderr.join().unwrap_or_default().trim().to_string();
    let code = status
        .code()
        .map_or("null".to_string(), |code| code.to_string());
    let error = serde_json::from_str::<Value>(&stderr)
        .ok()
        .map(|mut printed| printed["error"].take())
        .filter(Value::is_object);
    super::logs::write(
        "warn",
        &format!("[desktop external-cli] {arguments} exited with {code}: {stderr}"),
    );
    let message = match (stderr.is_empty(), stdout.is_empty()) {
        (false, _) => stderr,
        (_, true) => format!("CLI command failed with exit code {code}"),
        (_, false) => {
            let start: String = stdout.chars().take(200).collect();
            format!("CLI command failed with exit code {code}\nstdout: {start}")
        }
    };
    Err(CliError { message, error })
}

/// Asks a program to end, and ends it when it does not within `grace`.
pub fn end(mut child: Child, grace: Duration) {
    // SAFETY: the child is not waited for yet, so the number still names it.
    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
    std::thread::spawn(move || {
        if wait(&mut child, grace).is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &Path, text: &str) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, PermissionsExt::from_mode(0o755)).unwrap();
    }

    #[test]
    fn a_packaged_app_runs_what_its_bundle_carries() {
        let folder = tempfile::tempdir().unwrap();
        let contents = folder.path().join("Paseo.app/Contents");
        let resources = bundle_resources(&contents.join("MacOS/paseo")).unwrap();
        assert_eq!(resources, contents.join("Resources"));
        let missing = packaged(&resources).err().unwrap();
        assert!(
            missing.starts_with("Bundled Node not found at "),
            "{missing}"
        );

        let packages = resources.join(PACKAGED_PACKAGES);
        file(&resources.join(PACKAGED_NODE), "");
        file(&packages.join(SERVER_ENTRY), "");
        file(
            &packages.join("server/package.json"),
            r#"{"version":"1.2.3"}"#,
        );
        file(&packages.join(CLI_ENTRY), "");
        file(&resources.join(PACKAGED_LAUNCHER), "");
        let runtime = packaged(&resources).unwrap();
        assert_eq!(runtime.version().unwrap(), "1.2.3");
        assert_eq!(runtime.launcher, resources.join("bin/paseo"));
    }

    #[test]
    fn a_development_build_runs_its_repository_with_the_nearest_node() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("repository");
        assert_eq!(bundle_resources(&root.join("target/release/paseo")), None);
        file(&root.join("packages/server/package.json"), "{}");
        file(&root.join("packages").join(SERVER_ENTRY), "");
        file(&root.join("packages").join(CLI_ENTRY), "");
        file(&root.join("packages/cli/bin/paseo"), "");
        assert_eq!(
            repository(&root.join(".artifacts/app.bundle")),
            Some(root.clone())
        );
        assert_eq!(repository(folder.path()), None);

        let mut environment = Environment::from([("PATH".into(), "/nowhere".into())]);
        assert!(development(&root, &environment).is_err());
        file(&folder.path().join("bin/node"), "");
        std::fs::create_dir_all(folder.path().join("folder/node")).unwrap();
        environment.insert(
            "PATH".into(),
            format!("{0}/folder:{0}/bin", folder.path().display()),
        );
        let runtime = development(&root, &environment).unwrap();
        assert_eq!(runtime.node, folder.path().join("bin/node"));
        assert!(!runtime.packaged);
    }

    fn shell(script: &str, timeout: Duration) -> Result<String, CliError> {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        run_cli(command, &["daemon", "status"], timeout)
    }

    #[test]
    fn json_is_found_behind_a_warning() {
        assert_eq!(parse_output("warning\n{\"a\":1}").unwrap()["a"], 1);
        assert!(parse_output("").is_err());
        assert!(parse_output("warning")
            .unwrap_err()
            .ends_with("Output: warning"));
    }

    #[test]
    fn a_failed_command_explains_itself() {
        let long = Duration::from_secs(10);
        assert_eq!(shell("echo ' running '", long).unwrap(), "running");
        assert_eq!(
            shell("exit 3", long).unwrap_err().message,
            "CLI command failed with exit code 3"
        );
        let refused = shell(r#"echo '{"error":{"code":"NOPE"}}' >&2; exit 1"#, long).unwrap_err();
        assert_eq!(refused.code(), Some("NOPE"));
        assert_eq!(
            shell("sleep 30", Duration::from_millis(100))
                .unwrap_err()
                .message,
            "CLI command timed out after 100ms: daemon status"
        );
    }
}
