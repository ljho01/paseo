//! The switches of WebKit's own features, which only private API has.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, msg_send, sel};
use objc2_foundation::{NSArray, NSObjectProtocol, NSString};
use objc2_web_kit::WKPreferences;

/// Each feature that this WebKit has, by its name.
pub fn all() -> Vec<(String, Retained<AnyObject>)> {
    // SAFETY: the selectors are checked. `WKPreferencesPrivate.h` declares the
    // first as a list of `_WKFeature`, whose `key` is a string.
    unsafe {
        let preferences = class!(WKPreferences);
        let has_features: bool = msg_send![preferences, respondsToSelector: sel!(_features)];
        if !has_features {
            return Vec::new();
        }
        let features: Retained<NSArray<AnyObject>> = msg_send![preferences, _features];
        features
            .iter()
            .map(|feature| {
                let key: Retained<NSString> = msg_send![&feature, key];
                (key.to_string(), feature)
            })
            .collect()
    }
}

/// Turns off those of `names` that this WebKit has.
pub fn turn_off(preferences: &WKPreferences, names: &[&str]) {
    if !preferences.respondsToSelector(sel!(_setEnabled:forFeature:)) {
        return;
    }
    for (key, feature) in all() {
        if names.contains(&key.as_str()) {
            // SAFETY: the selector is there, and takes a BOOL and a `_WKFeature` as
            // `WKPreferencesPrivate.h` says.
            let _: () =
                unsafe { msg_send![preferences, _setEnabled: Bool::NO, forFeature: &*feature] };
        }
    }
}
