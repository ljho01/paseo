//! Paints a diff that JS laid out: `PaseoDiffView` draws the lines as one
//! element, and the `NativeDiffText` TurboModule measures text for the layout
//! with the same fonts.

mod drawing;
mod module;
mod painter;
mod surface;
mod text;
mod view;

use std::sync::Arc;

use module::DiffTextModule;
use view::DiffView;

rn_gpui_module::include_specs!();

/// Called by the app's autolinked entry point.
pub fn rn_gpui_register() {
    react_native_gpui::register_app_init(Arc::new(|cx| {
        text::set_text_system(cx.text_system().clone());
    }));
    rn_gpui_module::register(native_diff_text_module::<DiffTextModule>());
    react_native_gpui::host_component::register_component(paseo_diff_view_component::<DiffView>());
}
