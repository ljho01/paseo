//! Pages on macOS, as `WKWebView`s. All but `connect` runs on the main thread.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard, PoisonError};

use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeString};
use objc2_foundation::{ns_string, NSArray, NSData, NSError, NSString};
use react_native_gpui::native_surface::{NativeViewHandle, Result as ViewResult};
use rn_gpui_module::{HostId, ModuleError};

use crate::policy::{self, LoadError};
use crate::{
    CaptureRect, ClipboardContent, NativePaseoBrowserEvents, PageDialog, PageId, PagePicture,
    PagePointer, PageResponse, PageState,
};

mod appearance;
mod automation;
mod console;
mod dialogs;
mod download;
mod features;
pub mod fill;
mod frame;
mod guest;
mod icon;
mod image;
mod menu;
mod page;
mod remote;
mod stand_in;
mod store;
mod web_view;

pub use frame::install;
use page::{Document, Page};

thread_local! {
    static PAGES: RefCell<HashMap<PageId, Retained<Page>>> = RefCell::default();
    static PREFIXES: RefCell<String> = RefCell::new("[]".to_string());
    static ZOOM_FACTOR: Cell<f64> = const { Cell::new(1.0) };
}

/// What each window hears through. The JS thread makes the module, so this is not of the main one.
static EVENTS: Mutex<BTreeMap<HostId, NativePaseoBrowserEvents>> = Mutex::new(BTreeMap::new());

fn events() -> MutexGuard<'static, BTreeMap<HostId, NativePaseoBrowserEvents>> {
    EVENTS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn main_thread() -> MainThreadMarker {
    MainThreadMarker::new().expect("pages are on the main thread")
}

/// The page with this id. Nothing stays borrowed: AppKit and WebKit call back
/// into this module from almost every call to them.
fn page(id: &PageId) -> Option<Retained<Page>> {
    PAGES.with_borrow(|pages| pages.get(id).cloned())
}

fn all_pages() -> Vec<Retained<Page>> {
    PAGES.with_borrow(|pages| pages.values().cloned().collect())
}

fn pages_in(window: HostId) -> Vec<Retained<Page>> {
    let mut pages = all_pages();
    pages.retain(|page| page.id().window == window);
    pages
}

/// Sends an event about `page` to its window.
fn emit(page: &PageId, send: impl FnOnce(&NativePaseoBrowserEvents, String)) {
    if let Some(events) = events().get(&page.window) {
        send(events, page.browser.clone());
    }
}

fn prefixes() -> String {
    PREFIXES.with_borrow(Clone::clone)
}

/// A reload of the JS makes a new module, which hears of the pages from then on.
/// The commands that the old one ran do not end.
pub fn connect(sender: NativePaseoBrowserEvents) {
    let window = sender.host();
    events().insert(window, sender);
    rn_gpui_module::spawn_main(Box::new(move || {
        Box::pin(async move {
            for page in pages_in(window) {
                page.commands().forget();
                frame::sync_parked(&page);
            }
            remote::let_go(window, main_thread());
        })
    }));
}

/// Closes the pages of a window that has closed.
pub fn forget(window: HostId) {
    events().remove(&window);
    for page in pages_in(window) {
        close(page.id());
    }
    remote::let_go(window, main_thread());
}

pub fn open(id: &PageId, partition: &str, url: &str) {
    let mtm = main_thread();
    if let Some(page) = page(id) {
        if page.partition() == partition {
            // A retained tab may have acquired another host since the last open.
            frame::place(&page);
            page.report();
            page.report_icon();
            return;
        }
        close(id);
    }
    if !remote::can_open(partition) {
        return;
    }
    frame::find_window(id.window);
    let page = Page::new(id, partition, mtm);
    PAGES.with_borrow_mut(|pages| pages.insert(id.clone(), page.clone()));
    frame::place(&page);
    let url = if url.is_empty() { "about:blank" } else { url };
    let (id, first) = (id.clone(), url.to_string());
    fill::before_load(partition, url, mtm, move || {
        // By then the page may be closed or have gone somewhere else.
        // SAFETY: a plain getter on the main thread.
        let page = self::page(&id).filter(|page| unsafe { page.web_view().URL() }.is_none());
        if let Some(page) = page {
            page.load(&first);
        }
    });
}

pub fn open_document(id: &PageId, html: &str) {
    document_page(id, true).show_document(Document::Html(html.to_string()));
}

pub fn open_file(id: &PageId, url: &str) {
    document_page(id, false).show_document(Document::File(url.to_string()));
}

pub fn open_frame(id: &PageId, html: &str, scrolls: bool) {
    let page = document_page(id, true);
    page.set_frame_scrolls(scrolls);
    page.show_document(Document::Frame(html.to_string()));
}

pub fn post_to_frame(id: &PageId, json: &str) {
    if let Some(page) = page(id) {
        page.post_to_frame(json);
    }
}

/// The page with this id, which is there for documents and nothing else.
fn document_page(id: &PageId, runs_scripts: bool) -> Retained<Page> {
    page(id).unwrap_or_else(|| {
        frame::find_window(id.window);
        let page = Page::for_document(id, runs_scripts, main_thread());
        PAGES.with_borrow_mut(|pages| pages.insert(id.clone(), page.clone()));
        frame::place(&page);
        page
    })
}

pub fn close(id: &PageId) {
    let page = PAGES.with_borrow_mut(|pages| pages.remove(id));
    if let Some(page) = page {
        page.close();
    }
}

pub fn go_back(id: &PageId) {
    if let Some(page) = page(id) {
        // SAFETY: a plain call on the main thread.
        unsafe { page.web_view().goBack() };
    }
}

pub fn go_forward(id: &PageId) {
    if let Some(page) = page(id) {
        // SAFETY: a plain call on the main thread.
        unsafe { page.web_view().goForward() };
    }
}

pub fn reload(id: &PageId, ignore_cache: bool) {
    if let Some(page) = page(id) {
        page.web_view().reload_page(ignore_cache);
    }
}

pub fn stop(id: &PageId) {
    if let Some(page) = page(id) {
        page.stop();
    }
}

/// Does what the View menu says to the popup that has the keyboard, and answers
/// whether one has it.
pub fn command_popup(command: &str) -> bool {
    let popup = all_pages().iter().find_map(|page| page.active_popup());
    popup.is_some_and(|popup| popup.web_view().command_popup(command))
}

pub fn set_zoom_factor(factor: f64) {
    ZOOM_FACTOR.set(factor);
    for page in all_pages() {
        // SAFETY: a plain setter on the main thread.
        unsafe { page.web_view().setPageZoom(factor) };
    }
}

pub fn focus(id: &PageId) -> bool {
    page(id).is_some_and(|page| frame::focus(page.web_view()))
}

pub fn open_inspector(id: &PageId) -> bool {
    page(id).is_some_and(|page| page.web_view().open_inspector())
}

pub fn set_shortcut_prefixes(prefixes: &str) {
    if PREFIXES.with_borrow(|current| current == prefixes) {
        return;
    }
    PREFIXES.set(prefixes.to_string());
    for page in all_pages() {
        page.set_prefixes(prefixes);
    }
}

pub async fn evaluate(id: &PageId, code: &str) -> Result<Option<String>, ModuleError> {
    let page = page(id).ok_or_else(|| ModuleError::new("The page is closed"))?;
    page.evaluate(code).await.map_err(ModuleError::new)
}

pub async fn capture(id: &PageId, rect: CaptureRect) -> Result<Option<String>, ModuleError> {
    let page = page(id).ok_or_else(|| ModuleError::new("The page is closed"))?;
    image::capture(page.web_view(), rect)
        .await
        .map_err(ModuleError::new)
}

fn open_page(id: &PageId) -> Result<Retained<Page>, ModuleError> {
    page(id).ok_or_else(|| ModuleError::new("The page is closed"))
}

pub fn state(id: &PageId) -> Option<PageState> {
    page(id).map(|page| page.state())
}

pub async fn navigate(id: &PageId, url: &str) -> Result<(), ModuleError> {
    let page = open_page(id)?;
    page.navigate(url).await.map_err(ModuleError::new)
}

pub async fn evaluate_expression(id: &PageId, code: &str) -> Result<Option<String>, ModuleError> {
    let page = open_page(id)?;
    page.evaluate_expression(code)
        .await
        .map_err(ModuleError::new)
}

pub fn begin_command(id: &PageId) -> Result<f64, ModuleError> {
    let page = open_page(id)?;
    let first = page.commands().begin();
    frame::sync_parked(&page);
    Ok(first)
}

pub fn end_command(id: &PageId, first: f64) -> Vec<PageDialog> {
    page(id).map_or_else(Vec::new, |page| {
        let dialogs = page.commands().end(first);
        frame::sync_parked(&page);
        dialogs
    })
}

pub async fn emulate_focus(id: &PageId) -> Result<(), ModuleError> {
    let page = open_page(id)?;
    automation::focus(&page).await;
    Ok(())
}

pub async fn send_pointer(id: &PageId, input: PagePointer) -> Result<(), ModuleError> {
    let page = open_page(id)?;
    automation::pointer(&page, input)
        .await
        .map_err(ModuleError::new)
}

pub async fn press_key(id: &PageId, key: &str, text: &str) -> Result<(), ModuleError> {
    let page = open_page(id)?;
    automation::press(&page, key, text).await;
    Ok(())
}

pub async fn insert_text(id: &PageId, text: &str) -> Result<(), ModuleError> {
    let page = open_page(id)?;
    automation::insert(&page, text).await;
    Ok(())
}

pub async fn choose_files(
    id: &PageId,
    expression: &str,
    files: Vec<String>,
) -> Result<(), ModuleError> {
    let page = open_page(id)?;
    automation::choose_files(&page, expression, files)
        .await
        .map_err(ModuleError::new)
}

pub fn resize(id: &PageId, width: f64, height: f64) {
    if let Some(page) = page(id) {
        frame::resize(&page, objc2_foundation::NSSize::new(width, height));
    }
}

pub async fn take_picture(
    id: &PageId,
    full_page: bool,
) -> Result<Option<PagePicture>, ModuleError> {
    let page = open_page(id)?;
    automation::picture(&page, full_page)
        .await
        .map_err(ModuleError::new)
}

pub fn responses(id: &PageId) -> Vec<PageResponse> {
    page(id).map_or_else(Vec::new, |page| page.responses())
}

pub fn observe_console(id: &PageId) -> Result<(), ModuleError> {
    open_page(id)?.observe_console();
    Ok(())
}

pub fn copy_to_clipboard(content: &ClipboardContent) -> bool {
    let png = content
        .image_data_url
        .as_deref()
        .and_then(image::png_of_data_url);
    if png.is_none() && content.text.is_none() {
        return false;
    }
    // SAFETY: plain calls on the main thread with live objects.
    unsafe {
        let mut types: Vec<&NSString> = Vec::new();
        if content.text.is_some() {
            types.push(NSPasteboardTypeString);
        }
        if png.is_some() {
            types.push(NSPasteboardTypePNG);
        }
        let pasteboard = NSPasteboard::generalPasteboard();
        pasteboard.clearContents();
        pasteboard.declareTypes_owner(&NSArray::from_slice(&types), None);
        let text = content.text.as_deref().is_none_or(|text| {
            pasteboard.setString_forType(&NSString::from_str(text), NSPasteboardTypeString)
        });
        let image = png.is_none_or(|png| {
            pasteboard.setData_forType(Some(&NSData::from_vec(png)), NSPasteboardTypePNG)
        });
        text && image
    }
}

fn pages_of(partitions: &[String]) -> Vec<Retained<Page>> {
    PAGES.with_borrow(|pages| {
        let used = |page: &&Retained<Page>| partitions.iter().any(|name| name == page.partition());
        pages.values().filter(used).cloned().collect()
    })
}

pub async fn bind_partition(window: HostId, partition: &str, port: u16) -> Result<(), ModuleError> {
    remote::bind(window, partition, port, main_thread())
        .await
        .map_err(ModuleError::new)
}

pub async fn clear_partitions(partitions: Vec<String>) {
    for partition in &partitions {
        store::clear(partition, main_thread()).await;
    }
    for page in pages_of(&partitions) {
        page.web_view().reload_page(true);
    }
}

pub async fn remove_partitions(partitions: Vec<String>) -> Result<(), ModuleError> {
    for page in pages_of(&partitions) {
        close(page.id());
    }
    for partition in &partitions {
        remote::forget(partition);
        store::remove(partition, main_thread())
            .await
            .map_err(ModuleError::new)?;
    }
    Ok(())
}

pub fn create_view(id: &PageId) -> ViewResult<NativeViewHandle> {
    let frame = frame::PageFrame::new(id, main_thread());
    // SAFETY: the pointer is a view with a reference of its own.
    Ok(unsafe { NativeViewHandle::from_owned_nsview(Retained::into_raw(frame).cast()) })
}

pub fn show_in(view: NativeViewHandle, id: &PageId) {
    // SAFETY: `create_view` made the view, and the surface keeps it alive.
    let frame = unsafe { view.as_nsview().cast::<frame::PageFrame>().as_ref() };
    if let Some(frame) = frame {
        frame.show(id);
    }
}

/// What a page that asks for a new window gets, if not a window of its own.
fn request_tab(source: &PageId, url: String) {
    emit(source, |events, browser_id| {
        events.on_new_tab_request(crate::PageUrl { browser_id, url })
    });
}

/// Why a load failed, or `None` when nothing went wrong for the user: the load was
/// stopped, or the policy refused it. `is_remote` is whether the page is on the
/// network of a remote host, and `has_page` whether the page had begun to arrive.
fn load_error(error: &NSError, is_remote: bool, has_page: bool) -> Option<LoadError> {
    let code = error.code();
    match error.domain().to_string().as_str() {
        "NSURLErrorDomain" if code == -999 => None,
        "NSURLErrorDomain" if is_remote && policy::is_proxy_error(code) => {
            Some(LoadError::SOCKS_CONNECTION_FAILED)
        }
        "NSURLErrorDomain" => {
            let cause = error
                .userInfo()
                .objectForKey(ns_string!("NSUnderlyingError"));
            let cause = cause
                .and_then(|cause| cause.downcast::<NSError>().ok())
                .filter(|cause| cause.domain().to_string() == "NSPOSIXErrorDomain");
            Some(LoadError::of(
                code,
                cause.map(|cause| cause.code()),
                has_page,
            ))
        }
        "WebKitErrorDomain" if matches!(code, 102 | 204) => None,
        "WebKitErrorDomain" if code == 103 => Some(LoadError::UNSAFE_PORT),
        _ => Some(LoadError::FAILED),
    }
}
