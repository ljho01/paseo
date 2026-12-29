//! The GPUI host for `paseo-ghostty-vt`: the `NativeGhosttyTerminal` TurboModule
//! feeds terminals off the JS thread, and `PaseoGhosttyTerminalView` shows one.
//!
//! The two meet only at a session id, in either order: a view can mount before
//! its session is created and stays attached across a destroy and create.

mod composition;
mod controller;
mod input;
mod links;
mod menu;
mod module;
mod painter;
mod screen;
mod scrollbar;
mod session;
mod surface;
mod view;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use rn_gpui_module::HostId;

use menu::TerminalMenu;
use module::GhosttyTerminalModule;
use session::SessionRegistry;
use view::TerminalView;

rn_gpui_module::include_specs!();

/// The sessions of each window, whose JS names them for itself.
static REGISTRIES: Mutex<BTreeMap<HostId, Arc<SessionRegistry>>> = Mutex::new(BTreeMap::new());

/// The sessions that the registered module and views of a window share. JS is
/// the only way to change them, so that it hears about every input mode change.
fn shared_registry(window: HostId) -> Arc<SessionRegistry> {
    let mut registries = REGISTRIES.lock().unwrap_or_else(PoisonError::into_inner);
    registries.entry(window).or_default().clone()
}

/// The window has closed, and its JS with it.
fn forget_registry(window: HostId) {
    let mut registries = REGISTRIES.lock().unwrap_or_else(PoisonError::into_inner);
    registries.remove(&window);
}

/// Called by the app's autolinked entry point.
pub fn rn_gpui_register() {
    react_native_gpui::register_host_ended_handler(forget_registry);
    rn_gpui_module::register(native_ghostty_terminal_module::<GhosttyTerminalModule>());
    react_native_gpui::host_component::register_component(paseo_ghostty_terminal_view_component::<
        TerminalView,
    >());
    react_native_gpui::extensions::register_component_renderer(
        "PaseoGhosttyTerminalView",
        Arc::new(TerminalMenu),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_has_sessions_of_its_own() {
        let first = shared_registry(HostId::FIRST);
        let second = HostId::from_index(1).expect("the host after the first");
        let other = shared_registry(second);
        session::tests::create(&first, "terminal#1");

        assert!(shared_registry(HostId::FIRST).get("terminal#1").is_some());
        assert!(other.get("terminal#1").is_none());

        forget_registry(second);
        assert!(!Arc::ptr_eq(&other, &shared_registry(second)));
    }
}
