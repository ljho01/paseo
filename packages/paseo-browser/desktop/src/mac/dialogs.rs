//! The dialogs a page asks for, as sheets of its window.

use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSModalResponse, NSOpenPanel, NSSavePanel, NSTextField,
    NSWindow,
};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString, NSURL};
use objc2_web_kit::WKOpenPanelParameters;

const FIELD_SIZE: NSSize = NSSize::new(260.0, 24.0);

/// Shows `panel`, and calls `done` once with the button that closed it.
pub fn show_panel(
    panel: &NSSavePanel,
    window: Option<&NSWindow>,
    done: impl Fn(NSModalResponse) + 'static,
) {
    let done = block2::RcBlock::new(done);
    match window {
        Some(window) => panel.beginSheetModalForWindow_completionHandler(window, &done),
        None => panel.beginWithCompletionHandler(&done),
    }
}

fn show_alert(
    window: Option<&NSWindow>,
    message: &NSString,
    buttons: &[&str],
    field: Option<&NSTextField>,
    done: impl Fn(bool) + 'static,
    mtm: MainThreadMarker,
) {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(message);
    for title in buttons {
        alert.addButtonWithTitle(&NSString::from_str(title));
    }
    if let Some(field) = field {
        alert.setAccessoryView(Some(field));
        alert.layout();
        alert.window().setInitialFirstResponder(Some(field));
    }
    match window {
        Some(window) => {
            let done = block2::RcBlock::new(move |response: NSModalResponse| {
                done(response == NSAlertFirstButtonReturn);
            });
            alert.beginSheetModalForWindow_completionHandler(window, Some(&done));
        }
        None => done(alert.runModal() == NSAlertFirstButtonReturn),
    }
}

pub fn alert(
    window: Option<&NSWindow>,
    message: &NSString,
    done: impl Fn() + 'static,
    mtm: MainThreadMarker,
) {
    show_alert(window, message, &["OK"], None, move |_| done(), mtm);
}

pub fn confirm(
    window: Option<&NSWindow>,
    message: &NSString,
    done: impl Fn(bool) + 'static,
    mtm: MainThreadMarker,
) {
    show_alert(window, message, &["OK", "Cancel"], None, done, mtm);
}

pub fn prompt(
    window: Option<&NSWindow>,
    message: &NSString,
    default: Option<&NSString>,
    done: impl Fn(Option<Retained<NSString>>) + 'static,
    mtm: MainThreadMarker,
) {
    let field = NSTextField::new(mtm);
    field.setFrame(NSRect::new(NSPoint::default(), FIELD_SIZE));
    if let Some(default) = default {
        field.setStringValue(default);
    }
    let entered = field.clone();
    let done = move |accepted: bool| done(accepted.then(|| entered.stringValue()));
    show_alert(window, message, &["OK", "Cancel"], Some(&field), done, mtm);
}

pub fn choose_files(
    window: Option<&NSWindow>,
    parameters: &WKOpenPanelParameters,
    done: impl Fn(Option<Retained<NSArray<NSURL>>>) + 'static,
    mtm: MainThreadMarker,
) {
    let panel = NSOpenPanel::openPanel(mtm);
    // SAFETY: plain getters on the main thread.
    let (several, directories) = unsafe {
        (
            parameters.allowsMultipleSelection(),
            parameters.allowsDirectories(),
        )
    };
    panel.setAllowsMultipleSelection(several);
    panel.setCanChooseDirectories(directories);
    panel.setCanChooseFiles(!directories);
    let chosen = panel.clone();
    show_panel(&panel, window, move |response| {
        let accepted = response == objc2_app_kit::NSModalResponseOK;
        done(accepted.then(|| chosen.URLs()));
    });
}
