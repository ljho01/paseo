//! The app log: console output of the app and what the shell itself reports, in `main.log`.

use super::commands::Commands;
use super::paths;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const COMMANDS: Commands = &[("desktop_app_logs", |_| read(&file(), 100))];

const LARGEST_FILE: u64 = 1024 * 1024;

fn file() -> PathBuf {
    paths::app_logs().join("main.log")
}

pub fn write(level: &str, message: &str) {
    static WRITING: Mutex<()> = Mutex::new(());
    let _guard = WRITING.lock();
    // Nobody can be told that the log itself failed.
    let _ = append(&file(), level, message);
}

fn append(path: &Path, level: &str, message: &str) -> std::io::Result<()> {
    if std::fs::metadata(path).is_ok_and(|file| file.len() > LARGEST_FILE) {
        std::fs::rename(path, path.with_extension("old.log"))?;
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(format!("[{time}] [{level}] {message}\n").as_bytes())
}

/// Where a log is and its last `count` lines, as the diagnostics commands answer.
pub fn read(path: &Path, count: usize) -> Result<Value, String> {
    let contents = tail(path, count).map_err(|error| error.to_string())?;
    Ok(json!({ "logPath": path, "contents": contents }))
}

/// The last `count` lines that are not empty. A missing file has none.
fn tail(path: &Path, count: usize) -> std::io::Result<String> {
    let contents = match std::fs::read(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(error) => return Err(error),
    };
    let contents = String::from_utf8_lossy(&contents);
    let lines: Vec<&str> = contents
        .split('\n')
        .filter(|line| !line.is_empty())
        .collect();
    Ok(lines[lines.len().saturating_sub(count)..].join("\n"))
}

/// Records a crash of the shell before the process ends.
pub fn record_panics() {
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        write("error", &panic.to_string());
        report(panic);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tail_skips_empty_lines_and_a_full_log_starts_over() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("logs/main.log");
        assert_eq!(tail(&path, 2).unwrap(), "");
        append(&path, "info", "one\n\ntwo").unwrap();
        append(&path, "warn", "three").unwrap();
        let end = tail(&path, 2).unwrap();
        assert!(end.starts_with("two\n["), "{end}");
        assert!(end.ends_with("] [warn] three"), "{end}");

        append(&path, "info", &"x".repeat(LARGEST_FILE as usize)).unwrap();
        append(&path, "info", "fresh").unwrap();
        assert!(tail(&path, 100).unwrap().ends_with("fresh"));
        assert_eq!(tail(&path, 100).unwrap().lines().count(), 1);
        assert!(path.with_file_name("main.old.log").exists());
    }
}
