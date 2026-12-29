//! Objects that stand between a page and AppKit while an agent acts on it.
//!
//! WebKit asks its window whether the page is active, takes text from the
//! system's input method, sends a key that the page leaves unused to the app
//! again, and hands a drag to the system. An agent's input must do none of that
//! to the person at the keyboard, so these answer in AppKit's place.

use std::cell::Cell;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Once, OnceLock};

use block2::DynBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, NSObject, Sel};
use objc2::{
    define_class, msg_send, sel, AnyThread, ClassType, DefinedClass, MainThreadOnly, Message,
};
use objc2_app_kit::{
    NSDragOperation, NSEvent, NSEventType, NSPasteboard, NSPasteboardNameDrag, NSResponder,
    NSWindow, NSWindowOcclusionState,
};
use objc2_foundation::{NSObjectProtocol, NSPoint};

use super::web_view::PageWebView;

define_class!(
    /// The page's window, but key, visible, and with the page as its responder.
    // SAFETY: NSObject has no subclassing requirements, and the class has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PaseoBrowserStandInWindow"]
    #[ivars = (Retained<NSWindow>, Weak<PageWebView>)]
    pub struct StandInWindow;

    impl StandInWindow {
        #[unsafe(method(forwardingTargetForSelector:))]
        fn forwarding_target(&self, _selector: Sel) -> *const NSWindow {
            Retained::as_ptr(&self.ivars().0)
        }

        #[unsafe(method(respondsToSelector:))]
        fn responds_to_selector(&self, selector: Sel) -> bool {
            // SAFETY: the superclass has the method with this signature.
            let own: bool = unsafe { msg_send![super(self), respondsToSelector: selector] };
            own || self.ivars().0.respondsToSelector(selector)
        }

        #[unsafe(method(isKeyWindow))]
        fn is_key_window(&self) -> bool {
            true
        }

        #[unsafe(method(isMainWindow))]
        fn is_main_window(&self) -> bool {
            true
        }

        #[unsafe(method(isVisible))]
        fn is_visible(&self) -> bool {
            true
        }

        #[unsafe(method(occlusionState))]
        fn occlusion_state(&self) -> NSWindowOcclusionState {
            NSWindowOcclusionState::Visible
        }

        #[unsafe(method_id(firstResponder))]
        fn first_responder(&self) -> Option<Retained<NSResponder>> {
            let web_view = self.ivars().1.load();
            // SAFETY: a web view is a responder.
            web_view.map(|web_view| unsafe { Retained::cast_unchecked(web_view) })
        }

        #[unsafe(method(makeFirstResponder:))]
        fn make_first_responder(&self, _responder: Option<&AnyObject>) -> bool {
            true
        }

        /// The suggestions of a field would open over the app.
        #[unsafe(method(addChildWindow:ordered:))]
        fn add_child_window(&self, _window: &AnyObject, _place: isize) {}
    }

    unsafe impl NSObjectProtocol for StandInWindow {}
);

impl StandInWindow {
    pub fn of(window: Retained<NSWindow>, web_view: &PageWebView) -> Retained<NSWindow> {
        let ivars = (window, Weak::new(web_view));
        let this = web_view.mtm().alloc::<Self>().set_ivars(ivars);
        // SAFETY: the superclass's initializer. WebKit only sends messages to
        // the result, and what this class does not answer the window does.
        unsafe {
            let this: Retained<Self> = msg_send![super(this), init];
            Retained::cast_unchecked(this)
        }
    }
}

/// The buttons that an agent holds, or -1 while a person's event is handled.
static HELD_BUTTONS: AtomicIsize = AtomicIsize::new(-1);

/// WebKit asks the system which buttons are down, and an agent's are not. Until
/// the result is dropped, the answer is `buttons`, a bit for each button number.
pub fn hold_buttons(buttons: usize) -> HeldButtons {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        type Getter = extern "C-unwind" fn(*const AnyClass, Sel) -> usize;
        static SYSTEM: OnceLock<Getter> = OnceLock::new();
        extern "C-unwind" fn pressed(class: *const AnyClass, selector: Sel) -> usize {
            match HELD_BUTTONS.load(Ordering::Relaxed) {
                -1 => SYSTEM.get().map_or(0, |system| system(class, selector)),
                held => held as usize,
            }
        }
        let method = NSEvent::class().class_method(sel!(pressedMouseButtons));
        if let Some(method) = method {
            // SAFETY: the method takes nothing and returns an NSUInteger, and so
            // does what replaces it, which calls it unless an agent holds buttons.
            unsafe {
                let _ = SYSTEM.set(std::mem::transmute::<Imp, Getter>(method.implementation()));
                method.set_implementation(std::mem::transmute::<Getter, Imp>(pressed));
            }
        }
    });
    HELD_BUTTONS.store(buttons as isize, Ordering::Relaxed);
    HeldButtons
}

pub struct HeldButtons;

impl Drop for HeldButtons {
    fn drop(&mut self) {
        HELD_BUTTONS.store(-1, Ordering::Relaxed);
    }
}

/// What a key does in a text field.
#[derive(Clone)]
pub enum KeyAction {
    Text(String),
    Command(Sel),
    Nothing,
}

define_class!(
    /// The page's input context for one key, which the system's input method
    /// does not see.
    // SAFETY: NSObject has no subclassing requirements, and the class has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PaseoBrowserKeyContext"]
    #[ivars = (Weak<PageWebView>, KeyAction)]
    pub struct KeyContext;

    impl KeyContext {
        #[unsafe(method(forwardingTargetForSelector:))]
        fn forwarding_target(&self, _selector: Sel) -> *const AnyObject {
            let web_view = self.ivars().0.load();
            let context = web_view.and_then(|web_view| web_view.system_input_context());
            context.map_or(std::ptr::null(), |context| Retained::autorelease_ptr(context))
        }

        #[unsafe(method(handleEventByInputMethod:completionHandler:))]
        fn by_input_method(&self, _event: &AnyObject, done: &DynBlock<dyn Fn(Bool)>) {
            done.call((Bool::NO,));
        }

        #[unsafe(method(handleEventByKeyboardLayout:))]
        fn by_keyboard_layout(&self, _event: &AnyObject) -> bool {
            self.act();
            true
        }

        #[unsafe(method(handleEvent:))]
        fn handle(&self, _event: &AnyObject) -> bool {
            self.act();
            true
        }

        #[unsafe(method(handleEvent:completionHandler:))]
        fn handle_with(&self, _event: &AnyObject, done: &DynBlock<dyn Fn(Bool)>) {
            self.act();
            done.call((Bool::YES,));
        }
    }

    unsafe impl NSObjectProtocol for KeyContext {}
);

impl KeyContext {
    pub fn new(web_view: &PageWebView, action: KeyAction) -> Retained<Self> {
        let ivars = (Weak::new(web_view), action);
        let this = web_view.mtm().alloc::<Self>().set_ivars(ivars);
        // SAFETY: the superclass's initializer.
        unsafe { msg_send![super(this), init] }
    }

    fn act(&self) {
        let (web_view, action) = self.ivars();
        let Some(web_view) = web_view.load() else {
            return;
        };
        match action {
            KeyAction::Text(text) => web_view.type_text(text),
            // SAFETY: the web view takes the messages of AppKit's key bindings.
            KeyAction::Command(command) => unsafe {
                msg_send![&*web_view, doCommandBySelector: *command]
            },
            KeyAction::Nothing => {}
        }
    }
}

define_class!(
    /// A key event that is no key event any more once it is spent. WebKit keeps
    /// the event, and gives it back to the app if the page has no use for it.
    // SAFETY: NSObject has no subclassing requirements, and the class has no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "PaseoBrowserKeyEvent"]
    #[ivars = (Retained<NSEvent>, Cell<bool>)]
    pub struct KeyEvent;

    impl KeyEvent {
        #[unsafe(method(forwardingTargetForSelector:))]
        fn forwarding_target(&self, _selector: Sel) -> *const NSEvent {
            Retained::as_ptr(&self.ivars().0)
        }

        #[unsafe(method(respondsToSelector:))]
        fn responds_to_selector(&self, selector: Sel) -> bool {
            // SAFETY: the superclass has the method with this signature.
            let own: bool = unsafe { msg_send![super(self), respondsToSelector: selector] };
            own || self.ivars().0.respondsToSelector(selector)
        }

        #[unsafe(method(type))]
        fn kind(&self) -> NSEventType {
            if self.ivars().1.get() {
                NSEventType::ApplicationDefined
            } else {
                self.ivars().0.r#type()
            }
        }
    }

    unsafe impl NSObjectProtocol for KeyEvent {}
);

impl KeyEvent {
    pub fn new(event: Retained<NSEvent>) -> Retained<Self> {
        let this = Self::alloc().set_ivars((event, Cell::new(false)));
        // SAFETY: the superclass's initializer.
        unsafe { msg_send![super(this), init] }
    }

    pub fn as_event(&self) -> &NSEvent {
        // SAFETY: WebKit only sends messages to the event, and what this class
        // does not answer the event does.
        unsafe { &*std::ptr::from_ref(self).cast::<NSEvent>() }
    }

    pub fn spend(&self) {
        self.ivars().1.set(true);
    }
}

define_class!(
    /// An `NSDraggingInfo` at a point of the page's window.
    // SAFETY: NSObject has no subclassing requirements, and the class has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PaseoBrowserDrag"]
    #[ivars = (Retained<PageWebView>, NSPoint)]
    pub struct Drag;

    impl Drag {
        #[unsafe(method_id(draggingDestinationWindow))]
        fn window(&self) -> Option<Retained<NSWindow>> {
            self.ivars().0.real_window()
        }

        #[unsafe(method(draggingSourceOperationMask))]
        fn operations(&self) -> NSDragOperation {
            NSDragOperation::Every
        }

        #[unsafe(method(draggingLocation))]
        fn location(&self) -> NSPoint {
            self.ivars().1
        }

        #[unsafe(method(draggedImageLocation))]
        fn image_location(&self) -> NSPoint {
            self.ivars().1
        }

        #[unsafe(method_id(draggedImage))]
        fn image(&self) -> Option<Retained<AnyObject>> {
            None
        }

        #[unsafe(method_id(draggingPasteboard))]
        fn pasteboard(&self) -> Retained<NSPasteboard> {
            // SAFETY: a plain constant.
            NSPasteboard::pasteboardWithName(unsafe { NSPasteboardNameDrag })
        }

        #[unsafe(method(draggingSource))]
        fn source(&self) -> *const PageWebView {
            Retained::as_ptr(&self.ivars().0)
        }

        #[unsafe(method(draggingSequenceNumber))]
        fn sequence_number(&self) -> isize {
            1
        }

        #[unsafe(method(draggingFormation))]
        fn formation(&self) -> isize {
            0
        }

        #[unsafe(method(setDraggingFormation:))]
        fn set_formation(&self, _formation: isize) {}

        #[unsafe(method(animatesToDestination))]
        fn animates(&self) -> bool {
            false
        }

        #[unsafe(method(setAnimatesToDestination:))]
        fn set_animates(&self, _animates: bool) {}

        #[unsafe(method(numberOfValidItemsForDrop))]
        fn item_count(&self) -> isize {
            1
        }

        #[unsafe(method(setNumberOfValidItemsForDrop:))]
        fn set_item_count(&self, _count: isize) {}

        #[unsafe(method(slideDraggedImageTo:))]
        fn slide_image(&self, _point: NSPoint) {}

        // What is dragged has no picture to change.
        #[unsafe(method(enumerateDraggingItemsWithOptions:forView:classes:searchOptions:usingBlock:))]
        fn enumerate_items(
            &self,
            _options: usize,
            _view: Option<&AnyObject>,
            _classes: &AnyObject,
            _search: &AnyObject,
            _block: *const AnyObject,
        ) {
        }

        #[unsafe(method(springLoadingHighlight))]
        fn spring_loading(&self) -> isize {
            0
        }

        #[unsafe(method(resetSpringLoading))]
        fn reset_spring_loading(&self) {}
    }

    unsafe impl NSObjectProtocol for Drag {}
);

impl Drag {
    pub fn at(web_view: &PageWebView, place: NSPoint) -> Retained<Self> {
        let ivars = (web_view.retain(), place);
        let this = web_view.mtm().alloc::<Self>().set_ivars(ivars);
        // SAFETY: the superclass's initializer.
        unsafe { msg_send![super(this), init] }
    }
}
