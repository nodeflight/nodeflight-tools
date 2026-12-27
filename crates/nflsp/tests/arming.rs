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

//! Permits, classes and warnings of modules in every kind of file.

mod common;

use common::core::arming::{GATE, project};
use common::{add, cursor, opened, snapshot};
use nflsp::language::complete::complete;
use nflsp::language::diagnostics::check;
use nflsp::language::hover::hover;
use nflsp::language::outline::outline;
use nflsp::language::storage::Memory;

const TOP: &str = "/w/top.nfgraph";
const STAGE: &str = "/w/s.nfnet";

fn memory() -> Memory {
    let top = format!(
        "{GATE}block force module=arming_from_bool {{ at 0 0; arg schedule=fast; input in from=\"switch.high\"; }}\n"
    );
    let mut memory = Memory::new();
    add(&mut memory, "/w", project(&top, &[]));
    let stage = "begin s 0.1\nsch fast 1\nmod c clock fast 1000\nmod f arming_always fast\nmod t arming_to_bool fast f.out\nend s\n";
    memory.insert(STAGE.to_owned(), stage.into());
    memory
}

#[test]
fn a_hover_starts_with_the_warning() {
    let memory = memory();
    let state = snapshot(&memory);
    let text = |path: &str, pattern: &str| {
        let hover = hover(&state, path, cursor(&memory, path, pattern));
        hover
            .unwrap_or_else(|| panic!("no hover at {pattern}"))
            .text
    };
    let found = text(TOP, "module=arming_from|_bool");
    let start = "**Warning:** Permit in one step, without an arming sequence: a switch that is on when the netlist is loaded or the receiver connects can start motors and other outputs at once.\n\n**module** `arming_from_bool`";
    assert!(found.starts_with(start), "{found}");
    assert!(found.contains("class dangerous"), "{found}");
    assert!(found.contains("output `out`: arming"), "{found}");
    let found = text(TOP, "module=arming|_gate");
    assert!(found.starts_with("**module** `arming_gate`"), "{found}");
    let found = text(STAGE, "arming|_always");
    let start = "**Warning:** Permit without an arming sequence: motors and other outputs can start as soon as the netlist is loaded.\n\n";
    assert!(found.starts_with(start), "{found}");
}

#[test]
fn a_completion_of_a_module_starts_with_the_warning() {
    let memory = memory();
    for (path, from, to) in [
        (TOP, "module=arming_from_bool", "module=|"),
        (STAGE, "mod t arming_to_bool fast f.out", "mod t |"),
    ] {
        let (state, cursor) = opened(&memory, path, from, to);
        let items = complete(&state, path, cursor);
        let item = items.iter().find(|item| item.label == "arming_always");
        let text = &item.expect("module is suggested").documentation;
        assert_eq!(
            text,
            "**Warning:** Permit without an arming sequence: motors and other outputs can start as soon as the netlist is loaded.\n\nGrants the permit at all times.",
        );
    }
}

#[test]
fn an_input_is_offered_sources_of_its_type() {
    let memory = memory();
    let (state, cursor) = opened(
        &memory,
        STAGE,
        "mod t arming_to_bool fast f.out",
        "var go bool true\nmod t arming_to_bool fast |",
    );
    let items = complete(&state, STAGE, cursor);
    let labels: Vec<_> = items.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(labels, ["f.out"]);
}

#[test]
fn a_warning_is_a_finding() {
    let memory = memory();
    let lines = |own: &str| -> Vec<String> {
        let (state, _) = opened(&memory, own, "", "");
        let found = check(&state).into_iter().filter(|(path, _)| path == own);
        let found = found.flat_map(|(_, found)| found);
        found.map(|finding| finding.headline).collect()
    };
    assert_eq!(
        lines(TOP),
        [
            "force uses arming_from_bool: Permit in one step, without an arming sequence: a switch that is on when the netlist is loaded or the receiver connects can start motors and other outputs at once."
        ]
    );
    assert_eq!(
        lines(STAGE),
        [
            "f uses arming_always: Permit without an arming sequence: motors and other outputs can start as soon as the netlist is loaded."
        ]
    );
}

#[test]
fn the_outline_of_a_module_lists_its_ports() {
    let memory = memory();
    let state = snapshot(&memory);
    let document = state.document("/w/catalog/modules/arming.nfmod");
    let found = outline(&document.expect("file exists"));
    let always = found.iter().find(|item| item.name == "arming_always");
    let names = always.expect("module is listed").items.iter();
    let names: Vec<_> = names.map(|item| item.name.as_str()).collect();
    assert_eq!(names, ["schedule", "out"]);
}
