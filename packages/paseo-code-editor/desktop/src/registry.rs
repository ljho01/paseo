//! The open editors by their number. JS opens one and the view shows it, in
//! either order. Each window numbers its own.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use async_channel::{bounded, Receiver, Sender};
use rn_gpui_module::HostId;

use crate::document::Document;

pub struct Shared {
    document: Mutex<Option<Document>>,
    changed: Sender<()>,
    /// Hears when the view has to paint again.
    pub changes: Receiver<()>,
}

impl Default for Shared {
    fn default() -> Self {
        let (changed, changes) = bounded(1);
        Shared {
            document: Mutex::default(),
            changed,
            changes,
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Option<Document>> {
        // A panic in one call leaves the document as usable as it was.
        self.document
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// Reads or lays out the document, if it is open.
    pub fn with<T>(&self, read: impl FnOnce(&mut Document) -> T) -> Option<T> {
        self.lock().as_mut().map(read)
    }

    /// Changes the document, and has the view paint it.
    pub fn change<T>(&self, change: impl FnOnce(&mut Document) -> T) -> Option<T> {
        let result = self.with(change);
        self.repaint();
        result
    }

    /// Has the view paint the document. The channel holds one, which stands for all that come before it is heard.
    pub fn repaint(&self) {
        let _ = self.changed.try_send(());
    }
}

/// The window of an editor and its number there.
pub type EditorId = (HostId, i32);

type Editors = HashMap<EditorId, Arc<Shared>>;

static EDITORS: LazyLock<Mutex<Editors>> = LazyLock::new(Mutex::default);

fn editors() -> MutexGuard<'static, Editors> {
    EDITORS.lock().unwrap_or_else(|error| error.into_inner())
}

pub fn get(id: EditorId) -> Option<Arc<Shared>> {
    editors().get(&id).cloned()
}

/// For a view: the editor may not be open yet.
pub fn attach(id: EditorId) -> Arc<Shared> {
    editors().entry(id).or_default().clone()
}

/// The view is gone. An open editor stays until JS closes it.
pub fn detach(id: EditorId) {
    let mut editors = editors();
    if editors
        .get(&id)
        .is_some_and(|shared| shared.lock().is_none())
    {
        editors.remove(&id);
    }
}

pub fn open(id: EditorId, document: Document) {
    let shared = attach(id);
    *shared.lock() = Some(document);
    shared.repaint();
}

/// The window has closed, and its JS with it.
pub fn forget(host: HostId) {
    editors().retain(|(window, _), _| *window != host);
}

pub fn close(id: EditorId) {
    if let Some(shared) = get(id) {
        *shared.lock() = None;
        shared.repaint();
    }
    let mut editors = editors();
    // One reference is the map's own.
    if editors
        .get(&id)
        .is_some_and(|shared| Arc::strong_count(shared) == 1)
    {
        editors.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_number_their_editors_for_themselves() {
        let first = (HostId::FIRST, 1);
        let other = HostId::from_index(1).expect("the host after the first");
        let text = |id| {
            get(id)?.with(|document| {
                let rope = document.rope();
                rope.slice(0..rope.len())
            })
        };
        open(first, Document::open("first"));
        open((other, 1), Document::open("other"));

        assert_eq!(text(first).as_deref(), Some("first"));
        forget(other);
        assert!(get((other, 1)).is_none());
        assert!(get(first).is_some());
        close(first);
    }
}
