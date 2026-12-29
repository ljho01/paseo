//! The settings the desktop shell keeps outside the app's storage, in `desktop-settings.json`.
//! The document, its defaults and its migrations are the ones of the Electron shell.

use super::commands::Commands;
use super::paths;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const COMMANDS: Commands = &[
    ("get_desktop_settings", |_| STORE.with_file(Store::get)),
    ("patch_desktop_settings", |args| {
        STORE.with_file(|store| store.patch(args))
    }),
    ("migrate_legacy_desktop_settings", |args| {
        STORE.with_file(|store| store.migrate_legacy(args))
    }),
];

pub fn all() -> Result<Value, String> {
    STORE.with_file(Store::get)
}

/// One of the switches about the daemon, as the user set it.
pub fn daemon(name: &str) -> Result<bool, String> {
    Ok(all()?["daemon"][name] == true)
}

static STORE: SharedStore = SharedStore(Mutex::new(None));

struct SharedStore(Mutex<Option<Store>>);

impl SharedStore {
    /// One command at a time, so two changes cannot overwrite each other.
    fn with_file(
        &self,
        run: impl FnOnce(&mut Store) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let mut store = self.0.lock().map_err(|error| error.to_string())?;
        run(store.get_or_insert_with(|| Store::new(paths::app_data())))
    }
}

struct Store {
    path: PathBuf,
    document: Option<Map<String, Value>>,
}

impl Store {
    fn new(folder: PathBuf) -> Self {
        Self {
            path: folder.join("desktop-settings.json"),
            document: None,
        }
    }

    fn get(&mut self) -> Result<Value, String> {
        let document = self.load(false)?;
        Ok(public_settings(&document))
    }

    fn patch(&mut self, patch: &Value) -> Result<Value, String> {
        let mut document = self.load(false)?;
        let patch = known_changes(patch);
        // The renderer owned these two before the shell did. Choosing one here means the old
        // value must not be imported later.
        let replaces_legacy = patch.contains_key("releaseChannel")
            || patch
                .get("daemon")
                .is_some_and(|daemon| daemon.get("manageBuiltInDaemon").is_some());
        merge(section(&mut document, "settings"), patch);
        if replaces_legacy {
            section(&mut document, "migrations")
                .insert("legacyRendererSettingsImported".into(), true.into());
        }
        self.save(document)
    }

    fn migrate_legacy(&mut self, legacy: &Value) -> Result<Value, String> {
        let mut document = self.load(true)?;
        if document["migrations"]["legacyRendererSettingsImported"] == true {
            return Ok(public_settings(&document));
        }
        let changes = known_changes(&json!({
            "releaseChannel": legacy["releaseChannel"],
            "daemon": { "manageBuiltInDaemon": legacy["manageBuiltInDaemon"] },
        }));
        merge(section(&mut document, "settings"), changes);
        section(&mut document, "migrations")
            .insert("legacyRendererSettingsImported".into(), true.into());
        self.save(document)
    }

    /// Reads the file once. A missing file starts from the defaults. A damaged one is an error,
    /// except with `recover`, which replaces it.
    fn load(&mut self, recover: bool) -> Result<Map<String, Value>, String> {
        if let Some(document) = &self.document {
            return Ok(document.clone());
        }
        let mut document = match read(&self.path) {
            Ok(Some(raw)) => normalized(raw),
            Err(error) if !recover => return Err(error),
            Ok(None) | Err(_) => {
                self.save(default_document())?;
                return Ok(default_document());
            }
        };
        if document["migrations"]["daemonStopOnQuitDefaultApplied"] != true {
            merge(
                section(&mut document, "settings"),
                known_changes(&json!({ "daemon": { "keepRunningAfterQuit": false } })),
            );
            section(&mut document, "migrations")
                .insert("daemonStopOnQuitDefaultApplied".into(), true.into());
            self.save(document.clone())?;
        }
        self.document = Some(document.clone());
        Ok(document)
    }

    fn save(&mut self, document: Map<String, Value>) -> Result<Value, String> {
        let text = serde_json::to_string_pretty(&document).map_err(|error| error.to_string())?;
        paths::write_atomically(&self.path, &format!("{text}\n"), 0o644)
            .map_err(|error| error.to_string())?;
        let settings = public_settings(&document);
        self.document = Some(document);
        Ok(settings)
    }
}

fn read(path: &Path) -> Result<Option<Value>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|error| error.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn default_settings() -> Map<String, Value> {
    object(json!({
        "releaseChannel": "stable",
        "updates": { "mode": "automatic" },
        "notifications": { "playSound": true },
        "daemon": { "manageBuiltInDaemon": true, "keepRunningAfterQuit": false },
    }))
}

fn default_document() -> Map<String, Value> {
    object(json!({
        "version": 1,
        "settings": default_settings(),
        "migrations": {
            "legacyRendererSettingsImported": false,
            "daemonStopOnQuitDefaultApplied": true,
        },
    }))
}

/// A stored document with every known value valid. Keys this version does not know stay.
fn normalized(raw: Value) -> Map<String, Value> {
    let Value::Object(mut document) = raw else {
        return default_document();
    };
    document.insert("version".into(), 1.into());
    let stored = document.remove("settings").unwrap_or(Value::Null);
    let changes = known_changes(&stored);
    let mut settings = match stored {
        Value::Object(settings) => settings,
        _ => Map::new(),
    };
    merge(&mut settings, default_settings());
    merge(&mut settings, changes);
    document.insert("settings".into(), settings.into());

    let migrations = section(&mut document, "migrations");
    for name in [
        "legacyRendererSettingsImported",
        "daemonStopOnQuitDefaultApplied",
    ] {
        if !migrations.get(name).is_some_and(Value::is_boolean) {
            migrations.insert(name.into(), false.into());
        }
    }
    document
}

/// The settings in `input` that exist and have a valid value.
fn known_changes(input: &Value) -> Map<String, Value> {
    let mut changes = Map::new();
    // "beta" was a channel once. Its users stay on stable until they choose nightly.
    if matches!(input["releaseChannel"].as_str(), Some("stable" | "nightly")) {
        changes.insert("releaseChannel".into(), input["releaseChannel"].clone());
    }
    let mode = &input["updates"]["mode"];
    if matches!(mode.as_str(), Some("automatic" | "notify" | "off")) {
        changes.insert("updates".into(), json!({ "mode": mode }));
    }
    for (group, names) in [
        ("notifications", &["playSound"][..]),
        ("daemon", &["manageBuiltInDaemon", "keepRunningAfterQuit"]),
    ] {
        let values: Map<String, Value> = names
            .iter()
            .filter(|name| input[group][**name].is_boolean())
            .map(|name| (name.to_string(), input[group][*name].clone()))
            .collect();
        if !values.is_empty() {
            changes.insert(group.into(), values.into());
        }
    }
    changes
}

/// Copies `changes` over `target`, one level into groups.
fn merge(target: &mut Map<String, Value>, changes: Map<String, Value>) {
    for (name, value) in changes {
        match value {
            Value::Object(values) => section(target, &name).extend(values),
            value => {
                target.insert(name, value);
            }
        }
    }
}

/// What the app sees: the known settings without the keys of other versions.
fn public_settings(document: &Map<String, Value>) -> Value {
    known_changes(&document["settings"]).into()
}

fn section<'a>(parent: &'a mut Map<String, Value>, name: &str) -> &'a mut Map<String, Value> {
    let value = parent.entry(name).or_insert(Value::Null);
    if !value.is_object() {
        *value = Map::new().into();
    }
    value.as_object_mut().expect("made an object above")
}

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => unreachable!("written as an object"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(contents: Option<&str>) -> (tempfile::TempDir, Store) {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path().into());
        if let Some(contents) = contents {
            std::fs::write(&store.path, contents).unwrap();
        }
        (folder, store)
    }

    fn on_disk(store: &Store) -> Value {
        read(&store.path).unwrap().unwrap()
    }

    #[test]
    fn a_first_run_writes_the_defaults() {
        let (_folder, mut store) = store(None);
        assert_eq!(
            store.get().unwrap(),
            json!({
                "releaseChannel": "stable",
                "updates": { "mode": "automatic" },
                "notifications": { "playSound": true },
                "daemon": { "manageBuiltInDaemon": true, "keepRunningAfterQuit": false },
            })
        );
        assert_eq!(on_disk(&store), Value::from(default_document()));
        assert!(std::fs::read_to_string(&store.path)
            .unwrap()
            .ends_with("}\n"));
    }

    #[test]
    fn a_patch_keeps_unknown_keys_and_drops_invalid_values() {
        let (_folder, mut store) = store(Some(
            r#"{"version":1,"later":true,"settings":{"releaseChannel":"beta","window":{"zoom":2},
                "notifications":{"volume":3,"playSound":true}},
                "migrations":{"daemonStopOnQuitDefaultApplied":true,"other":1}}"#,
        ));
        let settings = store
            .patch(&json!({
                "notifications": { "playSound": false },
                "updates": { "mode": "weekly" },
                "unknown": 1,
            }))
            .unwrap();
        assert_eq!(settings["notifications"], json!({ "playSound": false }));
        assert_eq!(settings["updates"], json!({ "mode": "automatic" }));
        assert_eq!(settings["releaseChannel"], "stable");
        let saved = on_disk(&store);
        assert_eq!(saved["later"], true);
        assert_eq!(saved["settings"]["window"], json!({ "zoom": 2 }));
        assert_eq!(
            saved["settings"]["notifications"],
            json!({ "volume": 3, "playSound": false })
        );
        assert_eq!(saved["settings"].get("unknown"), None);
        assert_eq!(saved["migrations"]["other"], 1);
        assert_eq!(saved["migrations"]["legacyRendererSettingsImported"], false);
    }

    #[test]
    fn stopping_the_daemon_on_quit_becomes_the_default_once() {
        let (_folder, mut store) = store(Some(
            r#"{"settings":{"daemon":{"keepRunningAfterQuit":true}},"migrations":{}}"#,
        ));
        assert_eq!(
            store.get().unwrap()["daemon"]["keepRunningAfterQuit"],
            false
        );
        store
            .patch(&json!({ "daemon": { "keepRunningAfterQuit": true } }))
            .unwrap();
        let mut reopened = Store::new(store.path.parent().unwrap().into());
        assert_eq!(
            reopened.get().unwrap()["daemon"]["keepRunningAfterQuit"],
            true
        );
    }

    #[test]
    fn legacy_settings_are_imported_once_and_never_over_a_choice() {
        let legacy = json!({ "releaseChannel": "nightly", "manageBuiltInDaemon": false });
        let (_folder, mut imported) = store(None);
        let settings = imported.migrate_legacy(&legacy).unwrap();
        assert_eq!(settings["releaseChannel"], "nightly");
        assert_eq!(settings["daemon"]["manageBuiltInDaemon"], false);
        let again = imported
            .migrate_legacy(&json!({ "releaseChannel": "stable" }))
            .unwrap();
        assert_eq!(again["releaseChannel"], "nightly");

        let (_folder, mut chosen) = store(None);
        chosen
            .patch(&json!({ "releaseChannel": "stable" }))
            .unwrap();
        assert_eq!(
            chosen.migrate_legacy(&legacy).unwrap()["releaseChannel"],
            "stable"
        );
    }

    #[test]
    fn a_damaged_file_is_reported_and_only_the_migration_replaces_it() {
        let (_folder, mut store) = store(Some("{"));
        assert!(store.get().is_err());
        assert!(store.patch(&json!({})).is_err());
        assert_eq!(std::fs::read_to_string(&store.path).unwrap(), "{");
        assert!(store.migrate_legacy(&json!({})).is_ok());
        assert_eq!(on_disk(&store)["version"], 1);
    }
}
