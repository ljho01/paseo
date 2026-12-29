//! The choice of agent skills that the desktop app kept before the daemon did, in the file format of
//! the Electron shell. `migration` brings the file, and the app hands it to the daemon once.
// COMPAT(desktopSkillSelectionMigration): added in v0.4.0; remove after 2027-02-16.

use super::commands::Commands;
use super::paths;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub const COMMANDS: Commands = &[
    ("read_legacy_skill_selection", |_| read(&file())),
    ("delete_legacy_skill_selection", |_| delete(&file())),
];

pub const FILE: &str = "skill-selection.json";

fn file() -> PathBuf {
    paths::app_data().join(FILE)
}

fn read(path: &Path) -> Result<Value, String> {
    let text = match std::fs::read(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Value::Null),
        Err(error) => return Err(error.to_string()),
    };
    let document = serde_json::from_slice(&text).unwrap_or(Value::Null);
    Ok(selection(&document["selection"]))
}

/// All skills, unless the file clearly names some.
fn selection(stored: &Value) -> Value {
    let (true, Some(skills)) = (stored["mode"] == "custom", stored["skills"].as_array()) else {
        return json!({ "mode": "all" });
    };
    let skills: BTreeSet<&str> = skills
        .iter()
        .filter_map(|name| Some(name.as_str()?.trim()))
        .filter(|name| !name.is_empty())
        .collect();
    json!({ "mode": "custom", "skills": skills })
}

fn delete(path: &Path) -> Result<Value, String> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.to_string()),
        _ => Ok(Value::Null),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selection_is_read_like_electron_reads_it_until_it_is_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(FILE);
        assert_eq!(read(&path), Ok(Value::Null));
        let all = json!({ "mode": "all" });
        for (stored, expected) in [
            (r#"{"selection":{"mode":"all"}}"#, all.clone()),
            (
                r#"{"selection":{"mode":"custom","skills":[" b ","a","",1,"b"]}}"#,
                json!({ "mode": "custom", "skills": ["a", "b"] }),
            ),
            (
                r#"{"selection":{"mode":"custom","skills":"a"}}"#,
                all.clone(),
            ),
            (r#"{"selection":null}"#, all.clone()),
            ("[]", all.clone()),
            ("not JSON", all),
        ] {
            std::fs::write(&path, stored).unwrap();
            assert_eq!(read(&path), Ok(expected), "{stored}");
        }
        assert_eq!(delete(&path), Ok(Value::Null));
        assert!(!path.exists());
        assert_eq!(delete(&path), Ok(Value::Null));
    }
}
