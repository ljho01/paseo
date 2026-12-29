//! The `paseo` command in the user's shell: a link in `~/.local/bin` to the launcher this app
//! carries, installed and removed as `integrations/cli-install` of the Electron shell does.

use super::commands::Commands;
use super::{daemon_runtime, login_shell, logs, paths};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const COMMANDS: Commands = &[
    ("get_cli_install_status", |_| {
        Ok(Cli::of_this_user().status())
    }),
    ("install_cli", |_| {
        let launcher = daemon_runtime::launcher()?;
        let cli = Cli::of_this_user();
        cli.install(&launcher)
            .map_err(|error| format!("{}: {error}", cli.command.display()))?;
        let environment = login_shell::environment();
        let setting = |name: &str| {
            environment
                .get(name)
                .map(String::as_str)
                .unwrap_or_default()
        };
        match cli.add_to_path(setting("SHELL"), setting("PATH")) {
            Ok(Some(file)) => log("info", &format!("added ~/.local/bin to {}", file.display())),
            Ok(None) => {}
            Err(error) => log(
                "warn",
                &format!("failed to update the shell's settings: {error}"),
            ),
        }
        Ok(cli.status())
    }),
    ("uninstall_cli", |_| {
        let launcher = daemon_runtime::launcher()?;
        let cli = Cli::of_this_user();
        cli.uninstall(&launcher)
            .map_err(|error| format!("{}: {error}", cli.command.display()))?;
        Ok(cli.status())
    }),
];

fn log(level: &str, message: &str) {
    logs::write(level, &format!("[integrations] {message}"));
}

struct Cli {
    home: PathBuf,
    command: PathBuf,
}

impl Cli {
    fn of_this_user() -> Self {
        Self::of(paths::home())
    }

    fn of(home: PathBuf) -> Self {
        let command = home.join(".local/bin/paseo");
        Self { home, command }
    }

    /// Any `paseo` counts, also a broken link and one that something else put there.
    fn exists(&self) -> bool {
        self.command.symlink_metadata().is_ok()
    }

    fn status(&self) -> Value {
        json!({ "installed": self.exists() })
    }

    fn install(&self, launcher: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(self.home.join(".local/bin"))?;
        if self.exists() {
            std::fs::remove_file(&self.command)?;
        }
        std::os::unix::fs::symlink(launcher, &self.command)
    }

    /// Removes only the link that `install` makes, so a `paseo` the user put there some other way
    /// survives. The line for `PATH` stays: it is harmless, and other tools rely on it.
    fn uninstall(&self, launcher: &Path) -> std::io::Result<()> {
        if std::fs::read_link(&self.command).is_ok_and(|target| target == launcher) {
            return std::fs::remove_file(&self.command);
        }
        if self.exists() {
            log("warn", "left a paseo command that this app did not install");
        }
        Ok(())
    }

    /// Adds `~/.local/bin` to the file `shell` reads, unless `path` or the file has it. Answers
    /// with the file it changed.
    fn add_to_path(&self, shell: &str, path: &str) -> std::io::Result<Option<PathBuf>> {
        const EXPORT: &str = r#"export PATH="$HOME/.local/bin:$PATH""#;
        let folder = self.home.join(".local/bin");
        if std::env::split_paths(path)
            .any(|entry| entry == folder || entry == Path::new("~/.local/bin"))
        {
            return Ok(None);
        }
        let (file, line) = match shell.rsplit('/').next() {
            Some("zsh") => (".zshrc", EXPORT),
            Some("bash") => (".bash_profile", EXPORT),
            Some("fish") => (".config/fish/config.fish", "fish_add_path $HOME/.local/bin"),
            _ => return Ok(None),
        };
        let file = self.home.join(file);
        if file.symlink_metadata().is_ok()
            && String::from_utf8_lossy(&std::fs::read(&file)?).contains(".local/bin")
        {
            return Ok(None);
        }
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file)?
            .write_all(format!("\n# Added by Paseo\n{line}\n").as_bytes())?;
        Ok(Some(file))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cli() -> (tempfile::TempDir, Cli, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        let cli = Cli::of(home.path().to_path_buf());
        let launcher = home.path().join("Paseo.app/Contents/Resources/bin/paseo");
        (home, cli, launcher)
    }

    #[test]
    fn installs_a_link_to_the_launcher_and_removes_it() {
        let (_home, cli, launcher) = cli();
        assert_eq!(cli.status(), json!({ "installed": false }));
        cli.install(&launcher).unwrap();
        assert_eq!(std::fs::read_link(&cli.command).unwrap(), launcher);
        assert_eq!(cli.status(), json!({ "installed": true }));
        cli.uninstall(&launcher).unwrap();
        assert_eq!(cli.status(), json!({ "installed": false }));
    }

    #[test]
    fn replaces_another_paseo_but_never_removes_one() {
        let (_home, cli, launcher) = cli();
        cli.install(Path::new("/Applications/Old.app/bin/paseo"))
            .unwrap();
        cli.uninstall(&launcher).unwrap();
        assert_eq!(cli.status(), json!({ "installed": true }));
        cli.install(&launcher).unwrap();
        assert_eq!(std::fs::read_link(&cli.command).unwrap(), launcher);
    }

    #[test]
    fn adds_the_folder_to_the_file_the_shell_reads_once() {
        let (home, cli, _) = cli();
        let zshrc = home.path().join(".zshrc");
        std::fs::write(&zshrc, "alias ll='ls -l'").unwrap();
        let change = |shell| cli.add_to_path(shell, "/usr/bin:/bin").unwrap();
        assert_eq!(change("/bin/zsh"), Some(zshrc.clone()));
        assert_eq!(
            std::fs::read_to_string(&zshrc).unwrap(),
            "alias ll='ls -l'\n# Added by Paseo\nexport PATH=\"$HOME/.local/bin:$PATH\"\n"
        );
        assert_eq!(change("/bin/zsh"), None);

        assert_eq!(change("/bin/bash"), Some(home.path().join(".bash_profile")));
        let fish = home.path().join(".config/fish/config.fish");
        assert_eq!(change("/opt/homebrew/bin/fish"), Some(fish.clone()));
        assert_eq!(
            std::fs::read_to_string(fish).unwrap(),
            "\n# Added by Paseo\nfish_add_path $HOME/.local/bin\n"
        );
        assert_eq!(change("/bin/tcsh"), None);
    }

    #[test]
    fn leaves_the_shell_alone_when_the_folder_is_on_the_path() {
        let (home, cli, _) = cli();
        let path = format!("/usr/bin:{}/.local/bin", home.path().display());
        assert_eq!(cli.add_to_path("/bin/zsh", &path).unwrap(), None);
        assert_eq!(cli.add_to_path("/bin/zsh", "~/.local/bin").unwrap(), None);
        assert!(!home.path().join(".zshrc").exists());
    }
}
