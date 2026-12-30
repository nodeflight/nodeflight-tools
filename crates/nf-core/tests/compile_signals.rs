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

//! Names on the device of the values behind the wires of the graphs.

mod common;

use std::collections::BTreeMap;

use common::filters::{self, COEF, TIME};
use common::flat::report;
use common::labels::{Tags, with_labels};
use common::nested::project;
use common::projects::{Files, complete, load, project as example, servo_wave, texts};
use common::scenarios::loop_files;
use common::{arming, flat};
use nf_core::catalog::{LinkType, ValueType};
use nf_core::compile::{Signal, Signals, compile, computed, signals};
use nf_core::model::{BlockKind, Graph, HierarchicalName, LoadedProject, Name, WireReference};

/// Passes its inport on.
const PASS: &str = "inport in { at 0 0; }
outport same from=\"in\" { at 0 0; }
";

/// Adds `more` to its inport.
const PART: &str = "schedule run
param more type=float quantity=\"time\" default=1
inport in { at 0 0; }
outport out from=\"add.out\" { at 0 0; }
block add module=sum { at 0 0; arg s=run; input a from=\"in\"; input b param=more; }
";

fn find(files: &Files) -> Signals {
    signals(&load(files, flat::NAME).expect("project loads"))
}

fn instance(name: &str) -> Option<HierarchicalName> {
    (!name.is_empty()).then(|| HierarchicalName::new(name).expect("name is valid"))
}

fn start(text: &str) -> WireReference {
    let name = |text| Name::new(text).expect("name is valid");
    match text.split_once('.') {
        None => WireReference::Inport(name(text)),
        Some((block, output)) => WireReference::Output {
            block: name(block),
            output: name(output),
        },
    }
}

/// Checks the signals of an instance, the top graph for an empty name. The start
/// comes before the signal; `-` stands for none.
fn check(signals: &Signals, name: &str, expected: &[(&str, &str)]) {
    let instance = instance(name);
    for (from, expected) in expected {
        let found = signals.get(instance.as_ref(), &start(from));
        let found = found.map_or("-".to_owned(), ToString::to_string);
        assert_eq!(found, *expected, "{from} of {name:?}");
    }
}

#[test]
fn an_instance_has_its_own_sources() {
    let top = format!(
        "{TIME}block p graph=part {{ at 0 0; arg run=fast; input in from=\"time.t\"; }}
block q graph=part {{ at 0 0; arg run=fast; input in from=\"p.out\"; }}
"
    );
    let files = project(&top, &[("part", PART)]);
    assert_eq!(report(&files), (true, vec![]));
    let signals = find(&files);
    let top = [
        ("time.t", "time.t"),
        ("p.out", "p/add.out"),
        ("q.out", "q/add.out"),
        // No start of this graph.
        ("in", "-"),
        ("p.other", "-"),
        ("none.out", "-"),
    ];
    check(&signals, "", &top);
    check(&signals, "p", &[("in", "time.t"), ("add.out", "p/add.out")]);
    check(
        &signals,
        "q",
        &[("in", "p/add.out"), ("add.out", "q/add.out")],
    );
    check(&signals, "r", &[("in", "-")]);
    let found = signals.iter(instance("p").as_ref());
    let found: Vec<_> = found.map(|(start, _)| start.to_string()).collect();
    assert_eq!(found, ["in", "add.out"]);
    assert_eq!(signals.iter(instance("r").as_ref()).count(), 0);
}

#[test]
fn a_signal_passes_nested_instances() {
    let outer = "schedule run
inport in { at 0 0; }
outport out from=\"after.same\" { at 0 0; }
outport same from=\"before.same\" { at 0 0; }
block before graph=pass { at 0 0; input in from=\"in\"; }
block part graph=part { at 0 0; arg run=run; input in from=\"before.same\"; }
block after graph=pass { at 0 0; input in from=\"part.out\"; }
";
    let top = format!(
        "{TIME}block o graph=outer {{ at 0 0; arg run=fast; input in from=\"time.t\"; }}
block view module=show {{ at 0 0; arg s=fast; input in from=\"o.out\"; }}
"
    );
    let graphs = [("pass", PASS), ("part", PART), ("outer", outer)];
    let files = project(&top, &graphs);
    assert_eq!(report(&files), (true, vec![]));
    let signals = find(&files);
    check(
        &signals,
        "",
        &[("o.out", "o/part/add.out"), ("o.same", "time.t")],
    );
    let outer = [
        ("in", "time.t"),
        ("before.same", "time.t"),
        ("part.out", "o/part/add.out"),
        ("after.same", "o/part/add.out"),
    ];
    check(&signals, "o", &outer);
    check(&signals, "o/before", &[("in", "time.t")]);
    check(&signals, "o/part", &[("in", "time.t")]);
    check(&signals, "o/after", &[("in", "o/part/add.out")]);
}

#[test]
fn a_tag_has_the_signal_of_its_label() {
    let part = "schedule run
inport in { at 0 0; }
outport out from=\"done.t\" { at 0 0; }
label done from=\"add.out\" { at 0 0; tag t { at 0 0; }; }
label given from=\"in\" { at 0 0; tag t1 { at 0 0; }; tag t2 { at 0 0; }; }
label open { at 0 0; tag t { at 0 0; }; }
block add module=sum { at 0 0; arg s=run; input a from=\"given.t1\"; }
";
    let top = format!(
        "{TIME}label l from=\"time.t\" {{ at 0 0; tag t {{ at 0 0; }}; }}
block p graph=part {{ at 0 0; arg run=fast; input in from=\"l.t\"; }}
label m from=\"p.out\" {{ at 0 0; tag t {{ at 0 0; }}; }}
"
    );
    let signals = find(&project(&top, &[("part", part)]));
    check(&signals, "", &[("l.t", "time.t"), ("m.t", "p/add.out")]);
    let inside = [
        ("given.t1", "time.t"),
        ("given.t2", "time.t"),
        ("done.t", "p/add.out"),
        ("open.t", "-"),
    ];
    check(&signals, "p", &inside);
}

#[test]
fn a_param_has_the_name_of_its_declaration() {
    // The param of `outer` feeds an inport of the instances that it holds.
    let outer = "param level type=float quantity=\"time\" default=2
outport out from=\"p.same\" { at 0 0; }
block p graph=pass { at 0 0; input in param=level; }
";
    let top = "param shared type=float quantity=\"time\" default=3
block free graph=outer { at 0 0; }
block bound graph=outer { at 0 0; param level from=shared; }
block v module=wait { at 0 0; arg s=fast; input t from=\"free.out\"; }
block w module=wait { at 0 0; arg s=fast; input t from=\"bound.out\"; }
";
    let files = project(top, &[("pass", PASS), ("outer", outer)]);
    assert_eq!(report(&files), (true, vec![]));
    let signals = find(&files);
    check(
        &signals,
        "",
        &[("free.out", "@free/level"), ("bound.out", "@shared")],
    );
    check(&signals, "free/p", &[("in", "@free/level")]);
    check(&signals, "bound", &[("p.same", "@shared")]);
    check(&signals, "bound/p", &[("in", "@shared")]);
}

#[test]
fn an_open_or_recursive_wire_has_no_signal() {
    let top = format!(
        "{TIME}block open graph=pass {{ at 0 0; input in; }}
block none graph=pass {{ at 0 0; }}
block self graph=pass {{ at 0 0; input in from=\"self.same\"; }}
block x graph=pass {{ at 0 0; input in from=\"y.same\"; }}
block y graph=pass {{ at 0 0; input in from=\"x.same\"; }}
block good graph=pass {{ at 0 0; input in from=\"time.t\"; }}
"
    );
    let files = project(&top, &[("pass", PASS)]);
    assert!(!report(&files).0);
    let signals = find(&files);
    for name in ["open", "none", "self", "x", "y"] {
        check(&signals, "", &[(&format!("{name}.same"), "-")]);
        check(&signals, name, &[("in", "-")]);
    }
    check(&signals, "", &[("good.same", "time.t")]);
}

#[test]
fn an_output_has_its_type() {
    let link_type = |signals: &Signals, from: &str| match signals.get(None, &start(from)) {
        Some(Signal::Output { link_type, .. }) => *link_type,
        signal => panic!("{from} is {signal:?}"),
    };
    let pass = [("pass", PASS)];
    let top = format!(
        "{}block p graph=pass {{ at 0 0; input in from=\"gate.out\"; }}\n",
        arming::GATE
    );
    let permits = find(&arming::project(&top, &pass));
    assert_eq!(link_type(&permits, "gate.out"), LinkType::Arming);
    assert_eq!(link_type(&permits, "p.same"), LinkType::Arming);
    let bool = LinkType::Value(ValueType::Bool);
    assert_eq!(link_type(&permits, "switch.high"), bool);

    let top = format!("{COEF}{TIME}block p graph=pass {{ at 0 0; input in from=\"nc.coef\"; }}\n");
    let vectors = find(&filters::project(&top, &pass));
    let coef = link_type(&vectors, "p.same");
    assert_eq!(coef.to_string(), "float size 4");
    assert_eq!(link_type(&vectors, "nc.coef"), coef);
    let float = LinkType::Value(ValueType::Float);
    assert_eq!(link_type(&vectors, "time.t"), float);
}

#[test]
fn a_project_with_errors_keeps_the_other_signals() {
    let top = format!(
        "{TIME}block lost module=unknown {{ at 0 0; arg s=fast; }}
block wrong module=every {{ at 0 0; arg count=99; input on from=\"time.t\"; }}
block p graph=part {{ at 0 0; arg run=fast; input in from=\"time.t\"; }}
block q graph=part {{ at 0 0; arg run=fast; input in from=\"lost.out\"; }}
block r graph=missing {{ at 0 0; }}
"
    );
    let files = project(&top, &[("part", PART)]);
    assert!(!report(&files).0);
    let signals = find(&files);
    let top = [
        ("time.t", "time.t"),
        ("lost.out", "-"),
        ("wrong.high", "wrong.high"),
        ("p.out", "p/add.out"),
        ("q.out", "q/add.out"),
        ("r.out", "-"),
    ];
    check(&signals, "", &top);
    check(&signals, "p", &[("in", "time.t")]);
    check(&signals, "q", &[("in", "-"), ("add.out", "q/add.out")]);
}

/// Returns the example projects that compile, with the name of the project file.
fn examples() -> [(&'static str, Files); 6] {
    let loop_sim = loop_files().into_iter();
    let loop_sim = loop_sim
        .filter_map(|(path, bytes)| Some((path.strip_prefix("../")?.to_owned(), bytes)))
        .collect();
    [
        ("bench.nfproj", example("bench")),
        ("bench-lib.nfproj", example("bench-lib")),
        ("servo-wave.nfproj", servo_wave()),
        ("loop-sim.nfproj", loop_sim),
        ("sim.nfproj", complete("sim")),
        ("free.nfproj", complete("free")),
    ]
}

/// Returns the words after the keyword of the lines of the output, by the first one.
fn lines(project: &LoadedProject, keyword: &str) -> BTreeMap<String, Vec<String>> {
    let compiled = compile(project).unwrap_or_else(|errors| panic!("{:#?}", texts(&errors)));
    let files = compiled.files.into_iter();
    let files = files.filter(|file| file.name.ends_with(".nfnet"));
    let texts = files.map(|file| String::from_utf8(file.bytes).expect("output is UTF-8"));
    let mut found = BTreeMap::new();
    for text in texts {
        for line in text.lines() {
            let mut words = line.split(' ').map(str::to_owned);
            if words.next().as_deref() == Some(keyword) {
                let name = words.next().expect("line has a name");
                assert!(found.insert(name, words.collect()).is_none(), "{line}");
            }
        }
    }
    found
}

/// Returns the graph of each instance, `None` for the top graph.
fn instances(project: &LoadedProject) -> Vec<(Option<HierarchicalName>, &Graph)> {
    let libraries = project.libraries().iter();
    let libraries = libraries.flat_map(|library| library.graphs());
    let graphs: BTreeMap<_, _> = project
        .graphs()
        .chain(libraries)
        .map(|(_, file)| (file.path(), file.content()))
        .collect();
    let mut found = vec![(None, project.top().content())];
    for (path, instances) in computed(project).instances {
        let graph = graphs[path.as_str()];
        found.extend(instances.into_iter().map(|own| (Some(own.name), graph)));
    }
    found
}

/// Compares the signals with the netlists. Returns the number of wires.
fn compare(files: &Files, name: &str) -> usize {
    let project = load(files, name).expect("project loads");
    let (mods, vars) = (lines(&project, "mod"), lines(&project, "var"));
    let modules = &project.catalog().modules;
    let signals = signals(&project);
    let mut wires = 0;
    for (instance, graph) in instances(&project) {
        for (start, signal) in signals.iter(instance.as_ref()) {
            match signal {
                Signal::Output {
                    block,
                    output,
                    link_type,
                } => {
                    let module = &mods[block.as_str()][0];
                    let module = modules.get(module).expect("module is known");
                    let mut outputs = module.outputs.iter();
                    let output = outputs.find(|own| own.name == *output);
                    let output = output.expect("module has the output");
                    assert_eq!(output.signal.link_type(), *link_type, "{start}");
                }
                Signal::Param(param) => assert!(vars.contains_key(param.as_str()), "{start}"),
            }
        }
        for block in &graph.blocks {
            let BlockKind::Module(module) = &block.kind else {
                continue;
            };
            let block_name = match &instance {
                Some(instance) => format!("{instance}/{}", block.name.value),
                None => block.name.value.to_string(),
            };
            let words = &mods[&block_name];
            let module = modules.get(&module.value).expect("module is known");
            for output in &module.outputs {
                let from = start(&format!("{}.{}", block.name.value, output.name));
                let signal = signals.get(instance.as_ref(), &from);
                let signal = signal.map(ToString::to_string);
                assert_eq!(signal, Some(format!("{block_name}.{}", output.name)));
            }
            // The first word is the module.
            for (operand, word) in module.operands(block.input_names()).zip(&words[1..]) {
                let input = block.inputs.get(operand.name);
                if let Some(from) = input.and_then(|input| input.source.wire()) {
                    let signal = signals.get(instance.as_ref(), &from.value);
                    let signal = signal.map(ToString::to_string);
                    assert_eq!(signal.as_ref(), Some(word), "{name} {block_name}");
                    wires += 1;
                }
            }
        }
    }
    wires
}

#[test]
fn the_signals_of_the_examples_are_the_words_of_the_netlists() {
    for (name, files) in examples() {
        let wires = compare(&files, name);
        assert!(wires > 0, "{name}");
        let (labelled, _) = with_labels(&files, Tags::PerReader);
        assert_eq!(compare(&labelled, name), wires, "{name}");
    }
}
