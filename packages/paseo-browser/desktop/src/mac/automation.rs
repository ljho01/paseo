//! What an agent does to a page: input that the page trusts, without the
//! system's pointer and keyboard, and pictures of it.

use std::cell::{Cell, RefCell};
use std::time::{SystemTime, UNIX_EPOCH};

use objc2::runtime::{AnyObject, Sel};
use objc2::{msg_send, sel, MainThreadOnly};
use objc2_app_kit::{
    NSDragOperation, NSEvent, NSEventModifierFlags, NSEventType, NSImageView, NSScreen, NSView,
    NSWindowOrderingMode,
};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{CGEvent, CGEventField, CGScrollEventUnit};
use objc2_foundation::{NSObjectProtocol, NSPoint, NSProcessInfo, NSRect, NSSize, NSString};

use super::image;
use super::page::Page;
use super::stand_in::{hold_buttons, Drag, KeyAction, KeyContext, KeyEvent};
use super::web_view::PageWebView;
use crate::automation::{key, KeyKind, Modifier};
use crate::{PageDialog, PagePicture, PagePointer};

/// More than this many pixels is more than a picture can hold.
const MAX_PIXELS: f64 = 268_435_456.0;

/// The commands of agents that run on a page, and the dialogs it opened.
#[derive(Default)]
pub struct Commands {
    running: Cell<usize>,
    pictures: Cell<usize>,
    dialogs: RefCell<Vec<PageDialog>>,
}

impl Commands {
    pub fn is_running(&self) -> bool {
        self.running.get() > 0
    }

    pub(super) fn needs_frames(&self) -> bool {
        self.is_running() || self.pictures.get() != 0
    }

    pub fn begin(&self) -> f64 {
        if !self.is_running() {
            self.dialogs.borrow_mut().clear();
        }
        self.running.set(self.running.get() + 1);
        self.dialogs.borrow().len() as f64
    }

    pub fn end(&self, first: f64) -> Vec<PageDialog> {
        self.running.set(self.running.get().saturating_sub(1));
        let dialogs = self.dialogs.borrow();
        let first = (first.max(0.0) as usize).min(dialogs.len());
        dialogs[first..].iter().map(copy).collect()
    }

    /// The commands of a JS runtime that is gone do not end.
    pub fn forget(&self) {
        self.running.set(0);
    }

    /// Answers a dialog if a command runs, and returns whether it did.
    pub fn answer(&self, kind: &str, message: &str, default: &str) -> bool {
        if !self.is_running() {
            return false;
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        self.dialogs.borrow_mut().push(PageDialog {
            r#type: kind.to_string(),
            message: message.to_string(),
            default_value: default.to_string(),
            accepted: kind == "alert",
            timestamp: now.map_or(0.0, |now| now.as_millis() as f64),
        });
        true
    }
}

fn copy(dialog: &PageDialog) -> PageDialog {
    PageDialog {
        r#type: dialog.r#type.clone(),
        message: dialog.message.clone(),
        default_value: dialog.default_value.clone(),
        accepted: dialog.accepted,
        timestamp: dialog.timestamp,
    }
}

/// Resolves when WebKit calls the block of a private method that takes one, or
/// at once where there is no such method.
macro_rules! after {
    ($web_view:expr, $selector:ident) => {{
        let web_view: &PageWebView = $web_view;
        let (done, finished) = futures::channel::oneshot::channel::<()>();
        if web_view.respondsToSelector(sel!($selector:)) {
            let done = Cell::new(Some(done));
            let block = block2::RcBlock::new(move || {
                if let Some(done) = done.take() {
                    let _ = done.send(());
                }
            });
            // SAFETY: the selector is there, and takes a block without
            // arguments as `WKWebViewPrivate.h` and `WKWebViewPrivateForTesting.h` say.
            let _: () = unsafe { msg_send![web_view, $selector: &*block] };
        }
        let _ = finished.await;
    }};
}

/// Makes the page active, visible and focused, which WebKit takes for true until
/// something about the window changes.
pub async fn focus(page: &Page) {
    let state = "document.hasFocus() && document.visibilityState === 'visible'";
    if page.evaluate_in_guest(state).await.as_deref() == Some("true") {
        return;
    }
    let web_view = page.web_view();
    let emulation = web_view.emulate();
    web_view.activate();
    after!(web_view, _doAfterActivityStateUpdate);
    page.settle().await;
    drop(emulation);
    release_secure_input(web_view);
}

/// A focused password field turns on secure input for the whole system.
fn release_secure_input(web_view: &PageWebView) {
    if web_view.respondsToSelector(sel!(_resetSecureInputState)) {
        // SAFETY: the selector is there, and takes nothing as
        // `WKWebViewPrivateForTesting.h` says.
        let _: () = unsafe { msg_send![web_view, _resetSecureInputState] };
    }
}

fn flags(modifiers: f64) -> NSEventModifierFlags {
    let modifiers = modifiers as u32;
    let mut flags = NSEventModifierFlags::empty();
    for (bit, flag) in [
        (1, NSEventModifierFlags::Option),
        (2, NSEventModifierFlags::Control),
        (4, NSEventModifierFlags::Command),
        (8, NSEventModifierFlags::Shift),
    ] {
        if modifiers & bit != 0 {
            flags |= flag;
        }
    }
    flags
}

struct AgentInput<'a>(&'a Page);

impl Drop for AgentInput<'_> {
    fn drop(&mut self) {
        // An interrupted drag must not leave the guest swallowing real releases.
        self.0.tell_guest("paseoAgent(null)");
    }
}

pub async fn pointer(page: &Page, input: PagePointer) -> Result<(), String> {
    let web_view = page.web_view();
    let emulation = web_view.emulate();
    // SAFETY: a plain getter on the main thread.
    let zoom = unsafe { web_view.pageZoom() };
    let point = NSPoint::new(input.x * zoom, input.y * zoom);
    let place = web_view.convertPoint_toView(point, None);
    let drags = page.drags();
    let input_guard = AgentInput(page);
    page.tell_guest("paseoAgent({})");
    match input.r#type.as_str() {
        "wheel" => {
            wheel(web_view, place, input.delta_x, input.delta_y)?;
            page.settle().await;
            after!(web_view, _doAfterNextPresentationUpdate);
        }
        "move" if drags.get() => drag_over(page, place).await,
        "move" if input.button == "left" => {
            mouse(web_view, NSEventType::LeftMouseDragged, place, &input)?;
            after!(web_view, _doAfterProcessingAllPendingMouseEvents);
            if web_view.take_drag() {
                drags.set(true);
                let drag = Drag::at(web_view, place);
                // SAFETY: a web view is an `NSDraggingDestination`.
                let _: NSDragOperation = unsafe { msg_send![web_view, draggingEntered: &*drag] };
                page.settle().await;
            }
        }
        "up" if drags.replace(false) => drop_at(page, place, &input).await?,
        kind => {
            let event = match (kind, input.button.as_str()) {
                ("move", _) => NSEventType::MouseMoved,
                ("down", "right") => NSEventType::RightMouseDown,
                ("down", "middle") => NSEventType::OtherMouseDown,
                ("down", _) => NSEventType::LeftMouseDown,
                ("up", "right") => NSEventType::RightMouseUp,
                ("up", "middle") => NSEventType::OtherMouseUp,
                ("up", _) => NSEventType::LeftMouseUp,
                _ => return Err(format!("Unknown input {kind}")),
            };
            if event == NSEventType::RightMouseDown {
                page.expect_menu();
            }
            mouse(web_view, event, place, &input)?;
            after!(web_view, _doAfterProcessingAllPendingMouseEvents);
        }
    }
    page.settle().await;
    drop(input_guard);
    drop(emulation);
    release_secure_input(web_view);
    Ok(())
}

fn mouse(
    web_view: &PageWebView,
    kind: NSEventType,
    place: NSPoint,
    input: &PagePointer,
) -> Result<(), String> {
    let window = web_view.real_window();
    let window = window.ok_or("The page is in no window")?;
    let released = [
        NSEventType::LeftMouseUp,
        NSEventType::RightMouseUp,
        NSEventType::OtherMouseUp,
        NSEventType::MouseMoved,
    ];
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        kind,
        place,
        flags(input.modifiers),
        NSProcessInfo::processInfo().systemUptime(),
        window.windowNumber(),
        None,
        0,
        input.click_count as isize,
        if released.contains(&kind) { 0.0 } else { 1.0 },
    );
    let event = event.ok_or("The system made no mouse event")?;
    let button = match input.button.as_str() {
        "left" => 1,
        "right" => 2,
        "middle" => 4,
        _ => 0,
    };
    let _held = hold_buttons(if input.r#type == "up" { 0 } else { button });
    // SAFETY: plain calls on the main thread with a live event. These are what
    // AppKit itself would call for the event.
    unsafe {
        match kind {
            // WebKit takes `mouseMoved:` only for where the system's pointer is.
            NSEventType::MouseMoved => msg_send![web_view, mouseDragged: &*event],
            NSEventType::LeftMouseDown => msg_send![web_view, mouseDown: &*event],
            NSEventType::LeftMouseDragged => msg_send![web_view, mouseDragged: &*event],
            NSEventType::LeftMouseUp => msg_send![web_view, mouseUp: &*event],
            NSEventType::RightMouseDown => msg_send![web_view, rightMouseDown: &*event],
            NSEventType::RightMouseUp => msg_send![web_view, rightMouseUp: &*event],
            _ => {
                // The public constructor makes every other button the first one.
                let event = event.CGEvent();
                CGEvent::set_integer_value_field(
                    event.as_deref(),
                    CGEventField::MouseEventButtonNumber,
                    2,
                );
                let event = event.and_then(|event| NSEvent::eventWithCGEvent(&event));
                let event = event.ok_or("The system made no mouse event")?;
                if kind == NSEventType::OtherMouseDown {
                    msg_send![web_view, otherMouseDown: &*event]
                } else {
                    msg_send![web_view, otherMouseUp: &*event]
                }
            }
        }
    }
    Ok(())
}

fn wheel(web_view: &PageWebView, place: NSPoint, delta_x: f64, delta_y: f64) -> Result<(), String> {
    let screens = NSScreen::screens(web_view.mtm());
    let height = screens
        .firstObject()
        .map_or(0.0, |screen| screen.frame().size.height);
    let event = CGEvent::new_scroll_wheel_event2(
        None,
        CGScrollEventUnit::Pixel,
        2,
        -delta_y.round() as i32,
        -delta_x.round() as i32,
        0,
    );
    let event = event.ok_or("The system made no wheel event")?;
    // An event without a window has its place on the screen, from the top.
    CGEvent::set_location(Some(&event), CGPoint::new(place.x, height - place.y));
    let event = NSEvent::eventWithCGEvent(&event).ok_or("The system made no wheel event")?;
    // SAFETY: a plain call on the main thread with a live event.
    let _: () = unsafe { msg_send![web_view, scrollWheel: &*event] };
    Ok(())
}

/// Moves what the page drags. WebKit answers with what it found out about the
/// place before, so the page gets time to say.
async fn drag_over(page: &Page, place: NSPoint) {
    let drag = Drag::at(page.web_view(), place);
    // SAFETY: a web view is an `NSDraggingDestination`.
    let _: NSDragOperation = unsafe { msg_send![page.web_view(), draggingUpdated: &*drag] };
    page.settle().await;
}

async fn drop_at(page: &Page, place: NSPoint, input: &PagePointer) -> Result<(), String> {
    let web_view = page.web_view();
    drag_over(page, place).await;
    let drag = Drag::at(web_view, place);
    // SAFETY: a web view is an `NSDraggingDestination` and the source of its
    // own drags, which `WKWebViewMac.mm` declares with these signatures.
    unsafe {
        let operation: NSDragOperation = msg_send![web_view, draggingUpdated: &*drag];
        if operation.is_empty() {
            let _: () = msg_send![web_view, draggingExited: &*drag];
        } else {
            let ready: bool = msg_send![web_view, prepareForDragOperation: &*drag];
            if ready {
                let _: bool = msg_send![web_view, performDragOperation: &*drag];
            }
        }
        page.settle().await;
        let window = web_view.real_window();
        let place = window.map_or(place, |window| window.convertPointToScreen(place));
        let nothing: Option<&AnyObject> = None;
        let _: () = msg_send![
            web_view,
            draggingSession: nothing,
            endedAtPoint: place,
            operation: operation
        ];
    }
    page.settle().await;
    // WebKit holds the button for pressed until it hears of its release, which
    // the system would have kept to itself.
    page.tell_guest("paseoAgent({ hides: true })");
    let outside = web_view.convertPoint_toView(NSPoint::new(-20.0, -20.0), None);
    mouse(web_view, NSEventType::LeftMouseUp, outside, input)?;
    after!(web_view, _doAfterProcessingAllPendingMouseEvents);
    Ok(())
}

pub async fn press(page: &Page, name: &str, text: &str) {
    let web_view = page.web_view();
    let emulation = web_view.emulate();
    let key = key(name);
    let input_guard = AgentInput(page);
    page.tell_guest(if text.is_empty() {
        "paseoAgent({ quiet: true })"
    } else {
        "paseoAgent({})"
    });
    if let KeyKind::Modifier(modifier) = key.kind {
        let flag = match modifier {
            Modifier::Command => NSEventModifierFlags::Command,
            Modifier::Shift => NSEventModifierFlags::Shift,
            Modifier::CapsLock => NSEventModifierFlags::CapsLock,
            Modifier::Option => NSEventModifierFlags::Option,
            Modifier::Control => NSEventModifierFlags::Control,
        };
        let changed = NSEventType::FlagsChanged;
        for flags in [flag, NSEventModifierFlags::empty()] {
            if let Some(event) = key_event(changed, flags, "", key.code) {
                // SAFETY: a plain call on the main thread with a live event.
                let _: () = unsafe { msg_send![web_view, flagsChanged: event.as_event()] };
                event.spend();
            }
        }
    } else {
        let action = match key.kind {
            KeyKind::Text if !text.is_empty() => KeyAction::Text(text.to_string()),
            KeyKind::Command(command) => {
                let name = std::ffi::CString::new(command).unwrap_or_default();
                KeyAction::Command(Sel::register(&name))
            }
            _ => KeyAction::Nothing,
        };
        let mut flags = NSEventModifierFlags::empty();
        if key.shift {
            flags |= NSEventModifierFlags::Shift;
        }
        // The arrows, F5 and their like, by the place Unicode has for them.
        if key
            .characters
            .starts_with(|first| ('\u{f700}'..='\u{f8ff}').contains(&first))
        {
            flags |= NSEventModifierFlags::Function;
        }
        for (kind, action) in [
            (NSEventType::KeyDown, action),
            (NSEventType::KeyUp, KeyAction::Nothing),
        ] {
            let Some(event) = key_event(kind, flags, &key.characters, key.code) else {
                continue;
            };
            web_view.set_key_context(Some(KeyContext::new(web_view, action)));
            // SAFETY: a plain call on the main thread with a live event.
            let _: () = unsafe {
                if kind == NSEventType::KeyDown {
                    msg_send![web_view, keyDown: event.as_event()]
                } else {
                    msg_send![web_view, keyUp: event.as_event()]
                }
            };
            web_view.set_key_context(None);
            event.spend();
        }
    }
    after!(web_view, _doAfterProcessingAllPendingKeyEvents);
    page.settle().await;
    drop(input_guard);
    drop(emulation);
    release_secure_input(web_view);
}

fn key_event(
    kind: NSEventType,
    flags: NSEventModifierFlags,
    characters: &str,
    code: u16,
) -> Option<objc2::rc::Retained<KeyEvent>> {
    let characters = NSString::from_str(characters);
    NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        kind,
        NSPoint::ZERO,
        flags,
        NSProcessInfo::processInfo().systemUptime(),
        0,
        None,
        &characters,
        &characters,
        false,
        code,
    )
    .map(KeyEvent::new)
}

pub async fn insert(page: &Page, text: &str) {
    let web_view = page.web_view();
    let emulation = web_view.emulate();
    web_view.type_text(text);
    page.settle().await;
    drop(emulation);
    release_secure_input(web_view);
}

pub async fn choose_files(page: &Page, expression: &str, files: Vec<String>) -> Result<(), String> {
    let code = format!(
        "((element) => {{
          if (element?.localName !== 'input' || element.type !== 'file') {{
            throw new Error('Node is not a file input element');
          }}
          element.showPicker();
        }})({expression}\n)"
    );
    let chosen = page.choose(files);
    let asked = page.evaluate_expression(&code).await;
    if let Err(error) = asked {
        page.choose_nothing();
        return Err(error.strip_prefix("Error: ").unwrap_or(&error).to_string());
    }
    let _ = chosen.await;
    page.settle().await;
    Ok(())
}

/// A stream of pictures can outlive a command or run without one. Keep WebKit
/// painting while any capture is in flight, even if its tab just became hidden.
struct PictureLease<'a>(&'a Page);

impl Drop for PictureLease<'_> {
    fn drop(&mut self) {
        let pictures = &self.0.commands().pictures;
        pictures.set(pictures.get() - 1);
        super::frame::sync_parked(self.0);
    }
}

pub async fn picture(page: &Page, full_page: bool) -> Result<Option<PagePicture>, String> {
    let pictures = &page.commands().pictures;
    pictures.set(pictures.get() + 1);
    let _lease = PictureLease(page);
    super::frame::sync_parked(page);
    let web_view = page.web_view();
    let view = web_view.bounds().size;
    if !full_page {
        let Some(image) = image::snapshot(web_view, view).await? else {
            return Ok(None);
        };
        let png = image::encode(image).await;
        return Ok(png.map(|png| PagePicture {
            width: png.width as f64,
            height: png.height as f64,
            png: png.base64,
            painted: png.painted,
        }));
    }
    let read = "[document.scrollingElement?.scrollWidth ?? innerWidth, \
         document.scrollingElement?.scrollHeight ?? innerHeight, scrollX, scrollY]";
    let metrics = page.evaluate_in_guest(read).await.unwrap_or_default();
    let metrics: Vec<f64> = metrics
        .trim_matches(['[', ']'])
        .split(',')
        .filter_map(|number| number.trim().parse().ok())
        .collect();
    let [width, height, left, top] = metrics[..] else {
        return Err("The page has no size".to_string());
    };
    // SAFETY: a plain getter on the main thread.
    let zoom = unsafe { web_view.pageZoom() };
    let whole = NSSize::new((width * zoom).ceil(), (height * zoom).ceil());
    let scale = web_view
        .real_window()
        .map_or(1.0, |window| window.backingScaleFactor());
    if whole.width * whole.height * scale * scale > MAX_PIXELS {
        return Err(format!(
            "The page is too large for a picture: {width}x{height}"
        ));
    }
    let image = if whole.width <= view.width && whole.height <= view.height {
        image::snapshot(web_view, whole).await?
    } else {
        whole_page(page, view, whole, (left, top)).await?
    };
    let Some(image) = image else {
        return Ok(None);
    };
    Ok(image::encode(image).await.map(|png| PagePicture {
        width,
        height,
        png: png.base64,
        painted: png.painted,
    }))
}

/// WebKit draws no more than the view shows, so the view grows to all of the
/// page for a moment, while the page's layout keeps the size it had.
async fn whole_page(
    page: &Page,
    view: NSSize,
    whole: NSSize,
    scroll: (f64, f64),
) -> Result<Option<image::Snapshot>, String> {
    let web_view = page.web_view();
    if web_view.is_stretched() {
        return Err("No frame: another picture is being taken".to_string());
    }
    if !web_view.respondsToSelector(sel!(_setFixedLayoutSize:))
        || !web_view.respondsToSelector(sel!(_setLayoutMode:))
    {
        return Err("This version of macOS takes no pictures of whole pages".to_string());
    }
    let cover = cover(web_view, view).await;
    web_view.set_stretched(true);
    let frame = web_view.frame();
    // SAFETY: the selectors are there, and take a CGSize and an NSUInteger as
    // `WKWebViewPrivate.h` says. 1 keeps the layout at the fixed size.
    unsafe {
        let _: () = msg_send![web_view, _setFixedLayoutSize: view];
        let _: () = msg_send![web_view, _setLayoutMode: 1usize];
    }
    let size = NSSize::new(whole.width.max(view.width), whole.height.max(view.height));
    let bottom = frame.origin.y + frame.size.height - size.height;
    web_view.setFrame(NSRect::new(NSPoint::new(frame.origin.x, bottom), size));
    after!(web_view, _doAfterNextPresentationUpdate);
    let image = image::snapshot(web_view, whole).await;
    web_view.setFrame(frame);
    // SAFETY: as above. 0 is the layout that follows the view.
    let _: () = unsafe { msg_send![web_view, _setLayoutMode: 0usize] };
    web_view.set_stretched(false);
    super::frame::place(page);
    let (left, top) = scroll;
    let back = format!("scrollTo({{ left: {left}, top: {top}, behavior: 'instant' }})");
    page.evaluate_in_guest(&back).await;
    after!(web_view, _doAfterNextPresentationUpdate);
    if let Some(cover) = cover {
        cover.removeFromSuperview();
    }
    image
}

/// Puts a picture of the page over it, if someone can see it change.
async fn cover(web_view: &PageWebView, view: NSSize) -> Option<objc2::rc::Retained<NSImageView>> {
    if super::frame::is_parked(web_view) {
        return None;
    }
    let image = image::snapshot(web_view, view).await.ok()??;
    // SAFETY: a plain getter; the result is retained.
    let parent = unsafe { web_view.superview() }?;
    let cover = NSImageView::imageViewWithImage(&image.0, web_view.mtm());
    cover.setFrame(web_view.frame());
    let below: &NSView = web_view;
    parent.addSubview_positioned_relativeTo(&cover, NSWindowOrderingMode::Above, Some(below));
    Some(cover)
}
