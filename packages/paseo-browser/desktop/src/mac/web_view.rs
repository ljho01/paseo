//! The `WKWebView` of a page or popup: its keys, menu, zoom and inspector.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAppearance, NSApplication, NSDraggingItem, NSDraggingSession, NSEvent, NSEventModifierFlags,
    NSEventPhase, NSMenu, NSMenuItem, NSView, NSWindow,
};
use objc2_foundation::{
    NSArray, NSNotFound, NSObjectProtocol, NSRange, NSRect, NSSize, NSString, NSURLRequest, NSURL,
};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration};
use rn_gpui_module::HostId;

use super::stand_in::{KeyContext, StandInWindow};
use super::{appearance, download, emit, guest, guest::MenuTarget, menu};
use crate::policy::{self, Modifiers, ReservedKey};
use crate::{PageId, PageReference};

/// Chromium's zoom shortcuts take half a level.
const ZOOM_STEP: f64 = 0.5;

pub struct WebViewIvars {
    /// The page's id, or for a popup that of the page it came from.
    id: PageId,
    is_popup: bool,
    zoom_level: Cell<f64>,
    menu_target: RefCell<MenuTarget>,
    /// How many things need the page to believe that it has the keyboard.
    emulations: Cell<usize>,
    /// Takes the keys instead of the system's input method while there is one.
    key_context: RefCell<Option<Retained<KeyContext>>>,
    /// The page began to drag something while it was emulated.
    drags: Cell<bool>,
    /// The size the page has whatever shows it, or zero.
    fixed_size: Cell<NSSize>,
    /// The page is stretched for a picture of all of it.
    stretched: Cell<bool>,
    /// What can scroll in the frame of a page that is there for one.
    room: Cell<Option<Room>>,
    /// Whether the scrolling that is on goes to what is behind the page.
    passes_wheel: Cell<Option<bool>>,
}

/// How far the document of a frame, and what is under the pointer in it, can scroll.
#[derive(Clone, Copy, Default)]
pub struct Room {
    pub document: guest::Room,
    pub content: guest::Room,
}

define_class!(
    // SAFETY: the overrides keep WKWebView's behavior, and the class has no `Drop`.
    #[unsafe(super(WKWebView))]
    #[thread_kind = MainThreadOnly]
    #[name = "PaseoBrowserWebView"]
    #[ivars = WebViewIvars]
    pub struct PageWebView;

    impl PageWebView {
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> Bool {
            Bool::new(self.key_equivalent(event))
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            // SAFETY: a plain getter on the main thread.
            let behind = unsafe { self.nextResponder() }.filter(|_| self.passes_wheel(event));
            match behind {
                Some(behind) => behind.scrollWheel(event),
                // SAFETY: the superclass has the method with this signature.
                None => unsafe { msg_send![super(self), scrollWheel: event] },
            }
        }

        #[unsafe(method_id(effectiveAppearance))]
        fn effective_appearance(&self) -> Retained<NSAppearance> {
            appearance::of_system(self.mtm())
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> Bool {
            // SAFETY: the superclass has the method with this signature.
            let became: Bool = unsafe { msg_send![super(self), becomeFirstResponder] };
            if became.as_bool() && !self.ivars().is_popup {
                emit(&self.ivars().id, |events, browser_id| {
                    events.on_page_focus(PageReference { browser_id })
                });
            }
            became
        }

        #[unsafe(method_id(window))]
        fn window_of_page(&self) -> Option<Retained<NSWindow>> {
            let window = self.real_window();
            if self.is_emulated() {
                window.map(|window| StandInWindow::of(window, self))
            } else {
                window
            }
        }

        // WebKit drops the moves of a pointer that is outside of this, and of a
        // hidden page nothing is visible.
        #[unsafe(method(visibleRect))]
        fn visible_rect(&self) -> NSRect {
            if self.is_emulated() {
                return self.bounds();
            }
            // SAFETY: the superclass has the method with this signature.
            unsafe { msg_send![super(self), visibleRect] }
        }

        #[unsafe(method_id(_web_superInputContext))]
        fn input_context(&self) -> Option<Retained<AnyObject>> {
            let context = self.ivars().key_context.borrow().clone();
            // SAFETY: WebKit only sends messages to the context.
            context
                .map(|context| unsafe { Retained::cast_unchecked(context) })
                .or_else(|| self.system_input_context())
        }

        #[unsafe(method_id(beginDraggingSessionWithItems:event:source:))]
        fn begin_dragging(
            &self,
            items: &NSArray<NSDraggingItem>,
            event: &NSEvent,
            source: &AnyObject,
        ) -> Retained<NSDraggingSession> {
            if self.is_emulated() {
                self.ivars().drags.set(true);
                // SAFETY: a plain constructor. WebKit only sets its properties.
                return unsafe { msg_send![objc2::class!(NSDraggingSession), new] };
            }
            // SAFETY: the superclass has the method with this signature.
            unsafe {
                msg_send![super(self), beginDraggingSessionWithItems: items, event: event, source: source]
            }
        }

        #[unsafe(method(willOpenMenu:withEvent:))]
        fn will_open_menu(&self, menu: &NSMenu, event: &NSEvent) {
            // SAFETY: the superclass has the method with this signature.
            let _: () = unsafe { msg_send![super(self), willOpenMenu: menu, withEvent: event] };
            menu::rebuild(menu, &self.ivars().menu_target.borrow(), self);
        }

        #[unsafe(method(paseoOpenLink:))]
        fn open_link(&self, _sender: Option<&NSMenuItem>) {
            let link = self.ivars().menu_target.borrow().link.clone();
            download::open_outside(&link);
        }

        #[unsafe(method(paseoCopyLink:))]
        fn copy_link(&self, _sender: Option<&NSMenuItem>) {
            let link = self.ivars().menu_target.borrow().link.clone();
            super::copy_to_clipboard(&crate::ClipboardContent {
                text: Some(link),
                image_data_url: None,
            });
        }

        #[unsafe(method(paseoSaveImage:))]
        fn save_image(&self, _sender: Option<&NSMenuItem>) {
            let image = self.ivars().menu_target.borrow().image.clone();
            let page = super::page(&self.ivars().id);
            let is_remote = page.is_some_and(|page| page.is_remote());
            download::start(self, &image, is_remote);
        }
    }

    unsafe impl NSObjectProtocol for PageWebView {}
);

impl PageWebView {
    /// The app window that the page belongs to, wherever it is shown.
    pub fn window_id(&self) -> HostId {
        self.ivars().id.window
    }

    pub fn new(
        id: &PageId,
        is_popup: bool,
        frame: NSRect,
        configuration: &WKWebViewConfiguration,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(WebViewIvars {
            id: id.clone(),
            is_popup,
            zoom_level: Cell::new(0.0),
            menu_target: RefCell::default(),
            emulations: Cell::new(0),
            key_context: RefCell::new(None),
            drags: Cell::new(false),
            fixed_size: Cell::new(NSSize::ZERO),
            stretched: Cell::new(false),
            room: Cell::new(None),
            passes_wheel: Cell::new(None),
        });
        // SAFETY: the superclass's designated initializer.
        let this: Retained<Self> =
            unsafe { msg_send![super(this), initWithFrame: frame, configuration: configuration] };
        this.draw_background(is_popup);
        if !is_popup {
            // SAFETY: a plain setter on the main thread.
            unsafe { this.setPageZoom(super::ZOOM_FACTOR.get()) };
        }
        this
    }

    /// Whether WebKit fills what the page leaves clear. The pane shows through
    /// a page without a background. One that has its own needs the filling for
    /// the tracks of its scroll bars, which would show the pane too.
    pub fn draw_background(&self, draws: bool) {
        if self.respondsToSelector(sel!(_setDrawsBackground:)) {
            // SAFETY: the selector is there, and takes a BOOL as
            // `WKWebViewPrivate.h` says.
            let _: () = unsafe { msg_send![self, _setDrawsBackground: draws] };
        }
    }

    pub fn set_menu_target(&self, target: MenuTarget) {
        self.ivars().menu_target.replace(target);
    }

    /// The window of the page, which `window` hides while the page is emulated.
    pub fn real_window(&self) -> Option<Retained<NSWindow>> {
        // SAFETY: the superclass has the method with this signature.
        unsafe { msg_send![super(self), window] }
    }

    pub fn is_emulated(&self) -> bool {
        self.ivars().emulations.get() > 0
    }

    /// Until the result is dropped, the page is told that its window is active
    /// and that it has the keyboard.
    pub fn emulate(&self) -> Emulation {
        let count = &self.ivars().emulations;
        count.set(count.get() + 1);
        if count.get() == 1 {
            self.suppress_first_responder(true);
        }
        Emulation(self.retain())
    }

    /// Whether the page may not take the keyboard by itself.
    fn suppress_first_responder(&self, suppresses: bool) {
        if self.respondsToSelector(sel!(_setShouldSuppressFirstResponderChanges:)) {
            // SAFETY: the selector is there, and takes a BOOL as
            // `WKWebViewPrivateForTesting.h` says.
            let _: () =
                unsafe { msg_send![self, _setShouldSuppressFirstResponderChanges: suppresses] };
        }
    }

    pub fn take_drag(&self) -> bool {
        self.ivars().drags.take()
    }

    pub fn set_key_context(&self, context: Option<Retained<KeyContext>>) {
        self.ivars().key_context.replace(context);
    }

    pub fn system_input_context(&self) -> Option<Retained<AnyObject>> {
        // SAFETY: the superclass has the method, which `WKWebViewMac.mm` calls.
        unsafe { msg_send![super(self), _web_superInputContext] }
    }

    /// WebKit's own way to become active, without the report that the user did it.
    pub fn activate(&self) {
        // SAFETY: the superclass has the methods with these signatures.
        unsafe {
            let _: () = msg_send![self, viewDidMoveToWindow];
            let _: Bool = msg_send![super(self), becomeFirstResponder];
        }
    }

    /// Types at the caret.
    pub fn type_text(&self, text: &str) {
        let place = NSRange::new(NSNotFound as usize, 0);
        // SAFETY: a web view is an `NSTextInputClient`.
        let _: () = unsafe {
            msg_send![self, insertText: &*NSString::from_str(text), replacementRange: place]
        };
    }

    pub fn fixed_size(&self) -> Option<NSSize> {
        let size = self.ivars().fixed_size.get();
        (size.width > 0.0 && size.height > 0.0).then_some(size)
    }

    pub fn set_fixed_size(&self, size: NSSize) {
        self.ivars().fixed_size.set(size);
    }

    pub fn is_stretched(&self) -> bool {
        self.ivars().stretched.get()
    }

    pub fn set_stretched(&self, stretched: bool) {
        self.ivars().stretched.set(stretched);
    }

    pub fn set_room(&self, room: Option<Room>) {
        self.ivars().room.set(room);
    }

    /// Whether the event is for what is behind the page, as a browser gives a list the
    /// events that a frame in it has no use for. What a gesture began with gets all of it.
    fn passes_wheel(&self, event: &NSEvent) -> bool {
        let Some(room) = self.ivars().room.get() else {
            return false;
        };
        let (phase, momentum) = (event.phase(), event.momentumPhase());
        let is_gesture = phase != NSEventPhase::None || momentum != NSEventPhase::None;
        let passes = &self.ivars().passes_wheel;
        if !is_gesture || phase.intersects(NSEventPhase::MayBegin | NSEventPhase::Began) {
            passes.set(None);
        }
        let (x, y) = (event.scrollingDeltaX(), event.scrollingDeltaY());
        if passes.get().is_none() && (x != 0.0 || y != 0.0) {
            let scrolls = super::page(&self.ivars().id).is_some_and(|page| page.frame_scrolls());
            let takes = room.content.takes(x, y) || (scrolls && room.document.takes(x, y));
            passes.set(Some(!takes));
        }
        passes.get().unwrap_or(false)
    }

    pub fn has_keyboard(&self) -> bool {
        let responder = self
            .real_window()
            .and_then(|window| window.firstResponder());
        responder
            .and_then(|responder| responder.downcast::<NSView>().ok())
            .is_some_and(|view| view.isDescendantOf(self))
    }

    /// The page sees keys before the app, and WebKit sends those it leaves unused
    /// again. Then it is the turn of the app's menu, whose zoom is that of the
    /// app's window. A popup is a window of its own, and reloads and zooms by itself.
    fn key_equivalent(&self, event: &NSEvent) -> bool {
        if !self.has_keyboard() {
            return false;
        }
        let flags = event.modifierFlags();
        let modifiers = Modifiers {
            command: flags.contains(NSEventModifierFlags::Command),
            control: flags.contains(NSEventModifierFlags::Control),
            option: flags.contains(NSEventModifierFlags::Option),
            shift: flags.contains(NSEventModifierFlags::Shift),
        };
        let key = event
            .charactersIgnoringModifiers()
            .map(|key| key.to_string())
            .unwrap_or_default();
        let ivars = self.ivars();
        if !ivars.is_popup {
            if let Some(reserved) = policy::reserved_key(&key, modifiers) {
                self.perform(reserved);
                return true;
            }
        }
        // SAFETY: the superclass has the method with this signature.
        let handled: Bool = unsafe { msg_send![super(self), performKeyEquivalent: event] };
        if handled.as_bool() {
            return true;
        }
        if !modifiers.command && !modifiers.control {
            return false;
        }
        if ivars.is_popup && modifiers.command && !modifiers.control && !modifiers.option {
            let command = match key.as_str() {
                "=" | "+" => "zoom-in",
                "-" => "zoom-out",
                "0" => "actual-size",
                "r" | "R" if modifiers.shift => "force-reload",
                "r" | "R" => "reload",
                "w" => {
                    if let Some(window) = self.real_window() {
                        window.performClose(None);
                    }
                    return true;
                }
                _ => return self.offer_to_menu(event),
            };
            return self.command_popup(command);
        }
        self.offer_to_menu(event)
    }

    /// Does what the View menu says to a popup, and returns whether it knows how.
    pub fn command_popup(&self, command: &str) -> bool {
        match command {
            "reload" => self.reload_page(false),
            "force-reload" => self.reload_page(true),
            "zoom-in" => self.zoom_by(ZOOM_STEP),
            "zoom-out" => self.zoom_by(-ZOOM_STEP),
            "actual-size" => self.zoom_by(0.0),
            _ => return false,
        }
        true
    }

    /// The key ends here either way: the app's shortcuts come from the page's
    /// own script, which knows whether the page used the key.
    fn offer_to_menu(&self, event: &NSEvent) -> bool {
        if let Some(menu) = NSApplication::sharedApplication(self.mtm()).mainMenu() {
            menu.performKeyEquivalent(event);
        }
        true
    }

    fn perform(&self, key: ReservedKey) {
        match key {
            ReservedKey::FocusUrl => {
                emit(&self.ivars().id, |events, browser_id| {
                    events.on_focus_url_request(PageReference { browser_id })
                });
            }
            ReservedKey::Reload => match super::page(&self.ivars().id) {
                Some(page) if page.is_loading() => page.stop(),
                _ => self.reload_page(false),
            },
            ReservedKey::ForceReload => self.reload_page(true),
        }
    }

    pub fn reload_page(&self, ignore_cache: bool) {
        // SAFETY: plain calls on the main thread.
        unsafe {
            if ignore_cache {
                self.reloadFromOrigin();
            } else {
                self.reload();
            }
        }
    }

    /// Closes the page if it does not ask to stay. Returns whether its window can
    /// close at once, without `webViewDidClose:`.
    pub fn try_close(&self) -> bool {
        if !self.respondsToSelector(sel!(_tryClose)) {
            return true;
        }
        // SAFETY: the selector is there, and returns a BOOL as
        // `WKWebViewPrivate.h` says.
        unsafe { msg_send![self, _tryClose] }
    }

    /// Ends the page, whoever still holds the view. Until then a page that opened it
    /// takes it for open, and gets it again for the same name.
    pub fn end(&self) {
        if self.respondsToSelector(sel!(_close)) {
            // SAFETY: the selector is there, and takes nothing.
            let _: () = unsafe { msg_send![self, _close] };
        }
    }

    /// Where the page is, without the place that a load is on its way to.
    pub fn committed_url(&self) -> Option<Retained<NSURL>> {
        // SAFETY: plain getters on the main thread. The private one is checked, and
        // `WKWebViewPrivate.h` declares it as an NSURL.
        unsafe {
            if self.respondsToSelector(sel!(_committedURL)) {
                msg_send![self, _committedURL]
            } else {
                self.URL()
            }
        }
    }

    fn zoom_by(&self, levels: f64) {
        let level = &self.ivars().zoom_level;
        level.set(if levels == 0.0 {
            0.0
        } else {
            (level.get() + levels).clamp(*policy::ZOOM_LEVELS.start(), *policy::ZOOM_LEVELS.end())
        });
        // SAFETY: a plain setter on the main thread.
        unsafe { self.setPageZoom(policy::zoom_scale(level.get())) };
    }

    /// Opens WebKit's inspector in a window of its own. Only its own menu item
    /// opens it through public API, so this checks for each private name.
    pub fn open_inspector(&self) -> bool {
        // SAFETY: each selector is checked, and takes and returns what WebKit's
        // `WKPreferencesPrivate.h`, `WKWebViewPrivate.h` and `_WKInspector.h` say.
        unsafe {
            let preferences = self.configuration().preferences();
            if !preferences.respondsToSelector(sel!(_setDeveloperExtrasEnabled:))
                || !self.respondsToSelector(sel!(_inspector))
            {
                return false;
            }
            let _: () = msg_send![&*preferences, _setDeveloperExtrasEnabled: true];
            let inspector: Option<Retained<AnyObject>> = msg_send![self, _inspector];
            let Some(inspector) = inspector else {
                return false;
            };
            let _: () = msg_send![&*inspector, show];
            let _: () = msg_send![&*inspector, detach];
        }
        true
    }
}

pub struct Emulation(Retained<PageWebView>);

impl Drop for Emulation {
    fn drop(&mut self) {
        let count = &self.0.ivars().emulations;
        count.set(count.get() - 1);
        if count.get() == 0 {
            self.0.suppress_first_responder(false);
        }
    }
}

pub fn request(url: &str) -> Option<Retained<NSURLRequest>> {
    NSURL::URLWithString(&NSString::from_str(url)).map(|url| NSURLRequest::requestWithURL(&url))
}
