//! The number on the app's Dock icon. The command answers with the text the icon shows now.

use super::commands::{on_main, Commands};
use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use objc2_foundation::NSString;
use serde_json::Value;

pub const COMMANDS: Commands = &[("desktop_set_badge_count", |args| {
    set_badge(label(args["count"].as_u64().unwrap_or(0)))
})];

fn label(count: u64) -> Option<String> {
    (count > 0).then(|| count.to_string())
}

fn set_badge(label: Option<String>) -> Result<Value, String> {
    on_main(move |done| {
        let marker = MainThreadMarker::new().expect("on the main thread");
        let label = label.map(|label| NSString::from_str(&label));
        let tile = NSApplication::sharedApplication(marker).dockTile();
        tile.setBadgeLabel(label.as_deref());
        let _ = done.send(tile.badgeLabel().map(|label| label.to_string()));
    })
    .map(Value::from)
}
