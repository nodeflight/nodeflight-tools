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

//! Plot of signals that the user chooses in a graph.

mod support;

use egui_kittest::kittest::Queryable;
use support::{Editor, PROJECT, Place, TOP};

const EMPTY: &str = "No signals to plot. The menu of a wire has the entry Plot signal";
const SINE: &str = "gen/add.out";
const PHASE: &str = "gen/ph.out";

fn plot(editor: &mut Editor, port: &str) {
    editor.choose(editor.center(port), "Plot signal");
}

fn open(place: &Place) -> Editor {
    let mut editor = place.open();
    editor.settle();
    editor
}

/// Opens an editor with a signal of the top graph and one of an instance in the plot.
fn with_two(place: &Place) -> Editor {
    let mut editor = open(place);
    plot(&mut editor, "gen: out");
    editor.double_click("gen");
    editor.settle();
    plot(&mut editor, "ph: out");
    editor
}

#[test]
fn a_signal_has_the_name_of_its_source_and_a_unit() {
    let place = Place::new();
    let mut editor = open(&place);
    editor.click("Plot");
    assert!(editor.has(EMPTY));
    drop(editor);
    let mut editor = with_two(&place);
    // The entry has brought the panel to the front.
    assert!(!editor.has(EMPTY));
    assert!(editor.has(SINE) && editor.has(PHASE));
    assert!(editor.has("Row 1") && editor.has("Row 2, rad"));
    // The outport is the same signal as the output behind it.
    plot(&mut editor, "add: out");
    assert_eq!(editor.harness.query_all_by_label(SINE).count(), 1);
    assert!(!editor.has_part("Unsaved") && !editor.is_enabled("Undo"));
}

#[test]
fn the_signals_stay_with_the_project() {
    let place = Place::new();
    drop(with_two(&place));
    let mut editor = open(&place);
    editor.click("Plot");
    assert!(editor.has(SINE) && editor.has("Row 2, rad"));
    editor.press(&format!("Remove {SINE}"));
    editor.settle();
    drop(editor);

    let mut editor = open(&place);
    editor.click("Plot");
    assert!(!editor.has(SINE) && editor.has("Row 1, rad"));
    drop(editor);
    // Another project has a plot of its own.
    let other = Place::new();
    let mut editor = Place::start_in(place.state.path(), Some(&other.path(PROJECT)));
    editor.settle();
    editor.click("Plot");
    assert!(editor.has(EMPTY));
}

#[test]
fn a_signal_that_the_project_has_no_longer_goes_with_the_next_run() {
    let place = Place::new();
    drop(with_two(&place));
    place.edit(TOP, "block gen graph", "block wave graph");
    for _ in 0..2 {
        place.edit(TOP, "from=\"gen.out\"", "from=\"wave.out\"");
    }
    let mut editor = open(&place);
    editor.click("Plot");
    assert!(editor.has(EMPTY));
}

#[test]
fn a_graph_with_two_instances_gives_no_signal() {
    let place = Place::new();
    let second = "block lp2 graph=\"wave/lowpass1\" {\n    at 240 300\n    arg loop=fast\n    \
                  input in from=\"gen.out\"\n}\nblock sine ";
    place.edit(TOP, "block sine ", second);
    let mut editor = open(&place);
    editor.click("Graph wave/lowpass1");
    editor.settle();
    plot(&mut editor, "int: out");
    assert!(editor.has_part("[plot error]: Cannot plot int.out\nSeveral instances of the graph"));
    editor.click("Plot");
    assert!(editor.has(EMPTY));
}
