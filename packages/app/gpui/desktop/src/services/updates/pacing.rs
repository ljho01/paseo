//! Paces automatic updates, so that frequent releases stay calm: automatic checks run at most once
//! per interval, and a paced release waits after the app last moved to a newer version.
//!
//! The rules and the file are the ones of `app-update-pacing.ts` in the Electron shell. State that
//! is missing, damaged or cannot be written never holds an update back.

use super::release::is_newer;
use crate::services::{logs, paths};
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::Mutex;

const CHECK_INTERVAL_MS: u64 = 6 * 60 * 60 * 1000;
const COOLDOWN_MS: u64 = 24 * 60 * 60 * 1000;

const LAST_CHECK: &str = "lastAutoCheckAt";
const LAST_VERSION: &str = "lastVersionSeen";
const LAST_UPDATE: &str = "lastAutoUpdateAt";

pub struct Pacing {
    path: PathBuf,
    /// What is on disk. A change that cannot be stored is dropped, so that an update that fails to
    /// persist does not start the cooldown at every launch.
    state: Mutex<Map<String, Value>>,
}

impl Pacing {
    /// Reads the stored state and notes the running version.
    pub fn new(path: PathBuf, current_version: &str, now: u64) -> Self {
        let stored = std::fs::read(&path).unwrap_or_default();
        let state = match serde_json::from_slice(&stored) {
            Ok(Value::Object(state)) => state,
            _ => Map::new(),
        };
        let pacing = Self {
            path,
            state: Mutex::new(state),
        };
        pacing.note_version(current_version, now);
        pacing
    }

    /// The newest version this install has run is kept. A launch of an older build leaves it alone,
    /// so switching between two builds does not start the cooldown each time.
    fn note_version(&self, current: &str, now: u64) {
        let state = self.state.lock().unwrap().clone();
        match state.get(LAST_VERSION).and_then(Value::as_str) {
            Some(previous) if previous == current || is_newer(previous, current) => {}
            Some(previous) if is_newer(current, previous) => {
                self.store(json!({ LAST_VERSION: current, LAST_UPDATE: now }));
            }
            _ => self.store(json!({ LAST_VERSION: current })),
        }
    }

    pub fn is_check_due(&self, now: u64) -> bool {
        !self.is_within(LAST_CHECK, now, CHECK_INTERVAL_MS)
    }

    pub fn is_in_cooldown(&self, now: u64) -> bool {
        self.is_within(LAST_UPDATE, now, COOLDOWN_MS)
    }

    pub fn record_check(&self, now: u64) {
        self.store(json!({ LAST_CHECK: now }));
    }

    /// A time in the future comes from a clock that moved back, and holds nothing.
    fn is_within(&self, name: &str, now: u64, duration: u64) -> bool {
        let started = self.state.lock().unwrap().get(name).and_then(Value::as_f64);
        started.is_some_and(|started| {
            let elapsed = now as f64 - started;
            elapsed >= 0.0 && elapsed < duration as f64
        })
    }

    fn store(&self, changes: Value) {
        let mut state = self.state.lock().unwrap();
        let mut next = state.clone();
        if let Value::Object(changes) = changes {
            next.extend(changes);
        }
        let text = format!("{:#}\n", Value::Object(next.clone()));
        match paths::write_atomically(&self.path, &text, 0o644) {
            Ok(()) => *state = next,
            Err(error) => logs::write(
                "warn",
                &format!("[auto-updater] Update pacing state is unavailable, not pacing updates: {error}"),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 60 * 60 * 1000;

    #[test]
    fn checks_keep_their_interval_over_restarts() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("data/pacing.json");
        let open = || Pacing::new(path.clone(), "1.0.0", 0);
        let now = 100 * HOUR;
        assert!(open().is_check_due(now));
        open().record_check(now);
        assert!(!open().is_check_due(now + 6 * HOUR - 1));
        assert!(open().is_check_due(now + 6 * HOUR));
        assert!(open().is_check_due(now - 1), "the clock moved back");

        std::fs::write(&path, "{").unwrap();
        assert!(open().is_check_due(now + 1));
    }

    #[test]
    fn only_a_newer_version_starts_the_cooldown() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("pacing.json");
        let started = |version: &str, now: u64| {
            let pacing = Pacing::new(path.clone(), version, now * HOUR);
            pacing.is_in_cooldown(now * HOUR)
        };
        assert!(!started("1.0.0", 1), "a first start is no update");
        assert!(!started("1.0.0", 2));
        assert!(started("1.1.0", 3));
        assert!(started("1.0.0", 4), "an older build leaves the state alone");
        assert!(started("1.1.0", 26));
        assert!(!started("1.1.0", 27));
    }

    #[test]
    fn unknown_keys_stay_and_state_that_cannot_be_stored_holds_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("pacing.json");
        std::fs::write(&path, r#"{"later":1,"lastAutoCheckAt":"soon"}"#).unwrap();
        let pacing = Pacing::new(path.clone(), "1.0.0", 0);
        assert!(pacing.is_check_due(0));
        let stored: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(stored["later"], 1);

        let blocked = Pacing::new(path.join("pacing.json"), "1.0.0", 0);
        blocked.record_check(HOUR);
        assert!(blocked.is_check_due(HOUR));
    }
}
