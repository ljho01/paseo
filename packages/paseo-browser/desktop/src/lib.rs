//! The pages of the built-in browser: the `NativePaseoBrowser` TurboModule owns
//! them, and `PaseoBrowserPageView` shows one.
//!
//! A page is a `WKWebView` that lives until JS closes it. The two meet only at a
//! browser id, in either order: a view can mount before its page is opened, and
//! a page keeps running while no view shows it.

#[cfg(target_os = "macos")]
mod automation;
#[cfg(target_os = "macos")]
mod http;
#[cfg(target_os = "macos")]
mod loopback;
mod module;
mod policy;
#[cfg(target_os = "macos")]
mod proxy;
mod view;

#[cfg(target_os = "macos")]
#[path = "mac/mod.rs"]
mod pages;
#[cfg(not(target_os = "macos"))]
#[path = "unsupported.rs"]
mod pages;

use rn_gpui_module::HostId;

#[cfg(target_os = "macos")]
pub use pages::fill::{fill_partitions, Contents, Cookie, SameSite, Site};

rn_gpui_module::include_specs!();

/// A page: the window it belongs to, and what JS calls it there. A browser tab
/// that several windows show has a page in each.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PageId {
    pub window: HostId,
    pub browser: String,
}

/// Called by the app's autolinked entry point.
pub fn rn_gpui_register() {
    #[cfg(target_os = "macos")]
    react_native_gpui::register_app_init(std::sync::Arc::new(pages::install));
    react_native_gpui::register_host_ended_handler(|window| {
        pages::forget(window);
        #[cfg(target_os = "macos")]
        proxy::forget(window);
    });
    rn_gpui_module::register(native_paseo_browser_module::<module::BrowserModule>());
    rn_gpui_module::register(native_paseo_browser_proxy_module::<module::ProxyModule>());
    react_native_gpui::host_component::register_component(paseo_browser_page_view_component::<
        view::PageView,
    >());
}
