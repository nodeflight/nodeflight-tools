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

//! Outputs whose quantity is that of what they feed, on the catalog of the
//! project `free` of the fixtures.

mod common;

use std::fs;

use common::projects::{Files, edit, load, texts};
use nf_core::compile::{compile, computed};

const NAME: &str = "free.nfproj";

const HEAD: &str = "nodeflight-graph version=1
schedule fast priority=1
block clock module=clock { at 0 0; arg schedule=fast frequency=10; }
";

/// Returns the project of the fixtures.
fn fixture() -> Files {
    let root = common::root().join("free");
    let mut files = Files::new();
    for directory in [
        "",
        "catalog/",
        "catalog/hw/",
        "catalog/int/",
        "catalog/modules/",
    ] {
        for entry in fs::read_dir(root.join(directory)).expect("directory is readable") {
            let path = entry.expect("entry is readable").path();
            if path.is_file() {
                let name = path.strip_prefix(&root).expect("path is below the root");
                let name = name.to_str().expect("path is UTF-8").to_owned();
                files.insert(name, fs::read(&path).expect("fixture is readable"));
            }
        }
    }
    files
}

/// Returns a block on the schedule `on`.
fn block(name: &str, module: &str, on: &str, inputs: &[(&str, &str)]) -> String {
    let argument = if module == "feed" { " name=a" } else { "" };
    let inputs = inputs.iter();
    let inputs = inputs.map(|(input, from)| format!("input {input} from=\"{from}\"; "));
    let inputs: String = inputs.collect();
    format!("block {name} module={module} {{ at 0 0; arg schedule={on}{argument}; {inputs}}}\n")
}

/// Block with its module and its inputs, each with its source.
type Block<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

fn graph(on: &str, blocks: &[Block<'_>]) -> String {
    let blocks = blocks.iter();
    let blocks = blocks.map(|(name, module, inputs)| block(name, module, on, inputs));
    blocks.collect()
}

/// Returns the project with another top graph, and with a graph `inner` whose
/// schedule is `run`.
fn project(top: &str, inner: &str) -> Files {
    let mut files = fixture();
    let top = format!("{HEAD}{top}");
    files.insert("top.nfgraph".to_owned(), top.into_bytes());
    let inner = format!("nodeflight-graph version=1\nschedule run\n{inner}");
    files.insert("inner.nfgraph".to_owned(), inner.into_bytes());
    let list = "graph inner \"inner.nfgraph\"\ntop ";
    edit(&mut files, NAME, "top ", list);
    files
}

/// Returns the errors as `<file>: <headline>`.
fn errors(files: &Files) -> Vec<String> {
    let project = load(files, NAME).expect("project loads");
    let errors = compile(&project).err().unwrap_or_default();
    let lines = texts(&errors).into_iter().map(|line| {
        let (place, headline) = line.split_once(" error: ").expect("line has an error");
        let file = place.split(':').next().expect("place has a file");
        format!("{file}: {headline}")
    });
    lines.collect()
}

/// Returns the known quantities of the inputs.
fn quantities(files: &Files) -> Vec<String> {
    let project = load(files, NAME).expect("project loads");
    let found = computed(&project).quantities;
    let lines = found
        .iter()
        .map(|((block, input), quantity)| format!("{block}.{input} {quantity}"));
    lines.collect()
}

fn check(blocks: &[Block<'_>], expected: &[&str]) {
    let files = project(&graph("fast", blocks), "");
    let expected = expected.iter();
    let expected = expected.map(|line| format!("top.nfgraph: [quantity error]: {line}"));
    let expected: Vec<_> = expected.collect();
    assert_eq!(errors(&files), expected, "{blocks:?}");
}

#[test]
fn an_output_takes_the_quantity_of_what_it_feeds() {
    let files = fixture();
    assert_eq!(errors(&files), [""; 0]);
    // The quantity of `view`, which reads any, stays open.
    assert_eq!(
        quantities(&files),
        [
            "motor.angle angle",
            "pause.time time",
            "speed.in angle/time"
        ]
    );
}

#[test]
fn only_inputs_of_any_quantity_leave_it_open() {
    let blocks: &[Block<'_>] = &[
        ("f", "feed", &[]),
        ("s", "sum", &[("a", "f.out")]),
        ("v", "show", &[("in", "s.out")]),
        ("w", "show", &[("in", "f.out")]),
    ];
    let files = project(&graph("fast", blocks), "");
    assert_eq!(errors(&files), [""; 0]);
    assert_eq!(quantities(&files), [""; 0]);
}

#[test]
fn inputs_of_different_quantities_are_an_error_at_the_second_wire() {
    check(
        &[
            ("a", "wait", &[("time", "f.out")]),
            ("b", "turn", &[("angle", "f.out")]),
            ("f", "feed", &[]),
        ],
        &["Expected angle for angle, found time of f.out, given by a.time"],
    );
    // The place is the wire, and the order that of the names.
    let blocks: &[Block<'_>] = &[
        ("f", "feed", &[]),
        ("z", "wait", &[("time", "f.out")]),
        ("b", "turn", &[("angle", "f.out")]),
    ];
    let files = project(&graph("fast", blocks), "");
    let project = load(&files, NAME).expect("project loads");
    let found = compile(&project).expect_err("quantities differ");
    assert_eq!(
        texts(&found),
        [
            "top.nfgraph:5:61: error: [quantity error]: Expected time for time, found angle of f.out, given by b.angle"
        ]
    );
}

#[test]
fn the_error_names_the_input_that_has_a_quantity_of_its_own() {
    // `a` reads any quantity.
    check(
        &[
            ("a", "show", &[("in", "f.out")]),
            ("b", "wait", &[("time", "f.out")]),
            ("c", "turn", &[("angle", "f.out")]),
            ("f", "feed", &[]),
        ],
        &["Expected angle for angle, found time of f.out, given by b.time"],
    );
    // The other term gives the sum its quantity.
    let sums: &[Block<'_>] = &[
        ("a", "wait", &[("time", "g.out")]),
        ("b", "sum", &[("a", "f.out"), ("b", "g.out")]),
        ("f", "feed", &[]),
        ("g", "feed", &[]),
    ];
    check(sums, &[]);
    check(
        &[sums, &[("h", "turn", &[("angle", "f.out")])]].concat(),
        &["Expected angle for angle, found time of f.out, given by b.a"],
    );
    // The second input has its quantity from another wire too.
    check(
        &[
            ("a", "sum", &[("a", "g.out"), ("b", "f.out")]),
            ("b", "turn", &[("angle", "g.out")]),
            ("c", "wait", &[("time", "h.out")]),
            ("d", "sum", &[("a", "h.out"), ("b", "f.out")]),
            ("f", "feed", &[]),
            ("g", "feed", &[]),
            ("h", "feed", &[]),
        ],
        &["Expected time for b, found angle of f.out, given by a.b"],
    );
}

#[test]
fn outputs_of_one_block_share_the_variable() {
    check(
        &[
            ("a", "wait", &[("time", "r.rate")]),
            ("b", "turn", &[("angle", "r.value")]),
            ("r", "feed_rate", &[]),
        ],
        // No input of `value` gives the quantity.
        &["Expected angle for angle, found time*time of r.value"],
    );
    // Two blocks have two variables.
    check(
        &[
            ("a", "wait", &[("time", "f.out")]),
            ("b", "turn", &[("angle", "g.out")]),
            ("f", "feed", &[]),
            ("g", "feed", &[]),
        ],
        &[],
    );
}

#[test]
fn a_bound_variable_has_the_quantity_of_the_wires_before() {
    check(
        &[
            ("a", "sum", &[("a", "f.out")]),
            ("b", "wait", &[("time", "a.out")]),
            ("c", "turn", &[("angle", "a.out")]),
            ("f", "feed", &[]),
        ],
        &["Expected angle for angle, found time of a.out, given by b.time"],
    );
}

#[test]
fn instances_give_quantities() {
    let inner = "inport in { at 0 0; }
outport out from=\"f.out\" { at 0 0; }
block f module=feed { at 0 0; arg schedule=run name=a; }
block w module=wait { at 0 0; arg schedule=run; input time from=\"in\"; }
";
    let instance = |name, from| {
        format!("block {name} graph=inner {{ at 0 0; arg run=fast; input in from=\"{from}\"; }}\n")
    };
    let instances = [instance("i", "f.out"), instance("j", "i.out")].concat();
    let feed = graph("fast", &[("f", "feed", &[])]);
    let with_turn = |from| {
        let turn = graph("fast", &[("t", "turn", &[("angle", from)])]);
        project(&format!("{instances}{feed}{turn}"), inner)
    };
    // Each instance has a variable: the one of `j` feeds an angle.
    let valid = with_turn("j.out");
    assert_eq!(errors(&valid), [""; 0]);
    assert_eq!(
        quantities(&valid),
        [
            "i.in time",
            "i/w.time time",
            "j.in time",
            "j/w.time time",
            "t.angle angle"
        ]
    );
    // An inport has the quantity of the wires inside the instance.
    let wrong = with_turn("f.out");
    assert_eq!(
        errors(&wrong),
        [
            "top.nfgraph: [quantity error]: Expected angle for angle, found time of f.out, given by i.in"
        ]
    );
    let wrong = with_turn("i.out");
    assert_eq!(
        errors(&wrong),
        [
            "top.nfgraph: [quantity error]: Expected angle for angle, found time of i.out, given by j.in"
        ]
    );
}

#[test]
fn blocks_have_the_names_of_the_graph_with_the_error() {
    let inner = "outport out from=\"f.out\" { at 0 0; }
block f module=feed { at 0 0; arg schedule=run name=a; }
block w module=wait { at 0 0; arg schedule=run; input time from=\"f.out\"; }
";
    let instance = "block i graph=inner { at 0 0; arg run=fast; }\n";
    let turn = "block t module=turn { at 0 0; arg schedule=run; input angle from=\"f.out\"; }\n";
    let inside = project(instance, &format!("{inner}{turn}"));
    assert_eq!(
        errors(&inside),
        [
            "inner.nfgraph: [quantity error]: Expected time for time, found angle of f.out, given by t.angle"
        ]
    );
    let top = graph("fast", &[("t", "turn", &[("angle", "i.out")])]);
    let outside = project(&format!("{instance}{top}"), inner);
    assert_eq!(
        errors(&outside),
        [
            "top.nfgraph: [quantity error]: Expected angle for angle, found time of i.out, given by i/w.time"
        ]
    );
}
