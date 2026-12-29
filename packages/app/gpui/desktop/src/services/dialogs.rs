//! The panels that open and save files, as sheets on the window that asks for them.

use super::commands::{caller, optional_text, text, Commands};
use super::windows;
use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSModalResponse, NSModalResponseCancel, NSModalResponseOK, NSOpenPanel, NSSavePanel, NSWindow,
};
use objc2_foundation::{ns_string, NSArray, NSString, NSUserDefaults, NSURL};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const COMMANDS: Commands = &[("dialog_open", open), ("dialog_save", save)];

fn open(args: &Value) -> Result<Value, String> {
    let multiple = args["multiple"] == true;
    let request = Request {
        title: optional_text(args, "title").map(Into::into),
        folder: optional_text(args, "defaultPath").map(Into::into),
        directory: args["directory"] == true,
        create_directory: args["createDirectory"] == true,
        multiple,
        extensions: args["filters"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|filter| filter["extensions"].as_array().into_iter().flatten())
            .filter_map(|extension| extension.as_str().map(Into::into))
            .collect(),
    };
    let (answer, answered) = std::sync::mpsc::channel();
    windows::with_native(caller(), move |window| {
        present(request, window.as_deref(), move |paths| {
            let _ = answer.send(paths);
        });
    });
    let paths = answered
        .recv()
        .map_err(|_| "The main thread did not answer".to_string())?;
    Ok(match paths {
        Some(paths) if multiple => paths.into(),
        Some(paths) => paths.into_iter().next().into(),
        None => Value::Null,
    })
}

/// Asks where to put a file, and answers with the path. The panel itself asks before a file is
/// replaced.
fn save(args: &Value) -> Result<Value, String> {
    let name = text(args, "defaultName")?.to_string();
    let (answer, answered) = std::sync::mpsc::channel();
    windows::with_native(caller(), move |window| {
        present_save(&name, window.as_deref(), move |path| {
            let _ = answer.send(path);
        });
    });
    let path = answered
        .recv()
        .map_err(|_| "The main thread did not answer".to_string())?;
    Ok(path.into())
}

struct Request {
    title: Option<String>,
    folder: Option<String>,
    directory: bool,
    create_directory: bool,
    multiple: bool,
    /// Empty, or with `*`, lets the user pick any file.
    extensions: Vec<String>,
}

/// Answers once, with None when the user cancels.
fn present(
    request: Request,
    window: Option<&NSWindow>,
    answer: impl FnOnce(Option<Vec<String>>) + 'static,
) {
    let marker = MainThreadMarker::new().expect("on the main thread");
    let panel = NSOpenPanel::openPanel(marker);
    panel.setCanChooseFiles(!request.directory);
    panel.setCanChooseDirectories(request.directory);
    panel.setCanCreateDirectories(request.create_directory);
    panel.setAllowsMultipleSelection(request.multiple);
    if let Some(title) = &request.title {
        panel.setTitle(Some(&NSString::from_str(title)));
    }
    if let Some(folder) = &request.folder {
        let url = NSURL::fileURLWithPath(&NSString::from_str(folder));
        panel.setDirectoryURL(Some(&url));
    }
    let any_file = request.extensions.iter().any(|extension| extension == "*");
    if !request.extensions.is_empty() && !any_file {
        let extensions: Vec<_> = request
            .extensions
            .iter()
            .map(|extension| NSString::from_str(extension))
            .collect();
        #[allow(deprecated)]
        panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&extensions)));
    }

    let answer = std::cell::Cell::new(Some(answer));
    let chosen_in = panel.clone();
    let done = RcBlock::new(move |response: NSModalResponse| {
        let paths = (response == NSModalResponseOK).then(|| {
            let urls = chosen_in.URLs();
            urls.iter()
                .filter_map(|url| url.path().map(|path| path.to_string()))
                .collect()
        });
        if let Some(answer) = answer.take() {
            answer(paths);
        }
    });
    show(&panel, window, &done);
}

fn show(panel: &NSSavePanel, window: Option<&NSWindow>, done: &RcBlock<dyn Fn(NSModalResponse)>) {
    // A test run that keeps the system's questions off the screen gets no file panel either.
    #[cfg(feature = "test-driver")]
    if std::env::var_os("RN_GPUI_ALERT_DIALOG").is_some() {
        return done.call((NSModalResponseCancel,));
    }
    match window {
        Some(window) => panel.beginSheetModalForWindow_completionHandler(window, done),
        None => panel.beginWithCompletionHandler(done),
    }
}

/// Answers once, with None when the user cancels. The panel opens in the folder a file was last
/// saved to, or in Downloads.
fn present_save(
    name: &str,
    window: Option<&NSWindow>,
    answer: impl FnOnce(Option<String>) + 'static,
) {
    let last_folder = ns_string!("PaseoLastSaveFolder");
    let marker = MainThreadMarker::new().expect("on the main thread");
    let settings = NSUserDefaults::standardUserDefaults();
    let folder = settings
        .stringForKey(last_folder)
        .map(|folder| PathBuf::from(folder.to_string()))
        .filter(|folder| folder.is_dir())
        .or_else(|| Some(std::env::home_dir()?.join("Downloads")));

    let panel = NSSavePanel::savePanel(marker);
    panel.setAllowsOtherFileTypes(true);
    panel.setCanSelectHiddenExtension(true);
    // With a hidden extension the file would be saved without it.
    panel.setExtensionHidden(false);
    panel.setNameFieldStringValue(&NSString::from_str(name));
    if let Some(folder) = folder {
        let folder = NSString::from_str(&folder.to_string_lossy());
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&folder)));
    }

    let answer = std::cell::Cell::new(Some(answer));
    let chosen_in = panel.clone();
    let done = RcBlock::new(move |response: NSModalResponse| {
        let path = (response == NSModalResponseOK)
            .then(|| chosen_in.URL()?.path())
            .flatten()
            .map(|path| path.to_string());
        if let Some(folder) = path.as_deref().and_then(|path| Path::new(path).parent()) {
            let folder = NSString::from_str(&folder.to_string_lossy());
            unsafe { settings.setObject_forKey(Some(&folder), last_folder) };
        }
        if let Some(answer) = answer.take() {
            answer(path);
        }
    });
    show(&panel, window, &done);
}
