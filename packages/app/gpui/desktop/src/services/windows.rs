//! The app's windows. Each runs the app's JavaScript for itself, and what a service keeps for one
//! is kept apart from the others by its `HostId`.

use super::commands::{optional_text, Commands};
use super::{
    app_info, attachments, launch, local_transport, logs, power, quit, recovery, storage, updates,
};
use objc2::rc::Retained;
use objc2_app_kit::NSWindow;
use react_native_gpui::{AppWindowOptions, ModuleError};
use rn_gpui_module::HostId;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

pub const COMMANDS: Commands = &[("open_new_window", |args| {
    let project = optional_text(args, "pendingOpenProjectPath").map(Into::into);
    let (answer, answered) = std::sync::mpsc::channel();
    react_native_gpui::post_to_main(Box::new(move |cx| {
        let _ = answer.send(open(project, |options| {
            react_native_gpui::open_app_window(cx, options)
        }));
    }));
    answered
        .recv()
        .map_err(|_| "The main thread did not answer".to_string())?
        .map(|()| Value::Null)
})];

/// Call this before the app starts.
pub fn install() {
    launch::prepare();
    // The item is one of `gpui/application-menu.ts`, whose window may have closed.
    react_native_gpui::register_menu_action("file:new-window", |cx| {
        let _ = open(None, |options| {
            react_native_gpui::open_app_window(cx, options)
        });
    });
    react_native_gpui::register_launch_handler(|cx, arguments| {
        let project = launch::project(&arguments).map(Into::into);
        let _ = open(project, |options| {
            react_native_gpui::open_app_window(cx, options)
        });
        // In front was the start that has ended, not this app.
        cx.activate(true);
    });
    react_native_gpui::register_host_closing_handler(|window| {
        quit::save(window);
        local_transport::forget(window);
    });
    react_native_gpui::register_host_ended_handler(ended);
}

/// Forgets what the services keep for a window whose JavaScript has ended.
fn ended(window: HostId) {
    quit::forget(window);
    local_transport::forget(window);
    storage::forget(window);
    attachments::forget(window);
    launch::forget(window);
    power::release_all(window);
    recovery::forget(window);
    updates::forget(window);
    names().remove(&window);
}

fn open(
    project: Option<String>,
    open_window: impl FnOnce(AppWindowOptions) -> Result<u32, ModuleError>,
) -> Result<(), String> {
    launch::with_project(project, || {
        open_window(AppWindowOptions::default()).map(|window| HostId::of_tag(window as i32))
    })
    .map_err(|error| {
        let message = format!("Could not open a window: {}", error.message);
        logs::write("error", &format!("[window] {message}"));
        message
    })
}

/// Runs `work` on the main thread with the AppKit window of `window`, if there is one.
pub fn with_native(window: HostId, work: impl FnOnce(Option<Retained<NSWindow>>) + Send + 'static) {
    react_native_gpui::post_to_main(Box::new(move |cx| {
        let native = react_native_gpui::native_app_window(cx, window);
        // SAFETY: on the main thread the pointer is to a live window, which this keeps.
        let native = native.and_then(|native| unsafe { Retained::retain(native.cast()) });
        // Not here: AppKit calls the app back, which is busy until this returns.
        cx.spawn(async move |_| work(native)).detach();
    }));
}

/// A window's number, counted from the start of the app, and its random id.
struct Name {
    number: u32,
    id: String,
}

fn names() -> std::sync::MutexGuard<'static, BTreeMap<HostId, Name>> {
    static NAMES: Mutex<BTreeMap<HostId, Name>> = Mutex::new(BTreeMap::new());
    NAMES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What Electron's preload script tells the app: about the computer, and what agents call this
/// window when it offers them its browser.
pub fn describe(window: HostId) -> Value {
    static SESSION: OnceLock<String> = OnceLock::new();
    static LAST: AtomicU32 = AtomicU32::new(0);
    let session = SESSION.get_or_init(|| {
        let [a, b, c] = app_info::random();
        format!("{a:02X}{b:02X}{c:02X}")
    });
    let mut names = names();
    let Name { number, id } = names.entry(window).or_insert_with(|| Name {
        number: LAST.fetch_add(1, Ordering::Relaxed) + 1,
        id: app_info::uuid(),
    });
    let mut description = app_info::host();
    let computer = description["deviceName"].as_str().unwrap_or_default();
    let label = format!("{computer} · Window {number} ({session})");
    description["browserHostLabel"] = label.into();
    description["browserHostInstanceId"] = id.clone().into();
    description
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_have_numbers_and_ids_of_their_own() {
        let [first, second] = [(); 2].map(|()| HostId::reserve().unwrap());
        let label = |window| {
            let description = describe(window);
            let label = description["browserHostLabel"].as_str().unwrap();
            label.rsplit_once(" · ").unwrap().1.to_string()
        };
        let (one, two) = (label(first), label(second));
        assert_eq!(one.len(), "Window 1 (A1B2C3)".len());
        assert_eq!(one.replace("Window 1", "Window 2"), two);
        // Loading again does not make it another window.
        assert_eq!(describe(first), describe(first));
        assert_ne!(
            describe(first)["browserHostInstanceId"],
            describe(second)["browserHostInstanceId"]
        );
        ended(second);
        assert_eq!(label(second), one.replace("Window 1", "Window 3"));
    }
}
