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

//! Workspaces on the disk: saves, changes by others, links.

mod support;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use nf_app::{Access, Origin, Workspace};
use nf_core::netlist::Directory;
use support::{commands, flat, levels, projects};

type Disk = Workspace<Directory>;

/// Directory with the files of a project, removed at the end of the test.
struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        if root.exists() {
            fs::remove_dir_all(&root).expect("old directory can go");
        }
        for (path, bytes) in levels() {
            let path = root.join("project").join(path);
            fs::create_dir_all(path.parent().expect("file has a directory"))
                .expect("directory is new");
            fs::write(path, bytes).expect("file is new");
        }
        Self(root)
    }

    fn path(&self, path: &str) -> PathBuf {
        self.0.join("project").join(path)
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.path(path)).expect("file is readable")
    }

    fn edit(&self, path: &str, from: &str, to: &str) {
        let text = self.read(path);
        assert!(text.contains(from), "{text}");
        fs::write(self.path(path), text.replace(from, to)).expect("file is writable");
    }

    fn open(&self) -> Disk {
        let directory = Directory(self.0.join("project"));
        Workspace::open(directory, flat::NAME).expect("project file is readable")
    }

    fn open_for_ai(&self, ai: &str) -> Disk {
        let text = self.read(flat::NAME);
        fs::write(self.path(flat::NAME), format!("{text}{ai}\n")).expect("file is writable");
        let mut workspace = self.open();
        workspace.set_ai_consent(Some(Access::Edit));
        workspace
    }

    /// Returns the names in a directory of the project.
    fn names(&self, path: &str) -> Vec<String> {
        let entries = fs::read_dir(self.path(path)).expect("directory is readable");
        let names = entries.map(|entry| entry.expect("entry is readable").file_name());
        let mut names: Vec<_> = names
            .map(|name| name.to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn apply(workspace: &mut Disk, origin: Origin, json: &str) -> Result<(), String> {
    let applied = workspace.apply(origin, "Test", &commands(&format!("[{json}]")));
    applied.map(|_| ()).map_err(|error| error.to_string())
}

fn save(workspace: &mut Disk) -> Result<Vec<String>, String> {
    let saved = workspace
        .save(Origin::User)
        .map_err(|error| error.to_string())?;
    Ok(saved.iter().map(ToString::to_string).collect())
}

const SUBSYSTEM: &str = r#"{"op": "create_subsystem", "in": "outer", "blocks": ["i"], "name": "a", "graph": "new", "path": "deep/er/new.nfgraph"}"#;
const DOC: &str = r#"{"op": "set_graph_doc", "in": "inner", "doc": "New"}"#;

#[test]
fn save_writes_the_changed_files() {
    let project = Project::new("save");
    let before = project.read("outer.nfgraph");
    let private = fs::Permissions::from_mode(0o600);
    fs::set_permissions(project.path("outer.nfgraph"), private).expect("mode can change");
    let mut w = project.open();
    assert_eq!(save(&mut w), Ok(vec![]));
    apply(&mut w, Origin::User, SUBSYSTEM).expect("block can move");
    assert_eq!(project.read("outer.nfgraph"), before);
    assert!(!project.path("deep").exists());
    let files = [
        "a.nfvars",
        "deep/er/new.nfgraph",
        "flat.nfproj",
        "outer.nfgraph",
    ];
    assert_eq!(save(&mut w), Ok(files.map(str::to_owned).to_vec()));
    assert_eq!(w.unsaved().count(), 0);
    assert!(w.changed_in_storage().is_empty());
    assert!(
        project
            .read("outer.nfgraph")
            .contains("block a graph=\"new\"")
    );
    let mode = fs::metadata(project.path("outer.nfgraph"))
        .expect("file exists")
        .permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);
    assert!(project.names("").iter().all(|name| !name.ends_with(".tmp")));
    assert!(project.open().compile().is_ok());

    // An undo after the save takes the file away again.
    w.undo(Origin::User).expect("step can be undone");
    assert!(project.path("deep/er/new.nfgraph").exists());
    assert_eq!(save(&mut w), Ok(files.map(str::to_owned).to_vec()));
    assert!(!project.path("deep/er/new.nfgraph").exists());
    assert_eq!(project.read("outer.nfgraph"), before);
    w.redo(Origin::User).expect("step can be redone");
    assert_eq!(save(&mut w), Ok(files.map(str::to_owned).to_vec()));
    assert!(project.path("deep/er/new.nfgraph").exists());
}

#[test]
fn a_new_graph_is_a_file_after_the_save() {
    let project = Project::new("graph");
    let before = project.read(flat::NAME);
    let mut w = project.open();
    let json = r#"{"op": "add_graph", "name": "new", "path": "deep/new.nfgraph"}"#;
    apply(&mut w, Origin::User, json).expect("name is free");
    assert!(!project.path("deep").exists());
    let files = ["deep/new.nfgraph", "flat.nfproj"].map(str::to_owned);
    assert_eq!(save(&mut w), Ok(files.to_vec()));
    let saved = project.read(flat::NAME);
    let header = "nodeflight-graph version=1\n";
    assert_eq!(project.read("deep/new.nfgraph"), header);
    assert!(project.open().compile().is_ok());

    w.undo(Origin::User).expect("step can be undone");
    assert_eq!(save(&mut w), Ok(files.to_vec()));
    assert!(!project.path("deep/new.nfgraph").exists());
    assert_eq!(project.read(flat::NAME), before);
    w.redo(Origin::User).expect("step can be redone");
    assert_eq!(save(&mut w), Ok(files.to_vec()));
    assert_eq!(project.read("deep/new.nfgraph"), header);
    assert_eq!(project.read(flat::NAME), saved);

    // A file of others at the path stays, before the command and before the save.
    fs::write(project.path("mine.nfgraph"), "mine").expect("file is new");
    let json = r#"{"op": "add_graph", "name": "mine"}"#;
    let error = "[edit error]: Duplicate file mine.nfgraph";
    assert_eq!(apply(&mut w, Origin::User, json), Err(error.to_owned()));
    assert_eq!(w.unsaved().count(), 0);
    let json = r#"{"op": "add_graph", "name": "late"}"#;
    apply(&mut w, Origin::User, json).expect("name is free");
    fs::write(project.path("late.nfgraph"), "mine").expect("file is new");
    let error = "[save error]: Cannot save late.nfgraph, changed in storage";
    assert_eq!(save(&mut w), Err(error.to_owned()));
    assert_eq!(project.read("late.nfgraph"), "mine");
}

#[test]
fn save_does_not_overwrite_a_change_by_others() {
    let project = Project::new("conflict");
    let mut w = project.open();
    apply(
        &mut w,
        Origin::User,
        r#"{"op": "rename_inport", "in": "inner", "name": "u", "to": "v"}"#,
    )
    .expect("name is free");
    project.edit("sub/inner.nfgraph", "Inner", "Other");
    assert_eq!(
        w.changed_in_storage()
            .iter()
            .map(|p| p.as_str())
            .collect::<Vec<_>>(),
        ["sub/inner.nfgraph"]
    );
    let outer = project.read("outer.nfgraph");
    let error = "[save error]: Cannot save sub/inner.nfgraph, changed in storage";
    assert_eq!(save(&mut w), Err(error.to_owned()));
    // Also not the other files.
    assert_eq!(project.read("outer.nfgraph"), outer);
    assert_eq!(w.unsaved().count(), 3);

    fs::remove_file(project.path("sub/inner.nfgraph")).expect("file exists");
    assert_eq!(save(&mut w), Err(error.to_owned()));

    // A file in the place of a new one.
    let project = Project::new("conflict-new");
    let mut w = project.open();
    apply(&mut w, Origin::User, SUBSYSTEM).expect("block can move");
    fs::create_dir_all(project.path("deep/er")).expect("directory is new");
    fs::write(project.path("deep/er/new.nfgraph"), "mine").expect("file is new");
    let error = "[save error]: Cannot save deep/er/new.nfgraph, changed in storage";
    assert_eq!(save(&mut w), Err(error.to_owned()));
    assert_eq!(project.read("deep/er/new.nfgraph"), "mine");
}

#[test]
fn reload_is_a_step() {
    let project = Project::new("reload");
    let mut w = project.open();
    let first = project.read("sub/inner.nfgraph");
    apply(&mut w, Origin::User, DOC).expect("graph exists");
    project.edit("sub/inner.nfgraph", "Inner", "Other");
    let applied = w.reload().expect("files are readable");
    assert_eq!(applied.files.len(), 1);
    assert_eq!(w.unsaved().count(), 0);
    let read = |w: &Disk| {
        let view = w.view(Origin::User).expect("access is on");
        let bytes = view.read("sub/inner.nfgraph").expect("file is an input");
        String::from_utf8_lossy(bytes).into_owned()
    };
    assert_eq!(read(&w), project.read("sub/inner.nfgraph"));
    let step = w.undo_steps().next().expect("reload is a step");
    assert_eq!(
        (step.label(), step.origin(), step.files().count()),
        ("Reload", Origin::User, 1)
    );
    w.undo(Origin::User).expect("step can be undone");
    assert!(read(&w).contains("doc \"New\""));
    w.undo(Origin::User).expect("step can be undone");
    assert_eq!(read(&w), first);
    // The text before the reload is now an unsaved change.
    assert_eq!(save(&mut w), Ok(vec!["sub/inner.nfgraph".to_owned()]));
    assert_eq!(project.read("sub/inner.nfgraph"), first);

    assert!(w.reload().expect("files are readable").files.is_empty());
    // A project with an error stays open, and its texts can come back.
    project.edit("sub/inner.nfgraph", "schedule run", "schedule");
    w.reload().expect("files are readable");
    assert!(w.loaded().is_none());
    assert!(w.compile().is_err());
    assert_eq!(w.diagnostics().len(), 1);
    w.undo(Origin::User).expect("step can be undone");
    assert!(w.loaded().is_some());
    fs::remove_file(project.path(flat::NAME)).expect("file exists");
    let error = w.reload().map_err(|error| error.to_string());
    assert_eq!(
        error,
        Err("[io error]: Missing file flat.nfproj".to_owned())
    );
}

#[test]
fn storage_errors_are_reported() {
    let project = Project::new("errors");
    let open = |name: &str| {
        let workspace = Workspace::open(Directory(project.path("")), name);
        workspace.map(|_| ()).map_err(|error| error.to_string())
    };
    assert_eq!(
        open("none.nfproj"),
        Err("[io error]: Missing file none.nfproj".to_owned())
    );
    let invalid = "[io error]: Invalid project file name sub/inner.nfgraph".to_owned();
    assert_eq!(open("sub/inner.nfgraph"), Err(invalid));
    fs::create_dir(project.path("dir.nfproj")).expect("directory is new");
    assert_eq!(
        open("dir.nfproj"),
        Err("[io error]: Missing file dir.nfproj".to_owned())
    );

    let mut w = project.open();
    apply(&mut w, Origin::User, SUBSYSTEM).expect("block can move");
    // A file in the place of a directory.
    fs::write(project.path("deep"), "").expect("file is new");
    let error = save(&mut w).expect_err("directory cannot be created");
    assert!(
        error.starts_with("[io error]: Cannot write deep/er/new.nfgraph, ")
            || error == "[io error]: Cannot read deep/er/new.nfgraph",
        "{error}"
    );
    assert_eq!(w.unsaved().count(), 4);
    fs::remove_file(project.path("deep")).expect("file exists");
    assert_eq!(save(&mut w).map(|files| files.len()), Ok(4));
}

#[test]
fn links_give_no_access() {
    let read = "[access error]: Cannot change outer.nfgraph, level read";
    let edit = r#"{"op": "set_graph_doc", "in": "outer.nfgraph", "doc": "New"}"#;
    // The project names a link to a file with a lower level.
    let project = Project::new("links");
    fs::rename(
        project.path("outer.nfgraph"),
        project.path("sub/real.nfgraph"),
    )
    .expect("file exists");
    symlink("sub/real.nfgraph", project.path("outer.nfgraph")).expect("link is new");
    let mut w = project.open_for_ai("ai default=edit { level \"sub/real.nfgraph\" read; }");
    assert_eq!(apply(&mut w, Origin::Ai, edit), Err(read.to_owned()));
    let mut w = project.open();
    apply(&mut w, Origin::User, edit).expect("user may edit");
    assert_eq!(save(&mut w), Ok(vec!["outer.nfgraph".to_owned()]));
    let link = fs::symlink_metadata(project.path("outer.nfgraph")).expect("link exists");
    assert!(link.is_symlink());
    assert!(project.read("sub/real.nfgraph").contains("doc \"New\""));

    // The level names a link to the file.
    let project = Project::new("links-level");
    symlink("..", project.path("sub/up")).expect("link is new");
    let mut w = project.open_for_ai("ai default=edit { level \"sub/up/outer.nfgraph\" read; }");
    assert_eq!(apply(&mut w, Origin::Ai, edit), Err(read.to_owned()));

    // A new file, through a link to a directory outside of the project.
    let project = Project::new("links-out");
    fs::create_dir(project.0.join("out")).expect("directory is new");
    symlink("../out", project.path("deep")).expect("link is new");
    let mut w = project.open_for_ai("ai default=edit");
    let error = "[access error]: Cannot create deep/er/new.nfgraph, outside of project directory";
    assert_eq!(apply(&mut w, Origin::Ai, SUBSYSTEM), Err(error.to_owned()));

    // A link that leads nowhere can lead anywhere.
    let project = Project::new("links-dangling");
    symlink("nowhere", project.path("deep")).expect("link is new");
    let mut w = project.open_for_ai("ai default=edit");
    let error = "[access error]: Cannot change deep/er/new.nfgraph, path unresolved";
    assert_eq!(apply(&mut w, Origin::Ai, SUBSYSTEM), Err(error.to_owned()));

    let error = "[edit error]: Cannot resolve deep/er/new.nfgraph";
    assert_eq!(
        apply(&mut w, Origin::User, SUBSYSTEM),
        Err(error.to_owned())
    );

    // A link that appears between the edit and the save.
    let project = Project::new("links-late");
    fs::create_dir(project.0.join("out")).expect("directory is new");
    let mut w = project.open_for_ai("ai default=edit");
    apply(&mut w, Origin::Ai, SUBSYSTEM).expect("level is edit");
    symlink("../out", project.path("deep")).expect("link is new");
    let error = w.save(Origin::Ai).map_err(|error| error.to_string());
    let expected =
        "[access error]: Cannot create deep/er/new.nfgraph, outside of project directory";
    assert_eq!(error, Err(expected.to_owned()));

    // Two paths of one file.
    let project = Project::new("links-twice");
    symlink("outer.nfgraph", project.path("twin.nfgraph")).expect("link is new");
    project.edit(
        flat::NAME,
        "graph outer",
        "graph twin \"twin.nfgraph\"\ngraph outer",
    );
    let error = "[edit error]: Cannot edit project, outer.nfgraph and twin.nfgraph name one file";
    assert_eq!(
        apply(&mut project.open(), Origin::User, edit),
        Err(error.to_owned())
    );
}

/// The file of a level is a link to nothing by now, so the level can cover any file. The
/// step of the client, its save and a new edit are refused, and it still reads.
#[test]
fn a_level_that_cannot_be_resolved_allows_no_change() {
    let project = Project::new("links-level-gone");
    let mut w = project.open_for_ai("ai default=edit { level \"a.nfvars\" read; }");
    let edit = r#"{"op": "set_graph_doc", "in": "outer.nfgraph", "doc": "New"}"#;
    apply(&mut w, Origin::Ai, edit).expect("level is edit");
    let before = project.read("outer.nfgraph");
    fs::remove_file(project.path("a.nfvars")).expect("file exists");
    symlink("nowhere", project.path("a.nfvars")).expect("link is new");
    let unknown = "[access error]: Cannot change project, levels unknown";
    let undone = w.undo(Origin::Ai).map(drop);
    let saved = w.save(Origin::Ai).map(drop);
    for result in [undone, saved] {
        assert_eq!(result.map_err(|e| e.to_string()), Err(unknown.to_owned()));
    }
    let other = edit.replace("New", "Newer");
    assert_eq!(apply(&mut w, Origin::Ai, &other), Err(unknown.to_owned()));
    assert_eq!(project.read("outer.nfgraph"), before);
    let view = w.view(Origin::Ai).expect("access is on");
    assert!(view.read("outer.nfgraph").is_ok());
    assert!(view.files().iter().all(|file| file.access == Access::Read));
    w.undo(Origin::User).expect("user may undo");
}

/// The library is the one of the last load, until a reload.
#[test]
fn foreign_files_change_with_a_reload_only() {
    let mut files = projects::project("bench-lib");
    let name = "bench-lib.nfproj";
    let graph = "lib/nf-wave/lowpass1.nfgraph";
    let old = files[graph].clone();
    let mut w = support::open(&files, name);
    projects::edit(
        &mut files,
        graph,
        "nodeflight-graph version=1",
        "nodeflight-graph version=1\n",
    );
    let read = |w: &support::Memory| {
        w.view(Origin::User)
            .expect("access is on")
            .read(graph)
            .map(<[u8]>::to_vec)
    };
    support::apply(
        &mut w,
        Origin::User,
        r#"{"op": "set_graph_doc", "in": "system.nfgraph", "doc": "x"}"#,
    )
    .expect("graph is an own file");
    assert_eq!(read(&w), Ok(old.clone()));
    w.undo(Origin::User).expect("step can be undone");
    assert_eq!(read(&w), Ok(old));
    let mut w = support::open(&files, name);
    assert_eq!(read(&w), Ok(files[graph].clone()));
    assert_eq!(w.reload().map(|applied| applied.files), Ok(vec![]));
}

#[test]
fn a_new_batch_drops_the_undone_steps() {
    let mut w = support::open(&levels(), flat::NAME);
    let edit = |w: &mut support::Memory, doc: &str| {
        let json = format!(r#"{{"op": "set_graph_doc", "in": "inner", "doc": "{doc}"}}"#);
        support::apply(w, Origin::User, &json).expect("graph exists")
    };
    edit(&mut w, "one");
    w.undo(Origin::User).expect("step can be undone");
    assert_eq!(w.redo_steps().count(), 1);
    edit(&mut w, "two");
    assert_eq!(w.redo_steps().count(), 0);
    // A batch without effect is no step.
    assert!(edit(&mut w, "two").is_empty());
    assert_eq!(w.undo_steps().count(), 1);
    w.undo(Origin::User).expect("step can be undone");
    assert!(edit(&mut w, "two").len() == 1 && w.redo_steps().count() == 0);
}
