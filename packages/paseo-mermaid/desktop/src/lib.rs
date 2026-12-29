//! Mermaid diagrams without a browser. The real Mermaid library runs on a page
//! of its own (`runtime.gen.js`) in a second JavaScript runtime, on a thread of
//! its own, and answers with shapes and lines of text. `PaseoMermaidView` draws
//! them at whatever scale it is shown.

mod drawing;
mod engine;
mod ink;
mod library;
mod module;
mod raster;
mod surface;
mod text;
mod view;

use std::sync::Arc;

use module::MermaidModule;
use view::MermaidView;

rn_gpui_module::include_specs!();

/// Called by the app's autolinked entry point.
pub fn rn_gpui_register() {
    react_native_gpui::register_app_init(Arc::new(|cx| {
        text::set_text_system(cx.text_system().clone());
    }));
    rn_gpui_module::register(native_mermaid_module::<MermaidModule>());
    react_native_gpui::host_component::register_component(paseo_mermaid_view_component::<
        MermaidView,
    >());
}
