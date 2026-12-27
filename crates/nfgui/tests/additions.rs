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

//! Marks of blocks of modules with a warning.

mod support;

use eframe::egui::vec2;
use egui_kittest::kittest::{NodeT, Queryable};
use support::common::{arming, flat};
use support::{Editor, Place};

const TOP: &str = "top.nfgraph";
const WARNING: &str = "Permit without an arming sequence";

const PART: &str = "schedule run
block always module=arming_always { at 0 0; arg schedule=run; }
block again module=arming_always { at 0 100; arg schedule=run; }
";
const OUTER: &str = "schedule run
block in graph=part { at 0 0; arg run=run; }
";
/// Blocks that the project has before a test.
const BLOCKS: &str = "block own module=arming_always { at 0 400; arg schedule=fast; }
block m module=motor { at 200 400; arg schedule=fast; input armed from=\"own.out\"; }
block inside graph=part { at 400 400; arg run=fast; }
";

fn place() -> Place {
    let graphs = [("part", PART), ("outer", OUTER)];
    Place::with(&arming::project(
        &format!("{}{BLOCKS}", arming::GATE),
        &graphs,
    ))
}

fn open(place: &Place) -> Editor {
    place.start(Some(&place.path(flat::NAME)))
}

fn show_catalog(editor: &mut Editor, search: &str) {
    let gate = editor.center("gate");
    editor.choose(gate + vec2(0.0, 80.0), "Add block from catalog");
    editor.steps(5);
    editor.click("Search catalog");
    editor.write(search);
}

#[test]
fn dangerous_blocks_have_marks() {
    let place = place();
    let mut editor = open(&place);
    assert!(editor.has("permit to arm") && editor.has("dangerous block"));
    show_catalog(&mut editor, "");
    // The class counts without a warning, and a warning without the class does not.
    for name in ["Block experiment, dangerous", "Block notice", "Block motor"] {
        editor.reveal(name);
    }
    editor.reveal("Block arming_always, dangerous");
    editor.pointer(editor.center("Block arming_always, dangerous"));
    editor.wait(1.0);
    assert!(editor.has_part(WARNING));
    editor.select("inside");
    // The inspector names the blocks in the instance.
    assert!(editor.has_part("always (arming_always): Permit without"));
    editor.pointer(editor.center("inside") + vec2(0.0, 3.0));
    editor.wait(1.0);
    let mut found = editor
        .harness
        .get_all_by_label_contains("inside: graph part");
    assert!(found.any(|node| {
        let label = node.accesskit_node().label().unwrap_or_default();
        label.starts_with("again (arming_always): Permit")
    }));
    drop(found);
    editor.select("gate");
    assert!(!editor.has_part("always (arming_always)"));
}

/// As for every wire between other types, the port is no target.
#[test]
fn a_bool_does_not_go_to_an_input_for_a_permit() {
    let place = place();
    let wire = "; input armed from=\"own.out\"; }";
    place.edit(TOP, wire, "; }");
    let mut editor = open(&place);
    let (start, end) = (editor.center("switch: high"), editor.center("m: armed"));
    editor.drag_at(start, end);
    assert!(!editor.is_enabled("Undo") && !editor.has("Dismiss"));
    let start = editor.center("gate: out");
    editor.drag_at(start, end);
    assert!(editor.is_enabled("Undo"));
    editor.undo();
    // Other commands can make the wire, and the panel Problems names the way out.
    editor.apply(
        r#"[{"op": "connect", "in": "top.nfgraph", "block": "m", "input": "armed", "from": "switch.high"}]"#,
    );
    editor.settle();
    assert!(editor.has_part("arming_gate"));
}
