//! The script that runs beside each page, and what it says.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSDictionary, NSNumber, NSString};
use objc2_web_kit::{
    WKContentWorld, WKScriptMessageHandler, WKUserContentController, WKUserScript,
    WKUserScriptInjectionTime,
};

use super::{console, remote};

const SOURCE: &str = include_str!("guest.js");
const HANDLER: &str = "paseo";

pub fn world(mtm: MainThreadMarker) -> Retained<WKContentWorld> {
    // SAFETY: a plain constructor on the main thread.
    unsafe { WKContentWorld::worldWithName(&NSString::from_str("paseo-browser"), mtm) }
}

/// Puts the script in the documents that `controller` loads from now on.
/// `prefixes` is the JSON of the shortcuts to hand over, or `None` for a popup,
/// which keeps every key. `channel` is where the page's console is heard.
/// `is_remote` is whether the page is on the network of a remote host, and
/// `is_frame` whether it is there for the frame in it.
pub fn install(
    controller: &WKUserContentController,
    prefixes: Option<&str>,
    channel: Option<&str>,
    is_remote: bool,
    is_frame: bool,
    mtm: MainThreadMarker,
) {
    let source = SOURCE
        .replace("FRAME)", if is_frame { "true)" } else { "false)" })
        .replace(
            "KEYBOARD)",
            if prefixes.is_some() {
                "true)"
            } else {
                "false)"
            },
        )
        .replace("= PREFIXES;", &format!("= {};", prefixes.unwrap_or("[]")));
    // SAFETY: plain calls on the main thread with live objects.
    unsafe {
        controller.removeAllUserScripts();
        let add = |source: &str, world: &WKContentWorld| {
            let script = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                WKUserScript::alloc(mtm),
                &NSString::from_str(source),
                WKUserScriptInjectionTime::AtDocumentStart,
                false,
                world,
            );
            controller.addUserScript(&script);
        };
        add(&source, &world(mtm));
        if is_remote {
            add(remote::SCRIPT, &WKContentWorld::pageWorld(mtm));
        }
        if let Some(channel) = channel {
            add(&listen_to_console(channel), &world(mtm));
            add(&console::script(channel), &WKContentWorld::pageWorld(mtm));
        }
    }
}

/// What starts the guest script on the messages of `channel`.
pub fn listen_to_console(channel: &str) -> String {
    format!("paseoConsole({channel:?})")
}

pub fn listen(
    controller: &WKUserContentController,
    handler: &ProtocolObject<dyn WKScriptMessageHandler>,
    mtm: MainThreadMarker,
) {
    // SAFETY: the controller keeps the handler; `stop_listening` releases it.
    unsafe {
        controller.addScriptMessageHandler_contentWorld_name(
            handler,
            &world(mtm),
            &NSString::from_str(HANDLER),
        );
    }
}

pub fn stop_listening(controller: &WKUserContentController) {
    // SAFETY: a plain call on the main thread.
    unsafe { controller.removeAllScriptMessageHandlers() };
}

/// What was under the pointer when the page's menu was asked for.
#[derive(Clone, Default)]
pub struct MenuTarget {
    pub link: String,
    pub image: String,
    pub editable: bool,
    pub has_selection: bool,
}

pub struct Key {
    pub key: String,
    pub code: String,
    pub alt: bool,
    pub control: bool,
    pub meta: bool,
    pub shift: bool,
    pub repeat: bool,
    pub phase: String,
}

pub struct Log {
    pub level: f64,
    pub message: String,
    pub source: String,
    pub line: f64,
}

/// Which ways something can still scroll.
#[derive(Clone, Copy, Default)]
pub struct Room {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
}

impl Room {
    fn of(bits: f64) -> Room {
        let bits = bits as u32;
        Room {
            up: bits & 1 != 0,
            down: bits & 2 != 0,
            left: bits & 4 != 0,
            right: bits & 8 != 0,
        }
    }

    /// Whether the content moves on a wheel event with these deltas, which count
    /// up towards the top and the left.
    pub fn takes(self, x: f64, y: f64) -> bool {
        if y.abs() >= x.abs() {
            (y > 0.0 && self.up) || (y < 0.0 && self.down)
        } else {
            (x > 0.0 && self.left) || (x < 0.0 && self.right)
        }
    }
}

pub enum Message {
    Frame,
    /// The page around a frame is there, and the frame comes next.
    FrameStart,
    /// The frame has loaded a document.
    FrameLoad,
    /// What the frame posted to the page around it: its JSON, or why it has none.
    FrameMessage(Result<String, String>),
    /// How far the document of the frame, and what is under the pointer in it, can scroll.
    Room {
        document: Room,
        content: Room,
    },
    Log(Log),
    Ready,
    Icon(String),
    /// Whether the page has a background of its own.
    Background(bool),
    Menu(MenuTarget),
    Key(Key),
}

impl Message {
    pub fn read(body: &AnyObject) -> Option<Message> {
        let body = body.downcast_ref::<NSDictionary>()?;
        let value = |name: &str| body.objectForKey(&NSString::from_str(name));
        let text = |name: &str| {
            value(name)
                .and_then(|value| value.downcast::<NSString>().ok())
                .map(|value| value.to_string())
                .unwrap_or_default()
        };
        let flag = |name: &str| {
            value(name)
                .and_then(|value| value.downcast::<NSNumber>().ok())
                .is_some_and(|value| value.boolValue())
        };
        let number = |name: &str| {
            value(name)
                .and_then(|value| value.downcast::<NSNumber>().ok())
                .map_or(0.0, |value| value.as_f64())
        };
        Some(match text("type").as_str() {
            "log" => Message::Log(Log {
                level: number("level"),
                message: text("message"),
                source: text("source"),
                line: number("line"),
            }),
            "frame" => Message::Frame,
            "frame-start" => Message::FrameStart,
            "frame-load" => Message::FrameLoad,
            "frame-message" => Message::FrameMessage(match text("error") {
                error if error.is_empty() => Ok(text("json")),
                error => Err(error),
            }),
            "room" => Message::Room {
                document: Room::of(number("document")),
                content: Room::of(number("content")),
            },
            "ready" => Message::Ready,
            "icon" => Message::Icon(text("url")),
            "background" => Message::Background(flag("own")),
            "menu" => Message::Menu(MenuTarget {
                link: text("link"),
                image: text("image"),
                editable: flag("editable"),
                has_selection: flag("hasSelection"),
            }),
            "key" => Message::Key(Key {
                key: text("key"),
                code: text("code"),
                alt: flag("alt"),
                control: flag("control"),
                meta: flag("meta"),
                shift: flag("shift"),
                repeat: flag("repeat"),
                phase: text("phase"),
            }),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_takes_the_wheel_only_where_something_can_scroll() {
        let below = Room::of(2.0);
        assert!(below.takes(0.0, -3.0));
        assert!(below.takes(2.0, -3.0));
        assert!(!below.takes(0.0, 3.0));
        assert!(!below.takes(-4.0, -3.0));
        let sideways = Room::of(4.0 + 8.0);
        assert!(sideways.takes(4.0, 1.0));
        assert!(sideways.takes(-4.0, 1.0));
        assert!(!sideways.takes(0.0, -1.0));
        assert!(!Room::default().takes(1.0, 1.0));
    }
}
