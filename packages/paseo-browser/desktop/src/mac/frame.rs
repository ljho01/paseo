//! Where a page is: in the view that shows it, or parked out of sight.

use std::cell::RefCell;
use std::collections::BTreeMap;

use gpui::{App, AsyncApp};
use objc2::rc::{Retained, Weak};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSEvent, NSResponder, NSView, NSWindow, NSWindowOrderingMode};
use objc2_foundation::{NSObjectProtocol, NSPoint, NSRect, NSSize};
use objc2_web_kit::WKFullscreenState;
use react_native_gpui::native_app_window;
use rn_gpui_module::HostId;

use super::page::Page;
use super::web_view::PageWebView;
use crate::PageId;

/// The size of a page that no view has shown yet.
const UNSEEN_SIZE: NSSize = NSSize::new(1280.0, 800.0);

thread_local! {
    /// The views on screen, the one that mounted last at the end.
    static FRAMES: RefCell<Vec<Weak<PageFrame>>> = const { RefCell::new(Vec::new()) };
    static APP: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
    /// Where the pages of an app window are parked before a view has shown one.
    static WINDOWS: RefCell<BTreeMap<HostId, Weak<NSWindow>>> =
        const { RefCell::new(BTreeMap::new()) };
}

pub fn install(cx: &mut App) {
    APP.set(Some(cx.to_async()));
}

/// Remembers the window for `park`, which AppKit calls at times when the app
/// cannot be asked. This is for a call from JS.
pub fn find_window(id: HostId) {
    let app = APP.with_borrow(Clone::clone);
    let window = app.and_then(|app| app.update(|cx| native_app_window(cx, id)));
    // SAFETY: the pointer is a live window, which is retained here.
    let window = window.and_then(|window| unsafe { Retained::retain(window.cast::<NSWindow>()) });
    WINDOWS.with_borrow_mut(|windows| {
        windows.retain(|_, window| window.load().is_some());
        if let Some(window) = window {
            windows.insert(id, Weak::from_retained(&window));
        }
    });
}

define_class!(
    /// The view behind one `PaseoBrowserPageView`. It borrows the page.
    // SAFETY: NSView has no subclassing requirements that these methods break,
    // and the class has no `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "PaseoBrowserPageFrame"]
    #[ivars = RefCell<PageId>]
    pub struct PageFrame;

    impl PageFrame {
        #[unsafe(method(viewDidMoveToWindow))]
        fn view_did_move_to_window(&self) {
            // SAFETY: NSView owns the window and visibility bookkeeping.
            let _: () = unsafe { msg_send![super(self), viewDidMoveToWindow] };
            self.place_page();
        }

        #[unsafe(method(viewDidHide))]
        fn view_did_hide(&self) {
            // SAFETY: the superclass has the method with this signature.
            let _: () = unsafe { msg_send![super(self), viewDidHide] };
            self.place_page();
        }

        #[unsafe(method(viewDidUnhide))]
        fn view_did_unhide(&self) {
            // SAFETY: the superclass has the method with this signature.
            let _: () = unsafe { msg_send![super(self), viewDidUnhide] };
            self.place_page();
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            // SAFETY: the superclass has the method with this signature.
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            if size.width > 0.0 && size.height > 0.0 {
                self.place_page();
            }
        }

        // As in a browser, keys that the page leaves unused go nowhere: the page
        // hands the app's shortcuts over itself.
        #[unsafe(method(keyDown:))]
        fn key_down(&self, _event: &NSEvent) {}

        #[unsafe(method(keyUp:))]
        fn key_up(&self, _event: &NSEvent) {}

        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, _event: &NSEvent) {}
    }

    unsafe impl NSObjectProtocol for PageFrame {}
);

impl PageFrame {
    pub fn new(id: &PageId, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(RefCell::new(id.clone()));
        // SAFETY: the superclass's initializer.
        let this: Retained<Self> =
            unsafe { msg_send![super(this), initWithFrame: NSRect::default()] };
        this.setClipsToBounds(true);
        FRAMES.with_borrow_mut(|frames| {
            frames.retain(|frame| frame.load().is_some());
            frames.push(Weak::from_retained(&this));
        });
        this
    }

    pub fn show(&self, id: &PageId) {
        let previous = self.ivars().replace(id.clone());
        if previous != *id {
            if let Some(page) = super::page(&previous) {
                place(&page);
            }
            self.place_page();
        }
    }

    fn place_page(&self) {
        let id = self.ivars().borrow().clone();
        if let Some(page) = super::page(&id) {
            place(&page);
        }
    }

    fn shows(&self, id: &PageId) -> bool {
        *self.ivars().borrow() == *id
            && self.window().is_some()
            && !self.isHiddenOrHasHiddenAncestor()
    }
}

define_class!(
    /// Keeps a detached tab in its window at its last size. Automation can wake
    /// this transparent host without moving the page or claiming the keyboard.
    // SAFETY: NSView has no subclassing requirements that these methods break,
    // and the class has no `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "PaseoBrowserParkedPage"]
    pub struct ParkedPage;

    impl ParkedPage {
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> Option<Retained<NSView>> {
            None
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, _event: &NSEvent) {}

        #[unsafe(method(keyUp:))]
        fn key_up(&self, _event: &NSEvent) {}
    }

    unsafe impl NSObjectProtocol for ParkedPage {}
);

/// Moves the page to the view that shows it, or parks it.
pub fn place(page: &Page) {
    let web_view = page.web_view();
    // A page in full screen is in WebKit's own window until it leaves.
    // SAFETY: a plain getter.
    if unsafe { web_view.fullscreenState() } != WKFullscreenState::NotInFullscreen {
        return;
    }
    let frame = FRAMES.with_borrow(|frames| {
        let mut frames = frames.iter().rev().filter_map(Weak::load);
        frames.find(|frame| frame.shows(page.id()))
    });
    match frame {
        Some(frame) => {
            if !is_in(web_view, &frame) {
                let had_keyboard = web_view.has_keyboard();
                let parked = parked_place(web_view);
                frame.addSubview(web_view);
                if let Some(parked) = parked {
                    parked.removeFromSuperview();
                }
                if had_keyboard {
                    focus(web_view);
                }
            }
            fit(&frame, web_view);
        }
        None => {
            park(web_view);
            sync_parked(page);
        }
    }
}

fn is_in(web_view: &PageWebView, parent: &NSView) -> bool {
    // SAFETY: a plain getter; the superview is retained while it is compared.
    unsafe { web_view.superview() }.is_some_and(|view| std::ptr::eq(&*view, parent))
}

fn parked_place(web_view: &PageWebView) -> Option<Retained<ParkedPage>> {
    // SAFETY: a plain getter; the result is retained.
    unsafe { web_view.superview() }.and_then(|view| view.downcast::<ParkedPage>().ok())
}

pub fn is_parked(web_view: &PageWebView) -> bool {
    parked_place(web_view).is_some()
}

/// Zero alpha alone leaves every background tab painting at display speed. Hide
/// only the parking host: the page stays attached, and a live frame never inherits
/// the hidden flag. A command needs presentation callbacks even off screen.
pub(super) fn sync_parked(page: &Page) {
    if let Some(host) = parked_place(page.web_view()) {
        // Plugin documents have no partition and can measure themselves while parked.
        let hidden = !page.partition().is_empty() && !page.commands().needs_frames();
        if host.isHidden() != hidden {
            host.setHidden(hidden);
        }
    }
}

/// A view gets its size after it is attached, and a page must not be laid out
/// for no size in between. A page with a size of its own is at the top left.
fn fit(frame: &PageFrame, web_view: &PageWebView) {
    let bounds = frame.bounds();
    if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 || web_view.is_stretched() {
        return;
    }
    let place = match web_view.fixed_size() {
        Some(size) => NSRect::new(NSPoint::new(0.0, bounds.size.height - size.height), size),
        None => bounds,
    };
    if web_view.frame() != place {
        web_view.setFrame(place);
    }
}

/// Gives the page a size of its own, or with zeros that of the view that shows it.
pub fn resize(page: &Page, size: NSSize) {
    let web_view = page.web_view();
    web_view.set_fixed_size(size);
    if parked_place(web_view).is_none() {
        return place(page);
    }
    if let (Some(size), false) = (web_view.fixed_size(), web_view.is_stretched()) {
        web_view.setFrameSize(size);
    }
}

fn park(web_view: &PageWebView) {
    if parked_place(web_view).is_some_and(|place| place.window().is_some()) {
        return;
    }
    let mtm = web_view.mtm();
    // AppKit takes the keyboard from a view that is hidden or leaves its window
    // without telling it, and the page would think it is still focused. In a
    // window only AppKit may call `resignFirstResponder`: WebKit throws.
    match web_view.real_window() {
        Some(window) => {
            if web_view.has_keyboard() {
                window.makeFirstResponder(None);
            }
        }
        None => {
            web_view.resignFirstResponder();
        }
    }
    let window = web_view
        .real_window()
        .or_else(|| app_window(web_view.window_id(), mtm));
    let Some(content) = window.and_then(|window| window.contentView()) else {
        web_view.removeFromSuperview();
        return;
    };
    let point = NSRect::new(NSPoint::default(), NSSize::new(1.0, 1.0));
    // SAFETY: the superclass's initializer.
    let place: Retained<ParkedPage> =
        unsafe { msg_send![super(mtm.alloc().set_ivars(())), initWithFrame: point] };
    place.setClipsToBounds(true);
    place.setAlphaValue(0.0);
    let size = web_view.fixed_size().unwrap_or(web_view.frame().size);
    let size = if size.width > 1.0 && size.height > 1.0 {
        size
    } else {
        UNSEEN_SIZE
    };
    place.addSubview(web_view);
    web_view.setFrame(NSRect::new(NSPoint::default(), size));
    content.addSubview_positioned_relativeTo(&place, NSWindowOrderingMode::Below, None);
}

/// Takes the page out of its window for good.
pub fn remove(web_view: &PageWebView) {
    let parked = parked_place(web_view);
    web_view.removeFromSuperview();
    if let Some(parked) = parked {
        parked.removeFromSuperview();
    }
}

/// A window for a page that has not been in one.
fn app_window(id: HostId, mtm: MainThreadMarker) -> Option<Retained<NSWindow>> {
    let own = WINDOWS.with_borrow(|windows| windows.get(&id)?.load());
    if own.is_some() {
        return own;
    }
    let shown = FRAMES.with_borrow(|frames| {
        let mut frames = frames.iter().rev().filter_map(Weak::load);
        frames.find_map(|frame| frame.window())
    });
    let app = NSApplication::sharedApplication(mtm);
    shown.or_else(|| app.mainWindow()).or_else(|| {
        let mut windows = app.windows().into_iter();
        windows.find(|window| window.canBecomeMainWindow())
    })
}

/// Gives the page the keyboard, if a view shows it.
pub fn focus(web_view: &PageWebView) -> bool {
    if parked_place(web_view).is_some() {
        return false;
    }
    let responder: &NSResponder = web_view;
    web_view
        .real_window()
        .is_some_and(|window| window.makeFirstResponder(Some(responder)))
}
