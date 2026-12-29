//! What the page's scripts log. WebKit tells the app nothing of it, so a script
//! in the page's own world passes it on.

use objc2_foundation::NSUUID;

const SOURCE: &str = include_str!("console.js");

/// A name for the event that carries the messages, which no page can guess.
pub fn channel() -> String {
    format!("paseo-{}", NSUUID::new().to_string())
}

pub fn script(channel: &str) -> String {
    SOURCE.replace("(CHANNEL)", &format!("({channel:?})"))
}
