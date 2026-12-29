//! Which files of `src/attachments` the open windows still need.
//!
//! Each window reports what it refers to, and a file goes only once every window has reported and
//! none of them needs it. The rule is the one of `features/attachments.ts` in the Electron shell.

use super::commands::{caller, text, Commands};
use rn_gpui_module::HostId;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

pub const COMMANDS: Commands = &[
    ("attachment_write_started", |args| {
        attachments().write_started(caller(), text(args, "id")?, order(args));
        Ok(Value::Null)
    }),
    ("attachment_write_ended", |args| {
        attachments().write_ended(caller(), text(args, "id")?);
        Ok(Value::Null)
    }),
    ("attachment_used", |args| {
        attachments().touch(caller(), text(args, "id")?, order(args));
        Ok(Value::Null)
    }),
    ("attachment_deleted", |args| {
        attachments().deleted(caller(), text(args, "id")?);
        Ok(Value::Null)
    }),
    ("attachments_collect", |args| {
        let ids = args["referencedIds"].as_array().into_iter().flatten();
        let ids = ids.filter_map(|id| id.as_str().map(Into::into)).collect();
        // Held to the end: a write that starts meanwhile waits, and finds its file gone or kept.
        let mut attachments = attachments();
        attachments.report(caller(), ids, order(args));
        attachments
            .delete_unneeded(Path::new(text(args, "directory")?))
            .map(Into::into)
            .map_err(|error| error.to_string())
    }),
];

/// Commands run on threads of their own, so the window counts them to say which it gave first.
fn order(args: &Value) -> u64 {
    args["order"].as_u64().unwrap_or_default()
}

#[derive(Default)]
struct Window {
    /// What the window referred to when it reported last. Nothing while it loads, when what it
    /// needs is not known.
    reported: Option<BTreeSet<String>>,
    /// What it has written or read since then.
    touched: HashMap<String, u64>,
    /// How many times it is writing a file now.
    writes: HashMap<String, usize>,
}

struct Attachments(BTreeMap<HostId, Window>);

static ATTACHMENTS: Mutex<Attachments> = Mutex::new(Attachments(BTreeMap::new()));

fn attachments() -> MutexGuard<'static, Attachments> {
    ATTACHMENTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A window opens, or loads again.
pub fn loading(window: HostId) {
    attachments().loading(window);
}

/// The window has closed.
pub fn forget(window: HostId) {
    attachments().0.remove(&window);
}

impl Attachments {
    fn loading(&mut self, window: HostId) {
        let window = self.0.entry(window).or_default();
        window.reported = None;
        window.writes.clear();
        // Its JavaScript counts from the start again.
        window.touched.values_mut().for_each(|order| *order = 0);
    }

    fn touch(&mut self, window: HostId, id: &str, order: u64) {
        let window = self.0.entry(window).or_default();
        let last = window.touched.entry(id.into()).or_default();
        *last = order.max(*last);
    }

    fn write_started(&mut self, window: HostId, id: &str, order: u64) {
        self.touch(window, id, order);
        let window = self.0.entry(window).or_default();
        *window.writes.entry(id.into()).or_default() += 1;
    }

    fn write_ended(&mut self, window: HostId, id: &str) {
        let writes = &mut self.0.entry(window).or_default().writes;
        if let Some(count) = writes.get_mut(id) {
            *count -= 1;
            if *count == 0 {
                writes.remove(id);
            }
        }
    }

    fn deleted(&mut self, window: HostId, id: &str) {
        if let Some(window) = self.0.get_mut(&window) {
            window.touched.remove(id);
            if let Some(reported) = &mut window.reported {
                reported.remove(id);
            }
        }
    }

    fn report(&mut self, window: HostId, ids: BTreeSet<String>, order: u64) {
        let window = self.0.entry(window).or_default();
        window.reported = Some(ids);
        let writes = &window.writes;
        window
            .touched
            .retain(|id, touched| *touched > order || writes.contains_key(id));
    }

    fn needs(&self, id: &str) -> bool {
        self.0.values().any(|window| {
            window.touched.contains_key(id)
                || window.writes.contains_key(id)
                || window.reported.as_ref().is_none_or(|ids| ids.contains(id))
        })
    }

    fn delete_unneeded(&self, folder: &Path) -> std::io::Result<usize> {
        if self.0.values().any(|window| window.reported.is_none()) {
            return Ok(0);
        }
        let files = match std::fs::read_dir(folder) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            files => files?,
        };
        let mut deleted = 0;
        for file in files {
            let file = file?;
            let name = file.file_name();
            let id = name.to_str().and_then(|name| name.split('.').next());
            let unneeded = id.is_some_and(|id| !id.is_empty() && !self.needs(id));
            if unneeded && file.file_type()?.is_file() {
                std::fs::remove_file(file.path())?;
                deleted += 1;
            }
        }
        Ok(deleted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(ToString::to_string).collect()
    }

    struct Fixture {
        attachments: Attachments,
        folder: tempfile::TempDir,
        windows: [HostId; 2],
    }

    impl Fixture {
        fn new() -> Self {
            let mut fixture = Self {
                attachments: Attachments(BTreeMap::new()),
                folder: tempfile::tempdir().unwrap(),
                windows: [HostId::reserve().unwrap(), HostId::reserve().unwrap()],
            };
            for window in fixture.windows {
                fixture.attachments.loading(window);
            }
            for name in ["first.png", "second.png"] {
                std::fs::write(fixture.folder.path().join(name), "").unwrap();
            }
            fixture
        }

        fn collect(&mut self, window: usize, referenced: &[&str], order: u64) -> Vec<String> {
            let window = self.windows[window];
            self.attachments.report(window, ids(referenced), order);
            self.attachments
                .delete_unneeded(self.folder.path())
                .unwrap();
            let files = std::fs::read_dir(self.folder.path()).unwrap();
            let mut names: Vec<_> = files
                .map(|file| file.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    #[test]
    fn a_file_stays_while_another_window_may_need_it() {
        let mut fixture = Fixture::new();
        // The other window has not said yet what it needs.
        assert_eq!(fixture.collect(0, &[], 1), ["first.png", "second.png"]);
        assert_eq!(fixture.collect(1, &["second"], 1), ["second.png"]);
        assert_eq!(fixture.collect(0, &[], 2), ["second.png"]);
        // While it loads again, the same.
        fixture.attachments.loading(fixture.windows[1]);
        assert_eq!(fixture.collect(0, &[], 3), ["second.png"]);
        assert!(fixture.collect(1, &[], 1).is_empty());
    }

    #[test]
    fn a_window_that_closed_needs_nothing() {
        let mut fixture = Fixture::new();
        fixture.collect(1, &["second"], 1);
        fixture.attachments.0.remove(&fixture.windows[1]);
        assert_eq!(fixture.collect(0, &["first"], 1), ["first.png"]);
    }

    #[test]
    fn a_file_stays_from_its_first_use_to_the_next_report() {
        let mut fixture = Fixture::new();
        let window = fixture.windows[0];
        fixture.collect(1, &[], 1);
        fixture.attachments.touch(window, "first", 5);
        // This report was made before the file was used.
        assert_eq!(fixture.collect(0, &[], 4), ["first.png"]);

        fixture.attachments.write_started(window, "first", 6);
        assert_eq!(fixture.collect(0, &[], 7), ["first.png"]);
        fixture.attachments.write_ended(window, "first");
        assert!(fixture.collect(0, &[], 8).is_empty());
    }
}
