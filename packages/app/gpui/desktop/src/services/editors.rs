//! The editors and the file manager a workspace, a folder or a file can be opened in: the same
//! targets, in the same order, found and started the same way as in the Electron shell.

use super::commands::{optional_text, text, Commands};
use super::{login_shell, paths};
use base64::Engine;
use serde_json::{json, Value};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const COMMANDS: Commands = &[
    ("editor_list_targets", |args| {
        Ok(list(&System::new(), optional_text(args, "workspacePath")))
    }),
    ("editor_open_target", |args| {
        let system = System::new();
        let launch = plan(&system, args)?;
        run(launch).map(|()| Value::Null)
    }),
    ("editor_open_default_app", |args| {
        let path = System::new().local_path(text(args, "path")?, "Default app path")?;
        run(Launch::open([path])).map(|()| Value::Null)
    }),
];

macro_rules! icon {
    ($name:literal) => {
        Some(include_bytes!(concat!(
            "../../../../../desktop/assets/editor-targets/",
            $name,
            ".png"
        )))
    };
}

/// How an editor's command names a place in a file.
#[derive(Clone, Copy, PartialEq)]
enum Arguments {
    /// `workspace --goto file:line:column`
    VsCode,
    /// The same after a word that picks the editor over the command's other uses.
    VsCodeAfter(&'static str),
    /// `workspace file:line:column`
    Zed,
    /// `workspace --line 1 --column 1 file`
    AndroidStudio,
    /// `--line 1 --column 1 workspace file`
    JetBrains,
}

struct Editor {
    id: &'static str,
    label: &'static str,
    icon: Option<&'static [u8]>,
    /// Command names, looked up in `PATH`.
    commands: &'static [&'static str],
    /// Commands inside an app, looked up in both Applications folders.
    bundled: &'static [&'static str],
    /// The app `open -a` starts when there is no command.
    app: Option<&'static str>,
    arguments: Arguments,
}

const fn jetbrains(
    id: &'static str,
    label: &'static str,
    commands: &'static [&'static str],
) -> Editor {
    Editor {
        id,
        label,
        icon: None,
        commands,
        bundled: &[],
        app: None,
        arguments: Arguments::JetBrains,
    }
}

const BEFORE_XCODE: &[Editor] = &[
    Editor {
        id: "cursor",
        label: "Cursor",
        icon: icon!("cursor"),
        commands: &["cursor"],
        bundled: &["Cursor.app/Contents/Resources/app/bin/cursor"],
        app: Some("Cursor"),
        arguments: Arguments::VsCode,
    },
    Editor {
        id: "trae",
        label: "Trae",
        icon: None,
        commands: &["trae"],
        bundled: &[],
        app: None,
        arguments: Arguments::VsCode,
    },
    Editor {
        id: "kiro",
        label: "Kiro",
        icon: None,
        commands: &["kiro"],
        bundled: &[],
        app: None,
        arguments: Arguments::VsCodeAfter("ide"),
    },
    Editor {
        id: "vscode",
        label: "VS Code",
        icon: icon!("vscode"),
        commands: &["code"],
        bundled: &["Visual Studio Code.app/Contents/Resources/app/bin/code"],
        app: Some("Visual Studio Code"),
        arguments: Arguments::VsCode,
    },
    Editor {
        id: "vscode-insiders",
        label: "VS Code Insiders",
        icon: None,
        commands: &["code-insiders"],
        bundled: &["Visual Studio Code - Insiders.app/Contents/Resources/app/bin/code"],
        app: Some("Visual Studio Code - Insiders"),
        arguments: Arguments::VsCode,
    },
    Editor {
        id: "vscodium",
        label: "VSCodium",
        icon: None,
        commands: &["codium"],
        bundled: &["VSCodium.app/Contents/Resources/app/bin/codium"],
        app: Some("VSCodium"),
        arguments: Arguments::VsCode,
    },
    Editor {
        id: "zed",
        label: "Zed",
        icon: icon!("zed"),
        commands: &["zed", "zeditor", "dev.zed.Zed"],
        bundled: &[],
        app: Some("Zed"),
        arguments: Arguments::Zed,
    },
    // `Antigravity IDE.app` ships `antigravity-ide`. The launcher of `Antigravity.app` is the one
    // of builds before the rename; the app of that name today is not an editor.
    Editor {
        id: "antigravity",
        label: "Antigravity",
        icon: icon!("antigravity"),
        commands: &["antigravity-ide", "antigravity"],
        bundled: &[
            "Antigravity IDE.app/Contents/Resources/app/bin/antigravity-ide",
            "Antigravity.app/Contents/Resources/app/bin/antigravity",
        ],
        app: Some("Antigravity IDE"),
        arguments: Arguments::VsCode,
    },
    Editor {
        id: "android-studio",
        label: "Android Studio",
        icon: icon!("android-studio"),
        commands: &["studio", "studio64"],
        bundled: &["Android Studio.app/Contents/MacOS/studio"],
        app: None,
        arguments: Arguments::AndroidStudio,
    },
];

const AFTER_XCODE: &[Editor] = &[
    jetbrains("intellij-idea", "IntelliJ IDEA", &["idea", "idea64"]),
    jetbrains("aqua", "Aqua", &["aqua", "aqua64"]),
    jetbrains("clion", "CLion", &["clion", "clion64"]),
    jetbrains("datagrip", "DataGrip", &["datagrip", "datagrip64"]),
    jetbrains("dataspell", "DataSpell", &["dataspell", "dataspell64"]),
    jetbrains("goland", "GoLand", &["goland", "goland64"]),
    jetbrains("phpstorm", "PhpStorm", &["phpstorm", "phpstorm64"]),
    jetbrains("pycharm", "PyCharm", &["pycharm", "pycharm64"]),
    jetbrains("rider", "Rider", &["rider", "rider64"]),
    jetbrains("rubymine", "RubyMine", &["rubymine", "rubymine64"]),
    jetbrains("rustrover", "RustRover", &["rustrover", "rustrover64"]),
    Editor {
        icon: icon!("webstorm"),
        ..jetbrains("webstorm", "WebStorm", &["webstorm", "webstorm64"])
    },
];

/// Where programs and apps are looked for.
struct System {
    search: Vec<PathBuf>,
    home: PathBuf,
    applications: Vec<PathBuf>,
}

impl System {
    fn new() -> Self {
        let home = paths::home();
        let search = login_shell::environment()
            .get("PATH")
            .map(|path| std::env::split_paths(path).collect())
            .unwrap_or_default();
        Self {
            search,
            applications: vec![
                "/Applications".into(),
                home.join("Applications"),
                "/System/Applications".into(),
            ],
            home,
        }
    }

    fn command(&self, editor: &Editor) -> Option<PathBuf> {
        let on_path = editor.commands.iter().flat_map(|name| {
            self.search
                .iter()
                .filter(|folder| !folder.as_os_str().is_empty())
                .map(move |folder| folder.join(name))
        });
        let bundled = self
            .applications
            .iter()
            .take(2)
            .flat_map(|root| editor.bundled.iter().map(move |path| root.join(path)));
        on_path.chain(bundled).find(|path| path.exists())
    }

    fn app(&self, name: &str) -> Option<PathBuf> {
        self.applications
            .iter()
            .map(|root| root.join(format!("{name}.app")))
            .find(|path| path.exists())
    }

    fn has(&self, editor: &Editor) -> bool {
        self.command(editor).is_some() || editor.app.is_some_and(|app| self.app(app).is_some())
    }

    /// Answers of agents name files like `~/Downloads/x`.
    fn local_path(&self, path: &str, label: &str) -> Result<String, String> {
        let expanded = match (path, path.strip_prefix("~/")) {
            ("~", _) => self.home.display().to_string(),
            (_, Some(rest)) => self.home.join(rest).display().to_string(),
            _ => path.to_string(),
        };
        if !expanded.starts_with('/') {
            return Err(format!("{label} must be an absolute local path"));
        }
        if !Path::new(&expanded).exists() {
            return Err(format!("Path does not exist: {expanded}"));
        }
        Ok(expanded)
    }
}

fn describe(id: &str, label: &str, kind: &str, icon: Option<&[u8]>) -> Value {
    let icon = match icon {
        Some(png) => {
            let data = base64::engine::general_purpose::STANDARD.encode(png);
            json!({ "kind": "image", "dataUrl": format!("data:image/png;base64,{data}") })
        }
        None => json!({ "kind": "symbol", "name": "terminal" }),
    };
    json!({ "id": id, "label": label, "kind": kind, "icon": icon })
}

fn list(system: &System, workspace: Option<&str>) -> Value {
    let describe_all = |editors: &[Editor]| -> Vec<Value> {
        editors
            .iter()
            .filter(|editor| system.has(editor))
            .map(|editor| describe(editor.id, editor.label, "editor", editor.icon))
            .collect()
    };
    let mut targets = describe_all(BEFORE_XCODE);
    let opens_in_xcode = workspace
        .filter(|path| path.starts_with('/'))
        .is_some_and(|path| matches!(xcode_document(path), Ok(Some(_))));
    if opens_in_xcode && system.app("Xcode").is_some() {
        targets.push(describe("xcode", "Xcode", "editor", icon!("xcode")));
    }
    targets.extend(describe_all(AFTER_XCODE));
    targets.push(describe(
        "finder",
        "Finder",
        "file-manager",
        icon!("finder"),
    ));
    targets.into()
}

#[derive(Debug, PartialEq)]
struct Launch {
    program: PathBuf,
    arguments: Vec<String>,
    /// `open` ends at once and says what went wrong. An editor's command may run as long as the
    /// editor does.
    finishes: bool,
}

impl Launch {
    fn open<const N: usize>(arguments: [String; N]) -> Self {
        Self {
            program: "/usr/bin/open".into(),
            arguments: arguments.into(),
            finishes: true,
        }
    }

    fn open_app(app: String, paths: Vec<String>) -> Self {
        let mut launch = Self::open(["-a".into(), app]);
        launch.arguments.extend(paths);
        launch
    }
}

fn plan(system: &System, args: &Value) -> Result<Launch, String> {
    let workspace =
        system.local_path(text(args, "workspacePath")?, "Editor target workspace path")?;
    let file = optional_text(args, "filePath")
        .map(|path| system.local_path(path, "Editor target file path"))
        .transpose()?;
    let id = text(args, "editorId")?;
    if id == "finder" {
        return Ok(match file {
            Some(file) => Launch::open(["-R".into(), file]),
            None => Launch::open([workspace]),
        });
    }
    if id == "xcode" {
        let app = system
            .app("Xcode")
            .ok_or("Editor target unavailable: Xcode")?;
        let document = xcode_document(&workspace)?.ok_or_else(|| {
            format!("No Xcode project, workspace, or Swift package in {workspace}")
        })?;
        let paths = [Some(document), file].into_iter().flatten().collect();
        return Ok(Launch::open_app(app.display().to_string(), paths));
    }
    let editor = BEFORE_XCODE
        .iter()
        .chain(AFTER_XCODE)
        .find(|editor| editor.id == id)
        .ok_or_else(|| format!("Unknown editor target: {id}"))?;
    if let Some(program) = system.command(editor) {
        let line = args["line"].as_u64().filter(|line| *line > 0);
        let column = args["column"].as_u64().filter(|column| *column > 0);
        return Ok(Launch {
            program,
            arguments: arguments(editor.arguments, workspace, file, line, column),
            finishes: false,
        });
    }
    match editor.app {
        Some(app) if system.app(app).is_some() => Ok(Launch::open_app(
            app.into(),
            [Some(workspace), file].into_iter().flatten().collect(),
        )),
        _ => Err(format!("Editor target unavailable: {}", editor.label)),
    }
}

fn arguments(
    style: Arguments,
    workspace: String,
    file: Option<String>,
    line: Option<u64>,
    column: Option<u64>,
) -> Vec<String> {
    let prefix = match style {
        Arguments::VsCodeAfter(word) => Some(word.to_string()),
        _ => None,
    };
    let Some(file) = file else {
        return prefix.into_iter().chain([workspace]).collect();
    };
    let location = match (line, column) {
        (Some(line), Some(column)) => format!("{file}:{line}:{column}"),
        (Some(line), None) => format!("{file}:{line}"),
        (None, _) => file.clone(),
    };
    let flags = || {
        let line = line.map(|line| ["--line".to_string(), line.to_string()]);
        let column = column.map(|column| ["--column".to_string(), column.to_string()]);
        line.into_iter().chain(column).flatten()
    };
    match style {
        Arguments::VsCode | Arguments::VsCodeAfter(_) => prefix
            .into_iter()
            .chain([workspace])
            .chain(line.map(|_| "--goto".to_string()))
            .chain([location])
            .collect(),
        Arguments::Zed => vec![workspace, location],
        Arguments::AndroidStudio => [workspace]
            .into_iter()
            .chain(flags())
            .chain([file])
            .collect(),
        Arguments::JetBrains => flags().chain([workspace, file]).collect(),
    }
}

/// Xcode cannot open a plain folder, so this finds what it can open in one: a workspace, which
/// includes its projects, then a project, then a Swift package.
fn xcode_document(folder: &str) -> Result<Option<String>, String> {
    let folder = Path::new(folder);
    let mut folders = Vec::new();
    let mut has_package = false;
    for entry in std::fs::read_dir(folder).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => folders.push(name),
            Ok(kind) if kind.is_file() => has_package |= name == "Package.swift",
            _ => {}
        }
    }
    folders.sort_unstable();
    let own_name = folder.file_name().unwrap_or_default().to_string_lossy();
    let found = [".xcworkspace", ".xcodeproj"].iter().find_map(|extension| {
        let main = format!("{own_name}{extension}");
        folders
            .iter()
            .find(|name| **name == main)
            .or_else(|| folders.iter().find(|name| name.ends_with(extension)))
            .cloned()
    });
    Ok(found
        .or_else(|| has_package.then(|| "Package.swift".into()))
        .map(|name| folder.join(name).display().to_string()))
}

fn run(launch: Launch) -> Result<(), String> {
    let mut command = Command::new(&launch.program);
    command
        .args(&launch.arguments)
        .env_clear()
        .envs(login_shell::environment())
        .stdin(Stdio::null());
    if launch.finishes {
        let output = command.output().map_err(|error| error.to_string())?;
        if output.status.success() {
            return Ok(());
        }
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let mut child = command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|error| error.to_string())?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        root: tempfile::TempDir,
        system: System,
    }

    impl Fixture {
        fn new(files: &[&str]) -> Self {
            let root = tempfile::tempdir().unwrap();
            let system = System {
                search: vec![root.path().join("bin")],
                home: root.path().join("home"),
                applications: vec![
                    root.path().join("Applications"),
                    root.path().join("home/Applications"),
                    root.path().join("System"),
                ],
            };
            let fixture = Self { root, system };
            for file in files {
                let path = fixture.root.path().join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, "").unwrap();
            }
            fixture
        }

        fn path(&self, path: &str) -> String {
            self.root.path().join(path).display().to_string()
        }

        fn ids(&self, workspace: Option<&str>) -> Vec<String> {
            let targets = list(&self.system, workspace);
            let targets = targets.as_array().unwrap();
            targets
                .iter()
                .map(|target| target["id"].as_str().unwrap().to_string())
                .collect()
        }

        fn plan(&self, editor: &str, location: Value) -> Result<(String, Vec<String>), String> {
            let mut args = json!({
                "editorId": editor,
                "workspacePath": self.path("project"),
            });
            args.as_object_mut()
                .unwrap()
                .extend(location.as_object().unwrap().clone());
            let launch = plan(&self.system, &args)?;
            let root = self.path("");
            let short = |text: String| text.replace(&root, "");
            Ok((
                short(launch.program.display().to_string()),
                launch.arguments.into_iter().map(short).collect(),
            ))
        }
    }

    #[test]
    fn lists_what_is_installed_in_the_order_of_the_menu() {
        let fixture = Fixture::new(&[
            "bin/webstorm",
            "bin/zed",
            "bin/kiro",
            "Applications/Cursor.app/Contents/Resources/app/bin/cursor",
            "home/Applications/Visual Studio Code.app/x",
        ]);
        assert_eq!(
            fixture.ids(None),
            ["cursor", "kiro", "vscode", "zed", "webstorm", "finder"]
        );
        let targets = list(&fixture.system, None);
        assert!(targets[0]["icon"]["dataUrl"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,iVBOR"));
        assert_eq!(
            targets[1]["icon"],
            json!({ "kind": "symbol", "name": "terminal" })
        );
        assert_eq!(targets[5]["kind"], "file-manager");
    }

    #[test]
    fn xcode_is_listed_for_projects_it_opens() {
        let fixture = Fixture::new(&[
            "Applications/Xcode.app/x",
            "project/Alpha.xcodeproj/x",
            "project/project.xcodeproj/x",
            "package/Package.swift",
            "plain/README.md",
        ]);
        for (folder, listed) in [("project", true), ("package", true), ("plain", false)] {
            let ids = fixture.ids(Some(&fixture.path(folder)));
            assert_eq!(ids.contains(&"xcode".to_string()), listed, "{folder}");
        }
        assert_eq!(fixture.ids(None), ["finder"]);
        let (program, arguments) = fixture.plan("xcode", json!({})).unwrap();
        assert_eq!(program, "/usr/bin/open");
        assert_eq!(
            arguments,
            ["-a", "Applications/Xcode.app", "project/project.xcodeproj"]
        );
    }

    #[test]
    fn opens_a_file_at_its_line_in_the_words_of_each_editor() {
        let fixture = Fixture::new(&[
            "project/a.ts",
            "bin/code",
            "bin/kiro",
            "bin/zed",
            "bin/studio",
            "bin/idea64",
        ]);
        let file = fixture.path("project/a.ts");
        let at = json!({ "filePath": file, "line": 3, "column": 5 });
        for (editor, expected) in [
            ("vscode", &["project", "--goto", "project/a.ts:3:5"][..]),
            ("kiro", &["ide", "project", "--goto", "project/a.ts:3:5"]),
            ("zed", &["project", "project/a.ts:3:5"]),
            (
                "android-studio",
                &["project", "--line", "3", "--column", "5", "project/a.ts"],
            ),
            (
                "intellij-idea",
                &["--line", "3", "--column", "5", "project", "project/a.ts"],
            ),
        ] {
            assert_eq!(fixture.plan(editor, at.clone()).unwrap().1, expected);
        }
        let vscode = |location| fixture.plan("vscode", location).unwrap().1;
        assert_eq!(vscode(json!({})), ["project"]);
        assert_eq!(
            vscode(json!({ "filePath": file })),
            ["project", "project/a.ts"]
        );
        assert_eq!(
            vscode(json!({ "filePath": file, "line": 3 })),
            ["project", "--goto", "project/a.ts:3"]
        );
    }

    #[test]
    fn an_app_without_its_command_opens_through_the_system() {
        let fixture = Fixture::new(&["project/a.ts", "home/Applications/Zed.app/x"]);
        let file = json!({ "filePath": fixture.path("project/a.ts"), "line": 3 });
        assert_eq!(
            fixture.plan("zed", file.clone()).unwrap(),
            (
                "/usr/bin/open".into(),
                vec![
                    "-a".into(),
                    "Zed".into(),
                    "project".into(),
                    "project/a.ts".into()
                ]
            )
        );
        assert_eq!(
            fixture.plan("finder", file).unwrap().1,
            ["-R", "project/a.ts"]
        );
        assert_eq!(fixture.plan("finder", json!({})).unwrap().1, ["project"]);
    }

    #[test]
    fn refuses_what_it_cannot_open() {
        let fixture = Fixture::new(&["project/a.ts", "home/notes.txt"]);
        let refused = |editor, location| fixture.plan(editor, location).unwrap_err();
        assert_eq!(
            refused("cursor", json!({})),
            "Editor target unavailable: Cursor"
        );
        assert_eq!(refused("vi", json!({})), "Unknown editor target: vi");
        assert_eq!(
            refused("finder", json!({ "filePath": "a.ts" })),
            "Editor target file path must be an absolute local path"
        );
        assert!(refused("finder", json!({ "filePath": "~/missing" }))
            .starts_with("Path does not exist: "));
        assert_eq!(
            fixture
                .plan("finder", json!({ "filePath": "~/notes.txt" }))
                .unwrap()
                .1,
            ["-R", "home/notes.txt"]
        );
    }
}
