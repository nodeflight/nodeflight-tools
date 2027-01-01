// NodeFlight - platform for embedded control systems
// Copyright (C) Max Sikström
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! Scenarios that keep the old name of a renamed item.

mod support;

use std::cell::Cell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use nf_app::{Applied, ChangeError, Origin, ScenarioState, Storage, Workspace};
use nf_core::catalog::Listing;
use nf_core::model::{LoadedScenario, SourceFile};
use nf_core::netlist::{Directory, Files as Read, ReadError};
use support::{Files, Memory, commands, projects};

const NAME: &str = "loop-sim.nfproj";
/// Runs the top graph.
const STEP: &str = "step.nfscen";
/// Runs a graph of its own, in a subdirectory.
const LOOP: &str = "scenarios/loop.nfscen";
/// Runs the graph `pi` of the project, in a subdirectory of a subdirectory.
const PI: &str = "scenarios/graphs/pi.nfscen";

const PI_TEXT: &str = r#"nodeflight-scenario version=1

project "../../loop-sim.nfproj"
catalog "../../catalog"
test "pi"
duration 1.0

schedule loop frequency=1000 priority=4
param ki 20.0

stimulus "e" {
    constant 1.0
}
record "i.out"

check "u" {
    range min=0.0
}
"#;

fn files() -> Files {
    let mut files = projects::complete("examples/loop-sim");
    let mut add = |directory: &str, source: &str| {
        let added = projects::complete(source).into_iter();
        files.extend(added.map(|(path, bytes)| (format!("{directory}/{path}"), bytes)));
    };
    add("lib/nf-wave", "examples/nf-wave");
    add("catalog", "sim/catalog");
    files.insert(PI.to_owned(), PI_TEXT.into());
    files
}

fn open(files: &Files) -> Memory {
    support::open(files, NAME)
}

fn rename(kind: &str, graph: &str, name: &str, to: &str) -> String {
    format!(r#"{{"op": "rename_{kind}", "in": "{graph}", "name": "{name}", "to": "{to}"}}"#)
}

fn apply<S: Storage>(workspace: &mut Workspace<S>, batch: &[String]) -> Applied {
    let batch = commands(&format!("[{}]", batch.join(", ")));
    let applied = workspace.apply(Origin::User, "Test", &batch);
    applied.expect("batch applies")
}

/// Returns the paths of the scenarios with `!` for an outdated and `?` for an unchecked one.
fn shown<S: Storage>(workspace: &Workspace<S>, applied: &Applied) -> Vec<String> {
    let scenarios = applied.scenarios(workspace.storage()).into_iter();
    let scenarios = scenarios.map(|scenario| match scenario.state {
        ScenarioState::Outdated => format!("!{}", scenario.path),
        ScenarioState::Unchecked => format!("?{}", scenario.path),
    });
    scenarios.collect()
}

/// Applies a batch, and returns the scenarios.
fn names_after<S: Storage>(workspace: &mut Workspace<S>, batch: &[String]) -> Vec<String> {
    let applied = apply(workspace, batch);
    shown(workspace, &applied)
}

/// Renames one item of a project, and returns the scenarios.
fn left(files: &Files, kind: &str, graph: &str, name: &str) -> Vec<String> {
    let rename = rename(kind, graph, name, "renamed");
    names_after(&mut open(files), &[rename])
}

fn outdated(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|path| format!("!{path}")).collect()
}

#[test]
fn a_rename_names_the_scenarios_that_use_the_name() {
    let files = files();
    let pi = |kind, name| left(&files, kind, "pi", name);
    assert_eq!(pi("block", "i"), outdated(&[PI]));
    // The instances of the graph have the param, and an output of the name.
    assert_eq!(pi("param", "ki"), outdated(&[PI, LOOP]));
    assert_eq!(pi("outport", "u"), outdated(&[PI, LOOP, STEP]));
    assert_eq!(pi("inport", "e"), outdated(&[PI, LOOP]));
    assert_eq!(pi("schedule", "loop"), outdated(&[PI, LOOP]));
}

#[test]
fn a_name_with_another_meaning_does_not_count() {
    let files = files();
    let top = |kind, name| left(&files, kind, "system.nfgraph", name);
    // The graph of the other scenario has blocks of these names.
    assert_eq!(top("block", "plant"), outdated(&[STEP]));
    assert_eq!(top("block", "ctrl"), outdated(&[STEP]));
    // The signal has the name that the block gives as an argument.
    assert_eq!(top("block", "setpoint"), [""; 0]);
    assert_eq!(top("schedule", "loop"), [""; 0]);
    assert_eq!(top("block", "clock"), [""; 0]);
}

#[test]
fn an_error_in_a_graph_of_a_scenario_hides_what_it_uses() {
    let mut files = files();
    projects::edit(
        &mut files,
        "scenarios/loop.nfgraph",
        "input e ",
        "input { e ",
    );
    // Only the graph has the word.
    assert_eq!(
        left(&files, "inport", "pi", "e"),
        [format!("!{PI}"), format!("?{LOOP}")]
    );
    assert_eq!(left(&files, "block", "pi", "i"), outdated(&[PI]));
}

#[test]
fn a_scenario_of_another_project_does_not_count() {
    let mut files = files();
    let project = files[NAME].clone();
    files.insert("other.nfproj".to_owned(), project);
    projects::edit(&mut files, STEP, NAME, "other.nfproj");
    projects::edit(&mut files, PI, "../../loop-sim", "../loop-sim");
    assert_eq!(left(&files, "outport", "pi", "u"), outdated(&[LOOP]));
    // Its errors do not matter either.
    projects::edit(&mut files, STEP, "check ", "check { ");
    assert_eq!(left(&files, "outport", "pi", "u"), outdated(&[LOOP]));
}

#[test]
fn a_path_through_the_directory_above_leads_to_the_project() {
    let mut files = files();
    projects::edit(&mut files, STEP, NAME, "../project/loop-sim.nfproj");
    // The catalog and the library have one path only in the memory.
    let copies = files.clone().into_iter();
    let copies = copies.filter(|(path, _)| path.starts_with("lib/"));
    let copies: Vec<_> = copies.collect();
    files.extend(
        copies
            .into_iter()
            .map(|(path, bytes)| (format!("../project/{path}"), bytes)),
    );
    assert_eq!(
        left(&files, "block", "system.nfgraph", "plant"),
        outdated(&[STEP])
    );
}

#[test]
fn a_scenario_with_errors_is_named_as_unchecked() {
    let top = |files: &Files| left(files, "block", "system.nfgraph", "plant");
    let mut broken = files();
    projects::edit(&mut broken, STEP, "duration 1.0", "duration {");
    assert_eq!(top(&broken), [format!("?{STEP}")]);
    // The error hides the project, so the scenario can be one of this project.
    projects::edit(&mut broken, STEP, "project ", "project { ");
    assert_eq!(top(&broken), [format!("?{STEP}")]);
    let mut bytes = files();
    let text = bytes.get_mut(STEP).expect("fixture exists");
    text.extend(b"// \xff\n");
    assert_eq!(top(&bytes), [format!("?{STEP}")]);
    // Without the name, there is nothing to tell.
    assert_eq!(left(&broken, "block", "system.nfgraph", "clock"), [""; 0]);
    let mut without_catalog = files();
    projects::edit(&mut without_catalog, STEP, "\"catalog\"", "\"missing\"");
    assert_eq!(top(&without_catalog), [format!("?{STEP}")]);
}

#[test]
fn an_error_from_before_hides_no_old_name() {
    let mut files = files();
    projects::edit(&mut files, STEP, "record ", "record \"nothing.out\" ");
    let top = |name| left(&files, "block", "system.nfgraph", name);
    assert_eq!(top("plant"), outdated(&[STEP]));
    // The scenario has the word, and does not run before or after.
    assert_eq!(top("setpoint"), [format!("?{STEP}")]);
}

#[test]
fn unsaved_changes_of_the_project_count() {
    let files = files();
    let mut workspace = open(&files);
    let first = rename("block", "system.nfgraph", "probe", "sensor_probe");
    apply(&mut workspace, &[first]);
    let swap = rename("block", "system.nfgraph", "plant", "motor");
    assert_eq!(names_after(&mut workspace, &[swap]), outdated(&[STEP]));
    // Nothing uses the name since then, also not in the scenario that still has it.
    let back = rename("block", "system.nfgraph", "motor", "plant");
    assert_eq!(names_after(&mut workspace, &[back]), [""; 0]);
    let again = rename("block", "system.nfgraph", "plant", "motor");
    assert_eq!(names_after(&mut workspace, &[again]), outdated(&[STEP]));
}

#[test]
fn a_batch_with_several_renames_names_each_scenario_once() {
    let files = files();
    let mut workspace = open(&files);
    let batch = [
        rename("block", "system.nfgraph", "plant", "motor"),
        rename("block", "system.nfgraph", "sensor", "filter"),
        rename("param", "pi", "ki", "integral"),
    ];
    let applied = apply(&mut workspace, &batch);
    assert_eq!(shown(&workspace, &applied), outdated(&[PI, LOOP, STEP]));
    let undone = workspace.undo(Origin::User).expect("step can be undone");
    assert_eq!((undone.files.len(), undone.search), (3, None));
    let redone = workspace.redo(Origin::User).expect("step can be redone");
    assert_eq!(redone.search, None);
    // A name that comes back within the batch is no other name.
    let mut workspace = open(&files);
    let batch = [
        rename("block", "system.nfgraph", "plant", "motor"),
        rename("block", "system.nfgraph", "motor", "plant"),
    ];
    assert_eq!(names_after(&mut workspace, &batch), [""; 0]);
}

#[test]
fn no_scenario_changes_or_belongs_to_the_project() {
    let files = files();
    let mut workspace = open(&files);
    let inputs = workspace.dependencies();
    let batch = [rename("outport", "pi", "u", "command")];
    let applied = apply(&mut workspace, &batch);
    assert_eq!(applied.scenarios(workspace.storage()).len(), 3);
    assert_eq!(workspace.dependencies(), inputs);
    let is_scenario = |path: &str| path.ends_with(".nfscen");
    assert!(!applied.files.iter().any(|path| is_scenario(path)));
    assert!(!workspace.unsaved().any(|path| is_scenario(path)));
    let step = workspace.undo_steps().next().expect("batch is a step");
    assert!(!step.files().any(|path| is_scenario(path)));
    let saved = workspace.save(Origin::User).expect("project can be saved");
    assert!(!saved.iter().any(|path| is_scenario(path)));
}

/// Writes files into an empty directory for the test `name`.
fn written(name: &str, files: &Files) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&root);
    for (path, bytes) in files {
        let path = root.join(path);
        let directory = path.parent().expect("file has a directory");
        fs::create_dir_all(directory).expect("directory is writable");
        fs::write(path, bytes).expect("file is written");
    }
    root
}

#[test]
fn a_save_leaves_the_scenarios_on_the_disk() {
    let files = files();
    let root = written("scenarios-save", &files);
    let directory = Directory(root.clone());
    let mut workspace = Workspace::open(directory, NAME).expect("project file is readable");
    let applied = apply(&mut workspace, &[rename("outport", "pi", "u", "command")]);
    assert_eq!(shown(&workspace, &applied), outdated(&[PI, LOOP, STEP]));
    let saved = workspace.save(Origin::User).expect("project can be saved");
    assert_eq!(saved, applied.files);
    for path in [STEP, LOOP, PI] {
        assert_eq!(fs::read(root.join(path)).ok().as_ref(), files.get(path));
    }
}

#[cfg(unix)]
#[test]
fn links_lead_to_the_project_and_not_to_more_scenarios() {
    use std::os::unix::fs::symlink;

    let mut files = files();
    projects::edit(&mut files, STEP, NAME, "link.nfproj");
    let root = written("scenarios-links", &files);
    symlink(NAME, root.join("link.nfproj")).expect("link is new");
    symlink("scenarios", root.join("linked")).expect("link is new");
    symlink(".", root.join("loop")).expect("link is new");
    let directory = Directory(root);
    let mut workspace = Workspace::open(directory, NAME).expect("project file is readable");
    let applied = apply(&mut workspace, &[rename("outport", "pi", "u", "command")]);
    assert_eq!(shown(&workspace, &applied), outdated(&[PI, LOOP, STEP]));
}

/// Files that count the searches.
#[derive(Clone)]
struct Counted {
    files: Files,
    directories: Rc<Cell<usize>>,
    /// Whether no directory can be listed for a search.
    is_closed: bool,
}

impl Read for Counted {
    fn name(&self, path: &str) -> String {
        path.to_owned()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        self.files.read(path)
    }
}

impl Listing for Counted {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        self.files.list(directory)
    }
}

impl Storage for Counted {
    fn resolve(&self, path: &str) -> io::Result<String> {
        self.files.resolve(path)
    }

    fn directories(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        self.directories.set(self.directories.get() + 1);
        if self.is_closed {
            return Err(ReadError::Unreadable);
        }
        self.files.directories(directory)
    }

    fn create(&mut self, path: &str, bytes: &[u8]) -> Result<(), ChangeError> {
        self.files.create(path, bytes)
    }

    fn replace(&mut self, path: &str, old: &[u8], new: &[u8]) -> Result<(), ChangeError> {
        self.files.replace(path, old, new)
    }

    fn remove(&mut self, path: &str, old: &[u8]) -> Result<(), ChangeError> {
        Storage::remove(&mut self.files, path, old)
    }
}

fn counted(is_closed: bool) -> (Workspace<Counted>, Rc<Cell<usize>>) {
    let directories = Rc::new(Cell::new(0));
    let storage = Counted {
        files: files(),
        directories: directories.clone(),
        is_closed,
    };
    let workspace = Workspace::open(storage, NAME).expect("project file is readable");
    (workspace, directories)
}

#[test]
fn only_a_rename_searches() {
    let (mut workspace, directories) = counted(false);
    let batch = [
        r#"{"op": "move_block", "in": "system.nfgraph", "name": "plant", "at": [0, 0]}"#,
        r#"{"op": "add_label", "in": "system.nfgraph", "name": "speed", "at": [0, 500]}"#,
        r#"{"op": "rename_label", "in": "system.nfgraph", "name": "speed", "to": "rate"}"#,
        r#"{"op": "remove_block", "in": "system.nfgraph", "name": "probe"}"#,
    ];
    apply(&mut workspace, &batch.map(str::to_owned));
    // A rename to the same name changes nothing.
    apply(
        &mut workspace,
        &[rename("block", "system.nfgraph", "plant", "plant")],
    );
    workspace.undo(Origin::User).expect("step can be undone");
    workspace.redo(Origin::User).expect("step can be redone");
    workspace.save(Origin::User).expect("project can be saved");
    workspace.reload().expect("project can be read");
    let batch = [rename("block", "system.nfgraph", "plant", "motor")];
    let applied = apply(&mut workspace, &batch);
    // The batch itself does not wait for the search.
    assert_eq!(directories.get(), 0);
    assert_eq!(shown(&workspace, &applied), outdated(&[STEP]));
    assert!(directories.get() > 0);
}

#[test]
fn a_search_that_fails_refuses_nothing() {
    let (mut workspace, directories) = counted(true);
    let batch = [rename("block", "system.nfgraph", "plant", "motor")];
    let applied = apply(&mut workspace, &batch);
    assert_eq!((applied.files.len(), directories.get()), (2, 0));
    assert_eq!(applied.scenarios(workspace.storage()), []);
    assert_eq!(directories.get(), 1);
}

/// Loads a scenario over the open texts, with the bytes that the storage has.
fn load(workspace: &Memory, path: &str) -> Result<LoadedScenario, Vec<String>> {
    let storage = workspace.storage();
    let file = SourceFile {
        name: path.to_owned(),
        bytes: storage.read(path).expect("scenario is readable"),
    };
    let loaded = workspace.project_scenarios().load(storage, file);
    loaded.map_err(|errors| errors.iter().map(ToString::to_string).collect())
}

#[test]
fn the_list_has_the_scenarios_of_the_project() {
    let mut files = files();
    let other = PI_TEXT.replace("loop-sim.nfproj", "other.nfproj");
    files.insert("scenarios/graphs/other.nfscen".to_owned(), other.into());
    files.insert("broken.nfscen".to_owned(), "nodeflight-scenario {".into());
    let workspace = open(&files);
    let scenarios = workspace.project_scenarios();
    assert_eq!(scenarios.version(), workspace.version());
    let expected = ["broken.nfscen", PI, LOOP, STEP];
    let list = scenarios.list(workspace.storage());
    let paths: Vec<_> = list.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(paths, expected);
    assert_eq!(list.sources[1].bytes, files[PI]);

    // A rename has nothing to do with the generated ones.
    files.insert(".gitignore".to_owned(), "scenarios/graphs/\n".into());
    let mut workspace = open(&files);
    let list = workspace.project_scenarios().list(workspace.storage());
    let paths = |list: &[SourceFile]| -> Vec<String> {
        list.iter().map(|file| file.name.clone()).collect()
    };
    assert_eq!(paths(&list.sources), ["broken.nfscen", LOOP, STEP]);
    assert_eq!(paths(&list.ignored), [PI]);
    let applied = apply(&mut workspace, &[rename("outport", "pi", "u", "command")]);
    let uses = applied.scenarios(workspace.storage());
    assert!(uses.iter().all(|found| found.path != PI));
}

#[test]
fn a_scenario_loads_over_the_open_texts() {
    let files = files();
    let mut workspace = open(&files);
    let before = workspace.project_scenarios();
    assert!(load(&workspace, PI).is_ok());
    apply(&mut workspace, &[rename("outport", "pi", "u", "command")]);
    let loaded = load(&workspace, PI).expect("scenario loads");
    let text = |loaded: &LoadedScenario| {
        let mut files = loaded.project().files();
        let file = files.find(|file| file.name == "../../pi.nfgraph");
        String::from_utf8(file.expect("graph is an input").bytes.clone()).expect("text is UTF-8")
    };
    assert!(text(&loaded).contains("command"));
    // The access keeps the texts that it was made with.
    let file = SourceFile {
        name: PI.to_owned(),
        bytes: files[PI].clone(),
    };
    let loaded = before.load(workspace.storage(), file);
    assert!(!text(&loaded.expect("scenario loads")).contains("command"));
}

#[test]
fn errors_of_a_scenario_have_its_directory() {
    let mut files = files();
    projects::edit(&mut files, LOOP, "loop.nfgraph", "gone.nfgraph");
    let errors = load(&open(&files), LOOP).expect_err("graph is missing");
    assert!(errors[0].starts_with("loop.nfscen:"), "{errors:?}");
}
