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

//! Changes by others, recovery and snapshots.

mod support;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io;
use std::rc::Rc;

use nf_app::{
    ChangeError, Dependency, GraphItem, GraphOwner, Origin, Recovery, Relock, Site, Storage,
    StorageChanges, Unplaced, Workspace,
};
use nf_core::catalog::Listing;
use nf_core::catalog::symbol::ParamLinks;
use nf_core::model::Name;
use nf_core::netlist::ReadError;
use support::common::{nested, symbols};
use support::{Files, commands, flat, projects, selection};

const NAME: &str = "bench-lib.nfproj";
const TOP: &str = "system.nfgraph";
const LOWPASS: &str = "lib/nf-wave/lowpass1.nfgraph";

/// Files that the test changes behind the workspace.
#[derive(Clone)]
struct Shared(Rc<RefCell<Files>>, Rc<RefCell<Option<Late>>>);

/// Change of a file by another program, right after the next write of the workspace.
struct Late {
    path: &'static str,
    text: &'static str,
}

impl Shared {
    fn new() -> Self {
        Self(
            Rc::new(RefCell::new(projects::project("bench-lib"))),
            Rc::default(),
        )
    }

    fn open(&self) -> Workspace<Box<dyn Storage>> {
        let storage: Box<dyn Storage> = Box::new(self.clone());
        Workspace::open(storage, NAME).expect("project file is readable")
    }

    fn edit(&self, path: &str, from: &str, to: &str) {
        projects::edit(&mut self.0.borrow_mut(), path, from, to);
    }

    fn text(&self, path: &str) -> String {
        let files = self.0.borrow();
        String::from_utf8(files[path].clone()).expect("file is UTF-8")
    }
}

impl nf_core::netlist::Files for Shared {
    fn name(&self, path: &str) -> String {
        path.to_owned()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        self.0.borrow().read(path)
    }
}

impl Listing for Shared {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        self.0.borrow().list(directory)
    }
}

impl Storage for Shared {
    fn resolve(&self, path: &str) -> io::Result<String> {
        self.0.borrow().resolve(path)
    }

    fn directories(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        self.0.borrow().directories(directory)
    }

    fn create(&mut self, path: &str, bytes: &[u8]) -> Result<(), ChangeError> {
        self.0.borrow_mut().create(path, bytes)
    }

    fn replace(&mut self, path: &str, old: &[u8], new: &[u8]) -> Result<(), ChangeError> {
        self.0.borrow_mut().replace(path, old, new)?;
        if let Some(Late { path, text }) = self.1.take() {
            self.0.borrow_mut().insert(path.to_owned(), text.into());
        }
        Ok(())
    }

    fn remove(&mut self, path: &str, old: &[u8]) -> Result<(), ChangeError> {
        Storage::remove(&mut *self.0.borrow_mut(), path, old)
    }
}

fn set_doc(workspace: &mut Workspace<Box<dyn Storage>>, doc: &str) {
    let json = format!(r#"[{{"op": "set_graph_doc", "in": "{TOP}", "doc": "{doc}"}}]"#);
    let applied = workspace.apply(Origin::User, "Test", &commands(&json));
    applied.expect("graph takes a description");
}

fn present(workspace: &Workspace<Box<dyn Storage>>, path: &str) -> String {
    let view = workspace.view(Origin::User).expect("access is on");
    let bytes = view.read(path).expect("file is an input");
    String::from_utf8(bytes.to_vec()).expect("file is UTF-8")
}

/// Adds a comment to a file, which changes its content and not its meaning.
fn comment(files: &Shared, path: &str) {
    let text = files.text(path);
    let bytes = format!("{text}// other\n").into_bytes();
    files.0.borrow_mut().insert(path.to_owned(), bytes);
}

/// Returns a file of the library and one of the catalog.
fn foreign(files: &Shared) -> [String; 2] {
    let files = files.0.borrow();
    let find = |directory: &str, suffix: &str| {
        let mut paths = files.keys();
        let path = paths.find(|path| path.starts_with(directory) && path.ends_with(suffix));
        path.expect("project has the file").clone()
    };
    [find("lib/", ".nfgraph"), find("catalog/", ".nfmod")]
}

#[test]
fn own_saves_and_unchanged_files_are_no_change() {
    let files = Shared::new();
    let mut w = files.open();
    assert!(w.storage_changes().is_empty());
    set_doc(&mut w, "Mine");
    assert!(w.storage_changes().is_empty());
    w.save(Origin::User).expect("project can be saved");
    assert!(w.storage_changes().is_empty());
    w.undo(Origin::User).expect("step can be undone");
    assert!(w.storage_changes().is_empty());
}

#[test]
fn changes_name_own_files_libraries_and_the_catalog() {
    let files = Shared::new();
    let w = files.open();
    let [library, catalog] = foreign(&files);
    comment(&files, TOP);
    comment(&files, &library);
    files.0.borrow_mut().remove(&catalog);
    let directory = catalog.rsplit_once('/').expect("file is in a directory").0;
    let new = format!("{directory}/zzz.nfmod");
    let ignored = format!("{directory}/zzz.txt");
    files.0.borrow_mut().insert(ignored, Vec::new());
    let changes = w.storage_changes();
    let own: Vec<&str> = changes.own().map(|path| path.as_str()).collect();
    assert_eq!(own, [TOP]);
    let mut expected = [TOP, &library, &catalog, directory];
    expected.sort_unstable();
    assert_eq!(changes.paths(), expected);
    // Another file of a format can add modules.
    files.0.borrow_mut().insert(new, Vec::new());
    assert_ne!(w.storage_changes(), changes);
    let dependencies = w.dependencies();
    for path in expected {
        let file = Dependency::File(path.to_owned());
        let listed = Dependency::Directory(path.to_owned());
        assert!(
            dependencies.contains(&file) || dependencies.contains(&listed),
            "{path}"
        );
    }
}

#[test]
fn a_reload_of_a_library_keeps_unsaved_texts() {
    let files = Shared::new();
    let mut w = files.open();
    set_doc(&mut w, "Mine");
    let [library, _] = foreign(&files);
    comment(&files, &library);
    let seen = w.storage_changes();
    let (version, steps) = (w.version(), w.undo_steps().count());
    w.reload_from(&seen).expect("files are as seen");
    assert!(present(&w, &library).contains("// other"));
    assert!(present(&w, TOP).contains("Mine"));
    assert_eq!(w.undo_steps().count(), steps);
    assert_ne!(w.version(), version);
    assert!(w.storage_changes().is_empty());
}

#[test]
fn a_reload_of_own_files_is_a_step() {
    let files = Shared::new();
    let mut w = files.open();
    set_doc(&mut w, "Mine");
    comment(&files, TOP);
    let seen = w.storage_changes();
    w.reload_from(&seen).expect("files are as seen");
    assert_eq!(present(&w, TOP), files.text(TOP));
    assert_eq!(w.unsaved().count(), 0);
    w.undo(Origin::User).expect("reload can be undone");
    assert!(present(&w, TOP).contains("Mine"));
}

#[test]
fn kept_texts_overwrite_the_storage_once() {
    let files = Shared::new();
    let mut w = files.open();
    set_doc(&mut w, "Mine");
    comment(&files, TOP);
    assert!(w.save(Origin::User).is_err());
    let seen = w.storage_changes();
    let version = w.version();
    w.keep_present(&seen).expect("files are as seen");
    assert!(w.storage_changes().is_empty());
    assert_eq!(w.version(), version);
    assert!(present(&w, TOP).contains("Mine"));

    // Another change asks again.
    comment(&files, TOP);
    let error = w.save(Origin::User).expect_err("file has changed again");
    assert_eq!(error.code(), "save error");
    let seen = w.storage_changes();
    assert!(!seen.is_empty());
    w.keep_present(&seen).expect("files are as seen");
    w.save(Origin::User).expect("nothing has changed since");
    assert!(files.text(TOP).contains("Mine"));
    assert!(!files.text(TOP).contains("other"));
}

/// Without an edit, the present text itself counts as unsaved afterwards.
#[test]
fn kept_texts_differ_from_the_storage() {
    let files = Shared::new();
    let mut w = files.open();
    files.0.borrow_mut().remove(TOP);
    let seen = w.storage_changes();
    w.keep_present(&seen).expect("files are as seen");
    assert_eq!(w.unsaved().map(|p| p.as_str()).collect::<Vec<_>>(), [TOP]);
    w.save(Origin::User).expect("missing file is created");
    assert_eq!(files.text(TOP), present(&w, TOP));
}

#[test]
fn a_choice_for_older_contents_changes_nothing() {
    let files = Shared::new();
    let mut w = files.open();
    set_doc(&mut w, "Mine");
    comment(&files, TOP);
    let seen = w.storage_changes();
    comment(&files, TOP);
    let error = "[conflict error]: Cannot apply choice, files changed again";
    let texts = |w: &Workspace<Box<dyn Storage>>| (w.version(), present(w, TOP), w.recovery());
    let before = texts(&w);
    let reload = w.reload_from(&seen).expect_err("files have changed");
    assert_eq!(reload.to_string(), error);
    let keep = w.keep_present(&seen).expect_err("files have changed");
    assert_eq!(keep.to_string(), error);
    let none = StorageChanges::default();
    assert!(w.reload_from(&none).is_err());
    assert_eq!(texts(&w), before);
}

#[test]
fn unsaved_texts_come_back_as_one_step() {
    let files = Shared::new();
    let mut w = files.open();
    assert_eq!(w.recovery(), None);
    set_doc(&mut w, "Mine");
    let json = serde_json::to_string(&w.recovery().expect("a text is unsaved"));
    let json = json.expect("texts have a JSON form");
    let recovery: Recovery = serde_json::from_str(&json).expect("JSON is what was written");
    assert_eq!(recovery.paths().collect::<Vec<_>>(), [TOP]);

    let mut later = files.open();
    assert!(later.changed_since(&recovery).is_empty());
    assert!(!later.has_texts(&recovery));
    later.restore(&recovery).expect("paths are valid");
    assert!(later.has_texts(&recovery));
    assert_eq!(present(&later, TOP), present(&w, TOP));
    assert_eq!(later.recovery(), w.recovery());
    let labels: Vec<_> = later.undo_steps().map(|step| step.label()).collect();
    assert_eq!(labels, ["Restore"]);
    later.undo(Origin::User).expect("step can be undone");
    assert_eq!(present(&later, TOP), files.text(TOP));

    comment(&files, TOP);
    let later = files.open();
    assert_eq!(later.changed_since(&recovery), [TOP]);
}

#[test]
fn an_invalid_path_restores_nothing() {
    let files = Shared::new();
    let mut w = files.open();
    let json = r#"{"files": {"/etc/a": {"base": null, "text": {"text": "x"}},
        "system.nfgraph": {"base": null, "text": "removed"}}}"#;
    let recovery: Recovery = serde_json::from_str(json).expect("JSON has the form");
    let error = w.restore(&recovery).expect_err("path is absolute");
    assert_eq!(
        error.to_string(),
        "[recovery error]: Invalid path /etc/a of unsaved file"
    );
    assert_eq!(w.recovery(), None);
}

#[test]
fn a_project_with_errors_has_dependencies_and_no_snapshot() {
    let files = Shared::new();
    files.edit(
        TOP,
        "nodeflight-graph version=1",
        "nodeflight-graph version=1\nblock {",
    );
    let mut w = files.open();
    assert!(w.snapshot().is_none());
    assert!(!w.load_errors().is_empty());
    assert!(w.dependencies().contains(&Dependency::File(TOP.to_owned())));
    files.edit(TOP, "\nblock {", "");
    let seen = w.storage_changes();
    w.reload_from(&seen).expect("files are as seen");
    assert!(w.snapshot().is_some() && w.load_errors().is_empty());
}

#[test]
fn a_snapshot_stays_as_it_was() {
    let files = Shared::new();
    let mut w = files.open();
    let snapshot = w.snapshot().expect("project loads");
    let analysis = std::thread::spawn({
        let snapshot = snapshot.clone();
        move || snapshot.analyse()
    });
    let analysis = analysis.join().expect("compiler returns");
    assert_eq!(analysis.version, w.version());
    let found = analysis.problems.iter().map(|problem| &problem.diagnostic);
    let mut found: Vec<_> = found.cloned().collect();
    nf_core::diagnostic::sort(&mut found);
    assert_eq!(found, w.diagnostics());
    let text = |doc: &Option<String>| doc.clone().unwrap_or_default();
    let before = text(&snapshot.graph(TOP).expect("graph exists").1.doc);
    set_doc(&mut w, "Mine");
    assert_ne!(w.version(), analysis.version);
    assert_eq!(
        text(&snapshot.graph(TOP).expect("graph exists").1.doc),
        before
    );
}

/// The diagrams of a snapshot are those of the drawings.
#[test]
fn a_snapshot_draws_what_the_query_draws() {
    for (name, files) in support::all() {
        let w = support::open(&files, name);
        let snapshot = w.snapshot().expect("project loads");
        let computed = snapshot.analyse().computed;
        let view = w.view(Origin::User).expect("access is on");
        let query = view.query();
        let paths: BTreeSet<&str> = snapshot.graphs().iter().map(|file| file.path).collect();
        assert!(!paths.is_empty());
        for path in paths {
            let diagram = snapshot.diagram(path).expect("graph is listed");
            let annotations = snapshot.annotations(path, &computed);
            let svg = nf_layout::render_svg(&diagram, &annotations);
            assert_eq!(query.drawing(Some(path)), Ok(svg), "{path}");
        }
    }
}

#[test]
fn instances_lead_to_their_graphs() {
    let w = Shared::new().open();
    let snapshot = w.snapshot().expect("project loads");
    let (top, graph) = snapshot.graph(TOP).expect("top graph exists");
    assert_eq!(top.owner, GraphOwner::Top);
    let targets = graph.blocks.iter().filter_map(|block| {
        let path = snapshot.target(TOP, block.name.value.as_str())?;
        Some(snapshot.graph(path).expect("target is listed").0.owner)
    });
    let targets: Vec<_> = targets.collect();
    let is_library = |owner: &GraphOwner<'_>| matches!(owner, GraphOwner::Library { .. });
    assert!(targets.iter().any(is_library), "{targets:?}");
}

/// A reload can replace any block, so the block has to be equal.
#[test]
fn a_wire_of_a_cut_comes_back_to_an_input_that_a_reload_keeps() {
    let module = "catalog/modules/print.nfmod";
    let input = "arg in kind=link type=float quantity=\"x\"";
    let other = "arg in kind=link type=float quantity=\"time\"";
    let project = "library wave path=\"lib/nf-wave\"";
    let moved = "library wave path=\"lib/other\"";
    let inport = "inport in quantity=\"x\"";
    let edits: [(&str, &str, &str, &[&str]); 5] = [
        (TOP, "at 200 200", "at 210 200", &[]),
        (TOP, "at 240 120", "at 250 120", &["sine.in"]),
        (module, input, other, &["sine.in"]),
        (LOWPASS, inport, "inport in quantity=\"length\"", &["lp.in"]),
        (NAME, project, moved, &["lp.in"]),
    ];
    for (path, from, to, changed) in edits {
        let shared = Shared::new();
        let library = shared.0.borrow().clone().into_iter();
        let library = library.filter_map(|(path, bytes)| {
            let rest = path.strip_prefix("lib/nf-wave/")?;
            Some((format!("lib/other/{rest}"), bytes))
        });
        shared.0.borrow_mut().extend(library);
        let mut workspace = shared.open();
        let snapshot = workspace.snapshot().expect("project loads");
        let copying = snapshot.cut(TOP, &selection(["gen"], []));
        let copy = copying.expect("block exists").copy;
        let remove = commands(r#"[{"op": "remove_block", "in": "system.nfgraph", "name": "gen"}]"#);
        let applied = workspace.apply(Origin::User, "Cut", &remove);
        applied.expect("batch applies");
        workspace.save(Origin::User).expect("storage is writable");
        shared.edit(path, from, to);
        workspace.reload().expect("files are readable");

        let snapshot = workspace.snapshot().expect("project loads");
        let paste = snapshot.paste(TOP, &copy, nf_core::model::Point { x: 0, y: 0 });
        let cut = paste
            .expect("paste is possible")
            .cut
            .expect("copy is a cut");
        let restored = workspace.restore_cut(&cut);
        let left: Vec<String> = restored.wires.iter().map(ToString::to_string).collect();
        let expected = changed
            .iter()
            .map(|to| format!("gen.out to {to} (input changed since cut)"));
        assert_eq!(left, Vec::from_iter(expected), "{from}");
        assert_eq!(restored.commands.len() + left.len(), 2);
    }
}

/// A reload can replace any stage, so the stage has to be equal.
#[test]
fn a_cut_block_returns_to_a_stage_that_a_reload_keeps() {
    let top = format!(
        "{}block gen module=elapsed {{ at 0 0; arg s=fast; }}
block add module=elapsed {{ at 100 0; arg s=fast; }}
block show module=elapsed {{ at 200 0; arg s=fast; }}
",
        nested::SOURCES
    );
    let project = nested::Nested {
        lists: "",
        stages: "stage main; stage wave { include gen add; }; stage view { include show; }",
        top: &top,
        files: &[],
    };
    let path = flat::NAME;
    // After the cut, the stage has one block.
    let edits: [(&str, &str, &str, &[&str]); 5] = [
        ("top.nfgraph", "at 200 0", "at 210 0", &[]),
        (path, "stage main", "stage first", &[]),
        (path, "stage view", "stage late", &[]),
        (
            path,
            "stage wave",
            "stage sine",
            &["wave (removed since cut)"],
        ),
        (
            path,
            "include add",
            "include add time",
            &["wave (changed since cut)"],
        ),
    ];
    for (path, from, to, lost) in edits {
        let shared = Shared::new();
        *shared.0.borrow_mut() = project.files();
        let storage: Box<dyn Storage> = Box::new(shared.clone());
        let mut workspace = Workspace::open(storage, flat::NAME).expect("project is readable");
        let snapshot = workspace.snapshot().expect("project loads");
        let copying = snapshot.cut("top.nfgraph", &selection(["gen"], []));
        let copy = copying.expect("block exists").copy;
        let remove = commands(r#"[{"op": "remove_block", "in": "top.nfgraph", "name": "gen"}]"#);
        let applied = workspace.apply(Origin::User, "Cut", &remove);
        applied.expect("batch applies");
        workspace.save(Origin::User).expect("storage is writable");
        shared.edit(path, from, to);
        workspace.reload().expect("files are readable");

        let snapshot = workspace.snapshot().expect("project loads");
        let paste = snapshot.paste("top.nfgraph", &copy, nf_core::model::Point { x: 0, y: 0 });
        let cut = paste.expect("paste is possible").cut;
        let restored = workspace.restore_cut(&cut.expect("copy is a cut"));
        let stages: Vec<String> = restored.stages.iter().map(ToString::to_string).collect();
        assert_eq!(stages, lost, "{to}");
        assert_eq!(restored.commands.len(), 1 - lost.len(), "{to}");
    }
}

/// The blocks of a graph have no stages of their own before it is the top graph.
#[test]
fn a_cut_from_a_graph_that_becomes_the_top_graph_has_no_stage() {
    let nodes = "block gen module=elapsed { at 0 0; arg s=fast; }
block add module=elapsed { at 100 0; arg s=fast; }
";
    let top = format!("{}{nodes}", nested::SOURCES);
    let shared = Shared::new();
    *shared.0.borrow_mut() = nested::Nested {
        lists: "graph out \"out.nfgraph\"",
        stages: "stage main; stage wave { include gen add; }",
        top: &top,
        files: &[("out.nfgraph", &top)],
    }
    .files();
    let storage: Box<dyn Storage> = Box::new(shared.clone());
    let mut workspace = Workspace::open(storage, flat::NAME).expect("project is readable");
    let snapshot = workspace.snapshot().expect("project loads");
    let copying = snapshot.cut("out.nfgraph", &selection(["gen"], []));
    let copy = copying.expect("block exists").copy;
    let remove = commands(r#"[{"op": "remove_block", "in": "out.nfgraph", "name": "gen"}]"#);
    let applied = workspace.apply(Origin::User, "Cut", &remove);
    applied.expect("batch applies");
    workspace.save(Origin::User).expect("storage is writable");
    shared.edit(
        flat::NAME,
        "graph out \"out.nfgraph\"",
        "graph out \"top.nfgraph\"",
    );
    shared.edit(flat::NAME, "top \"top.nfgraph\"", "top \"out.nfgraph\"");
    workspace.reload().expect("files are readable");

    let snapshot = workspace.snapshot().expect("project loads");
    assert_eq!(snapshot.stages().len(), 2);
    let paste = snapshot.paste("out.nfgraph", &copy, nf_core::model::Point { x: 0, y: 0 });
    let cut = paste.expect("paste is possible").cut;
    let restored = workspace.restore_cut(&cut.expect("copy is a cut"));
    assert_eq!((restored.commands, restored.stages), (vec![], vec![]));
}

/// No netlist depends on symbols, while a view of the project shows them.
#[test]
fn a_changed_symbol_file_is_a_change() {
    let files = Shared::new();
    *files.0.borrow_mut() = symbols::files();
    let storage: Box<dyn Storage> = Box::new(files.clone());
    let mut w = Workspace::open(storage, flat::NAME).expect("project file is readable");
    let shown = |w: &Workspace<Box<dyn Storage>>| {
        let snapshot = w.snapshot().expect("project loads");
        let symbol = snapshot
            .project()
            .catalog()
            .symbol("sum", ParamLinks::Other);
        symbol.map(|symbol| symbol.size().width)
    };
    assert_eq!(shown(&w), Some(60.0));
    // An edit keeps the files of the catalog.
    let json = r#"[{"op": "set_graph_doc", "in": "top.nfgraph", "doc": "Mine"}]"#;
    let applied = w.apply(Origin::User, "Test", &commands(json));
    applied.expect("graph takes a description");
    assert_eq!(shown(&w), Some(60.0));
    assert!(w.storage_changes().is_empty());

    files.edit(symbols::PATH, "sum width=60", "sum width=80");
    files.edit(
        symbols::PATH,
        "rectangle -30 -20 30 20",
        "rectangle -40 -20 40 20",
    );
    let seen = w.storage_changes();
    assert_eq!(seen.paths(), [symbols::PATH]);
    assert_eq!(seen.own().count(), 0);
    w.reload_from(&seen).expect("files are as seen");
    assert_eq!(shown(&w), Some(80.0));
    assert!(w.storage_changes().is_empty());

    files.0.borrow_mut().remove(symbols::PATH);
    let seen = w.storage_changes();
    assert!(!seen.is_empty());
    w.reload_from(&seen).expect("files are as seen");
    assert_eq!(shown(&w), None);
    // The file can come back.
    files
        .0
        .borrow_mut()
        .insert(symbols::PATH.to_owned(), symbols::SYMBOLS.into());
    let seen = w.storage_changes();
    w.reload_from(&seen).expect("files are as seen");
    assert_eq!(shown(&w), Some(60.0));
}

/// The lock was made from a project file that is no longer the one of the storage.
/// The check of all files before the first write does not see such a change.
#[test]
fn a_change_during_the_save_is_not_overwritten() {
    const VARIABLES: &str = "variables.nfvars";
    let files = Shared::new();
    let mut w = files.open();
    let rename = r#"[{"op": "rename_block", "in": "system.nfgraph", "name": "lp", "to": "low"}]"#;
    w.apply(Origin::User, "Rename", &commands(rename))
        .expect("name is free");
    *files.1.borrow_mut() = Some(Late {
        path: VARIABLES,
        text: "other",
    });
    let error = w.save(Origin::User).map_err(|error| error.to_string());
    let expected = "[save error]: Cannot save variables.nfvars, changed in storage";
    assert_eq!(error, Err(expected.to_owned()));
    assert_eq!(files.text(VARIABLES), "other");
    // The file before it is saved, and the own text of the other one is still there.
    let unsaved: Vec<_> = w.unsaved().map(ToString::to_string).collect();
    assert_eq!(unsaved, [VARIABLES]);
    assert_eq!(files.text(TOP), present(&w, TOP));
    assert!(present(&w, VARIABLES).contains("low/"));
}

#[test]
fn a_lock_does_not_overwrite_a_changed_project_file() {
    let files = Shared::new();
    let mut workspace = files.open();
    comment(&files, NAME);
    let changed = files.text(NAME);
    let added = ["variables.nfvars".to_owned()];
    let locks = workspace.lock(Relock::Files(&[]), &added);
    assert_eq!(locks.map(|locks| locks.len()), Ok(1));
    let error = workspace.save(Origin::User).map_err(|e| e.to_string());
    let expected = "[save error]: Cannot save bench-lib.nfproj, changed in storage";
    assert_eq!(error, Err(expected.to_owned()));
    assert_eq!(files.text(NAME), changed);
}

/// Two blocks of the same form change places in the file, so that the line of one is the
/// line of the other. Each finding keeps the item of the text that it was made for.
#[test]
fn a_finding_keeps_its_item_when_the_text_changes() {
    let files = Shared::new();
    files.edit(TOP, "block sine module=print_f", "block sine module=no");
    let mut w = files.open();
    let site = |w: &Workspace<Box<dyn Storage>>| {
        let project = w.snapshot().expect("project loads");
        let found = project.analyse().problems.into_iter();
        let mut found = found.filter(|p| p.diagnostic.headline == "Unknown module no");
        found.next().expect("module is unknown")
    };
    let before = site(&w);
    let text = files.text(TOP);
    let at = |name: &str| {
        let start = text.find(&format!("block {name} ")).expect("block exists");
        let end = start + text[start..].find("\n}\n").expect("block ends") + 3;
        start..end
    };
    let (filt, sine) = (&text[at("filt")], &text[at("sine")]);
    let mut blocks = text.replace(sine, "SINE").replace(filt, sine);
    blocks = blocks.replace("SINE", filt);
    files
        .0
        .borrow_mut()
        .insert(TOP.to_owned(), blocks.into_bytes());
    let seen = w.storage_changes();
    w.reload_from(&seen).expect("files are as seen");
    let after = site(&w);
    assert_ne!(before.diagnostic.position, after.diagnostic.position);
    assert_eq!(before.site, after.site);
    let expected = Site::Graph {
        graph: TOP.to_owned(),
        item: GraphItem::Block(Name::new("sine").expect("name is valid")),
    };
    assert_eq!(after.site, Ok(expected));
}

/// A project with a text error shows an earlier state, whose lines are others.
#[test]
fn a_file_that_does_not_load_has_no_items() {
    let files = Shared::new();
    let mut w = files.open();
    let shown = w.snapshot().expect("project loads");
    files.edit(
        TOP,
        "block sine module=print_f {",
        "block sine module=print_f {{",
    );
    let seen = w.storage_changes();
    w.reload_from(&seen).expect("files are as seen");
    let problems = w.load_problems(Some(&shown));
    assert_eq!(problems.len(), w.load_errors().len());
    assert!(!problems.is_empty());
    for problem in problems {
        assert_eq!(problem.diagnostic.path, TOP);
        assert_eq!(problem.site, Err(Unplaced::Text));
    }
}
