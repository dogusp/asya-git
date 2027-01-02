//! The QML of the app: each `qml/tests/tst_*.qml` in a process of its own, `qmllint` over the whole module, and that the lists the build works
//! by and the stand-ins of the tests are what is really there. A warning of Qt fails them.
//!
//! The tests need no screen and no built bridge: `qml/tests/mock` stands in for its objects. Lint and stand-ins are held against the module that
//! the build of the app exported. Qt is found by `qmake6`; `QMAKE` names another one.

// A test that can't go on fails, in its helpers too; Clippy sees tests only in what is marked as one.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::OnceLock,
};

include!("../qml_module.rs");

/// The objects of the bridge that have a stand-in, and whether there is one of each.
const STAND_INS: [(&str, bool); 42] = [
    ("ChangeList", true),
    ("Asked", true),
    ("Accounts", true),
    ("AboutApp", false),
    ("GitChoice", false),
    ("Preferences", true),
    ("ProgramChoice", false),
    ("RepositorySettings", false),
    ("AtService", true),
    ("BranchChoices", false),
    ("CheckedOut", true),
    ("Cloner", false),
    ("CodeLine", false),
    ("Commands", true),
    ("CommitBox", true),
    ("Mentions", true),
    ("CommitDetails", false),
    ("CommitList", false),
    ("CommitWording", false),
    ("DiffList", false),
    ("FolderPicker", false),
    ("GitForm", false),
    ("Identity", false),
    ("ItemList", false),
    ("JoinPreview", false),
    ("Notices", true),
    ("OtherEditor", false),
    ("Publisher", false),
    ("PullPreview", false),
    ("Questions", true),
    ("RemoteButton", true),
    ("RemoteList", false),
    ("Repository", true),
    ("RepositoryFinder", false),
    ("RepositoryList", false),
    ("RepositoryMaker", false),
    ("Session", true),
    ("Shell", true),
    ("Stashed", true),
    ("ShortcutList", false),
    ("SignIn", false),
    ("WindowFrame", true),
];

macro_rules! qml_tests {
    ($($name:ident $file:literal)*) => {
        const TEST_FILES: &[&str] = &[$($file),*];

        $(#[test]
        fn $name() {
            run($file);
        })*
    };
}

qml_tests! {
    asked "tst_Asked.qml"
    basics "tst_Basics.qml"
    branches "tst_Branches.qml"
    buttons "tst_Buttons.qml"
    changes "tst_Changes.qml"
    choices "tst_Choices.qml"
    diff "tst_Diff.qml"
    failure "tst_Failure.qml"
    fields "tst_Fields.qml"
    help "tst_Help.qml"
    history "tst_History.qml"
    list_pane "tst_ListPane.qml"
    main_window "tst_Main.qml"
    menus "tst_Menus.qml"
    parts "tst_Parts.qml"
    popups "tst_Popups.qml"
    remote "tst_Remote.qml"
    repositories "tst_Repositories.qml"
    settings "tst_Settings.qml"
    start "tst_Start.qml"
    theme "tst_Theme.qml"
    window_body "tst_Window.qml"
}

fn app() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The folder of Qt's programs, or on Windows that of its libraries as well.
fn qt_programs() -> &'static Path {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let names = std::env::var("QMAKE").map_or_else(|_| vec!["qmake6".to_owned(), "qmake".to_owned()], |name| vec![name]);
        let answer = names.iter().find_map(|name| Command::new(name).args(["-query", "QT_INSTALL_BINS"]).output().ok());
        let answer = answer.unwrap_or_else(|| panic!("Qt was not found: none of {names:?} runs; set QMAKE"));
        PathBuf::from(String::from_utf8(answer.stdout).unwrap().trim())
    })
}

fn words(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

/// A folder with the module as QML imports it: our files, and the stand-ins for the bridge. Copied, as Windows gives links only to some users.
fn imports() -> &'static Path {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("qml-imports");
        // What an earlier run left may have files that are gone.
        let _ = fs::remove_dir_all(&root);
        let module = root.join(QML_URI);
        let copy = |file: &str| {
            let to = module.join(file);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::copy(app().join(file), to).unwrap_or_else(|error| panic!("{file}: {error}"));
        };
        let mut qmldir = format!("module {QML_URI}\n");
        for (name, is_singleton) in STAND_INS {
            let file = format!("qml/tests/mock/{name}.qml");
            copy(&file);
            writeln!(qmldir, "{}{name} 1.0 {file}", if is_singleton { "singleton " } else { "" }).unwrap();
        }
        for &(file, is_singleton) in QML_FILES {
            copy(file);
            let name = Path::new(file).file_stem().unwrap().to_str().unwrap();
            writeln!(qmldir, "{}{name} 1.0 {file}", if is_singleton { "singleton " } else { "" }).unwrap();
        }
        for file in RESOURCES {
            copy(file);
        }
        fs::write(module.join("qmldir"), qmldir).unwrap();
        root
    })
}

fn run(file: &str) {
    let output = Command::new(qt_programs().join("qmltestrunner"))
        .arg("-import")
        .arg(imports())
        .arg("-input")
        .arg(app().join("qml/tests").join(file))
        .env("QT_QPA_PLATFORM", "offscreen")
        .env("QT_QUICK_BACKEND", "software")
        .env("QT_FORCE_STDERR_LOGGING", "1")
        // As in the app: `shims/start.cpp`.
        .env("QV4_GC_TIMELIMIT", "0")
        .env_remove("QT_LOGGING_RULES")
        .env_remove("QT_QPA_PLATFORMTHEME")
        .env_remove("QML_IMPORT_PATH")
        .env_remove("QML2_IMPORT_PATH")
        .output()
        .expect("qmltestrunner runs");
    let words = words(&output);
    // Without this line nothing was tested, whatever the program ended with.
    let totals = words.lines().find(|line| line.starts_with("Totals: ")).unwrap_or_else(|| panic!("{file} did not run:\n{words}"));
    assert!(output.status.success() && totals.contains(" 0 failed"), "{file}:\n{words}");
    assert!(!totals.starts_with("Totals: 0 passed"), "{file} has no tests:\n{words}");
    // Qt's platform without a screen has "Sans Serif" as its font, which no Mac has; the app has the one of the system. Qt says once that it looked
    // for another. On Windows that platform looks for fonts beside Qt's libraries, where there are none; the app has those of the system.
    let of_no_screen = if cfg!(target_os = "macos") { r#"uses of missing font family "Sans Serif""# } else { "Cannot find font directory" };
    let is_of_no_screen = |line: &str| !cfg!(target_os = "linux") && line.contains(of_no_screen);
    let warnings: Vec<_> = words
        .lines()
        .filter(|line| line.starts_with("QWARN") || line.contains("Warning:") || line.contains("Error: "))
        .filter(|line| !is_of_no_screen(line))
        .collect();
    assert!(warnings.is_empty(), "{file} warns:\n{}", warnings.join("\n"));
}

/// The files with this ending below a folder, as `qml_module.rs` writes them.
fn files(folder: &str, ending: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut open = vec![app().join(folder)];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else if path.extension().is_some_and(|found| found == ending) {
                let parts: Vec<_> = path.strip_prefix(app()).unwrap().iter().map(|part| part.to_str().unwrap()).collect();
                found.insert(parts.join("/"));
            }
        }
    }
    found
}

#[test]
fn every_test_file_runs() {
    let on_disk: BTreeSet<_> = files("qml/tests", "qml").into_iter().filter(|file| file.contains("/tst_")).collect();
    assert_eq!(on_disk, TEST_FILES.iter().map(|file| format!("qml/tests/{file}")).collect::<BTreeSet<_>>());
}

#[allow(clippy::case_sensitive_file_extension_comparisons, reason = "they are our own files")]
#[test]
fn the_module_has_every_file() {
    let views: BTreeSet<_> = files("qml", "qml").into_iter().filter(|file| !file.starts_with("qml/tests/")).collect();
    assert_eq!(views, QML_FILES.iter().map(|(file, _)| (*file).to_owned()).collect::<BTreeSet<_>>());
    for (file, is_singleton) in QML_FILES {
        let is_marked = fs::read_to_string(app().join(file)).unwrap().lines().any(|line| line.trim() == "pragma Singleton");
        assert_eq!(is_marked, *is_singleton, "{file}");
    }
    let resources: BTreeSet<_> = files("resources", "svg").into_iter().chain(files("resources", "ttf")).collect();
    let listed: BTreeSet<_> =
        RESOURCES.iter().map(|file| (*file).to_owned()).filter(|file| file.ends_with(".svg") || file.ends_with(".ttf")).collect();
    assert_eq!(resources, listed);
}

#[test]
fn the_build_has_every_bridge_and_shim() {
    let bridges: BTreeSet<_> = files("src/bridge", "rs")
        .into_iter()
        .filter(|file| fs::read_to_string(app().join(file)).unwrap().contains("\n#[cxx_qt::bridge]"))
        .collect();
    assert_eq!(bridges, BRIDGE_FILES.iter().map(|file| (*file).to_owned()).collect::<BTreeSet<_>>());
    let shims: BTreeSet<_> = files("shims", "cpp").into_iter().chain(files("shims", "mm")).collect();
    let of_systems = ["linux", "windows", "macos"].into_iter().flat_map(system_shims);
    assert_eq!(shims, SHIM_FILES.iter().chain(of_systems).map(|file| (*file).to_owned()).collect::<BTreeSet<_>>());
}

/// Nothing of a desktop, of the network or of another application of Qt's enters by an import.
#[test]
fn only_a_few_modules_are_imported() {
    let allowed = ["QtQuick", "QtQuick.Window", "QtQuick.Templates", "QtQuick.Effects", "QtQml.Models", QML_URI];
    // What tints an icon stands in this one. It draws in no style.
    let is_tinting = |file: &str, module: &str| file == "qml/Controls/Icon.qml" && module == "QtQuick.Controls.impl";
    for (file, _) in QML_FILES {
        for line in fs::read_to_string(app().join(file)).unwrap().lines().filter(|line| line.starts_with("import ")) {
            let module = line.split_whitespace().nth(1).unwrap();
            assert!(allowed.contains(&module) || is_tinting(file, module), "{file}: {line}");
        }
    }
}

/// Where the build of the app put the module, with the types of the real bridge.
fn exported() -> PathBuf {
    let folder = std::env::var_os("CXX_QT_EXPORT_DIR")
        .map_or_else(|| Path::new(env!("CARGO_TARGET_TMPDIR")).parent().unwrap().join("cxxqt"), PathBuf::from)
        .join("qml_modules");
    assert!(folder.join(QML_URI).join("qmldir").is_file(), "the module is not in {}: build the app first", folder.display());
    folder
}

/// The exported module for `qmllint`. The build of cxx-qt tells the tool that describes our types nothing of Qt's own, so that one writes an empty stand-in for each that a
/// property has, `QString` among them. Those would hide the real ones, which have members, so they are left out.
fn exported_for_lint() -> PathBuf {
    let (from, root) = (exported().join(QML_URI), Path::new(env!("CARGO_TARGET_TMPDIR")).join("qml-lint"));
    let _ = fs::remove_dir_all(&root);
    let to = root.join(QML_URI);
    for file in QML_FILES.iter().map(|(file, _)| *file).chain(["qmldir"]) {
        let place = to.join(file);
        fs::create_dir_all(place.parent().unwrap()).unwrap();
        fs::copy(from.join(file), place).unwrap_or_else(|error| panic!("{file}: {error}"));
    }
    let types = fs::read_to_string(from.join("plugin.qmltypes")).unwrap();
    let ours: String = types.split_inclusive('\n').filter(|line| !line.contains("Component { isTypeOpaque: true;")).collect();
    fs::write(to.join("plugin.qmltypes"), ours).unwrap();
    root
}

#[test]
fn qmllint_finds_nothing() {
    let modules = exported_for_lint();
    let output = Command::new(qt_programs().join("qmllint"))
        .current_dir(modules.join(QML_URI))
        .arg("-I")
        .arg(&modules)
        .args(QML_FILES.iter().map(|(file, _)| file))
        .output()
        .expect("qmllint runs");
    let words = words(&output);
    // qmllint looks for the qmldir beside the file, and ours is at the root of the module.
    let is_ours = |line: &str| line.ends_with("not declared as singleton in qmldir but using pragma Singleton [import]");
    let found: Vec<_> =
        words.lines().filter(|line| (line.starts_with("Warning: ") || line.starts_with("Error: ")) && !is_ours(line)).collect();
    assert!(output.status.success() && found.is_empty(), "{words}");
}

/// The members of an object: what each is, by its name.
type Members = BTreeMap<String, String>;

/// Of every object of the bridge, from what the build says of them.
fn real_objects() -> BTreeMap<String, Members> {
    let text = fs::read_to_string(exported().join(QML_URI).join("plugin.qmltypes")).expect("the build wrote the types");
    // One token a line: qmltyperegistrar writes short objects on one.
    let text = text.replace("; ", "\n").replace(" { ", " {\n").replace(" }\n", "\n}\n");
    let value = |line: &str, name: &str| {
        line.strip_prefix(name).and_then(|rest| rest.strip_prefix(": ")).map(|rest| rest.trim_matches(['"', ';']).to_owned())
    };
    let mut objects = BTreeMap::new();
    let mut open: Vec<String> = Vec::new();
    let (mut object, mut members) = (String::new(), Members::new());
    let (mut name, mut kind, mut parameters) = (String::new(), String::new(), Vec::new());
    for line in text.lines().map(str::trim) {
        if let Some(what) = line.strip_suffix(" {") {
            if ["Property", "Signal", "Method"].contains(&what) {
                (name, kind, parameters) = (String::new(), String::new(), Vec::new());
            }
            open.push(what.to_owned());
        } else if line == "}" {
            match open.pop().as_deref() {
                Some("Property") => drop(members.insert(name.clone(), format!("property {}", of_qml(&kind)))),
                Some("Signal") => drop(members.insert(name.clone(), format!("signal({})", parameters.join(", ")))),
                Some("Method") => drop(members.insert(name.clone(), format!("function({}): {}", parameters.join(", "), of_qml(&kind)))),
                Some("Component") => drop(objects.insert(object.clone(), std::mem::take(&mut members))),
                _ => {}
            }
        } else {
            match open.last().map(String::as_str) {
                Some("Component") => object = value(line, "name").unwrap_or(object),
                Some("Parameter") => parameters.extend(value(line, "type").map(|kind| of_qml(&kind).to_owned())),
                Some(_) => {
                    name = value(line, "name").unwrap_or(name);
                    kind = value(line, "type").unwrap_or(kind);
                }
                None => {}
            }
        }
    }
    objects
}

/// A type of C++ as QML writes it.
fn of_qml(kind: &str) -> &str {
    match kind {
        "" => "void",
        "double" => "real",
        "QString" => "string",
        "QColor" => "color",
        "QStringList" => "list<string>",
        "QVariant" => "var",
        other => other,
    }
}

/// Of a stand-in: all it has before its own part.
fn stand_in(name: &str) -> Members {
    let text = fs::read_to_string(app().join(format!("qml/tests/mock/{name}.qml"))).unwrap();
    let types = |parameters: &str, is_signal: bool| {
        let one = |parameter: &str| {
            // "string name" in a signal, "name: string" in a function.
            let kind = if is_signal { parameter.split_whitespace().next() } else { parameter.split(": ").nth(1) };
            kind.unwrap().to_owned()
        };
        parameters.split(", ").filter(|parameter| !parameter.is_empty()).map(one).collect::<Vec<_>>().join(", ")
    };
    let mut members = Members::new();
    // Deeper lines are inside of a function.
    for line in text.lines().take_while(|line| !line.contains("Of the stand-in only")).filter_map(|line| line.strip_prefix("    ")) {
        let line = line.trim_start_matches("readonly ");
        if let Some(rest) = line.strip_prefix("property ") {
            let mut words = rest.split_whitespace();
            let kind = words.next().unwrap();
            members.insert(words.next().unwrap().trim_end_matches(':').to_owned(), format!("property {kind}"));
        } else if let Some(rest) = line.strip_prefix("signal ") {
            let (name, parameters) = rest.trim_end_matches(')').split_once('(').unwrap();
            members.insert(name.to_owned(), format!("signal({})", types(parameters, true)));
        } else if let Some(rest) = line.strip_prefix("function ") {
            let (name, rest) = rest.split_once('(').unwrap();
            let (parameters, rest) = rest.split_once(')').unwrap();
            let kind = rest.strip_prefix(": ").and_then(|rest| rest.split(' ').next()).unwrap_or("void");
            members.insert(name.to_owned(), format!("function({}): {kind}", types(parameters, false)));
        }
    }
    members
}

#[test]
fn the_stand_ins_are_what_the_bridge_is() {
    let mut real = real_objects();
    for (name, _) in STAND_INS {
        if name != "ShortcutList" {
            let real = real.remove(name).unwrap_or_else(|| panic!("the bridge has no {name}"));
            // A signal that a stand-in has no use for is the notice of a property: QML's own do that there.
            let of_properties = |(name, kind): &(String, String)| kind == "signal()" && name.ends_with("Changed");
            // What every list model has of Qt's.
            let of_models = |name: &str| ["data", "roleNames", "rowCount"].contains(&name);
            let ours: Members = stand_in(name).into_iter().filter(|member| !of_properties(member)).collect();
            // cxx-qt makes a function of each property that can be written. QML assigns.
            let setters: BTreeSet<_> = real
                .iter()
                .filter_map(|(name, kind)| {
                    Some((
                        format!("set{}{}", name[..1].to_uppercase(), &name[1..]),
                        format!("function({}): void", kind.strip_prefix("property ")?),
                    ))
                })
                .collect();
            // A stand-in that is a ListModel counts its rows by itself.
            let counts = fs::read_to_string(app().join(format!("qml/tests/mock/{name}.qml")))
                .unwrap()
                .lines()
                .any(|line| line.starts_with("ListModel {"));
            let is_counted = |name: &str| counts && name == "count" && !ours.contains_key(name);
            let is_bare = |member: &(String, String)| {
                !of_properties(member)
                    && !of_models(&member.0)
                    && !is_counted(&member.0)
                    && (!setters.contains(member) || ours.contains_key(&member.0))
            };
            let real: Members = real.into_iter().filter(is_bare).collect();
            assert_eq!(ours, real, "{name}");
        }
    }
    // The model's roles are in its Rust file.
    let model = fs::read_to_string(app().join("src/bridge/shortcuts.rs")).unwrap();
    let roles = model.lines().find(|line| line.starts_with("const ROLES")).unwrap();
    let ours = fs::read_to_string(app().join("qml/tests/mock/ShortcutList.qml")).unwrap();
    for row in ours.lines().filter(|line| line.trim_start().starts_with("ListElement")) {
        for role in roles.split('"').skip(1).step_by(2) {
            assert!(row.contains(&format!("{role}: ")), "{role} in {row}");
        }
    }
}
