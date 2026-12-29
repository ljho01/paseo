//! The app's own folders. They are the ones `@react-native-gpui/fs` reports as `appData` and
//! `appLogs`, so what Rust and JavaScript store sits together.

use std::path::{Path, PathBuf};

/// Names the folders after the app id. The fs module falls back to the executable's name, which
/// differs between a development build and a packaged one.
#[cfg(target_os = "macos")]
pub fn fix_app_folder() {
    if std::env::var_os("RN_GPUI_APP_ID").is_none() {
        std::env::set_var("RN_GPUI_APP_ID", env!("RN_GPUI_APP_ID"));
    }
}

fn app_id() -> String {
    std::env::var("RN_GPUI_APP_ID").unwrap_or_else(|_| env!("RN_GPUI_APP_ID").into())
}

fn root_override() -> Option<PathBuf> {
    std::env::var_os("RN_GPUI_APP_DATA_DIR")
        .filter(|root| !root.is_empty())
        .map(PathBuf::from)
}

/// Whether the app keeps its files apart from the ones it has by default.
pub fn has_own_root() -> bool {
    root_override().is_some()
}

/// `Paseo.app` for `Paseo.app/Contents/MacOS/Paseo`, and nothing for a development build.
pub fn app_bundle(executable: &Path) -> Option<&Path> {
    let folder = executable.parent()?;
    let bundle = folder.parent()?.parent()?;
    let packaged = folder.ends_with("Contents/MacOS") && bundle.extension()? == "app";
    packaged.then_some(bundle)
}

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").expect("HOME is set"))
}

/// Settings and other small files, like Electron's `userData`.
pub fn app_data() -> PathBuf {
    if let Some(root) = root_override() {
        return root.join(app_id());
    }
    #[cfg(target_os = "macos")]
    let base = home().join("Library/Application Support");
    #[cfg(not(target_os = "macos"))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|base| !base.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/share"));
    base.join(app_id())
}

pub fn app_logs() -> PathBuf {
    if let Some(root) = root_override() {
        return root.join("logs").join(app_id());
    }
    #[cfg(target_os = "macos")]
    return home().join("Library/Logs").join(app_id());
    #[cfg(not(target_os = "macos"))]
    app_data().join("logs")
}

/// What the app can make again.
#[cfg(target_os = "macos")]
pub fn app_caches() -> PathBuf {
    let base =
        root_override().map_or_else(|| home().join("Library/Caches"), |root| root.join("cache"));
    base.join(app_id())
}

/// One file for each key that `adapters/async-storage.js` holds.
pub fn storage() -> PathBuf {
    app_data().join("paseo-gpui/storage")
}

/// Files the composer holds until they are sent, which `src/attachments` names by their path.
#[cfg(target_os = "macos")]
pub fn attachments() -> PathBuf {
    app_data().join("paseo-gpui/paseo-native-attachments")
}

/// Where the framework keeps the place and the zoom of the window.
#[cfg(target_os = "macos")]
pub fn window_state() -> PathBuf {
    let name = app_id().replace(
        |c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_',
        "_",
    );
    app_data()
        .with_file_name("rn-gpui")
        .join(format!("{name}-window.json"))
}

/// The profile of the installed Electron app. `migration/source.rs` says who may read it.
#[cfg(target_os = "macos")]
pub fn electron_app_data(home: &Path) -> PathBuf {
    home.join("Library/Application Support/Paseo")
}

/// Where the cached copy of the hosts' data lives.
pub fn replica_database() -> PathBuf {
    #[cfg(target_os = "macos")]
    return app_data().join("replica.db");
    #[cfg(not(target_os = "macos"))]
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/share"))
        .join("paseo-gpui/replica.db")
}

/// Replaces `path` in one step, so a crash leaves the old file or the new one.
pub fn write_atomically(path: &Path, contents: &str, mode: u32) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let folder = path.parent().expect("a file in a folder");
    std::fs::create_dir_all(folder)?;
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".tmp.{}", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(mode)
        .open(&temporary)?;
    file.write_all(contents.as_bytes())?;
    std::fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_packaged_app_has_a_bundle() {
        let packaged = Path::new("/Applications/Paseo.app/Contents/MacOS/paseo");
        assert_eq!(
            app_bundle(packaged),
            Some(Path::new("/Applications/Paseo.app"))
        );
        for other in ["/repo/target/release/paseo", "/a.app/MacOS/paseo", "paseo"] {
            assert_eq!(app_bundle(Path::new(other)), None);
        }
    }
}
