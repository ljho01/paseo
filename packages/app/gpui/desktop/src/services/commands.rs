//! The desktop commands JavaScript runs by name, with the names, arguments and results of the
//! Electron shell's `invoke`.
//!
//! A service lists its commands in a `COMMANDS` table and joins [`SERVICES`]. A handler may block:
//! each command runs on a thread of its own.

use futures::channel::oneshot;
use rn_gpui_module::HostId;
use serde_json::Value;
use std::cell::Cell;

pub type Handler = fn(&Value) -> Result<Value, String>;
pub type Commands = &'static [(&'static str, Handler)];

const SERVICES: &[Commands] = &[
    #[cfg(target_os = "macos")]
    super::app_info::COMMANDS,
    super::attachments::COMMANDS,
    #[cfg(target_os = "macos")]
    super::daemon::COMMANDS,
    #[cfg(target_os = "macos")]
    super::dialogs::COMMANDS,
    #[cfg(target_os = "macos")]
    super::dock::COMMANDS,
    #[cfg(target_os = "macos")]
    super::editors::COMMANDS,
    #[cfg(target_os = "macos")]
    super::idle::COMMANDS,
    #[cfg(target_os = "macos")]
    super::integrations::COMMANDS,
    #[cfg(target_os = "macos")]
    super::launch::COMMANDS,
    #[cfg(target_os = "macos")]
    super::local_transport::COMMANDS,
    super::logs::COMMANDS,
    #[cfg(target_os = "macos")]
    super::power::COMMANDS,
    super::protocols::COMMANDS,
    super::settings::COMMANDS,
    super::skill_selection::COMMANDS,
    #[cfg(target_os = "macos")]
    super::updates::COMMANDS,
    #[cfg(target_os = "macos")]
    super::windows::COMMANDS,
];

thread_local! {
    static CALLER: Cell<HostId> = const { Cell::new(HostId::FIRST) };
}

/// The window whose JavaScript runs the command. For the thread of a handler only.
pub fn caller() -> HostId {
    CALLER.get()
}

fn find(command: &str) -> Option<Handler> {
    SERVICES
        .iter()
        .flat_map(|commands| commands.iter())
        .find(|(name, _)| *name == command)
        .map(|(_, handler)| *handler)
}

/// Runs `command` for the window `caller`, with JSON arguments, and answers with JSON.
pub async fn run(caller: HostId, command: String, args: String) -> Result<String, String> {
    let handler = find(&command).ok_or_else(|| format!("Unknown desktop command: {command}"))?;
    let args: Value = serde_json::from_str(&args).map_err(|error| error.to_string())?;
    let (sender, receiver) = oneshot::channel();
    std::thread::Builder::new()
        .name(format!("command {command}"))
        .spawn(move || {
            CALLER.set(caller);
            let _ = sender.send(handler(&args));
        })
        .map_err(|error| error.to_string())?;
    let result = receiver
        .await
        .map_err(|_| format!("Desktop command failed: {command}"))??;
    serde_json::to_string(&result).map_err(|error| error.to_string())
}

/// Runs `job` on the main thread, which AppKit needs, and waits for its answer. For handlers only:
/// they never run on the main thread.
#[cfg(target_os = "macos")]
pub fn on_main<T: Send + 'static>(
    job: impl FnOnce(std::sync::mpsc::Sender<T>) + Send + 'static,
) -> Result<T, String> {
    let (sender, receiver) = std::sync::mpsc::channel();
    rn_gpui_module::spawn_main(Box::new(move || Box::pin(async move { job(sender) })));
    receiver
        .recv()
        .map_err(|_| "The main thread did not answer".to_string())
}

/// A required, non-empty string argument.
pub fn text<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    optional_text(args, name).ok_or_else(|| format!("Missing argument: {name}"))
}

pub fn optional_text<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args[name]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_unknown_commands_are_refused() {
        let mut names: Vec<_> = SERVICES
            .iter()
            .flat_map(|commands| commands.iter().map(|(name, _)| *name))
            .collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count);
        assert_eq!(
            futures::executor::block_on(run(
                HostId::FIRST,
                "run_local_daemon_update".into(),
                "{}".into()
            )),
            Err("Unknown desktop command: run_local_daemon_update".into())
        );
    }
}
