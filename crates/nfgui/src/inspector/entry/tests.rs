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

//! Edits from a picture whose files have changed. The window ends an entry before it
//! loads another catalog, so its tests do not get here.

use nf_app::{Basis, Origin, Workspace};
use nf_diagram::Picture;
use nf_layout::Annotations;

use super::Target;
use common::flat;
use common::projects::Files;

#[path = "../../../../nf-core/tests/common/mod.rs"]
mod common;

const TOP: &str = "top.nfgraph";
const MODULE: &str = "catalog/modules/turn.nfmod";

const TURN: &str = r#"nodeflight-modules version=2
module turn {
    doc "Rotation."
    arg s kind=scheduler dir=in { doc "S."; }
    arg top kind=const type=float quantity="angle/time" unit="rpm" { doc "Top."; }
    arg count kind=const type=int quantity="1" { doc "Count."; }
    output out type=float quantity="angle/time" { doc "Out."; }
}
"#;

const GRAPH: &str = r#"nodeflight-graph version=1
schedule fast priority=4
block clock module=clock { at 0 0; arg s=fast f=1000.0; }
block one module=turn { at 300 0; arg s=fast top=1 count=1; }
"#;

fn open(module: &str) -> Workspace<Files> {
    let mut files = flat::edited(&[]);
    files.insert(TOP.to_owned(), GRAPH.into());
    files.insert(MODULE.to_owned(), module.into());
    Workspace::open(files, flat::NAME).expect("project opens")
}

#[test]
fn a_number_of_an_argument_belongs_to_the_description() {
    let snapshot = open(TURN).snapshot().expect("project loads");
    let picture = Picture::new(&snapshot, TOP, &Annotations::default());
    let picture = picture.expect("graph exists");
    for argument in ["top", "count"] {
        let target = Target::Argument {
            block: "one".to_owned(),
            argument: argument.to_owned(),
        };
        let edit = target.edit(&picture, "60").expect("text is valid");
        let edit = edit.expect("value is another");
        let apply = |module: &str| {
            let basis = Basis::Complete(&edit.revisions);
            let mut workspace = open(module);
            workspace.apply_from(Origin::User, &edit.label, &edit.commands, basis)
        };
        assert!(apply(TURN).is_ok(), "{argument}");
        let error = apply(&TURN.replace("rpm", "Hz")).expect_err("description is another");
        assert_eq!(
            error.into_error().to_string(),
            format!("[conflict error]: Changed file {MODULE}, read it again")
        );
    }
}
