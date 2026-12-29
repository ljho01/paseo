//! What a start of the program asks for: a folder to open as a project, or a command of the CLI.
//! The rules are the ones of `open-project-routing.ts` and `desktop-startup.ts` in the Electron
//! shell. `paseo:` links arrive through React Native's `Linking`.

use super::commands::{caller, Commands};
use super::{daemon_runtime, logs, paths};
use rn_gpui_module::HostId;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

pub const COMMANDS: Commands = &[
    // Once per window, so that it does not open the project again when it loads again.
    ("take_launch", |_| {
        let taken = launches().insert(caller(), Launch::Taken);
        Ok(match taken {
            Some(Launch::Taken) => Value::Null,
            Some(Launch::Waiting(project)) => json!({ "project": project }),
            None => json!({ "project": null }),
        })
    }),
];

enum Launch {
    /// The project that the window has to open.
    Waiting(Option<String>),
    Taken,
}

static LAUNCHES: Mutex<BTreeMap<HostId, Launch>> = Mutex::new(BTreeMap::new());

fn launches() -> MutexGuard<'static, BTreeMap<HostId, Launch>> {
    LAUNCHES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The app's first window opens the project this process was started with.
pub fn prepare() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let project = project(&arguments).map(str::to_string);
    launches().insert(HostId::FIRST, Launch::Waiting(project));
}

/// Opens a window that has to open `project`. Its JavaScript, which starts before `open` returns,
/// has to wait until this knows which window it is.
pub fn with_project<E>(
    project: Option<String>,
    open: impl FnOnce() -> Result<Option<HostId>, E>,
) -> Result<(), E> {
    let mut launches = launches();
    if let Some(window) = open()? {
        launches.insert(window, Launch::Waiting(project));
    }
    Ok(())
}

/// The window has closed.
pub fn forget(window: HostId) {
    launches().remove(&window);
}

/// The bundle to start this app from. LaunchServices gives the new process the app's own identity:
/// its Dock icon and the permissions the user gave it. It does not pass the environment on, so an
/// app that has its files elsewhere starts from its program, like a development build.
pub fn bundle_to_open(executable: &Path) -> Option<&Path> {
    paths::app_bundle(executable).filter(|_| !paths::has_own_root())
}

/// The program and the arguments that start the app in `bundle`.
pub fn start_command(bundle: &Path) -> Vec<OsString> {
    if !paths::has_own_root() {
        return vec!["/usr/bin/open".into(), "-n".into(), bundle.into()];
    }
    let mut arguments = std::env::args_os();
    let executable = arguments.next().map(std::path::PathBuf::from);
    let name = executable.as_deref().and_then(Path::file_name);
    let program = bundle.join("Contents/MacOS").join(name.unwrap_or_default());
    std::iter::once(program.into()).chain(arguments).collect()
}

/// Finder used to add an argument with its own number for the process.
fn is_finders(argument: &str) -> bool {
    argument.starts_with("-psn_")
}

/// The project of a launch: switches and then one folder that exists, by its full path.
pub fn project(arguments: &[String]) -> Option<&str> {
    let mut arguments = arguments.iter().filter(|argument| !is_finders(argument));
    let folder = arguments.next_back()?;
    let only_switches = arguments.all(|argument| argument.starts_with('-'));
    let exists = folder.starts_with('/') && Path::new(folder).is_dir();
    (only_switches && exists).then_some(folder)
}

/// Whether the arguments are for the CLI. What AppKit reads, such as `-AppleLanguages (ko)`, is not.
fn is_for_cli(arguments: &[String]) -> bool {
    let Some(first) = arguments.iter().find(|argument| !is_finders(argument)) else {
        return false;
    };
    let is_appkits = first
        .strip_prefix('-')
        .is_some_and(|name| name.starts_with(char::is_uppercase));
    let is_link = |argument: &String| argument.to_ascii_lowercase().starts_with("paseo:");
    !is_appkits && project(arguments).is_none() && !arguments.iter().any(is_link)
}

/// Becomes the CLI when the program was started with a command for it.
pub fn run_cli_if_asked() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if !is_for_cli(&arguments) {
        return;
    }
    let error = match daemon_runtime::launcher() {
        Ok(launcher) => std::process::Command::new(launcher)
            .args(arguments.iter().filter(|argument| !is_finders(argument)))
            .exec()
            .to_string(),
        Err(error) => error,
    };
    logs::write("error", &format!("[launch] failed to run the CLI: {error}"));
    eprintln!("{error}");
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(arguments: &[&str]) -> Vec<String> {
        arguments.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_project_is_switches_and_then_one_folder() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("file");
        std::fs::write(&file, "").unwrap();
        let folder = folder.path().to_str().unwrap();
        let of = |arguments: &[&str]| project(&list(arguments)).map(str::to_string);
        for arguments in [
            &[folder][..],
            &["--open-project", folder],
            &["-psn_0_1", folder],
            &[folder, "-psn_0_1"],
        ] {
            assert_eq!(of(arguments).as_deref(), Some(folder), "{arguments:?}");
        }
        for arguments in [
            &[][..],
            &["--open-project"],
            &["."],
            &["/no/such/folder"],
            &[file.to_str().unwrap()],
            &["ls", folder],
            &[folder, "--verbose"],
        ] {
            assert_eq!(of(arguments), None, "{arguments:?}");
        }
    }

    #[test]
    fn other_arguments_are_for_the_cli() {
        for arguments in [
            &["ls"][..],
            &["--version"],
            &["-h"],
            &["-psn_0_1", "status"],
        ] {
            assert!(is_for_cli(&list(arguments)), "{arguments:?}");
        }
        for arguments in [
            &[][..],
            &["-psn_0_1"],
            &["-AppleInterfaceStyle", "Dark"],
            &["/"],
            &["paseo://settings"],
            &["PASEO://unknown"],
        ] {
            assert!(!is_for_cli(&list(arguments)), "{arguments:?}");
        }
    }
}
