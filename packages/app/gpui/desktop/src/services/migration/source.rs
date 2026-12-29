//! Which profile of the Electron app may be read. It holds the user's keys and drafts, so only the
//! released app looks for it by itself. Every other run reads a profile only when it is told which,
//! and never the one the installed Electron app uses.
//!
//! Nothing here opens a file of a profile, or looks into the installed one.

use super::super::paths;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Names a profile to read, for tests and development.
pub const GIVEN_PROFILE: &str = "PASEO_IMPORT_ELECTRON_PROFILE";

/// Variables that make a run a test, a development run, or one with its own data.
const OWN_DATA: &[&str] = &[
    "RN_GPUI_APP_DATA_DIR",
    "RN_GPUI_BUNDLE",
    "RN_GPUI_DEV_MODE",
    "PASEO_HOME",
];
const TEST_PREFIX: &str = "RN_GPUI_TEST";

/// Such an app would import nothing, and nobody would notice before its users do.
#[cfg(any(feature = "test-driver", feature = "visual-capture"))]
const _: () = assert!(
    option_env!("PASEO_GPUI_RELEASED").is_none(),
    "PASEO_GPUI_RELEASED does not go with the features that tests need"
);

/// What is known about the running app.
pub struct Run {
    /// Built by the release workflow, without the features that tests need.
    pub released: bool,
    pub executable: PathBuf,
    /// The home folder in the user database, which no variable changes.
    pub account_home: PathBuf,
    pub variables: Vec<(String, String)>,
}

impl Run {
    pub fn current() -> Option<Self> {
        Some(Self {
            released: option_env!("PASEO_GPUI_RELEASED") == Some("1")
                && !cfg!(any(
                    debug_assertions,
                    test,
                    feature = "test-driver",
                    feature = "visual-capture"
                )),
            executable: std::env::current_exe().ok()?,
            account_home: account_home()?,
            variables: std::env::vars_os()
                .map(|(name, value)| {
                    let text = |text: std::ffi::OsString| text.to_string_lossy().into_owned();
                    (text(name), text(value))
                })
                .collect(),
        })
    }

    fn variable(&self, name: &str) -> Option<&str> {
        self.variables
            .iter()
            .find(|(candidate, value)| candidate == name && !value.is_empty())
            .map(|(_, value)| value.as_str())
    }

    fn uses_the_users_data(&self) -> bool {
        let packaged = paths::app_bundle(&self.executable).is_some();
        let moved = OWN_DATA.iter().any(|name| self.variable(name).is_some())
            || self
                .variables
                .iter()
                .any(|(name, _)| name.starts_with(TEST_PREFIX));
        let own_home = self
            .variable("HOME")
            .is_some_and(|home| Path::new(home) == self.account_home);
        self.released && packaged && !moved && own_home
    }
}

/// What this run may read.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// Electron's `userData` folder.
    pub profile: PathBuf,
    /// The Paseo home that has the files of unsent messages.
    pub paseo_home: Option<PathBuf>,
}

pub fn allowed(run: &Run) -> Result<Option<Source>, String> {
    let installed = paths::electron_app_data(&run.account_home);
    let installed_home = run.account_home.join(".paseo");
    let Some(given) = run.variable(GIVEN_PROFILE) else {
        return Ok(run.uses_the_users_data().then_some(Source {
            profile: installed,
            paseo_home: Some(installed_home),
        }));
    };
    let profile = Path::new(given)
        .canonicalize()
        .map_err(|error| format!("{GIVEN_PROFILE}: {error}"))?;
    if overlaps(&profile, &installed) || links_to(&profile, &installed) {
        return Err(format!(
            "{GIVEN_PROFILE} names the profile of the installed app. Copy a test profile instead."
        ));
    }
    let paseo_home = run
        .variable("PASEO_HOME")
        .and_then(|home| Path::new(home).canonicalize().ok())
        .filter(|home| !overlaps(home, &installed_home));
    Ok(Some(Source {
        profile,
        paseo_home,
    }))
}

/// Whether one of the two is the other or lies in it. Only looks up where they are.
pub fn overlaps(one: &Path, other: &Path) -> bool {
    let place = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.into());
    let (one, other) = (place(one), place(other));
    // A folder of the user's volume has a second real path, below `/System/Volumes/Data`.
    let id = |path: &Path| path.metadata().ok().map(|file| (file.dev(), file.ino()));
    let is_in = |inner: &Path, outer: &Path| {
        let outer_id = id(outer);
        inner
            .ancestors()
            .any(|around| around == outer || (outer_id.is_some() && id(around) == outer_id))
    };
    is_in(&one, &other) || is_in(&other, &one)
}

/// Whether something that is read from `profile` is a link into the `installed` one.
fn links_to(profile: &Path, installed: &Path) -> bool {
    ["", "Local Storage", "Partitions"]
        .iter()
        .filter_map(|folder| std::fs::read_dir(profile.join(folder)).ok())
        .flat_map(|entries| entries.flatten())
        .map(|entry| entry.path())
        .any(|path| path.is_symlink() && overlaps(&path, installed))
}

fn account_home() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut entry = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut buffer = vec![0; 16 * 1024];
    let mut found = std::ptr::null_mut();
    // SAFETY: the entry and the strings it points to live in `entry` and `buffer`, and are read
    // only when the call reports a user.
    unsafe {
        let status = libc::getpwuid_r(
            libc::getuid(),
            entry.as_mut_ptr(),
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        );
        if status != 0 || found.is_null() || (*found).pw_dir.is_null() {
            return None;
        }
        let home = std::ffi::CStr::from_ptr((*found).pw_dir);
        Some(std::ffi::OsStr::from_bytes(home.to_bytes()).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(home: &Path, variables: &[(&str, &str)]) -> Run {
        let mut all = vec![("HOME".to_string(), home.to_string_lossy().into_owned())];
        all.extend(
            variables
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_string())),
        );
        Run {
            released: true,
            executable: "/Applications/Paseo.app/Contents/MacOS/Paseo".into(),
            account_home: home.into(),
            variables: all,
        }
    }

    #[test]
    fn only_the_released_app_finds_the_installed_profile_by_itself() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let installed = Source {
            profile: home.join("Library/Application Support/Paseo"),
            paseo_home: Some(home.join(".paseo")),
        };
        assert_eq!(allowed(&run(home, &[])), Ok(Some(installed)));

        let development = Run {
            released: false,
            ..run(home, &[])
        };
        assert_eq!(allowed(&development), Ok(None));
        let unpackaged = Run {
            executable: "/repo/target/release/react-native-gpui-paseo-gpui".into(),
            ..run(home, &[])
        };
        assert_eq!(allowed(&unpackaged), Ok(None));
    }

    #[test]
    fn a_run_with_its_own_data_or_for_a_test_finds_none() {
        let home = tempfile::tempdir().unwrap();
        for variable in [
            ("RN_GPUI_APP_DATA_DIR", "/tmp/data"),
            ("RN_GPUI_BUNDLE", "/repo/paseo.bundle"),
            ("RN_GPUI_DEV_MODE", "0"),
            ("RN_GPUI_TEST_HEADLESS", "1"),
            ("RN_GPUI_TEST_OFFSCREEN", "1"),
            ("PASEO_HOME", "/tmp/paseo"),
        ] {
            assert_eq!(
                allowed(&run(home.path(), &[variable])),
                Ok(None),
                "{variable:?}"
            );
        }
        let mut elsewhere = run(home.path(), &[]);
        elsewhere.variables = vec![("HOME".into(), "/tmp/other".into())];
        assert_eq!(allowed(&elsewhere), Ok(None));
        elsewhere.variables.clear();
        assert_eq!(allowed(&elsewhere), Ok(None));
    }

    #[test]
    fn this_test_is_not_a_released_app() {
        let current = Run::current().unwrap();
        assert!(!current.released);
        assert!(!current.uses_the_users_data());
    }

    /// A run of a test build that is told to read `profile`.
    fn told(home: &Path, profile: &Path, variables: &[(&str, &str)]) -> Run {
        let given = (GIVEN_PROFILE, profile.to_str().unwrap());
        Run {
            released: false,
            ..run(home, &[&[given], variables].concat())
        }
    }

    #[test]
    fn a_given_profile_is_read_by_any_run() {
        let home = tempfile::tempdir().unwrap();
        let copy = tempfile::tempdir().unwrap();
        let profile = copy.path().canonicalize().unwrap();
        let without_home = Source {
            profile: profile.clone(),
            paseo_home: None,
        };
        let told_alone = told(home.path(), copy.path(), &[]);
        assert_eq!(allowed(&told_alone), Ok(Some(without_home.clone())));

        let paseo_home = [("PASEO_HOME", copy.path().to_str().unwrap())];
        let source = allowed(&told(home.path(), copy.path(), &paseo_home));
        assert_eq!(source.unwrap().unwrap().paseo_home, Some(profile));

        let real = home.path().join(".paseo");
        std::fs::create_dir(&real).unwrap();
        let paseo_home = [("PASEO_HOME", real.to_str().unwrap())];
        let source = allowed(&told(home.path(), copy.path(), &paseo_home));
        assert_eq!(source, Ok(Some(without_home)));

        assert!(allowed(&told(home.path(), Path::new("/nowhere"), &[])).is_err());
    }

    #[test]
    fn the_installed_profile_is_refused_however_it_is_named() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let support = home.join("Library/Application Support");
        let installed = support.join("Paseo");
        std::fs::create_dir_all(installed.join("Local Storage")).unwrap();
        std::os::unix::fs::symlink(&installed, home.join("link")).unwrap();
        std::fs::create_dir(support.join("Paseo-copy")).unwrap();
        for name in [
            installed.clone(),
            installed.join("Local Storage"),
            support.join("Paseo-copy/../Paseo"),
            support.clone(),
            home.into(),
            home.join("link"),
        ] {
            let development = told(home, &name, &[]);
            assert!(allowed(&development).is_err(), "{}", name.display());
            let released = Run {
                released: true,
                ..development
            };
            assert!(allowed(&released).is_err(), "{}", name.display());
        }
        // A volume may tell upper from lower case, and then this is no folder at all.
        assert!(allowed(&told(home, &support.join("paseo"), &[])).is_err());
        let second_path =
            Path::new("/System/Volumes/Data").join(&installed.strip_prefix("/").unwrap());
        assert!(allowed(&told(home, &second_path, &[])).is_err());

        let copy = support.join("Paseo-copy");
        let source = allowed(&told(home, &copy, &[])).unwrap().unwrap();
        assert_eq!(source.profile, copy.canonicalize().unwrap());
    }

    #[test]
    fn a_profile_that_links_to_the_installed_one_is_refused() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let installed = home.join("Library/Application Support/Paseo");
        std::fs::create_dir_all(installed.join("Local Storage/leveldb")).unwrap();
        std::fs::create_dir_all(installed.join("Partitions/paseo-browser")).unwrap();
        std::fs::write(installed.join("Preferences"), "{}").unwrap();
        for name in [
            "Local Storage",
            "Local Storage/leveldb",
            "Partitions/paseo-browser",
            "Preferences",
        ] {
            let given = tempfile::tempdir().unwrap();
            let link = given.path().join(name);
            std::fs::create_dir_all(link.parent().unwrap()).unwrap();
            assert!(allowed(&told(home, given.path(), &[])).is_ok());
            std::os::unix::fs::symlink(installed.join(name), link).unwrap();
            assert!(allowed(&told(home, given.path(), &[])).is_err(), "{name}");
        }
    }

    #[test]
    fn an_installed_profile_that_is_a_link_is_refused_where_it_really_is() {
        let home = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let support = home.path().join("Library/Application Support");
        std::fs::create_dir_all(&support).unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), support.join("Paseo")).unwrap();
        assert!(allowed(&told(home.path(), elsewhere.path(), &[])).is_err());
    }
}
