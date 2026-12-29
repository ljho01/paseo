//! The part of a code editor that shows: text, line numbers, selection, cursor
//! and scrollbars, and what the user does with keys, mouse and input methods.
//! JS holds the editor's state and decides what all of that does.
//!
//! The two meet at a number. JS opens a document and changes it through the
//! `NativeCodeEditor` TurboModule; a `PaseoCodeEditor` view shows it.

mod composition;
mod document;
mod event;
mod glide;
mod keys;
mod layout;
mod menu;
mod module;
mod painter;
mod registry;
mod rope;
mod scrollbar;
mod surface;
mod text;
mod view;

use std::sync::Arc;

use menu::EditorMenu;
use module::CodeEditorModule;
use view::EditorView;

rn_gpui_module::include_specs!();

/// Called by the app's autolinked entry point.
pub fn rn_gpui_register() {
    react_native_gpui::register_app_init(Arc::new(|cx| {
        text::set_text_system(cx.text_system().clone());
    }));
    react_native_gpui::register_host_ended_handler(registry::forget);
    rn_gpui_module::register(native_code_editor_module::<CodeEditorModule>());
    react_native_gpui::host_component::register_component(
        paseo_code_editor_component::<EditorView>(),
    );
    react_native_gpui::extensions::register_component_renderer(
        "PaseoCodeEditor",
        Arc::new(EditorMenu),
    );
}
