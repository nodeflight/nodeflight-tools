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

//! Small projects in memory, for the tests with and without a window.

// Every test binary compiles the module and uses a part of it.
#![allow(dead_code)]

#[path = "../../../nf-core/tests/common/mod.rs"]
pub mod common;

use std::sync::Arc;

use common::arming;
use common::flat;
use common::lists;
use common::nested::Nested;
use common::projects::Files;
use common::symbols;
use nf_app::{Basis, Origin, Workspace};
use nf_diagram::{Edit, Picture};
use nf_layout::Annotations;

/// Project path of the graph under test.
pub const PATH: &str = "g.nfgraph";

/// Graph with two schedules, for instances.
const TWO: &str = "schedule x\nschedule y\n";

pub type Memory = Workspace<Files>;

/// Opens a project that has a graph with these nodes at [`PATH`], beside the graph
/// `two`.
pub fn open(nodes: &str) -> Memory {
    open_files(files(nodes))
}

/// Opens the same project with symbols of the modules `gain` and `sum`.
pub fn open_with_symbols(nodes: &str) -> Memory {
    let mut files = files(nodes);
    let symbols = symbols::files();
    for path in [symbols::MODULES, symbols::PATH] {
        files.insert(path.to_owned(), symbols[path].clone());
    }
    open_files(files)
}

/// Opens the same project with the modules and symbols of `logic.nfmod` of the firmware.
pub fn open_with_gates(nodes: &str) -> Memory {
    let mut files = files(nodes);
    for (name, content) in [
        (
            "logic.nfmod",
            include_str!("../../../../tests/fixtures/sim/catalog/modules/logic.nfmod"),
        ),
        (
            "logic.nfsym",
            include_str!("../../../../tests/fixtures/sim/catalog/modules/logic.nfsym"),
        ),
    ] {
        files.insert(format!("catalog/modules/{name}"), content.into());
    }
    open_files(files)
}

/// Opens the same project with the modules around a permit.
pub fn open_with_arming(nodes: &str) -> Memory {
    let mut files = files(nodes);
    files.insert(arming::PATH.to_owned(), arming::MODULES.into());
    open_files(files)
}

/// Opens the same project with modules that have a list of inputs.
pub fn open_with_lists(nodes: &str) -> Memory {
    let mut files = files(nodes);
    files.insert(lists::PATH.to_owned(), lists::MODULES.into());
    open_files(files)
}

/// Opens the same project with an inport of the name `name` in the graph `two`.
pub fn open_with_inport(nodes: &str, name: &str) -> Memory {
    let mut files = files(nodes);
    let inport = format!("inport {name} quantity=\"x\" {{\n    at 0 0\n}}\n");
    let two = files.get_mut("two.nfgraph").expect("project has the graph");
    two.extend(inport.into_bytes());
    open_files(files)
}

fn files(nodes: &str) -> Files {
    let project = Nested {
        lists: "graph g \"g.nfgraph\"\ngraph two \"two.nfgraph\"",
        stages: "",
        top: "",
        files: &[(PATH, nodes), ("two.nfgraph", TWO)],
    };
    project.files()
}

fn open_files(files: Files) -> Memory {
    let workspace = Workspace::open(files, flat::NAME).expect("project opens");
    assert_eq!(workspace.load_errors(), []);
    workspace
}

/// Draws the graph under test.
pub fn draw(workspace: &Memory) -> Arc<Picture> {
    let project = workspace.snapshot().expect("project loads");
    let picture = Picture::new(&project, PATH, &Annotations::default());
    Arc::new(picture.expect("graph exists"))
}

pub fn text(workspace: &Memory) -> String {
    let bytes = workspace
        .view(Origin::User)
        .expect("access is on")
        .read(PATH);
    String::from_utf8(bytes.expect("file exists").to_vec()).expect("file is UTF-8")
}

/// Applies an edit and returns the changed lines, `-` before a removed and `+`
/// before a new one. Checks that one undo brings the bytes back.
pub fn apply(workspace: &mut Memory, edit: &Edit) -> Result<Vec<String>, nf_app::Error> {
    let before = text(workspace);
    let basis = Basis::Complete(&edit.revisions);
    workspace
        .apply_from(Origin::User, &edit.label, &edit.commands, basis)
        .map_err(nf_app::BatchError::into_error)?;
    let after = text(workspace);
    workspace.undo(Origin::User).expect("step exists");
    assert_eq!(text(workspace), before);
    workspace.redo(Origin::User).expect("step exists");
    Ok(changes(&before, &after))
}

fn changes(before: &str, after: &str) -> Vec<String> {
    let (old, new): (Vec<_>, Vec<_>) = (before.lines().collect(), after.lines().collect());
    // Lengths of the common subsequences of the ends of both texts.
    let mut common = vec![vec![0_usize; new.len() + 1]; old.len() + 1];
    for (i, a) in old.iter().enumerate().rev() {
        for (j, b) in new.iter().enumerate().rev() {
            common[i][j] = if a == b {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut lines = Vec::new();
    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && old[i] == new[j] {
            (i, j) = (i + 1, j + 1);
        } else if j == new.len() || i < old.len() && common[i + 1][j] >= common[i][j + 1] {
            lines.push(format!("-{}", old[i].trim()));
            i += 1;
        } else {
            lines.push(format!("+{}", new[j].trim()));
            j += 1;
        }
    }
    lines
}
