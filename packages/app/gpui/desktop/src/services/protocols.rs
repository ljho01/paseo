//! Keeps the custom link protocols the user always allows, in the file format of the Electron
//! shell. `@getpaseo/protocol` owns the format; this only stores the text.

use super::commands::{text, Commands};
use super::paths;
use serde_json::Value;

pub const COMMANDS: Commands = &[
    ("read_external_protocols", |_| read(&file())),
    ("write_external_protocols", |args| {
        paths::write_atomically(&file(), text(args, "contents")?, 0o600)
            .map(|()| Value::Null)
            .map_err(|error| error.to_string())
    }),
];

fn file() -> std::path::PathBuf {
    paths::app_data().join("external-protocols.json")
}

/// The file's text, or null when nothing was allowed yet.
fn read(path: &std::path::Path) -> Result<Value, String> {
    match std::fs::read_to_string(path) {
        Ok(contents) => Ok(contents.into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
        Err(error) => Err(error.to_string()),
    }
}
