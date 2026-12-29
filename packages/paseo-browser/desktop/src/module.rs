//! The TurboModules: `NativePaseoBrowser`, which is on the main thread as all of
//! WebKit is, and `NativePaseoBrowserProxy`.

use rn_gpui_module::{ArrayBuffer, HostId, ModuleError, ModuleThread};

use crate::{
    pages, CaptureRect, ClipboardContent, NativePaseoBrowserEvents, NativePaseoBrowserProxyEvents,
    NativePaseoBrowserProxySpec, NativePaseoBrowserSpec, PageDialog, PageId, PagePicture,
    PagePointer, PageResponse, PageState,
};

pub struct BrowserModule {
    window: HostId,
}

impl BrowserModule {
    fn page(&self, browser_id: String) -> PageId {
        PageId {
            window: self.window,
            browser: browser_id,
        }
    }
}

impl NativePaseoBrowserSpec for BrowserModule {
    const THREAD: ModuleThread = ModuleThread::Main;

    fn new(events: NativePaseoBrowserEvents) -> Self {
        let window = events.host();
        pages::connect(events);
        BrowserModule { window }
    }

    fn open_page(&self, browser_id: String, partition: String, url: String) {
        pages::open(&self.page(browser_id), &partition, &url);
    }

    fn open_document(&self, browser_id: String, html: String) {
        pages::open_document(&self.page(browser_id), &html);
    }

    fn open_file(&self, browser_id: String, url: String) {
        pages::open_file(&self.page(browser_id), &url);
    }

    fn open_frame(&self, browser_id: String, html: String, scrolls: bool) {
        pages::open_frame(&self.page(browser_id), &html, scrolls);
    }

    fn post_to_frame(&self, browser_id: String, json: String) {
        pages::post_to_frame(&self.page(browser_id), &json);
    }

    fn close_page(&self, browser_id: String) {
        pages::close(&self.page(browser_id));
    }

    fn go_back(&self, browser_id: String) {
        pages::go_back(&self.page(browser_id));
    }

    fn go_forward(&self, browser_id: String) {
        pages::go_forward(&self.page(browser_id));
    }

    fn reload(&self, browser_id: String, ignore_cache: bool) {
        pages::reload(&self.page(browser_id), ignore_cache);
    }

    fn stop(&self, browser_id: String) {
        pages::stop(&self.page(browser_id));
    }

    async fn focus_page(&self, browser_id: String) -> Result<bool, ModuleError> {
        Ok(pages::focus(&self.page(browser_id)))
    }

    async fn command_popup(&self, command: String) -> Result<bool, ModuleError> {
        Ok(pages::command_popup(&command))
    }

    fn set_zoom_factor(&self, factor: f64) {
        pages::set_zoom_factor(factor);
    }

    async fn evaluate(
        &self,
        browser_id: String,
        code: String,
    ) -> Result<Option<String>, ModuleError> {
        pages::evaluate(&self.page(browser_id), &code).await
    }

    async fn capture(
        &self,
        browser_id: String,
        rect: CaptureRect,
    ) -> Result<Option<String>, ModuleError> {
        pages::capture(&self.page(browser_id), rect).await
    }

    async fn copy_to_clipboard(&self, content: ClipboardContent) -> Result<bool, ModuleError> {
        Ok(pages::copy_to_clipboard(&content))
    }

    async fn open_inspector(&self, browser_id: String) -> Result<bool, ModuleError> {
        Ok(pages::open_inspector(&self.page(browser_id)))
    }

    fn set_shortcut_prefixes(&self, prefixes: String) {
        pages::set_shortcut_prefixes(&prefixes);
    }

    async fn clear_partitions(&self, partitions: Vec<String>) -> Result<(), ModuleError> {
        pages::clear_partitions(partitions).await;
        Ok(())
    }

    async fn remove_partitions(&self, partitions: Vec<String>) -> Result<(), ModuleError> {
        pages::remove_partitions(partitions).await
    }

    async fn bind_partition(&self, partition: String, port: f64) -> Result<(), ModuleError> {
        pages::bind_partition(self.window, &partition, port as u16).await
    }

    async fn get_page_state(&self, browser_id: String) -> Result<Option<PageState>, ModuleError> {
        Ok(pages::state(&self.page(browser_id)))
    }

    async fn navigate(&self, browser_id: String, url: String) -> Result<(), ModuleError> {
        pages::navigate(&self.page(browser_id), &url).await
    }

    async fn evaluate_expression(
        &self,
        browser_id: String,
        expression: String,
    ) -> Result<Option<String>, ModuleError> {
        pages::evaluate_expression(&self.page(browser_id), &expression).await
    }

    async fn begin_command(&self, browser_id: String) -> Result<f64, ModuleError> {
        pages::begin_command(&self.page(browser_id))
    }

    async fn end_command(
        &self,
        browser_id: String,
        first: f64,
    ) -> Result<Vec<PageDialog>, ModuleError> {
        Ok(pages::end_command(&self.page(browser_id), first))
    }

    async fn emulate_focus(&self, browser_id: String) -> Result<(), ModuleError> {
        pages::emulate_focus(&self.page(browser_id)).await
    }

    async fn send_pointer(
        &self,
        browser_id: String,
        input: PagePointer,
    ) -> Result<(), ModuleError> {
        pages::send_pointer(&self.page(browser_id), input).await
    }

    async fn press_key(
        &self,
        browser_id: String,
        key: String,
        text: String,
    ) -> Result<(), ModuleError> {
        pages::press_key(&self.page(browser_id), &key, &text).await
    }

    async fn insert_text(&self, browser_id: String, text: String) -> Result<(), ModuleError> {
        pages::insert_text(&self.page(browser_id), &text).await
    }

    async fn choose_files(
        &self,
        browser_id: String,
        expression: String,
        files: Vec<String>,
    ) -> Result<(), ModuleError> {
        pages::choose_files(&self.page(browser_id), &expression, files).await
    }

    fn resize_page(&self, browser_id: String, width: f64, height: f64) {
        pages::resize(&self.page(browser_id), width, height);
    }

    async fn take_picture(
        &self,
        browser_id: String,
        full_page: bool,
    ) -> Result<Option<PagePicture>, ModuleError> {
        pages::take_picture(&self.page(browser_id), full_page).await
    }

    async fn get_responses(&self, browser_id: String) -> Result<Vec<PageResponse>, ModuleError> {
        Ok(pages::responses(&self.page(browser_id)))
    }

    async fn observe_console(&self, browser_id: String) -> Result<(), ModuleError> {
        pages::observe_console(&self.page(browser_id))
    }
}

pub struct ProxyModule {
    #[cfg(target_os = "macos")]
    window: HostId,
}

#[cfg(target_os = "macos")]
impl NativePaseoBrowserProxySpec for ProxyModule {
    fn new(events: NativePaseoBrowserProxyEvents) -> Self {
        use crate::proxy::Event;
        let window = events.host();
        crate::proxy::connect(window, move |event| match event {
            Event::Opened {
                port,
                connection,
                peer_port,
            } => events.on_connection(crate::ProxyConnection {
                connection: connection.into(),
                port: port.into(),
                peer_port: peer_port.into(),
            }),
            Event::Bytes { connection, bytes } => {
                let mut framed = Vec::with_capacity(4 + bytes.len());
                framed.extend(connection.to_le_bytes());
                framed.extend(bytes);
                events.on_bytes(framed.into());
            }
            Event::Drained { connection, bytes } => events.on_drained(crate::ProxyProgress {
                connection: connection.into(),
                bytes: bytes as f64,
            }),
            Event::Ended { connection } => events.on_ended(reference(connection)),
            Event::Closed { connection } => events.on_closed(reference(connection)),
        });
        ProxyModule { window }
    }

    async fn listen(&self) -> Result<f64, ModuleError> {
        crate::proxy::listen(self.window)
            .map(f64::from)
            .map_err(ModuleError::new)
    }

    fn close(&self, port: f64) {
        crate::proxy::close(self.window, port as u16);
    }

    fn write(&self, connection: f64, bytes: ArrayBuffer) {
        crate::proxy::write(self.window, connection as u32, bytes.into_vec());
    }

    fn set_reading(&self, connection: f64, reading: bool) {
        crate::proxy::read(self.window, connection as u32, reading);
    }

    fn end(&self, connection: f64) {
        crate::proxy::end(self.window, connection as u32);
    }

    fn close_connection(&self, connection: f64) {
        crate::proxy::close_connection(self.window, connection as u32);
    }
}

#[cfg(target_os = "macos")]
fn reference(connection: u32) -> crate::ProxyReference {
    crate::ProxyReference {
        connection: connection.into(),
    }
}

/// There are no pages, so nothing calls this.
#[cfg(not(target_os = "macos"))]
impl NativePaseoBrowserProxySpec for ProxyModule {
    fn new(_: NativePaseoBrowserProxyEvents) -> Self {
        ProxyModule {}
    }

    async fn listen(&self) -> Result<f64, ModuleError> {
        Err(ModuleError::new("There is no browser on this system"))
    }

    fn close(&self, _: f64) {}

    fn write(&self, _: f64, _: ArrayBuffer) {}

    fn set_reading(&self, _: f64, _: bool) {}

    fn end(&self, _: f64) {}

    fn close_connection(&self, _: f64) {}
}
