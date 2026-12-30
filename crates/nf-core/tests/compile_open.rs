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

//! Inputs and outports without a source: valid files, and one error each.

mod common;

use common::arming;
use common::filters::{self, COEF, TIME, notch};
use common::flat::{report, with_graph};
use common::lists;
use common::nested::{Nested, SOURCES, project};
use common::projects::{Files, complete, load, project as example, servo_wave, texts};
use common::read_model;
use common::scenarios::{self, loop_files};
use nf_core::compile::{Wiring, compile, computed, execution_order, scenario::resolve};
use nf_core::format::Format;
use nf_core::model::{Graph, Items, Named, Source, SourceFile, canonical};

fn refused(files: &Files, expected: &[&str]) {
    let (compiles, found) = report(files);
    assert_eq!(found, expected);
    assert!(!compiles);
}

#[test]
fn an_open_reader_keeps_its_place_in_the_file() {
    let text = "nodeflight-graph version=1

outport o {
    at 0 0
    doc \"Without a source.\"
}
outport p from=\"b.out\" {
    at 0 40
}

block b module=total {
    at 0 0
    input a from=\"x.out\"
    input c
    input d param=level
    input e
}
";
    let graph = read_model(text, Graph::parse);
    assert_eq!(graph.to_text(), text);
    assert_eq!(graph.outports.as_slice()[0].from, None);
    let block = &graph.blocks.as_slice()[0];
    let open = block.inputs.iter().filter(|i| i.source == Source::Open);
    assert_eq!(open.map(Named::name).collect::<Vec<_>>(), ["c", "e"]);
    let file = SourceFile {
        name: "g.nfgraph".to_owned(),
        bytes: text.as_bytes().to_vec(),
    };
    let formatted = canonical(&file, Format::Graph).expect("file is valid");
    assert_eq!(formatted, text);
}

#[test]
fn each_open_input_is_one_error() {
    // Needed.
    refused(
        &with_graph(
            "schedule fast priority=4
block clock module=clock { at 0 0; arg s=fast f=1000; }
block v module=show { at 0 0; arg s=fast; input in; }
",
        ),
        &["top.nfgraph:4:49: error: [graph error]: Missing source of input in of v"],
    );
    // Optional, between two others.
    refused(
        &with_graph(
            "schedule fast priority=4
block clock module=clock { at 0 0; arg s=fast f=1000; }
block t module=elapsed { at 0 0; arg s=fast; }
block x module=sum { at 0 0; arg s=fast; input a from=\"t.t\"; input b; input c from=\"t.t\"; }
",
        ),
        &["top.nfgraph:5:68: error: [graph error]: Missing source of input b of x"],
    );
    // Of a list. The list of `all` needs an input, and has one.
    refused(
        &lists::files("block x module=all { at 0 0; arg s=fast; input a param=on; input b; }"),
        &["top.nfgraph:9:66: error: [graph error]: Missing source of input b of x"],
    );
    refused(
        &lists::files("block x module=all { at 0 0; arg s=fast; input a; }"),
        &["top.nfgraph:9:48: error: [graph error]: Missing source of input a of x"],
    );
    // Of a permit.
    let motor = "block m module=motor { at 0 0; arg schedule=fast; input armed; }\n";
    refused(
        &arming::project(&format!("{}{motor}", arming::GATE), &[]),
        &["top.nfgraph:8:57: error: [graph error]: Missing source of input armed of m"],
    );
    // The error of a needed input without a node stays.
    refused(
        &arming::project(
            &format!("{}{}", arming::GATE, motor.replace(" input armed;", "")),
            &[],
        ),
        &["top.nfgraph:8:1: error: [argument error]: Missing input armed of m"],
    );
}

/// Passes a value, and a permit without a source.
const PART: &str = "schedule run
inport in { at 0 0; }
outport out { at 0 0; }
outport permit { at 0 0; }
outport same from=\"in\" { at 0 0; }
";

#[test]
fn readers_of_an_open_outport_have_no_error() {
    let time = "block time module=elapsed { at 0 0; arg s=fast; }\n";
    let top = "block p graph=part { at 0 0; arg run=fast; input in from=\"time.t\"; }
block q graph=part { at 0 0; arg run=slow; input in from=\"p.out\"; }
block m module=motor { at 0 0; arg schedule=fast; input armed from=\"p.permit\"; }
block on module=every { at 0 0; arg count=3; input on from=\"q.out\"; }
block w module=wait { at 0 0; arg s=slow; input t from=\"q.out\"; }
block g module=gain { at 0 0; arg s=slow; input in from=\"q.same\"; input k from=\"p.out\"; }
label l from=\"p.out\" { at 0 0; tag t { at 0 0; }; }
block v module=show { at 0 0; arg s=fast; input in from=\"l.t\"; }
";
    refused(
        &arming::project(&format!("{time}{top}"), &[("part", PART)]),
        &[
            "part.nfgraph:4:9: error: [graph error]: Missing source of outport out",
            "part.nfgraph:5:9: error: [graph error]: Missing source of outport permit",
        ],
    );
    // An open input of the instance hides nothing and adds nothing.
    let open = "block p graph=part { at 0 0; arg run=fast; input in; }
block v module=show { at 0 0; arg s=fast; input in from=\"p.same\"; }
";
    let part = PART.replace("outport out { at 0 0; }\noutport permit { at 0 0; }\n", "");
    refused(
        &project(open, &[("part", &part)]),
        &["top.nfgraph:6:50: error: [graph error]: Missing source of input in of p"],
    );
}

/// The size of a vector and the rule for its schedule follow the wire, which is missing.
#[test]
fn a_vector_without_a_source_is_one_error() {
    let open = notch("n", "fast", "nc.coef").replace(" from=\"nc.coef\"", "");
    refused(
        &filters::project(&format!("{COEF}{TIME}{open}"), &[]),
        &["top.nfgraph:9:89: error: [graph error]: Missing source of input coef of n"],
    );
    let part = "schedule run\ninport in { at 0 0; }\noutport out { at 0 0; }\n";
    let top = format!(
        "{COEF}{TIME}block p graph=part {{ at 0 0; arg run=fast; input in from=\"nc.coef\"; }}\n{}{}",
        notch("n", "fast", "p.out"),
        notch("m", "slow", "p.out"),
    );
    refused(
        &filters::project(&top, &[("part", part)]),
        &["part.nfgraph:4:9: error: [graph error]: Missing source of outport out"],
    );
}

/// The block of the first stage would read a value of the second one.
#[test]
fn a_wire_without_a_source_crosses_no_stage() {
    let files = |part: &str, input: &str| {
        let top = format!(
            "{SOURCES}block p graph=part {{ at 0 0; arg run=fast; }}
block v module=show {{ at 0 0; arg s=fast; {input}; }}
"
        );
        let nested = Nested {
            lists: "graph part \"part.nfgraph\"",
            stages: "stage one\nstage two { include p; }",
            top: &top,
            files: &[("part.nfgraph", part)],
        };
        nested.files()
    };
    let part = "schedule run
outport out from=\"t.t\" { at 0 0; }
block t module=elapsed { at 0 0; arg s=run; }
";
    let (compiles, found) = report(&files(part, "input in from=\"p.out\""));
    assert!(
        !compiles && found.iter().any(|line| line.contains("[stage error]")),
        "{found:?}"
    );
    refused(
        &files(
            &part.replace(" from=\"t.t\"", ""),
            "input in from=\"p.out\"",
        ),
        &["part.nfgraph:3:9: error: [graph error]: Missing source of outport out"],
    );
    refused(
        &files(part, "input in"),
        &["top.nfgraph:7:49: error: [graph error]: Missing source of input in of v"],
    );
}

#[test]
fn an_open_label_is_the_error_of_its_readers() {
    let nodes = "label l { at 0 0; tag t { at 0 0; }; }
block v module=show { at 0 0; arg s=fast; input in from=\"l.t\"; }
block w module=show { at 0 0; arg s=fast; input in from=\"l.t\"; }
";
    refused(
        &project(nodes, &[]),
        &["top.nfgraph:6:7: error: [graph error]: Missing source of label l"],
    );
}

/// Returns the items with a change of the one called `name`.
fn with<T: Named + Clone>(items: &Items<T>, name: &str, change: impl Fn(&mut T)) -> Items<T> {
    let mut items = items.as_slice().to_vec();
    let mut own = items.iter_mut().filter(|item| item.name() == name);
    change(own.next().expect("item exists"));
    Items::new(items).expect("names are unique")
}

/// Calls `visit` with the files after each input and each outport of a graph has lost
/// its source, and with the text of the error.
fn for_each_open(files: &Files, mut visit: impl FnMut(&Files, &str, &str)) -> usize {
    let mut count = 0;
    for (path, bytes) in files.iter().filter(|(path, _)| path.ends_with(".nfgraph")) {
        let file = SourceFile {
            name: path.clone(),
            bytes: bytes.clone(),
        };
        let graph = Graph::parse(&file).expect("fixture is valid");
        let mut open = |graph: Graph, item: &str| {
            let mut files = files.clone();
            files.insert(path.clone(), graph.to_text().into_bytes());
            visit(&files, path, &format!("Missing source of {item}"));
            count += 1;
        };
        for port in &graph.outports {
            let outports = with(&graph.outports, port.name(), |port| port.from = None);
            let changed = Graph {
                outports,
                ..graph.clone()
            };
            open(changed, &format!("outport {}", port.name()));
        }
        for block in &graph.blocks {
            for input in &block.inputs {
                let blocks = with(&graph.blocks, block.name(), |block| {
                    block.inputs = with(&block.inputs, input.name(), |input| {
                        input.source = Source::Open;
                    });
                });
                let changed = Graph {
                    blocks,
                    ..graph.clone()
                };
                let item = format!("input {} of {}", input.name(), block.name());
                open(changed, &item);
            }
        }
    }
    count
}

#[test]
fn every_reader_of_the_examples_is_one_error() {
    let examples = [
        ("bench.nfproj", example("bench")),
        ("bench-lib.nfproj", example("bench-lib")),
        ("servo-wave.nfproj", servo_wave()),
        ("sim.nfproj", complete("sim")),
        ("free.nfproj", complete("free")),
    ];
    let mut count = 0;
    for (name, files) in examples {
        count += for_each_open(&files, |files, path, error| {
            let project = load(files, name).expect("project loads");
            // A graph that the project does not list is not read.
            if project.files().all(|file| file.name != *path) {
                return;
            }
            let found = compile(&project).expect_err("project has an open reader");
            let found = texts(&found);
            let errors: Vec<_> = found.iter().filter(|l| l.contains(" error: ")).collect();
            let [found] = errors[..] else {
                panic!("{path} {error}: {errors:#?}");
            };
            assert!(found.starts_with(path), "{found}");
            assert!(
                found.ends_with(&format!("[graph error]: {error}")),
                "{found}"
            );
            // The editor asks for these while the graph is incomplete.
            computed(&project);
            execution_order(&project);
            assert!(Wiring::of(&project, path).is_some());
        });
    }
    assert!(count > 50, "{count} readers");
}

#[test]
fn a_scenario_does_not_run_with_an_open_reader() {
    let count = for_each_open(&loop_files(), |files, path, error| {
        let loaded = scenarios::load(files, "loop.nfscen").expect("scenario loads");
        let is_read = loaded
            .project()
            .files()
            .any(|file| path.ends_with(&file.name));
        if !is_read {
            return;
        }
        let found = resolve(&loaded).expect_err("graph has an open reader");
        let found = texts(&found);
        let [found] = &found[..] else {
            panic!("{path} {error}: {found:#?}");
        };
        assert!(
            found.ends_with(&format!("[graph error]: {error}")),
            "{found}"
        );
    });
    assert!(count > 10, "{count} readers");
}

#[test]
fn an_empty_list_is_not_an_open_one() {
    assert_eq!(
        report(&lists::files(
            "block x module=total { at 0 0; arg s=fast; }"
        )),
        (true, vec![])
    );
}
