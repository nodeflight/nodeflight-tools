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

//! Names in the `show` node of a block.

mod common;

use common::flat::{build, report};
use common::nested::project;
use common::projects::{Files, edit};

/// Block of a module with every kind of argument, and two instances of a graph
/// whose param and inport have the same name. `SHOW` stands for a `show` node.
const TOP: &str = "param gain type=float quantity=\"1\" default=2
block time module=elapsed { at 0 0; arg s=fast; SHOW0 }
block every module=every { at 0 0; arg count=3; SHOW1 }
block a graph=part { at 0 0; arg s=fast; SHOW2 param k from=gain; input in from=\"time.t\"; input k from=\"every.high\"; }
block b graph=part { at 0 0; arg s=fast; SHOW3 input in from=\"time.t\"; input k from=\"every.high\"; }
";
const PART: &str = "schedule s
param k type=float quantity=\"1\" default=1
inport in { at 0 0; }
inport k { at 0 0; }
block out module=gain { at 0 0; arg s=s; input in from=in; input k param=k; }
block on module=every { at 0 0; arg count=1; input on from=k; }
";

fn files(shown: [&str; 4]) -> Files {
    let mut top = TOP.to_owned();
    for (index, names) in shown.iter().enumerate() {
        let node = if names.is_empty() {
            String::new()
        } else {
            format!("show {names};")
        };
        top = top.replace(&format!("SHOW{index}"), &node);
    }
    project(&top, &[("part", PART)])
}

#[test]
fn shown_names_do_not_change_the_netlist() {
    let netlists = |files: &Files| {
        let compiled = build(files).expect("project is valid");
        let netlists = compiled.files.into_iter();
        let netlists = netlists.filter(|file| file.name.ends_with(".nfnet"));
        netlists
            .map(|file| (file.name, file.bytes))
            .collect::<Vec<_>>()
    };
    let plain = netlists(&files([""; 4]));
    assert!(!plain.is_empty());
    let shown = files(["", "real count flag free on", "in k", "k none"]);
    assert_eq!(netlists(&shown), plain);
}

/// A schedule has a mark of its own, so its name is of no use here.
#[test]
fn a_name_that_the_block_does_not_have_is_an_info() {
    let (_, found) = report(&files(["s t", "on nothing real", "in s k", "k out"]));
    let info = |place: &str, name: &str, block: &str| {
        format!("top.nfgraph:{place}: info: [show info]: Unused {name} in show of {block}")
    };
    assert_eq!(
        found,
        [
            info("7:54", "s", "time"),
            info("7:56", "t", "time"),
            info("8:57", "nothing", "every"),
            info("9:50", "s", "a"),
            info("10:49", "out", "b"),
        ]
    );
}

#[test]
fn names_of_an_unknown_module_or_graph_give_no_info() {
    let mut files = files(["x", "", "y", ""]);
    edit(&mut files, "top.nfgraph", "module=elapsed", "module=none");
    edit(&mut files, "top.nfgraph", "a graph=part", "a graph=other");
    let (_, found) = report(&files);
    assert!(!found.is_empty());
    assert!(!found.iter().any(|line| line.contains("show")), "{found:?}");
}
