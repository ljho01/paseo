//! Other systems have no page engine yet. JS does not offer the browser there.

use react_native_gpui::native_surface::{NativeViewHandle, Result};
use rn_gpui_module::{HostId, ModuleError};

use crate::{
    CaptureRect, ClipboardContent, NativePaseoBrowserEvents, PageDialog, PageId, PagePicture,
    PagePointer, PageResponse, PageState,
};

type Done<T> = std::result::Result<T, ModuleError>;

fn closed<T>() -> Done<T> {
    Err(ModuleError::new("The page is closed"))
}

pub fn connect(_events: NativePaseoBrowserEvents) {}
pub fn forget(_window: HostId) {}
pub fn open(_id: &PageId, _partition: &str, _url: &str) {}
pub fn open_document(_id: &PageId, _html: &str) {}
pub fn open_file(_id: &PageId, _url: &str) {}
pub fn open_frame(_id: &PageId, _html: &str, _scrolls: bool) {}
pub fn post_to_frame(_id: &PageId, _json: &str) {}
pub fn close(_id: &PageId) {}
pub fn go_back(_id: &PageId) {}
pub fn go_forward(_id: &PageId) {}
pub fn reload(_id: &PageId, _ignore_cache: bool) {}
pub fn stop(_id: &PageId) {}
pub fn command_popup(_command: &str) -> bool {
    false
}
pub fn set_zoom_factor(_factor: f64) {}
pub fn focus(_id: &PageId) -> bool {
    false
}
pub fn open_inspector(_id: &PageId) -> bool {
    false
}
pub fn set_shortcut_prefixes(_prefixes: &str) {}
pub fn copy_to_clipboard(_content: &ClipboardContent) -> bool {
    false
}
pub async fn evaluate(_id: &PageId, _code: &str) -> Done<Option<String>> {
    Ok(None)
}
pub async fn capture(_id: &PageId, _rect: CaptureRect) -> Done<Option<String>> {
    Ok(None)
}
pub async fn clear_partitions(_partitions: Vec<String>) {}
pub async fn remove_partitions(_partitions: Vec<String>) -> Done<()> {
    Ok(())
}
pub fn state(_id: &PageId) -> Option<PageState> {
    None
}
pub async fn navigate(_id: &PageId, _url: &str) -> Done<()> {
    closed()
}
pub async fn evaluate_expression(_id: &PageId, _expression: &str) -> Done<Option<String>> {
    closed()
}
pub fn begin_command(_id: &PageId) -> Done<f64> {
    closed()
}
pub fn end_command(_id: &PageId, _first: f64) -> Vec<PageDialog> {
    Vec::new()
}
pub async fn emulate_focus(_id: &PageId) -> Done<()> {
    closed()
}
pub async fn send_pointer(_id: &PageId, _input: PagePointer) -> Done<()> {
    closed()
}
pub async fn press_key(_id: &PageId, _key: &str, _text: &str) -> Done<()> {
    closed()
}
pub async fn insert_text(_id: &PageId, _text: &str) -> Done<()> {
    closed()
}
pub async fn choose_files(_id: &PageId, _expression: &str, _files: Vec<String>) -> Done<()> {
    closed()
}
pub fn resize(_id: &PageId, _width: f64, _height: f64) {}
pub async fn take_picture(_id: &PageId, _full_page: bool) -> Done<Option<PagePicture>> {
    closed()
}
pub fn responses(_id: &PageId) -> Vec<PageResponse> {
    Vec::new()
}

pub fn observe_console(_id: &PageId) -> Done<()> {
    closed()
}
pub async fn bind_partition(_window: HostId, _partition: &str, _port: u16) -> Done<()> {
    closed()
}
pub fn create_view(_id: &PageId) -> Result<NativeViewHandle> {
    Ok(NativeViewHandle::composited())
}
pub fn show_in(_view: NativeViewHandle, _id: &PageId) {}
