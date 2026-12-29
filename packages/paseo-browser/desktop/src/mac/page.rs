//! One page: its web view, what it may do, and what it reports.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::time::{Duration, Instant};

use block2::DynBlock;
use futures::channel::oneshot;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSBackingStoreType, NSEventModifierFlags, NSMenu, NSScreen, NSWindow, NSWindowDelegate,
    NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_foundation::{
    ns_string, NSArray, NSBundle, NSError, NSHTTPURLResponse, NSJSONSerialization,
    NSJSONWritingOptions, NSKeyValueObservingOptions, NSMutableCopying, NSNotification, NSNull,
    NSNumber, NSObject, NSObjectNSKeyValueObserverRegistration, NSObjectProtocol, NSPoint, NSRect,
    NSSize, NSString, NSURLErrorFailingURLErrorKey, NSURLRequest, NSURLResponse, NSURL,
};
use objc2_web_kit::{
    WKContentWorld, WKDownload, WKErrorCode, WKFrameInfo, WKInactiveSchedulingPolicy,
    WKMediaCaptureType, WKNavigation, WKNavigationAction, WKNavigationActionPolicy,
    WKNavigationDelegate, WKNavigationResponse, WKNavigationResponsePolicy, WKNavigationType,
    WKOpenPanelParameters, WKPermissionDecision, WKScriptMessage, WKScriptMessageHandler,
    WKSecurityOrigin, WKUIDelegate, WKUserContentController, WKWebView, WKWebViewConfiguration,
    WKWebsiteDataStore, WKWindowFeatures,
};

use super::automation::Commands;
use super::web_view::{request, PageWebView, Room};
use super::{
    console, dialogs, download, emit, features, frame, guest, icon, load_error, remote, store,
};
use crate::loopback;
use crate::policy::{self, LoadError, NewWindow};
use crate::{
    FrameMessage, PageConsoleMessage, PageId, PageKey, PageReference, PageResponse, PageState,
    PageUrl,
};

/// What the page's state is made of.
const OBSERVED: [&str; 5] = ["URL", "title", "loading", "canGoBack", "canGoForward"];

/// `WKNavigationAction.buttonNumber` of the middle button.
const MIDDLE_BUTTON: isize = 4;

/// As many requests as the network log shows.
const MAX_RESPONSES: usize = 200;

const POPUP_SIZE: NSSize = NSSize::new(800.0, 600.0);

/// A page that dies twice in this time would only die again.
const RESTART_INTERVAL: Duration = Duration::from_secs(10);

/// What reads the clipboard for a page. WebKit would ask the user with a button of
/// its own, and Electron refuses.
const CLIPBOARD_READS: [&str; 1] = ["DOMPasteAccessRequestsEnabled"];

/// The page asks for its menu a moment after the press that wants it.
const MENU_DELAY: Duration = Duration::from_secs(1);

/// The page around a frame, up to the frame's document.
const FRAME_START: &str = concat!(
    "<!doctype html><style>html,body{margin:0;height:100%;overflow:hidden}",
    "iframe{display:block;border:0;width:100%;height:100%;color-scheme:normal}</style>",
    "<iframe sandbox=\"allow-scripts\" referrerpolicy=\"no-referrer\" "
);

/// What a page shows that is one document of the app's, and nothing else.
#[derive(PartialEq)]
pub enum Document {
    Html(String),
    /// The URL of a file.
    File(String),
    /// HTML whose scripts run in a frame of their own origin.
    Frame(String),
}

/// A load that someone waits for.
struct Loading {
    navigation: Option<Retained<WKNavigation>>,
    url: String,
    started: bool,
    /// Why it failed, while the page that stands for it loads.
    failure: Option<String>,
    done: oneshot::Sender<Result<(), String>>,
}

/// What an agent chose for the file input it opens.
struct Choice {
    files: Vec<String>,
    done: oneshot::Sender<()>,
}

pub struct PageIvars {
    /// The workspace's id of the page. A popup has the id of the page it came from.
    id: PageId,
    partition: String,
    web_view: OnceCell<Retained<PageWebView>>,
    /// The window of a popup.
    popup: OnceCell<Retained<NSWindow>>,
    /// The popup is where `open_popup` put it, and its page may move it from now on.
    is_placed: Cell<bool>,
    document: RefCell<Option<Document>>,
    /// The document is about to load, which looks like the page going somewhere.
    opens_document: Cell<bool>,
    frame_scrolls: Cell<bool>,
    /// The frame has loaded its document. Another load is the page going somewhere.
    frame_loaded: Cell<bool>,
    /// The page asked not to be left. WebKit goes on as if the load it refused were
    /// on its way.
    stays: Cell<bool>,
    popups: RefCell<Vec<Retained<Page>>>,
    /// Frames below the main one, which each run the guest script.
    frames: RefCell<Vec<Retained<WKFrameInfo>>>,
    error: RefCell<Option<String>>,
    /// Loads the empty page that stands for one that did not load.
    error_page: RefCell<Option<Retained<WKNavigation>>>,
    /// Where the page says its icon is, and what the app shows of it.
    icon_source: RefCell<String>,
    icon: RefCell<String>,
    restarted: Cell<Option<Instant>>,
    reports: Cell<bool>,
    commands: Commands,
    loading: RefCell<Option<Loading>>,
    choice: RefCell<Option<Choice>>,
    /// An agent drags something over the page.
    drags: Cell<bool>,
    /// Until when a menu is one that an agent asked for.
    menu_until: Cell<Option<Instant>>,
    /// Where the page's console is heard, if it is.
    channel: RefCell<Option<String>>,
    /// The last answers to the page's requests, while its console is heard.
    responses: RefCell<VecDeque<(String, isize)>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the class has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PaseoBrowserPage"]
    #[ivars = PageIvars]
    pub struct Page;

    impl Page {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe_value(
            &self,
            _path: Option<&NSString>,
            _object: Option<&AnyObject>,
            _change: Option<&AnyObject>,
            _context: *mut c_void,
        ) {
            self.changed();
        }

        // Only a private delegate method can answer. Without it the page would
        // wait for its position for ever.
        #[unsafe(method(_webView:requestGeolocationPermissionForOrigin:initiatedByFrame:decisionHandler:))]
        fn geolocation_permission(
            &self,
            _web_view: &WKWebView,
            _origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            decide: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            decide.call((WKPermissionDecision::Deny,));
        }

        // `_WKResourceLoadDelegate`, for which the page signs up with its console.
        #[unsafe(method(webView:resourceLoad:didReceiveResponse:))]
        fn did_receive_response(
            &self,
            _web_view: &WKWebView,
            _load: &AnyObject,
            response: &NSURLResponse,
        ) {
            let Some(response) = response.downcast_ref::<NSHTTPURLResponse>() else {
                return;
            };
            let mut responses = self.ivars().responses.borrow_mut();
            if responses.len() == MAX_RESPONSES {
                responses.pop_front();
            }
            let url = self.real_url(response.URL().as_deref());
            responses.push_back((url, response.statusCode()));
        }

        // The menu would open over the app, where nobody asked for it.
        #[unsafe(method(_webView:getContextMenuFromProposedMenu:forElement:userInfo:completionHandler:))]
        fn context_menu(
            &self,
            _web_view: &WKWebView,
            menu: &NSMenu,
            _element: Option<&AnyObject>,
            _info: Option<&AnyObject>,
            done: &DynBlock<dyn Fn(*const NSMenu)>,
        ) {
            let until = self.ivars().menu_until.take();
            let is_agents = until.is_some_and(|until| Instant::now() < until);
            done.call((if is_agents { std::ptr::null() } else { menu },));
        }

        // Without this a page takes its window for one of no size in a corner of the
        // screen, and puts a popup that it wants before its own window there.
        #[unsafe(method(_webView:getWindowFrameWithCompletionHandler:))]
        fn window_frame(&self, _web_view: &WKWebView, done: &DynBlock<dyn Fn(NSRect)>) {
            let window = self.web_view().real_window();
            done.call((window.map_or(NSRect::ZERO, |window| window.frame()),));
        }

        // WebKit sets the frame of a new popup itself, but for a page of the size
        // that Electron gives the window, and then shows it.
        #[unsafe(method(_webView:setWindowFrame:))]
        fn set_window_frame(&self, _web_view: &WKWebView, frame: NSRect) {
            if let Some(window) = self.ivars().popup.get() {
                if self.ivars().is_placed.get() {
                    window.setFrame_display(frame, true);
                }
            }
        }

        #[unsafe(method(_showWebView:))]
        fn show_web_view(&self, _web_view: &WKWebView) {
            self.ivars().is_placed.set(true);
        }

        // As in Electron, a page that asks to stay does, and nobody is asked.
        #[unsafe(method(_webView:runBeforeUnloadConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn before_unload(
            &self,
            _web_view: &WKWebView,
            _message: Option<&NSString>,
            _frame: &WKFrameInfo,
            done: &DynBlock<dyn Fn(objc2::runtime::Bool)>,
        ) {
            let is_agents = self.answer("beforeunload", "", "");
            done.call((self.is_document().into(),));
            if self.is_document() {
                return;
            }
            let error = if is_agents {
                LoadError::FAILED
            } else {
                LoadError::ABORTED
            };
            self.settle_load(None, |url| Err(error.of_url(url)));
            self.ivars().stays.set(true);
            self.changed();
        }
    }

    unsafe impl NSObjectProtocol for Page {}

    unsafe impl WKNavigationDelegate for Page {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_navigation(
            &self,
            _web_view: &WKWebView,
            action: &WKNavigationAction,
            decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            decide.call((self.navigation_policy(action),));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response(
            &self,
            _web_view: &WKWebView,
            response: &WKNavigationResponse,
            decide: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            decide.call((if is_file(response) {
                if self.is_document() {
                    WKNavigationResponsePolicy::Cancel
                } else {
                    WKNavigationResponsePolicy::Download
                }
            } else {
                WKNavigationResponsePolicy::Allow
            },));
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_became_download(
            &self,
            _web_view: &WKWebView,
            _action: &WKNavigationAction,
            download: &WKDownload,
        ) {
            download::take(download, self.is_remote());
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_became_download(
            &self,
            _web_view: &WKWebView,
            _response: &WKNavigationResponse,
            download: &WKDownload,
        ) {
            download::take(download, self.is_remote());
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn did_start(&self, _web_view: &WKWebView, navigation: Option<&WKNavigation>) {
            if let Some(loading) = &mut *self.ivars().loading.borrow_mut() {
                loading.started |= loading.is(navigation);
            }
            self.ivars().stays.set(false);
            if !self.is_error_page(navigation) {
                self.ivars().error.replace(None);
                self.ivars().error_page.replace(None);
                self.changed();
                // The load can fail before that report, which has to tell it from the
                // one before it.
                if self.ivars().reports.get() {
                    self.report();
                }
            }
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn did_commit(&self, _web_view: &WKWebView, _navigation: Option<&WKNavigation>) {
            self.ivars().frames.borrow_mut().clear();
            self.ivars().icon_source.replace(String::new());
            self.ivars().icon.replace(String::new());
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, _web_view: &WKWebView, navigation: Option<&WKNavigation>) {
            self.settle_load(navigation, |_| Ok(()));
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_to_load(
            &self,
            _web_view: &WKWebView,
            navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            let shows_error = self.fail(error, false);
            if let Some(error_page) = shows_error.then(|| self.show_error_page(error)).flatten() {
                self.await_error_page(navigation, error_page, error);
            }
            self.settle_load(navigation, |url| Err(self.navigation_error(error, false, url)));
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(
            &self,
            _web_view: &WKWebView,
            navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            self.settle_load(navigation, |url| Err(self.navigation_error(error, true, url)));
            self.fail(error, true);
        }

        /// Memory pressure ends the process of a page too, so it starts again.
        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn process_ended(&self, _web_view: &WKWebView) {
            self.settle_load(None, |url| Err(LoadError::FAILED.of_url(url)));
            let restarted = self.ivars().restarted.replace(Some(Instant::now()));
            if restarted.is_none_or(|at| at.elapsed() > RESTART_INTERVAL) {
                if self.is_document() {
                    self.load_document();
                } else {
                    self.web_view().reload_page(false);
                }
            } else {
                self.ivars().error.replace(Some("The page crashed".to_string()));
                self.changed();
            }
        }
    }

    unsafe impl WKUIDelegate for Page {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_web_view(
            &self,
            _web_view: &WKWebView,
            configuration: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            // SAFETY: plain getters on the main thread.
            let (url, has_body) = unsafe {
                let request = action.request();
                let has_body = request.HTTPBody().is_some() || request.HTTPBodyStream().is_some();
                (url_of(request.URL().as_deref()), has_body)
            };
            let url = self.real(url);
            let request = if self.is_document() {
                NewWindow::Refused
            } else {
                policy::new_window(&url, wants_popup(features), has_body)
            };
            match request {
                NewWindow::Refused => None,
                NewWindow::Tab => {
                    self.request_tab(url);
                    None
                }
                NewWindow::Popup => Some(self.open_popup(configuration, features)),
            }
        }

        #[unsafe(method(webViewDidClose:))]
        fn did_close(&self, _web_view: &WKWebView) {
            // A script may only close a window that a script opened.
            self.close_window();
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn alert(
            &self,
            _web_view: &WKWebView,
            message: &NSString,
            _frame: &WKFrameInfo,
            done: &DynBlock<dyn Fn()>,
        ) {
            if self.is_document() || self.answer("alert", &message.to_string(), "") {
                return done.call(());
            }
            let done = done.copy();
            let window = self.web_view().real_window();
            dialogs::alert(window.as_deref(), message, move || done.call(()), self.mtm());
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn confirm(
            &self,
            _web_view: &WKWebView,
            message: &NSString,
            _frame: &WKFrameInfo,
            done: &DynBlock<dyn Fn(objc2::runtime::Bool)>,
        ) {
            if self.is_document() || self.answer("confirm", &message.to_string(), "") {
                return done.call((false.into(),));
            }
            let done = done.copy();
            let window = self.web_view().real_window();
            let answer = move |accepted: bool| done.call((accepted.into(),));
            dialogs::confirm(window.as_deref(), message, answer, self.mtm());
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn prompt(
            &self,
            _web_view: &WKWebView,
            message: &NSString,
            default: Option<&NSString>,
            _frame: &WKFrameInfo,
            done: &DynBlock<dyn Fn(*mut NSString)>,
        ) {
            let suggested = default.map(ToString::to_string).unwrap_or_default();
            if self.is_document() || self.answer("prompt", &message.to_string(), &suggested) {
                return done.call((std::ptr::null_mut(),));
            }
            let done = done.copy();
            let window = self.web_view().real_window();
            let answer = move |text: Option<Retained<NSString>>| {
                done.call((pointer(text.as_deref()),));
            };
            dialogs::prompt(window.as_deref(), message, default, answer, self.mtm());
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn choose_files(
            &self,
            _web_view: &WKWebView,
            parameters: &WKOpenPanelParameters,
            _frame: &WKFrameInfo,
            done: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            if let Some(Choice { files, done: chosen }) = self.ivars().choice.take() {
                // SAFETY: a plain getter on the main thread.
                let several = unsafe { parameters.allowsMultipleSelection() };
                let files: Vec<_> = files
                    .iter()
                    .take(if several { files.len() } else { 1 })
                    .map(|file| NSURL::fileURLWithPath(&NSString::from_str(file)))
                    .collect();
                done.call((pointer(Some(&*NSArray::from_retained_slice(&files))),));
                let _ = chosen.send(());
                return;
            }
            // An agent's click on a page that nobody sees asks nobody.
            if self.ivars().commands.is_running() && frame::is_parked(self.web_view()) {
                return done.call((std::ptr::null_mut(),));
            }
            let done = done.copy();
            let window = self.web_view().real_window();
            let answer = move |urls: Option<Retained<NSArray<NSURL>>>| {
                done.call((pointer(urls.as_deref()),));
            };
            dialogs::choose_files(window.as_deref(), parameters, answer, self.mtm());
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn media_permission(
            &self,
            _web_view: &WKWebView,
            _origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            _kind: WKMediaCaptureType,
            decide: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            decide.call((WKPermissionDecision::Deny,));
        }
    }

    unsafe impl WKScriptMessageHandler for Page {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn did_receive(&self, _controller: &WKUserContentController, message: &WKScriptMessage) {
            // SAFETY: plain getters on the main thread.
            let (body, frame) = unsafe { (message.body(), message.frameInfo()) };
            if let Some(message) = guest::Message::read(&body) {
                self.receive(message, frame);
            }
        }
    }

    unsafe impl NSWindowDelegate for Page {
        /// The page may ask to stay. If it does not, or does not answer in time,
        /// `webViewDidClose:` comes next.
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _window: &NSWindow) -> bool {
            self.web_view().try_close()
        }

        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            // The page and its window outlive this call, which both are in.
            let _ = Retained::autorelease_ptr(self.retain());
            if let Some(window) = self.ivars().popup.get() {
                if let Some(parent) = window.parentWindow() {
                    parent.removeChildWindow(window);
                }
            }
            self.disconnect();
            if let Some(source) = super::page(self.id()) {
                source.forget_popup(self);
            }
        }
    }
);

/// A block's object argument is only borrowed for the call.
fn pointer<T>(object: Option<&T>) -> *mut T {
    object.map_or(std::ptr::null_mut(), |object| {
        std::ptr::from_ref(object).cast_mut()
    })
}

fn url_of(url: Option<&NSURL>) -> String {
    url.and_then(|url| url.absoluteString())
        .map(|url| url.to_string())
        .unwrap_or_default()
}

impl Loading {
    fn is(&self, navigation: Option<&WKNavigation>) -> bool {
        match (self.navigation.as_deref(), navigation) {
            (Some(own), Some(navigation)) => std::ptr::eq(own, navigation),
            _ => false,
        }
    }
}

/// Whether to save the response instead of showing it.
fn is_file(response: &WKNavigationResponse) -> bool {
    use objc2_foundation::NSHTTPURLResponse;
    // SAFETY: plain getters on the main thread.
    let (shows, response) = unsafe { (response.canShowMIMEType(), response.response()) };
    let is_attachment = response
        .downcast::<NSHTTPURLResponse>()
        .ok()
        .and_then(|response| response.valueForHTTPHeaderField(ns_string!("Content-Disposition")))
        .is_some_and(|value| {
            let value = value.to_string().trim_start().to_ascii_lowercase();
            value.starts_with("attachment")
        });
    !shows || is_attachment
}

/// Whether the page asked for a popup. The public features leave out the
/// `popup` one itself.
fn wants_popup(features: &WKWindowFeatures) -> bool {
    // SAFETY: the selector is checked, and `WKWindowFeaturesPrivate.h` declares
    // it as a BOOL getter. The others are plain getters.
    unsafe {
        if features.respondsToSelector(sel!(_wantsPopup)) {
            return msg_send![features, _wantsPopup];
        }
        let places = [
            features.x(),
            features.y(),
            features.width(),
            features.height(),
        ];
        places.iter().any(Option::is_some)
    }
}

/// Puts a popup where the page asked for, or in the middle of the main screen. From
/// there AppKit moves it to the screen of the app's window, as it does in Electron.
fn place_popup(window: &NSWindow, place: Option<(f64, f64)>, app: Option<&NSWindow>) {
    let Some(main) = NSScreen::screens(window.mtm()).firstObject() else {
        return;
    };
    let (main, own) = (main.frame(), window.frame().size);
    let screen = app.and_then(|app| app.screen());
    let screen = screen.map_or(main, |screen| screen.frame());
    let (left, top) = policy::popup_corner(
        place,
        (own.width, own.height),
        (main.size.width, main.size.height),
        screen.origin.y + screen.size.height,
    );
    window.setFrameTopLeftPoint(NSPoint::new(left, top));
}

/// A user agent without a browser's name in it makes many sites think of an
/// embedded view and turn it away.
fn application_name() -> Retained<NSString> {
    let version = NSBundle::bundleWithPath(ns_string!("/Applications/Safari.app"))
        .and_then(|safari| {
            safari.objectForInfoDictionaryKey(ns_string!("CFBundleShortVersionString"))
        })
        .and_then(|version| version.downcast::<NSString>().ok())
        .map_or_else(|| "18.0".to_string(), |version| version.to_string());
    NSString::from_str(&format!("Version/{version} Safari/605.1.15"))
}

fn configuration(
    store: &WKWebsiteDataStore,
    mtm: MainThreadMarker,
) -> Retained<WKWebViewConfiguration> {
    // SAFETY: plain calls on the main thread with live objects.
    unsafe {
        let configuration = WKWebViewConfiguration::new(mtm);
        configuration.setWebsiteDataStore(store);
        configuration.setApplicationNameForUserAgent(Some(&application_name()));
        let preferences = configuration.preferences();
        features::turn_off(&preferences, &CLIPBOARD_READS);
        preferences.setElementFullscreenEnabled(true);
        preferences.setTabFocusesLinks(true);
        // Timers and scripts keep running; the parking view controls on-screen animation.
        preferences.setInactiveSchedulingPolicy(WKInactiveSchedulingPolicy::None);
        configuration
    }
}

impl Page {
    pub fn new(id: &PageId, partition: &str, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::with_id(id, partition, mtm);
        let configuration = configuration(&store::of(partition, mtm), mtm);
        if this.is_remote() {
            remote::configure(&configuration);
        }
        let web_view = PageWebView::new(id, false, NSRect::default(), &configuration, mtm);
        this.adopt(web_view, Some(&super::prefixes()));
        this
    }

    /// A page that shows a document and leaves nothing behind. It has no address
    /// and goes nowhere, and it opens and asks for nothing.
    pub fn for_document(id: &PageId, runs_scripts: bool, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::with_id(id, "", mtm);
        // SAFETY: a plain constructor on the main thread.
        let store = unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) };
        let configuration = configuration(&store, mtm);
        // SAFETY: plain calls on the main thread.
        unsafe {
            let preferences = configuration.defaultWebpagePreferences();
            preferences.setAllowsContentJavaScript(runs_scripts);
        }
        let web_view = PageWebView::new(id, false, NSRect::default(), &configuration, mtm);
        this.adopt(web_view, None);
        this
    }

    fn is_document(&self) -> bool {
        self.ivars().document.borrow().is_some()
    }

    fn is_frame(&self) -> bool {
        matches!(&*self.ivars().document.borrow(), Some(Document::Frame(_)))
    }

    pub fn show_document(&self, document: Document) {
        if self.ivars().document.borrow().as_ref() == Some(&document) {
            return;
        }
        self.ivars().document.replace(Some(document));
        if self.is_frame() {
            // SAFETY: a plain getter on the main thread.
            let controller = unsafe { self.web_view().configuration().userContentController() };
            guest::install(&controller, None, None, false, true, self.mtm());
            self.web_view().set_room(Some(Default::default()));
        }
        self.load_document();
    }

    fn load_document(&self) {
        let html = match &*self.ivars().document.borrow() {
            Some(Document::Html(html)) => html.clone(),
            Some(Document::Frame(html)) => {
                let scrolls = if self.ivars().frame_scrolls.get() {
                    "yes"
                } else {
                    "no"
                };
                let html = html.replace('&', "&amp;").replace('"', "&quot;");
                format!("{FRAME_START}scrolling=\"{scrolls}\" srcdoc=\"{html}\"></iframe>")
            }
            Some(Document::File(url)) => return self.load_file(url),
            None => return,
        };
        self.ivars().opens_document.set(true);
        // SAFETY: a plain call on the main thread.
        unsafe {
            let base = NSURL::URLWithString(ns_string!("about:blank"));
            self.web_view()
                .loadHTMLString_baseURL(&NSString::from_str(&html), base.as_deref());
        }
    }

    fn load_file(&self, url: &str) {
        let Some(url) =
            NSURL::URLWithString(&NSString::from_str(url)).filter(|url| url.isFileURL())
        else {
            return;
        };
        self.ivars().opens_document.set(true);
        // SAFETY: a plain call on the main thread.
        unsafe {
            self.web_view()
                .loadFileURL_allowingReadAccessToURL(&url, &url);
        }
    }

    pub fn frame_scrolls(&self) -> bool {
        self.ivars().frame_scrolls.get()
    }

    pub fn set_frame_scrolls(&self, scrolls: bool) {
        if self.ivars().frame_scrolls.replace(scrolls) != scrolls && self.is_frame() {
            self.tell_guest(&format!("paseoSetFrameScrolls({scrolls})"));
        }
    }

    pub fn post_to_frame(&self, json: &str) {
        if self.is_frame() {
            // A string for the script: an object literal gives `__proto__` a meaning.
            let text = json.replace('\\', r"\\").replace('"', r#"\""#);
            self.tell_guest(&format!("paseoPostToFrame(\"{text}\")"));
        }
    }

    fn with_id(id: &PageId, partition: &str, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(PageIvars {
            id: id.clone(),
            partition: partition.to_string(),
            web_view: OnceCell::new(),
            popup: OnceCell::new(),
            is_placed: Cell::new(false),
            document: RefCell::new(None),
            opens_document: Cell::new(false),
            frame_scrolls: Cell::new(false),
            frame_loaded: Cell::new(false),
            stays: Cell::new(false),
            popups: RefCell::default(),
            frames: RefCell::default(),
            error: RefCell::new(None),
            error_page: RefCell::new(None),
            icon_source: RefCell::default(),
            icon: RefCell::default(),
            restarted: Cell::new(None),
            reports: Cell::new(false),
            commands: Commands::default(),
            loading: RefCell::new(None),
            choice: RefCell::new(None),
            drags: Cell::new(false),
            menu_until: Cell::new(None),
            channel: RefCell::new(None),
            responses: RefCell::default(),
        });
        // SAFETY: the superclass's initializer.
        unsafe { msg_send![super(this), init] }
    }

    fn adopt(&self, web_view: Retained<PageWebView>, prefixes: Option<&str>) {
        let mtm = self.mtm();
        // SAFETY: plain calls on the main thread. The web view keeps weak
        // references to its delegates; `disconnect` ends the ones to the
        // observer and the message handler.
        unsafe {
            web_view.setNavigationDelegate(Some(ProtocolObject::from_ref(self)));
            web_view.setUIDelegate(Some(ProtocolObject::from_ref(self)));
            web_view.setAllowsLinkPreview(false);
            web_view.setInspectable(true);
            let controller = web_view.configuration().userContentController();
            guest::listen(&controller, ProtocolObject::from_ref(self), mtm);
            guest::install(&controller, prefixes, None, self.is_remote(), false, mtm);
            if self.is_remote() {
                remote::install_rules(&controller);
            }
            for path in OBSERVED {
                web_view.addObserver_forKeyPath_options_context(
                    self,
                    &NSString::from_str(path),
                    NSKeyValueObservingOptions::empty(),
                    std::ptr::null_mut(),
                );
            }
        }
        let _ = self.ivars().web_view.set(web_view);
    }

    pub fn id(&self) -> &PageId {
        &self.ivars().id
    }

    pub fn partition(&self) -> &str {
        &self.ivars().partition
    }

    /// Whether the page is on the network of a remote host.
    pub fn is_remote(&self) -> bool {
        remote::is_remote(self.partition())
    }

    /// `url` as the user knows it.
    fn real(&self, url: String) -> String {
        if self.is_remote() {
            loopback::real(&url)
        } else {
            url
        }
    }

    fn real_url(&self, url: Option<&NSURL>) -> String {
        self.real(url_of(url))
    }

    /// Where the page gets `url` from, which is as the user knows it.
    fn source(&self, url: &str) -> String {
        if self.is_remote() {
            loopback::aliased(url)
        } else {
            loopback::without_wildcard(url)
        }
    }

    pub fn request(&self, url: &str) -> Option<Retained<NSURLRequest>> {
        request(&self.source(url))
    }

    pub fn web_view(&self) -> &PageWebView {
        let web_view = self.ivars().web_view.get();
        web_view.expect("a page has its web view from the start")
    }

    pub fn load(&self, url: &str) {
        if !policy::allows_url(url) {
            return;
        }
        if let Some(request) = self.request(url) {
            // SAFETY: a plain call on the main thread.
            unsafe { self.web_view().loadRequest(&request) };
        }
    }

    /// Who waits for the load hears that it failed, as in Electron.
    pub fn stop(&self) {
        self.settle_load(None, |url| Err(LoadError::FAILED.of_url(url)));
        // SAFETY: a plain call on the main thread.
        unsafe { self.web_view().stopLoading() };
    }

    pub fn close(&self) {
        self.ivars().loading.take();
        self.ivars().choice.take();
        for popup in self.ivars().popups.take() {
            popup.close_window();
        }
        self.disconnect();
        frame::remove(self.web_view());
    }

    /// Closes the window of a popup without asking the page. A dialog in it goes
    /// unanswered, which WebKit has to hear.
    fn close_window(&self) {
        if let Some(window) = self.ivars().popup.get() {
            if let Some(sheet) = window.attachedSheet() {
                window.endSheet(&sheet);
            }
            window.close();
        }
    }

    fn disconnect(&self) {
        let web_view = self.web_view();
        // SAFETY: plain calls on the main thread that undo those of `adopt`.
        unsafe {
            web_view.stopLoading();
            web_view.closeAllMediaPresentationsWithCompletionHandler(None);
            web_view.setNavigationDelegate(None);
            web_view.setUIDelegate(None);
            for path in OBSERVED {
                web_view.removeObserver_forKeyPath(self, &NSString::from_str(path));
            }
            guest::stop_listening(&web_view.configuration().userContentController());
        }
        web_view.end();
    }

    pub fn set_prefixes(&self, prefixes: &str) {
        self.install_scripts(prefixes);
        self.tell_guest(&format!("paseoSetPrefixes({prefixes})"));
    }

    fn install_scripts(&self, prefixes: &str) {
        // SAFETY: a plain getter on the main thread.
        let controller = unsafe { self.web_view().configuration().userContentController() };
        let channel = self.ivars().channel.borrow();
        guest::install(
            &controller,
            Some(prefixes),
            channel.as_deref(),
            self.is_remote(),
            false,
            self.mtm(),
        );
    }

    /// Runs `script` beside the page, in each of its frames.
    pub fn tell_guest(&self, script: &str) {
        self.run_everywhere(script, &guest::world(self.mtm()));
    }

    fn run_everywhere(&self, script: &str, world: &WKContentWorld) {
        let script = NSString::from_str(script);
        let run = |frame: Option<&WKFrameInfo>| {
            // SAFETY: a plain call on the main thread. A frame that is gone
            // answers with an error, which nothing waits for.
            unsafe {
                self.web_view()
                    .evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                        &script, frame, world, None,
                    );
            }
        };
        run(None);
        for frame in self.ivars().frames.borrow().iter() {
            run(Some(frame));
        }
    }

    pub async fn evaluate(&self, code: &str) -> Result<Option<String>, String> {
        // SAFETY: a plain constructor on the main thread.
        let world = unsafe { WKContentWorld::pageWorld(self.mtm()) };
        self.evaluate_in(code, &world).await
    }

    /// The JSON of the value of `code` in the world beside the page.
    pub async fn evaluate_in_guest(&self, code: &str) -> Option<String> {
        let world = guest::world(self.mtm());
        self.evaluate_in(code, &world).await.ok().flatten()
    }

    /// Resolves once the page has done what it was told before.
    pub async fn settle(&self) {
        self.evaluate_in_guest("0").await;
    }

    async fn evaluate_in(
        &self,
        code: &str,
        world: &WKContentWorld,
    ) -> Result<Option<String>, String> {
        let (completion, finished) = script_completion();
        // SAFETY: plain calls on the main thread; WebKit calls the block once.
        unsafe {
            self.web_view()
                .evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                    &NSString::from_str(code),
                    None,
                    world,
                    Some(&completion),
                );
        }
        finished.await.unwrap_or(Ok(None))
    }

    /// The JSON of the value of `code`, once it is there if it is a promise.
    pub async fn evaluate_expression(&self, code: &str) -> Result<Option<String>, String> {
        let (completion, finished) = script_completion();
        // SAFETY: plain calls on the main thread; WebKit calls the block once.
        unsafe {
            self.web_view()
                .callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
                    &NSString::from_str(&format!("return ({code}\n)")),
                    None,
                    None,
                    &WKContentWorld::pageWorld(self.mtm()),
                    Some(&completion),
                );
        }
        finished.await.unwrap_or(Ok(None))
    }

    pub fn commands(&self) -> &Commands {
        &self.ivars().commands
    }

    /// Whether an agent's command answers the dialog of the page, or of a popup
    /// that it opened.
    fn answer(&self, kind: &str, message: &str, default: &str) -> bool {
        let owner = super::page(self.id());
        owner.is_some_and(|page| page.commands().answer(kind, message, default))
    }

    pub fn drags(&self) -> &Cell<bool> {
        &self.ivars().drags
    }

    pub fn expect_menu(&self) {
        let until = Instant::now() + MENU_DELAY;
        self.ivars().menu_until.set(Some(until));
    }

    /// Answers the next file input that opens. The result resolves when it did.
    pub fn choose(&self, files: Vec<String>) -> oneshot::Receiver<()> {
        let (done, chosen) = oneshot::channel();
        self.ivars().choice.replace(Some(Choice { files, done }));
        chosen
    }

    pub fn choose_nothing(&self) {
        self.ivars().choice.take();
    }

    pub fn responses(&self) -> Vec<PageResponse> {
        let responses = self.ivars().responses.borrow();
        let response = |(url, status): &(String, isize)| PageResponse {
            url: url.clone(),
            status: *status as f64,
        };
        responses.iter().map(response).collect()
    }

    pub fn observe_console(&self) {
        if self.is_document() || self.ivars().channel.borrow().is_some() {
            return;
        }
        let channel = console::channel();
        self.ivars().channel.replace(Some(channel.clone()));
        self.install_scripts(&super::prefixes());
        self.tell_guest(&guest::listen_to_console(&channel));
        // SAFETY: a plain constructor on the main thread.
        let world = unsafe { WKContentWorld::pageWorld(self.mtm()) };
        self.run_everywhere(&console::script(&channel), &world);
        let web_view = self.web_view();
        if web_view.respondsToSelector(sel!(_setResourceLoadDelegate:)) {
            // SAFETY: the selector is there, and takes a delegate that it does not
            // retain as `WKWebViewPrivate.h` says. The page outlives its web view.
            let _: () = unsafe { msg_send![web_view, _setResourceLoadDelegate: self] };
        }
    }

    /// Resolves once `url` has loaded, or did not.
    pub async fn navigate(&self, url: &str) -> Result<(), String> {
        self.settle_load(None, |url| Err(LoadError::ABORTED.of_url(url)));
        let request = self.request(url).filter(|_| policy::allows_url(url));
        let request = request.ok_or_else(|| LoadError::INVALID_URL.of_url(url))?;
        let url = self.real_url(request.URL().as_deref());
        let (done, finished) = oneshot::channel();
        self.ivars().stays.set(false);
        // SAFETY: a plain call on the main thread.
        let navigation = unsafe { self.web_view().loadRequest(&request) };
        self.ivars().loading.replace(Some(Loading {
            navigation,
            url,
            started: false,
            failure: None,
            done,
        }));
        finished
            .await
            .unwrap_or_else(|_| Err("The page is closed".to_string()))
    }

    /// Tells who waits for `navigation`, or for any if it is `None`, how it went.
    fn settle_load(
        &self,
        navigation: Option<&WKNavigation>,
        result: impl FnOnce(&str) -> Result<(), String>,
    ) {
        let loading = &self.ivars().loading;
        let is_awaited = loading
            .borrow()
            .as_ref()
            .is_some_and(|loading| navigation.is_none() || loading.is(navigation));
        if let Some(loading) = is_awaited.then(|| loading.take()).flatten() {
            let result = loading.failure.map_or_else(|| result(&loading.url), Err);
            let _ = loading.done.send(result);
        }
    }

    /// Who waits for `navigation` hears that it failed once the page that stands for
    /// it is there. That page would take the place of one opened before.
    fn await_error_page(
        &self,
        navigation: Option<&WKNavigation>,
        error_page: Retained<WKNavigation>,
        error: &NSError,
    ) {
        if let Some(loading) = &mut *self.ivars().loading.borrow_mut() {
            if loading.is(navigation) {
                loading.failure = Some(self.navigation_error(error, false, &loading.url));
                loading.navigation = Some(error_page);
            }
        }
    }

    /// A load of a place in the document that is shown neither starts nor
    /// finishes. The page is there and not loading, and that is all.
    fn settle_move(&self) {
        // SAFETY: a plain getter on the main thread.
        let url = self.real_url(unsafe { self.web_view().URL() }.as_deref());
        let is_loading = self.is_loading();
        let moved = self
            .ivars()
            .loading
            .borrow()
            .as_ref()
            .is_some_and(|loading| !loading.started && !is_loading && loading.url == url);
        if moved {
            self.settle_load(None, |_| Ok(()));
        }
    }

    /// Reports the page's state once what is happening to it now is over.
    fn changed(&self) {
        if let Some(window) = self.ivars().popup.get() {
            // SAFETY: a plain getter on the main thread.
            let title = unsafe { self.web_view().title() }.filter(|title| !title.is_empty());
            let title = title.unwrap_or_else(|| {
                // SAFETY: as above.
                NSString::from_str(&self.real_url(unsafe { self.web_view().URL() }.as_deref()))
            });
            window.setTitle(&title);
            return;
        }
        if self.is_document() || self.ivars().reports.replace(true) {
            return;
        }
        let id = self.id().clone();
        rn_gpui_module::spawn_main(Box::new(move || {
            Box::pin(async move {
                if let Some(page) = super::page(&id) {
                    page.report();
                }
            })
        }));
    }

    pub fn report(&self) {
        self.ivars().reports.set(false);
        self.settle_move();
        let state = self.state();
        emit(self.id(), |events, _| events.on_page_state(state));
    }

    pub fn is_loading(&self) -> bool {
        // SAFETY: a plain getter on the main thread.
        !self.ivars().stays.get() && unsafe { self.web_view().isLoading() }
    }

    pub fn state(&self) -> PageState {
        let web_view = self.web_view();
        let error = self.ivars().error.borrow().clone();
        // WebKit gives the title of the page before it until the error page is there.
        let has_title = self.ivars().error_page.borrow().is_none();
        // SAFETY: plain getters on the main thread.
        unsafe {
            PageState {
                browser_id: self.id().browser.clone(),
                url: if self.ivars().stays.get() {
                    self.real_url(web_view.committed_url().as_deref())
                } else {
                    self.real_url(web_view.URL().as_deref())
                },
                title: web_view
                    .title()
                    .filter(|_| has_title)
                    .map(|title| title.to_string())
                    .unwrap_or_default(),
                loading: self.is_loading() && error.is_none(),
                can_go_back: web_view.canGoBack(),
                can_go_forward: web_view.canGoForward(),
                error: error.unwrap_or_default(),
            }
        }
    }

    pub fn report_icon(&self) {
        let url = self.ivars().icon.borrow().clone();
        emit(self.id(), |events, browser_id| {
            events.on_page_icon(PageUrl { browser_id, url })
        });
    }

    /// Shows `icon`, which is what the app found at `source`.
    pub fn set_icon(&self, source: &str, icon: String) {
        if *self.ivars().icon_source.borrow() == source {
            self.ivars().icon.replace(icon);
            self.report_icon();
        }
    }

    fn navigation_policy(&self, action: &WKNavigationAction) -> WKNavigationActionPolicy {
        // SAFETY: plain getters on the main thread.
        let (url, target, is_download, kind, flags, button) = unsafe {
            (
                url_of(action.request().URL().as_deref()),
                action.targetFrame(),
                action.shouldPerformDownload(),
                action.navigationType(),
                action.modifierFlags(),
                action.buttonNumber(),
            )
        };
        if self.is_document() {
            // SAFETY: a plain getter on the main thread.
            let is_main_frame = target.is_none_or(|frame| unsafe { frame.isMainFrame() });
            let shows = !is_download && self.shows_document(&url, is_main_frame);
            if !shows && !is_download && !is_main_frame {
                self.report_frame_navigation();
            }
            return if shows {
                WKNavigationActionPolicy::Allow
            } else {
                WKNavigationActionPolicy::Cancel
            };
        }
        let source = self.source(&url);
        if source != url {
            return self.load_instead(action, &source, target.as_deref(), is_download);
        }
        if is_download {
            return if policy::allows_download(&url) {
                WKNavigationActionPolicy::Download
            } else {
                WKNavigationActionPolicy::Cancel
            };
        }
        // SAFETY: a plain getter on the main thread.
        let is_main_frame = target.is_none_or(|frame| unsafe { frame.isMainFrame() });
        let allowed = if is_main_frame {
            policy::allows_url(&url)
        } else {
            policy::allows_frame_url(&url)
        };
        if !allowed {
            return WKNavigationActionPolicy::Cancel;
        }
        let elsewhere = NSEventModifierFlags::Command | NSEventModifierFlags::Shift;
        if kind == WKNavigationType::LinkActivated
            && (flags.intersects(elsewhere) || button == MIDDLE_BUTTON)
        {
            self.request_tab(url);
            return WKNavigationActionPolicy::Cancel;
        }
        WKNavigationActionPolicy::Allow
    }

    /// Whether a load of `url` is of the app's document. A link to a place in it
    /// moves within it.
    fn shows_document(&self, url: &str, is_main_frame: bool) -> bool {
        let (page, place) = url
            .split_once('#')
            .map_or((url, false), |(page, _)| (page, true));
        if !is_main_frame {
            return page == "about:srcdoc" || page == "about:blank";
        }
        let is_page = match &*self.ivars().document.borrow() {
            Some(Document::File(_)) => page.starts_with("file:"),
            _ => page == "about:blank",
        };
        is_page && (place || self.ivars().opens_document.replace(false))
    }

    /// The frames in the frame's document do not get here: the policy of the document
    /// stops them before.
    fn report_frame_navigation(&self) {
        if self.is_frame() {
            emit(self.id(), |events, browser_id| {
                events.on_frame_navigation(PageReference { browser_id })
            });
        }
    }

    /// Goes on to `source` where a page asks for an address that is not to be loaded
    /// as it is. Who waits for this load waits for that one.
    fn load_instead(
        &self,
        action: &WKNavigationAction,
        source: &str,
        target: Option<&WKFrameInfo>,
        is_download: bool,
    ) -> WKNavigationActionPolicy {
        // SAFETY: plain calls on the main thread.
        unsafe {
            if is_download {
                download::start(self.web_view(), source, self.is_remote());
            } else if target.is_none_or(|frame| frame.isMainFrame()) {
                let request = action.request().mutableCopy();
                request.setURL(NSURL::URLWithString(&NSString::from_str(source)).as_deref());
                let navigation = self.web_view().loadRequest(&request);
                if let Some(loading) = &mut *self.ivars().loading.borrow_mut() {
                    loading.navigation = navigation;
                    loading.started = false;
                }
            } else {
                // The rules can redirect a frame.
                return WKNavigationActionPolicy::Allow;
            }
        }
        WKNavigationActionPolicy::Cancel
    }

    fn request_tab(&self, url: String) {
        super::request_tab(self.id(), self.real(url));
    }

    fn is_error_page(&self, navigation: Option<&WKNavigation>) -> bool {
        let error_page = self.ivars().error_page.borrow();
        match (error_page.as_deref(), navigation) {
            (Some(error_page), Some(navigation)) => std::ptr::eq(error_page, navigation),
            _ => false,
        }
    }

    /// The text that Electron has for who waits for a load that failed.
    fn navigation_error(&self, error: &NSError, has_page: bool, url: &str) -> String {
        let is_aborted = error.domain().to_string() == "NSURLErrorDomain" && error.code() == -999;
        let error = if is_aborted {
            LoadError::ABORTED
        } else {
            load_error(error, self.is_remote(), has_page).unwrap_or(LoadError::FAILED)
        };
        error.of_url(url)
    }

    /// Notes a failed load, and returns whether it is one for the user.
    fn fail(&self, error: &NSError, has_page: bool) -> bool {
        let error = load_error(error, self.is_remote(), has_page);
        if let Some(error) = error {
            self.ivars().error.replace(Some(error.name().to_string()));
        }
        self.changed();
        error.is_some()
    }

    /// Puts an empty page at the URL that did not load. WebKit would go on
    /// showing the page before it, and a reload would load that one again.
    fn show_error_page(&self, error: &NSError) -> Option<Retained<WKNavigation>> {
        // SAFETY: a plain constant.
        let key = unsafe { NSURLErrorFailingURLErrorKey };
        let url = error.userInfo().objectForKey(key)?;
        let url = url.downcast::<NSURL>().ok()?;
        let request = objc2_foundation::NSURLRequest::requestWithURL(&url);
        // SAFETY: a plain call on the main thread.
        let navigation = unsafe {
            self.web_view()
                .loadSimulatedRequest_responseHTMLString(&request, ns_string!(""))
        };
        self.ivars().error_page.replace(Some(navigation.clone()));
        Some(navigation)
    }

    fn open_popup(
        &self,
        configuration: &WKWebViewConfiguration,
        features: &WKWindowFeatures,
    ) -> Retained<WKWebView> {
        let mtm = self.mtm();
        // SAFETY: plain calls on the main thread with live objects.
        let (size, place) = unsafe {
            // The configuration shares the opener's scripts until it has its own.
            configuration.setUserContentController(&WKUserContentController::new(mtm));
            let number = |value: Option<Retained<NSNumber>>| value.map(|value| value.as_f64());
            let size = NSSize::new(
                number(features.width())
                    .unwrap_or(POPUP_SIZE.width)
                    .max(100.0),
                number(features.height())
                    .unwrap_or(POPUP_SIZE.height)
                    .max(100.0),
            );
            (size, number(features.x()).zip(number(features.y())))
        };
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable;
        // The size a page asks for is that of the window, as in Electron.
        let frame = NSRect::new(NSPoint::default(), size);
        let size = NSWindow::contentRectForFrameRect_styleMask(frame, style, mtm).size;
        let content = NSRect::new(NSPoint::default(), size);
        let popup = Page::with_id(self.id(), self.partition(), mtm);
        let web_view = PageWebView::new(self.id(), true, content, configuration, mtm);
        popup.adopt(web_view.clone(), None);

        // SAFETY: the window does not release itself, as `popup` owns it.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                mtm.alloc(),
                content,
                style,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        window.setContentView(Some(&web_view));
        window.setDelegate(Some(ProtocolObject::from_ref(&*popup)));
        // A popup of a popup belongs to the app's window as well.
        let opener = self.web_view().real_window();
        let app = opener.map(|opener| opener.parentWindow().unwrap_or(opener));
        place_popup(&window, place, app.as_deref());
        let _ = popup.ivars().popup.set(window.clone());
        popup.changed();

        let source = super::page(self.id());
        let mut is_agents = false;
        if let Some(source) = source {
            is_agents = source.commands().is_running();
            source.ivars().popups.borrow_mut().push(popup);
        }
        if let Some(app) = app {
            // SAFETY: both windows are live. `window_will_close` parts them.
            unsafe { app.addChildWindow_ordered(&window, NSWindowOrderingMode::Above) };
            // An agent's popup leaves the keyboard where it is, and one of a hidden
            // window comes with it.
            if !is_agents && app.isVisible() {
                window.makeKeyAndOrderFront(None);
            }
        }
        Retained::into_super(web_view)
    }

    /// The popup of this page that has the keyboard, itself or in a dialog.
    pub fn active_popup(&self) -> Option<Retained<Page>> {
        let popups = self.ivars().popups.borrow();
        let is_active = |popup: &&Retained<Page>| {
            let window = popup.ivars().popup.get();
            window.is_some_and(|window| window.isMainWindow())
        };
        popups.iter().find(is_active).cloned()
    }

    fn forget_popup(&self, popup: &Page) {
        let mut popups = self.ivars().popups.borrow_mut();
        popups.retain(|other| !std::ptr::eq(&**other, popup));
    }

    fn receive(&self, message: guest::Message, frame: Retained<WKFrameInfo>) {
        // SAFETY: a plain getter on the main thread.
        let is_main_frame = unsafe { frame.isMainFrame() };
        let is_silent = self.ivars().popup.get().is_some() || self.is_document();
        match message {
            guest::Message::Menu(mut target) => {
                if self.is_remote() {
                    target.link = loopback::real(&target.link);
                    target.image = loopback::aliased(&target.image);
                }
                self.web_view().set_menu_target(target);
            }
            guest::Message::FrameStart if is_main_frame => {
                self.ivars().frame_loaded.set(false);
                emit(self.id(), |events, browser_id| {
                    events.on_frame_start(PageReference { browser_id })
                });
            }
            guest::Message::FrameLoad if is_main_frame => {
                if self.ivars().frame_loaded.replace(true) {
                    self.report_frame_navigation();
                }
            }
            guest::Message::FrameMessage(message) if is_main_frame => {
                let (json, error) = match message {
                    Ok(json) => (json, String::new()),
                    Err(error) => (String::new(), error),
                };
                emit(self.id(), |events, browser_id| {
                    events.on_frame_message(FrameMessage {
                        browser_id,
                        json,
                        error,
                    });
                });
            }
            guest::Message::Room { document, content } if self.is_frame() => {
                self.web_view().set_room(Some(Room { document, content }));
            }
            guest::Message::FrameStart
            | guest::Message::FrameLoad
            | guest::Message::FrameMessage(_)
            | guest::Message::Room { .. } => {}
            _ if is_silent => {}
            guest::Message::Frame => {
                if !is_main_frame {
                    self.ivars().frames.borrow_mut().push(frame);
                }
            }
            guest::Message::Ready => {
                emit(self.id(), |events, browser_id| {
                    events.on_page_ready(PageReference { browser_id })
                });
            }
            // The error page is at the address that did not load, which has no icon.
            guest::Message::Icon(_) if self.ivars().error_page.borrow().is_some() => {}
            guest::Message::Icon(url) => {
                if self.ivars().icon_source.replace(url.clone()) != url {
                    if self.is_remote() && url.starts_with("http") {
                        icon::load(self, url, self.mtm());
                    } else {
                        self.set_icon(&url, url.clone());
                    }
                }
            }
            guest::Message::Log(log) => emit(self.id(), |events, browser_id| {
                events.on_console_message(PageConsoleMessage {
                    browser_id,
                    level: log.level,
                    message: log.message,
                    source: self.real(log.source),
                    line: log.line,
                });
            }),
            guest::Message::Background(own) => self.web_view().draw_background(own),
            guest::Message::Key(key) => emit(self.id(), |events, browser_id| {
                events.on_page_key(PageKey {
                    browser_id,
                    key: key.key,
                    code: key.code,
                    alt: key.alt,
                    control: key.control,
                    meta: key.meta,
                    shift: key.shift,
                    repeat: key.repeat,
                    phase: key.phase,
                });
            }),
        }
    }
}

type ScriptResult = Result<Option<String>, String>;
type ScriptCompletion = block2::RcBlock<dyn Fn(*mut AnyObject, *mut NSError)>;

/// What WebKit calls with the value of a script, and where it arrives.
fn script_completion() -> (ScriptCompletion, oneshot::Receiver<ScriptResult>) {
    let (done, finished) = oneshot::channel();
    let done = Cell::new(Some(done));
    let completion = block2::RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
        // SAFETY: WebKit passes null or a live object for each.
        let (value, error) = unsafe { (value.as_ref(), error.as_ref()) };
        let result = match error {
            Some(error) => script_error(error),
            None => Ok(value.and_then(json)),
        };
        if let Some(done) = done.take() {
            let _ = done.send(result);
        }
    });
    (completion, finished)
}

/// The JSON of a script's value. WebKit hands it over as Foundation objects.
fn json(value: &AnyObject) -> Option<String> {
    if value.downcast_ref::<NSNull>().is_some() {
        return None;
    }
    // JSON's own rules want a list or an object at the top.
    let list = NSArray::from_slice(&[value]);
    // SAFETY: the list is checked to be one that has a JSON form.
    let data = unsafe {
        if !NSJSONSerialization::isValidJSONObject(&list) {
            return None;
        }
        NSJSONSerialization::dataWithJSONObject_options_error(&list, NSJSONWritingOptions::empty())
    };
    let text = String::from_utf8(data.ok()?.to_vec()).ok()?;
    Some(text.strip_prefix('[')?.strip_suffix(']')?.to_string())
}

/// The exception of a script, which WebKit keeps beside its own description.
fn script_error(error: &NSError) -> Result<Option<String>, String> {
    // The script ran, and its value has no JSON form.
    if error.code() == WKErrorCode::JavaScriptResultTypeIsUnsupported.0 {
        return Ok(None);
    }
    let message = error
        .userInfo()
        .objectForKey(ns_string!("WKJavaScriptExceptionMessage"))
        .and_then(|message| message.downcast::<NSString>().ok());
    let message = message.unwrap_or_else(|| error.localizedDescription());
    Err(message.to_string())
}

#[cfg(test)]
mod tests {
    use objc2_foundation::{NSArray, NSNull, NSNumber, NSObject, NSString};

    use super::json;

    #[test]
    fn values_of_scripts_have_their_json() {
        assert_eq!(json(&NSNull::null()), None);
        assert_eq!(json(&NSObject::new()), None);
        assert_eq!(json(&NSNumber::new_i32(3)).as_deref(), Some("3"));
        let text = NSString::from_str("a \"b\"");
        assert_eq!(json(&text).as_deref(), Some(r#""a \"b\"""#));
        let list = NSArray::from_slice(&[&*text]);
        assert_eq!(json(&list).as_deref(), Some(r#"["a \"b\""]"#));
    }
}
