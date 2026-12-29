//! What the app's JavaScript keeps by key, for `adapters/async-storage.js`: one file for each key.
//!
//! One thread writes for all windows, so that a file holds what was stored last, whichever window
//! stored it. The other windows hear about a key they watch, as the pages of a browser hear about
//! each other through its `storage` event.

use super::paths;
use futures::channel::oneshot;
use rn_gpui_module::HostId;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

pub enum Change {
    Set(String, String),
    Remove(String),
    Clear,
}

struct Request {
    window: HostId,
    change: Change,
    done: oneshot::Sender<Result<(), String>>,
}

type Listener = Arc<dyn Fn(&str, Option<&str>) + Send + Sync>;

struct Window {
    listener: Listener,
    watches: BTreeSet<String>,
}

static WINDOWS: Mutex<BTreeMap<HostId, Window>> = Mutex::new(BTreeMap::new());

fn windows() -> MutexGuard<'static, BTreeMap<HostId, Window>> {
    WINDOWS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Tells `listener` about the keys that `window` watches, when another window changes them.
pub fn listen(window: HostId, listener: impl Fn(&str, Option<&str>) + Send + Sync + 'static) {
    let entry = Window {
        listener: Arc::new(listener),
        watches: BTreeSet::new(),
    };
    windows().insert(window, entry);
}

pub fn watch(window: HostId, key: String) {
    if let Some(window) = windows().get_mut(&window) {
        window.watches.insert(key);
    }
}

/// The window has closed.
pub fn forget(window: HostId) {
    windows().remove(&window);
}

/// Resolves when the change is on disk and the other windows were told. Changes happen in the
/// order of the calls.
pub async fn change(window: HostId, change: Change) -> Result<(), String> {
    static WRITER: LazyLock<Sender<Request>> = LazyLock::new(|| {
        let (sender, requests) = channel::<Request>();
        let run = move || {
            let mut writer = Writer::new(paths::storage());
            for request in requests {
                let result = writer.write(request.window, &request.change);
                let _ = request.done.send(result.map_err(|error| error.to_string()));
            }
        };
        std::thread::Builder::new()
            .name("storage".into())
            .spawn(run)
            .expect("spawn the storage thread");
        sender
    });
    let (done, finished) = oneshot::channel();
    let request = Request {
        window,
        change,
        done,
    };
    let stopped = || "The storage has stopped".to_string();
    WRITER.send(request).map_err(|_| stopped())?;
    finished.await.map_err(|_| stopped())?
}

struct Writer {
    folder: PathBuf,
    /// The values that were told last.
    told: HashMap<String, Option<String>>,
}

impl Writer {
    fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            told: HashMap::new(),
        }
    }

    fn write(&mut self, window: HostId, change: &Change) -> std::io::Result<()> {
        match change {
            Change::Set(key, value) => {
                let contents = json!({ "key": key, "value": value }).to_string();
                paths::write_atomically(&file(&self.folder, key), &contents, 0o644)?;
                self.tell(window, key, Some(value));
            }
            Change::Remove(key) => {
                unless_missing(std::fs::remove_file(file(&self.folder, key)))?;
                self.tell(window, key, None);
            }
            Change::Clear => {
                self.told.clear();
                unless_missing(std::fs::remove_dir_all(&self.folder))?;
            }
        }
        Ok(())
    }

    fn tell(&mut self, source: HostId, key: &str, value: Option<&str>) {
        let listeners: Vec<_> = windows()
            .iter()
            .filter(|(window, entry)| **window != source && entry.watches.contains(key))
            .map(|(_, entry)| entry.listener.clone())
            .collect();
        if listeners.is_empty() {
            // A window that opens later reads this value itself.
            self.told.remove(key);
            return;
        }
        // A window that takes over what another stored stores it again.
        if self
            .told
            .get(key)
            .is_some_and(|told| told.as_deref() == value)
        {
            return;
        }
        self.told.insert(key.into(), value.map(Into::into));
        for listener in listeners {
            listener(key, value);
        }
    }
}

fn unless_missing(result: std::io::Result<()>) -> std::io::Result<()> {
    match result {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn file(folder: &Path, key: &str) -> PathBuf {
    use sha2::{Digest, Sha256};
    folder.join(format!("{:x}.json", Sha256::digest(key.as_bytes())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_hears_what_another_one_stores_under_a_key_it_watches() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().join("storage");
        let mut writer = Writer::new(folder.clone());
        let [writes, watches, other] = [(); 3].map(|()| HostId::reserve().unwrap());
        let heard: Arc<Mutex<Vec<(usize, Option<String>)>>> = Arc::default();
        for (index, window) in [writes, watches, other].into_iter().enumerate() {
            let heard = heard.clone();
            listen(window, move |_, value| {
                let value = value.map(ToString::to_string);
                heard.lock().unwrap().push((index, value));
            });
        }
        watch(writes, "drafts".into());
        watch(watches, "drafts".into());
        let mut set = |window, key: &str, value: &str| {
            let change = Change::Set(key.into(), value.into());
            writer.write(window, &change).unwrap();
        };

        set(writes, "drafts", "\"한\"");
        set(writes, "settings", "1");
        // The one that heard stores the same, which is no news to the other.
        set(watches, "drafts", "\"한\"");
        set(watches, "drafts", "2");
        writer
            .write(writes, &Change::Remove("drafts".into()))
            .unwrap();

        let heard = std::mem::take(&mut *heard.lock().unwrap());
        assert_eq!(
            heard,
            [(1, Some("\"한\"".into())), (0, Some("2".into())), (1, None)]
        );
        let stored = std::fs::read_to_string(file(&folder, "settings")).unwrap();
        assert_eq!(stored, r#"{"key":"settings","value":"1"}"#);
        assert!(!file(&folder, "drafts").exists());
        writer.write(writes, &Change::Clear).unwrap();
        writer.write(writes, &Change::Clear).unwrap();
        assert!(!folder.exists());
        for window in [writes, watches, other] {
            forget(window);
        }
    }
}
