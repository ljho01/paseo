//! Whether a page is told that the user wants dark colors. The app gives its window the look of its
//! own theme, and pages follow the system all the same, as in Chromium.

use std::ffi::c_void;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAppearance, NSApplication};
use objc2_foundation::{
    ns_string, NSDictionary, NSKeyValueObservingOptions, NSObject,
    NSObjectNSKeyValueObserverRegistration, NSObjectProtocol, NSString,
};

thread_local! {
    static WATCH: Retained<Watch> = Watch::start(super::main_thread());
}

define_class!(
    /// Tells the pages that the system changed. AppKit does not while their window has its own look.
    // SAFETY: NSObject has no subclassing requirements, and the class has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PaseoBrowserAppearanceWatch"]
    struct Watch;

    unsafe impl NSObjectProtocol for Watch {}

    impl Watch {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn changed(
            &self,
            _path: Option<&NSString>,
            _object: Option<&AnyObject>,
            _change: Option<&NSDictionary>,
            _context: *mut c_void,
        ) {
            for page in super::all_pages() {
                page.web_view().viewDidChangeEffectiveAppearance();
            }
        }
    }
);

impl Watch {
    fn start(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: the superclass's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![mtm.alloc::<Self>(), init] };
        // SAFETY: the application and this object both live until the process ends.
        unsafe {
            NSApplication::sharedApplication(mtm).addObserver_forKeyPath_options_context(
                &this,
                ns_string!("effectiveAppearance"),
                NSKeyValueObservingOptions::empty(),
                std::ptr::null_mut(),
            );
        }
        this
    }
}

/// The look of the system, which pages have whatever their window looks like.
pub fn of_system(mtm: MainThreadMarker) -> Retained<NSAppearance> {
    WATCH.with(|_| ());
    NSApplication::sharedApplication(mtm).effectiveAppearance()
}
