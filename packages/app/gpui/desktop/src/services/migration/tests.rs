use super::leveldb::testing::database;
use super::*;
use std::os::unix::fs::PermissionsExt;

/// An Electron profile, a Paseo home, and an app that starts on them.
struct Fixture {
    folder: tempfile::TempDir,
    places: Places,
}

const PICTURE: &[u8] = b"picture";

impl Fixture {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        // The importer names files by their real path.
        let root = folder.path().canonicalize().unwrap();
        let data = root.join("data/app");
        let shared = SHARED_FILES.iter().map(|name| (*name, data.join(name)));
        let places = Places {
            record: data.join("electron-import.json"),
            staging: data.join("electron-import"),
            set_aside: data.join("before-electron-import"),
            storage: data.join("paseo-gpui/storage"),
            attachments: root.join("cache/attachments"),
            files: shared
                .chain([
                    (browser::FILE, data.join(browser::FILE)),
                    (WINDOW, root.join("data/rn-gpui/app-window.json")),
                ])
                .collect(),
        };
        for name in [
            "account",
            "profile/Partitions/paseo-browser",
            "paseo/desktop-attachments",
        ] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        Self { folder, places }
    }

    /// With what a person's profile has.
    fn filled() -> Self {
        let fixture = Self::new();
        let picture = fixture.path("paseo/desktop-attachments/att_1.png");
        std::fs::write(&picture, PICTURE).unwrap();
        fixture.store(&[
            (
                "@paseo:daemon-registry",
                r#"[{"serverId":"one"},{"serverId":"둘"}]"#,
            ),
            ("@paseo:client-id-v1", "cid_electron"),
            ("paseo-drafts", &draft(&picture)),
        ]);
        for (name, text) in [
            ("browser-profiles.json", r#"{"version":1,"profiles":[]}"#),
            ("desktop-settings.json", r#"{"settings":{},"version":1}"#),
            (
                "external-protocols.json",
                r#"{"version":1,"allowedProtocols":["vscode:"]}"#,
            ),
            (
                "window-state.json",
                r#"{"state":{"x":1,"y":2,"width":900,"height":600}}"#,
            ),
        ] {
            std::fs::write(fixture.path("profile").join(name), text).unwrap();
        }
        fixture
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().canonicalize().unwrap().join(name)
    }

    fn leveldb(&self) -> PathBuf {
        self.path("profile/Local Storage/leveldb")
    }

    /// Makes `entries` the storage of the Electron app's page.
    fn store(&self, entries: &[(&str, &str)]) {
        let text = |text: &str| {
            let wide = text.encode_utf16().flat_map(u16::to_le_bytes);
            [0].into_iter().chain(wide).collect::<Vec<u8>>()
        };
        let mut stored: Vec<(Vec<u8>, Vec<u8>)> = vec![
            (b"VERSION".to_vec(), b"1".to_vec()),
            (
                b"_http://localhost:8081\0\x01key".to_vec(),
                text("of a page"),
            ),
        ];
        for (key, value) in entries {
            let key = [b"_paseo://app\0\x01", key.as_bytes()].concat();
            stored.push((key, text(value)));
        }
        let stored: Vec<_> = stored.iter().map(|(k, v)| (&k[..], &v[..])).collect();
        database(&self.leveldb(), &stored);
    }

    fn start(&self) -> Result<Option<String>, String> {
        self.start_with(&self.places)
    }

    fn start_with(&self, places: &Places) -> Result<Option<String>, String> {
        let variable =
            |name: &str, path: &str| (name.to_string(), self.path(path).display().to_string());
        let run = Run {
            released: false,
            executable: "/repo/app".into(),
            account_home: self.path("account"),
            variables: vec![
                variable(source::GIVEN_PROFILE, "profile"),
                variable("PASEO_HOME", "paseo"),
            ],
        };
        import(&run, places)
    }

    fn source(&self) -> Source {
        Source {
            profile: self.path("profile"),
            paseo_home: Some(self.path("paseo")),
        }
    }

    /// What the app reads under `key`.
    fn stored(&self, key: &str) -> Option<String> {
        let name = format!("{:x}.json", Sha256::digest(key.as_bytes()));
        let text = std::fs::read(self.places.storage.join(name)).ok()?;
        let entry: Value = serde_json::from_slice(&text).unwrap();
        assert_eq!(entry["key"], key);
        Some(entry["value"].as_str().unwrap().into())
    }

    /// The app stores `value`.
    fn write(&self, key: &str, value: &str) {
        std::fs::create_dir_all(&self.places.storage).unwrap();
        let name = format!("{:x}.json", Sha256::digest(key.as_bytes()));
        let entry = json!({ "key": key, "value": value }).to_string();
        std::fs::write(self.places.storage.join(name), entry).unwrap();
    }

    fn file(&self, name: &str) -> Option<String> {
        let (_, path) = self.places.files.iter().find(|(file, _)| *file == name)?;
        std::fs::read_to_string(path).ok()
    }
}

fn draft(picture: &Path) -> String {
    json!({ "state": { "drafts": { "one": { "attachments": [
        { "id": "att_1", "storageType": "desktop-file", "storageKey": picture },
    ] } } } })
    .to_string()
}

#[test]
fn a_first_start_finds_everything_and_later_ones_leave_it_alone() {
    let fixture = Fixture::filled();
    let message = fixture.start().unwrap().unwrap();
    assert!(
        message.contains("3 entries, 1 of 1 attachments"),
        "{message}"
    );

    let hosts = fixture.stored("@paseo:daemon-registry");
    assert_eq!(
        hosts.as_deref(),
        Some(r#"[{"serverId":"one"},{"serverId":"둘"}]"#)
    );
    assert_eq!(fixture.stored("@paseo:client-id-v1"), None);
    assert_eq!(fixture.stored("key"), None);
    let profiles = fixture.stored(BROWSER_PROFILES).unwrap();
    let profiles: Value = serde_json::from_str(&profiles).unwrap();
    assert_eq!(profiles, json!({ "version": 1, "profiles": [] }));
    let drafts = fixture.stored("paseo-drafts").unwrap();
    let copy = fixture.places.attachments.join("att_1.png");
    let expected = draft(&copy).replace("desktop-file", "native-file");
    assert_eq!(drafts, expected);
    assert_eq!(std::fs::read(copy).unwrap(), PICTURE);
    assert_eq!(
        fixture.file("desktop-settings.json").unwrap(),
        r#"{"settings":{},"version":1}"#
    );
    assert!(fixture
        .file("external-protocols.json")
        .unwrap()
        .contains("vscode:"));
    assert!(fixture.file(WINDOW).unwrap().contains(r#""width":900.0"#));
    assert_eq!(
        fixture.file(browser::FILE).unwrap(),
        r#"["persist:paseo-browser"]"#
    );
    assert_eq!(fixture.file(skill_selection::FILE), None);

    let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
    for folder in [&fixture.places.storage, &fixture.places.attachments] {
        assert_eq!(mode(folder), 0o700);
        for file in std::fs::read_dir(folder).unwrap() {
            assert_eq!(mode(&file.unwrap().path()), 0o600);
        }
    }
    assert!(!fixture.places.staging.exists());
    assert!(!fixture.places.set_aside.exists());

    // Both apps go on by themselves.
    fixture.write("@paseo:daemon-registry", "[]");
    fixture.store(&[("@paseo:daemon-registry", "changed in Electron")]);
    assert_eq!(fixture.start(), Ok(None));
    assert_eq!(
        fixture.stored("@paseo:daemon-registry").as_deref(),
        Some("[]")
    );
}

#[test]
fn the_profile_stays_as_it_is() {
    let fixture = Fixture::filled();
    let look = || {
        let mut files = Vec::new();
        let mut folders = vec![fixture.path("profile"), fixture.path("paseo")];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let changed = path.metadata().unwrap().modified().unwrap();
                    files.push((path.clone(), changed, std::fs::read(path).unwrap()));
                }
            }
        }
        files.sort();
        files
    };
    let before = look();
    fixture.start().unwrap().unwrap();
    assert_eq!(look(), before);
}

#[test]
fn the_apps_own_data_is_never_replaced() {
    let fixture = Fixture::filled();
    fixture.write("@paseo:keyboard-shortcut-overrides", "{}");
    assert!(fixture
        .start()
        .unwrap()
        .unwrap()
        .contains("data of its own"));
    assert_eq!(fixture.stored("@paseo:daemon-registry"), None);
    assert_eq!(fixture.file("desktop-settings.json"), None);
    // Also not when that data goes away.
    std::fs::remove_dir_all(&fixture.places.storage).unwrap();
    assert_eq!(fixture.start(), Ok(None));
    assert!(!fixture.places.storage.exists());
}

#[test]
fn a_person_without_the_electron_app_is_asked_for_nothing() {
    let fixture = Fixture::new();
    assert!(fixture.start().unwrap().unwrap().contains("no data"));
    assert!(!fixture.places.storage.exists());
    assert!(!fixture.places.staging.exists());
    assert_eq!(fixture.start(), Ok(None));
}

const LOCAL_HOST: &str = r#"[{"serverId":"one","connections":[
    {"type":"directSocket","path":"/tmp/one.sock"},{"type":"directTcp","endpoint":"localhost:6767"}]}]"#;

/// What the app writes at an empty first start.
fn start_empty(fixture: &Fixture) {
    for (key, value) in [
        ("@paseo:app-settings", r#"{"theme":"auto"}"#),
        ("@paseo:client-id-v1", "cid_own"),
        ("@paseo:daemon-registry", LOCAL_HOST),
        (
            "paseo-drafts",
            r#"{"state":{"drafts":{},"createModalDraft":null}}"#,
        ),
        (
            "workspace-layout-state",
            r#"{"state":{"layoutByWorkspace":{}}}"#,
        ),
        ("sidebar-view", "{}"),
    ] {
        fixture.write(key, value);
    }
}

fn damage(fixture: &Fixture) {
    std::fs::write(fixture.leveldb().join("CURRENT"), "nothing").unwrap();
}

fn repair(fixture: &Fixture) {
    std::fs::write(fixture.leveldb().join("CURRENT"), "MANIFEST-000001\n").unwrap();
}

#[test]
fn a_failure_leaves_an_empty_app_and_the_next_start_tries_again() {
    let fixture = Fixture::filled();
    damage(&fixture);
    let error = fixture.start().unwrap_err();
    assert!(error.contains("Attempt 1 of 3"), "{error}");
    assert!(!fixture.places.storage.exists());
    assert!(!fixture.places.staging.exists());

    start_empty(&fixture);
    std::fs::write(&fixture.places.files[0].1, "own settings").unwrap();
    repair(&fixture);
    fixture.start().unwrap().unwrap();
    assert!(fixture
        .stored("@paseo:daemon-registry")
        .unwrap()
        .contains("둘"));
    // Nothing of the empty start is left between it.
    assert_eq!(fixture.stored("sidebar-view"), None);
    assert_eq!(
        fixture.file("desktop-settings.json").unwrap(),
        r#"{"settings":{},"version":1}"#
    );
    let aside = &fixture.places.set_aside;
    assert_eq!(std::fs::read_dir(aside.join(STORAGE)).unwrap().count(), 6);
    assert_eq!(
        std::fs::read(aside.join("desktop-settings.json")).unwrap(),
        b"own settings"
    );
}

/// What a person can make in an app that started without its import.
const MADE: &[(&str, &str)] = &[
    (
        "paseo-drafts",
        r#"{"state":{"drafts":{"one":{}},"createModalDraft":null}}"#,
    ),
    (
        "workspace-layout-state",
        r#"{"state":{"layoutByWorkspace":{"one":{}}}}"#,
    ),
    (
        "@paseo:daemon-registry",
        r#"[{"serverId":"two","connections":[{"type":"directTcp","endpoint":"192.168.0.2:6767"}]}]"#,
    ),
    (
        "@paseo:daemon-registry",
        r#"[{"serverId":"three","connections":[{"type":"relay","relayEndpoint":"localhost:1"}]}]"#,
    ),
    ("@paseo:keyboard-shortcut-overrides", "{}"),
    ("@paseo:app-settings", r#"{"theme":"dark"}"#),
];

impl Fixture {
    /// The person makes something an hour after the app started without its import.
    fn make(&self, key: &str, value: &str) {
        start_empty(self);
        self.write(key, value);
        let name = format!("{:x}.json", Sha256::digest(key.as_bytes()));
        let file = std::fs::File::open(self.places.storage.join(name)).unwrap();
        file.set_modified(SystemTime::now() + Duration::from_secs(3600))
            .unwrap();
    }
}

#[test]
fn a_person_who_went_on_after_a_failure_keeps_what_they_made() {
    for (key, value) in MADE {
        let fixture = Fixture::filled();
        damage(&fixture);
        fixture.start().unwrap_err();
        fixture.make(key, value);
        repair(&fixture);
        let message = fixture.start().unwrap().unwrap();
        assert!(message.contains("data of its own"), "{key}");
        assert_eq!(fixture.stored(key).as_deref(), Some(*value));
    }
}

#[test]
fn a_person_who_went_on_between_two_halves_of_an_import_keeps_what_they_made() {
    for (key, value) in MADE {
        let fixture = Fixture::filled();
        stage(&fixture.source(), &fixture.places).unwrap().unwrap();
        Record::Ready.write(&fixture.places.record).unwrap();
        fixture.make(key, value);
        let message = fixture.start().unwrap().unwrap();
        assert!(message.contains("data of its own"), "{key}");
        assert_eq!(fixture.stored(key).as_deref(), Some(*value));
        assert!(!fixture.places.staging.exists());
    }
}

/// A disk that is full keeps the record of a failure from being written too.
#[test]
fn an_app_that_could_not_record_its_failure_tries_again() {
    let fixture = Fixture::filled();
    start_empty(&fixture);
    let message = fixture.start().unwrap().unwrap();
    assert!(message.contains("Imported"), "{message}");
    assert!(fixture
        .stored("@paseo:keyboard-shortcut-overrides")
        .is_none());
    assert!(fixture.places.set_aside.join(STORAGE).exists());
}

#[test]
fn attempts_that_ended_the_app_count() {
    let fixture = Fixture::filled();
    Record::Begun(ATTEMPTS - 1)
        .write(&fixture.places.record)
        .unwrap();
    assert!(fixture.start().unwrap().is_some());

    let fixture = Fixture::filled();
    Record::Begun(ATTEMPTS)
        .write(&fixture.places.record)
        .unwrap();
    assert_eq!(fixture.start(), Ok(None));
}

#[test]
fn it_gives_up_after_some_attempts() {
    let fixture = Fixture::filled();
    damage(&fixture);
    for _ in 0..ATTEMPTS {
        assert!(fixture.start().is_err());
    }
    repair(&fixture);
    assert_eq!(fixture.start(), Ok(None));
}

#[test]
fn a_start_that_was_stopped_while_things_moved_is_finished_by_the_next() {
    let whole = Fixture::filled();
    whole.start().unwrap();
    for moved in 0..=whole.places.files.len() + 1 {
        let fixture = Fixture::filled();
        stage(&fixture.source(), &fixture.places).unwrap().unwrap();
        Record::Ready.write(&fixture.places.record).unwrap();
        for (name, to) in fixture.places.moves().take(moved) {
            let staged = fixture.places.staging.join(name);
            if staged.exists() {
                put(&staged, to, &fixture.places.set_aside.join(name)).unwrap();
            }
        }
        // It no longer needs the Electron app.
        std::fs::remove_dir_all(fixture.leveldb()).unwrap();
        assert!(fixture.start().unwrap().unwrap().contains("Finished"));
        for (name, _) in &fixture.places.files {
            assert_eq!(
                fixture.file(name),
                whole.file(name),
                "{name}, {moved} moved"
            );
        }
        assert!(fixture.stored("@paseo:daemon-registry").is_some());
        assert_eq!(fixture.start(), Ok(None));
    }
}

#[test]
fn a_start_that_was_stopped_before_everything_was_there_begins_anew() {
    let fixture = Fixture::filled();
    std::fs::create_dir_all(fixture.places.staging.join(STORAGE)).unwrap();
    std::fs::write(fixture.places.staging.join(STORAGE).join("half.json"), "{").unwrap();
    fixture.start().unwrap().unwrap();
    assert!(!fixture.places.storage.join("half.json").exists());
    assert_eq!(
        std::fs::read_dir(&fixture.places.storage).unwrap().count(),
        3
    );
}

#[test]
fn starts_at_once_import_once_and_none_goes_on_before() {
    let fixture = Fixture::filled();
    let messages: Vec<_> = std::thread::scope(|scope| {
        let starts: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    let message = fixture.start().unwrap();
                    assert!(fixture.stored("@paseo:daemon-registry").is_some());
                    message
                })
            })
            .collect();
        let messages = starts.into_iter().map(|start| start.join().unwrap());
        messages.flatten().collect()
    });
    assert_eq!(messages.len(), 1, "{messages:?}");
}

#[test]
fn nothing_moves_under_an_app_that_runs_without_its_import() {
    let fixture = Fixture::filled();
    damage(&fixture);
    fixture.start().unwrap_err();
    let running = share(&fixture.places.record).unwrap();
    start_empty(&fixture);
    repair(&fixture);
    let error = fixture.start().unwrap_err();
    assert!(error.contains("running"), "{error}");
    assert_eq!(
        fixture.stored("@paseo:client-id-v1").as_deref(),
        Some("cid_own")
    );
    drop(running);
    let message = fixture.start().unwrap().unwrap();
    assert!(message.contains("Imported"), "{message}");
}

#[test]
fn an_app_with_the_same_folder_as_electron_is_refused() {
    let fixture = Fixture::filled();
    let mut places = Fixture::new().places;
    places.record = fixture.path("profile/electron-import.json");
    let error = fixture.start_with(&places).unwrap_err();
    assert!(error.contains("folder of the Electron app"), "{error}");
    assert!(!places.record.exists());
}

#[test]
fn a_damaged_file_does_not_hold_up_the_rest() {
    let fixture = Fixture::filled();
    for name in [
        "browser-profiles.json",
        "desktop-settings.json",
        "window-state.json",
    ] {
        std::fs::write(fixture.path("profile").join(name), "{\"half").unwrap();
    }
    let message = fixture.start().unwrap().unwrap();
    assert!(message.contains("2 entries, 1 of 1"), "{message}");
    assert_eq!(fixture.file("desktop-settings.json"), None);
    assert_eq!(fixture.file(WINDOW), None);
    assert!(fixture.file("external-protocols.json").is_some());
}

#[test]
fn a_picture_that_cannot_be_read_does_not_hold_up_the_rest() {
    let fixture = Fixture::filled();
    let picture = fixture.path("paseo/desktop-attachments/att_1.png");
    std::fs::set_permissions(&picture, PermissionsExt::from_mode(0o000)).unwrap();
    let message = fixture.start().unwrap().unwrap();
    assert!(message.contains("0 of 1 attachments"), "{message}");
}

#[test]
fn only_files_of_the_attachment_folder_are_copied() {
    let fixture = Fixture::filled();
    let secret = fixture.path("paseo/secret.json");
    std::fs::write(&secret, "secret").unwrap();
    let link = fixture.path("paseo/desktop-attachments/link.png");
    std::os::unix::fs::symlink(&secret, &link).unwrap();
    let gone = fixture.path("paseo/desktop-attachments/gone.png");
    let around = fixture.path("paseo/desktop-attachments/../secret.json");
    let drafts: Vec<String> = [secret, link, gone, around]
        .iter()
        .map(|path| draft(path))
        .collect();
    fixture.store(&[
        ("one", &drafts[0]),
        ("two", &drafts[1]),
        ("three", &drafts[2]),
        ("four", &drafts[3]),
    ]);
    let message = fixture.start().unwrap().unwrap();
    assert!(message.contains("0 of 4 attachments"), "{message}");
    assert!(!fixture.places.attachments.exists());
    // A picture that is gone is one that is missing, as in Electron.
    assert!(fixture.stored("three").unwrap().contains("native-file"));
}

#[test]
fn errors_and_messages_name_no_value() {
    let fixture = Fixture::filled();
    let key = [b"_paseo://app\0".as_slice(), b"\x02secret-key"].concat();
    database(&fixture.leveldb(), &[(&key, b"\x01secret-value")]);
    let error = fixture.start().unwrap_err();
    assert!(error.contains("is not text"), "{error}");
    assert!(!error.contains("secret"), "{error}");
}
