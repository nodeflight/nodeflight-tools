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

//! Wires that the compiler accepts, against the result of the commands.

mod support;

use std::collections::BTreeSet;

use nf_app::Origin;
use nf_core::compile::{WireTarget, Wiring};
use nf_core::diagnostic::Severity;
use nf_core::model::{BlockKind, Source, WireReference};
use nf_layout::{NodeId, PortId, WireId};
use support::common::filters;
use support::{Files, Memory, commands, nested, projects};

/// Pairs of ends that a graph is checked with. The pairs of a larger graph are
/// taken at equal distances.
const MAX_PAIRS: usize = 700;

/// Returns a project whose instances pass values on without a module, with
/// types and quantities that differ, with two stages and with a graph that no
/// other one instantiates.
fn passes() -> Files {
    let top = "block p graph=\"pass\" { at 0 0; input a from=\"t.t\"; input b from=\"e.high\"; }
block q graph=\"pass\" { at 0 0; input a from=\"p.x\"; input b from=\"p.y\"; }
block t module=elapsed { at 0 0; arg s=fast; }
block e module=every { at 0 0; arg count=3; }
block f module=every { at 0 0; arg count=3; input on from=\"q.y\"; }
block w module=wait { at 0 0; arg s=fast; input t from=\"q.x\"; }
block g module=gain { at 0 0; arg s=fast; input in from=\"q.x\"; input k from=\"p.x\"; }
block v module=show { at 0 0; arg s=slow; input in from=\"g.out\"; }
";
    let pass = "inport a { at 0 0; }\ninport b { at 0 0; }
outport x from=\"a\" { at 0 0; }\noutport y from=\"b\" { at 0 0; }\n";
    let unused = "schedule s\ninport a quantity=\"time\" { at 0 0; }\ninport b { at 0 0; }
outport o from=\"g.out\" { at 0 0; }
block g module=gain { at 0 0; arg s=s; input in from=\"a\"; input k from=\"b\"; }
block w module=wait { at 0 0; arg s=s; input t from=\"a\"; }
block e module=every { at 0 0; arg count=3; }
block p graph=\"pass\" { at 0 0; input a from=\"g.out\"; input b from=\"e.high\"; }
";
    nested::Nested {
        lists: "graph pass \"pass.nfgraph\"\ngraph unused \"unused.nfgraph\"",
        stages: "stage first; stage second { include v w g; }",
        top: &format!("{}{top}", nested::SOURCES),
        files: &[("pass.nfgraph", pass), ("unused.nfgraph", unused)],
    }
    .files()
}

/// Returns a project whose instances pass vectors on, of two sizes and two quantities
/// and on two schedules, with a graph that no other one instantiates.
fn vectors() -> Files {
    let pass = "inport a { at 0 0; }\noutport x from=\"a\" { at 0 0; }\n";
    let part = "schedule s\nschedule r\ninport c { at 0 0; }
param speed type=float quantity=\"angle/time\" default=900
outport o from=\"own.coef\" { at 0 0; }
block time module=elapsed { at 0 0; arg s=s; }
block own module=notch_coef_f { at 0 0; arg schedule=s width=126 min=300; input frequency param=speed; }
block n module=notch_apply_f { at 0 0; arg schedule=r; input in from=\"time.t\"; input coef from=\"c\"; }
block m module=notch_apply_f { at 0 0; arg schedule=s; input in from=\"time.t\"; }
";
    let top = "block lc module=lowpass2_coef_f { at 0 0; arg schedule=fast min=300; input cutoff param=speed; }
block bc module=bandpass_coef_f { at 0 0; arg schedule=slow width=126 min=300; input frequency param=speed; }
block sc module=notch_coef_f { at 0 0; arg schedule=slow width=126 min=300; input frequency param=speed; }
block p graph=pass { at 0 0; input a from=\"nc.coef\"; }
block q graph=part { at 0 0; arg s=fast r=slow; input c from=\"sc.coef\"; }
block r graph=part { at 0 0; arg s=slow r=fast; input c from=\"p.x\"; }
block l module=lowpass2_apply_f { at 0 0; arg schedule=fast; input in from=\"time.t\"; input coef from=\"lc.coef\"; }
block b module=bandpass_apply_f { at 0 0; arg schedule=slow; input in from=\"time.t\"; }
block v module=show { at 0 0; arg s=slow; input in from=\"time.t\"; }
";
    let top = format!(
        "{}{}{}{top}",
        filters::COEF,
        filters::TIME,
        filters::notch("n", "fast", "p.x")
    );
    let graphs = [("pass", pass), ("part", part), ("unused", part)];
    filters::project(&top, &graphs)
}

/// Returns the errors without their places, and without those of inputs that
/// have no wire.
fn errors(workspace: &Memory) -> BTreeSet<String> {
    let found = workspace.diagnostics().into_iter();
    let found = found.filter(|found| found.severity == Severity::Error);
    let texts = found.map(|found| {
        let place = format!("{}: ", found.path);
        format!("{place}[{}]: {}", found.code, found.headline)
    });
    texts
        .filter(|text| !text.contains("Missing input"))
        .collect()
}

fn connect(graph: &str, source: &WireReference, target: &WireTarget) -> String {
    match target {
        WireTarget::Input { block, input } => format!(
            r#"{{"op":"connect","in":"{graph}","block":"{block}","input":"{input}","from":"{source}"}}"#
        ),
        WireTarget::Outport(name) => {
            format!(r#"{{"op":"change_outport","in":"{graph}","name":"{name}","from":"{source}"}}"#)
        }
    }
}

fn disconnect(graph: &str, target: &WireTarget) -> Option<String> {
    let WireTarget::Input { block, input } = target else {
        return None;
    };
    Some(format!(
        r#"{{"op":"disconnect","in":"{graph}","block":"{block}","input":"{input}"}}"#
    ))
}

fn source_end(source: &WireReference) -> WireId<'_> {
    match source {
        WireReference::Inport(name) => WireId::new(NodeId::Inport(name), PortId::Output(name)),
        WireReference::Output { block, output } => {
            WireId::new(NodeId::Block(block), PortId::Output(output))
        }
    }
}

fn target_end(target: &WireTarget) -> WireId<'_> {
    match target {
        WireTarget::Outport(name) => WireId::new(NodeId::Outport(name), PortId::Input(name)),
        WireTarget::Input { block, input } => {
            WireId::new(NodeId::Block(block), PortId::Input(input))
        }
    }
}

/// Applies commands, calls `check` and takes them back.
fn with(workspace: &mut Memory, list: &[String], check: impl FnOnce(&Memory)) {
    let list = commands(&format!("[{}]", list.join(",")));
    let applied = workspace.apply(Origin::User, "Wire", &list);
    let applied = applied.expect("wire is applied");
    check(workspace);
    if !applied.files.is_empty() {
        workspace.undo(Origin::User).expect("wire is undone");
    }
}

/// Compares every pair of ends of the graphs of a project, each wire that moves to
/// another end, and every pair of a source and a label. Returns the numbers of accepted and refused pairs.
fn compare(name: &str, files: &Files) -> [usize; 2] {
    let name = if name == "vectors" {
        support::flat::NAME
    } else {
        name
    };
    let mut workspace = support::open(files, name);
    let before = errors(&workspace);
    let mut counts = [0, 0];
    let project = workspace.loaded().expect("project loads");
    let own = project.graphs().map(|(_, file)| file.path().to_owned());
    let paths: Vec<_> = own.chain([project.top().path().to_owned()]).collect();
    for path in paths {
        let project = workspace.loaded().expect("project loads");
        let wiring = Wiring::of(project, &path).expect("graph exists");
        let snapshot = workspace.snapshot().expect("project loads");
        let connections = snapshot.connections(&path).expect("graph exists");
        let (_, graph) = snapshot.graph(&path).expect("graph exists");
        let wired = graph.blocks.iter().flat_map(|block| {
            let wires = block.inputs.iter();
            let wires = wires.filter(|input| matches!(input.source, Source::Wire { .. }));
            wires.map(|input| WireTarget::Input {
                block: block.name.value.clone(),
                input: input.name.value.clone(),
            })
        });
        let wired: Vec<_> = wired.collect();
        let instances = graph.blocks.iter();
        let instances = instances.filter(|block| matches!(block.kind, BlockKind::Graph { .. }));
        let instances: BTreeSet<_> = instances.map(|block| block.name.value.clone()).collect();
        let is_inport = |target: &WireTarget| match target {
            WireTarget::Input { block, .. } => instances.contains(block),
            WireTarget::Outport(_) => false,
        };

        let mut pairs = Vec::new();
        for source in wiring.all_sources() {
            for target in wiring.all_targets() {
                pairs.push((source, target, None));
                // A few of the wires that can move here.
                let index = pairs.len() % (wired.len() + 1);
                if let Some(moved) = wired.get(index).filter(|moved| *moved != target) {
                    pairs.push((source, target, Some(moved)));
                }
            }
        }
        for (source, target, moved) in pairs.iter().step_by(pairs.len() / MAX_PAIRS + 1) {
            let is_allowed = wiring
                .targets(source, moved.map_or(&[], std::slice::from_ref))
                .contains(target);
            let moved_end = moved.map(target_end);
            assert_eq!(
                connections.can_connect(source_end(source), target_end(target), moved_end),
                is_allowed,
                "{path}: {source} to {target:?}"
            );
            assert_eq!(
                wiring
                    .sources(target, moved.map_or(&[], std::slice::from_ref))
                    .contains(source),
                is_allowed,
                "{path}: {source} to {target:?}"
            );
            let mut list: Vec<_> = moved.iter().filter_map(|m| disconnect(&path, m)).collect();
            list.push(connect(&path, source, target));
            with(&mut workspace, &list, |workspace| {
                let new: Vec<_> = errors(workspace).difference(&before).cloned().collect();
                // The compiler reports the open inport alone, not that its readers differ.
                if !is_allowed && new.is_empty() && moved.is_some_and(is_inport) {
                    return;
                }
                assert_eq!(
                    is_allowed,
                    new.is_empty(),
                    "{path}: {source} to {target:?}, moved {moved:?}: {new:?}"
                );
            });
            counts[usize::from(!is_allowed)] += 1;
        }

        let labels = graph.labels.iter().map(|label| label.name.value.clone());
        let labels: Vec<_> = labels.collect();
        let pairs = wiring
            .all_sources()
            .iter()
            .flat_map(|source| labels.iter().map(move |label| (source, label)));
        let pairs: Vec<_> = pairs.collect();
        for (source, label) in pairs.iter().step_by(pairs.len() / MAX_PAIRS + 1) {
            let is_allowed = wiring.labels(source, &[]).contains(*label);
            let is_source = wiring.label_sources(label, &[]).contains(source);
            assert_eq!(is_source, is_allowed, "{path}: {source} to label {label}");
            let end = WireId::new(NodeId::Label(label), PortId::Input(label));
            assert_eq!(
                connections.can_connect(source_end(source), end, None),
                is_allowed,
                "{path}: {source} to label {label}"
            );
            if labels
                .iter()
                .any(|label| source.to_string().starts_with(&format!("{label}.")))
            {
                assert!(!is_allowed, "{path}: {source} to label {label}");
                continue;
            }
            let change = format!(
                r#"{{"op":"change_label","in":"{path}","name":"{label}","from":"{source}"}}"#
            );
            with(&mut workspace, &[change], |workspace| {
                let new: Vec<_> = errors(workspace).difference(&before).cloned().collect();
                assert_eq!(
                    is_allowed,
                    new.is_empty(),
                    "{path}: {source} to label {label}: {new:?}"
                );
            });
            counts[usize::from(!is_allowed)] += 1;
        }
    }
    counts
}

#[test]
fn the_examples_accept_the_wires_that_compile() {
    let mut all = support::all();
    all.extend(support::labelled());
    all.push(("loop-sim.nfproj", projects::project("loop-sim")));
    all.push((support::flat::NAME, passes()));
    all.push(("vectors", vectors()));
    std::thread::scope(|scope| {
        let runs = all.iter().map(|(name, files)| {
            let run = scope.spawn(move || compare(name, files));
            (*name, run)
        });
        let runs: Vec<_> = runs.collect();
        let mut total = [0, 0];
        for (name, run) in runs {
            let [accepted, refused] = run.join().expect("no pair differs");
            println!("{name}: {accepted} accepted, {refused} refused");
            total = [total[0] + accepted, total[1] + refused];
        }
        assert!(total[0] > 200 && total[1] > 200, "{total:?}");
    });
}

/// The check keeps the answers for one end, whichever end the questions share.
#[test]
fn a_drag_can_hold_either_end() {
    let workspace = support::open(&projects::project("bench"), "bench.nfproj");
    let snapshot = workspace.snapshot().expect("project loads");
    let path = "system.nfgraph";
    let connections = snapshot.connections(path).expect("graph exists");
    let wiring = Wiring::of(snapshot.project(), path).expect("graph exists");
    let ask = |source: &WireReference, target: &WireTarget| {
        let is_allowed = connections.can_connect(source_end(source), target_end(target), None);
        let expected = wiring.targets(source, &[]).contains(target);
        assert_eq!(is_allowed, expected, "{source} to {target:?}");
    };
    for source in wiring.all_sources() {
        wiring.all_targets().iter().for_each(|t| ask(source, t));
    }
    for target in wiring.all_targets() {
        wiring.all_sources().iter().for_each(|s| ask(s, target));
    }
}

#[test]
fn ports_without_a_description_take_every_wire() {
    let mut files = passes();
    projects::edit(&mut files, "top.nfgraph", "module=gain", "module=other");
    let workspace = support::open(&files, support::flat::NAME);
    let snapshot = workspace.snapshot().expect("project loads");
    let connections = snapshot.connections("top.nfgraph").expect("graph exists");
    let end = |block, port| WireId::new(NodeId::Block(block), port);
    let (bool, time) = (
        end("e", PortId::Output("high")),
        end("t", PortId::Output("t")),
    );
    let allows = |source, target| connections.can_connect(source, target, None);
    assert!(allows(bool, end("g", PortId::Input("in"))));
    assert!(allows(
        end("g", PortId::Output("out")),
        end("w", PortId::Input("t"))
    ));
    assert!(!allows(bool, end("w", PortId::Input("t"))));
    assert!(allows(time, end("w", PortId::Input("t"))));
    // An input is no start of a wire.
    assert!(!allows(
        end("w", PortId::Input("t")),
        end("w", PortId::Input("t"))
    ));
}

/// The file has no outport without a source.
#[test]
fn the_wire_of_an_outport_keeps_its_target() {
    let workspace = support::open(&passes(), support::flat::NAME);
    let snapshot = workspace.snapshot().expect("project loads");
    let connections = snapshot.connections("pass.nfgraph").expect("graph exists");
    let outport = |name| WireId::new(NodeId::Outport(name), PortId::Input(name));
    let inport = WireId::new(NodeId::Inport("a"), PortId::Output("a"));
    assert!(connections.can_connect(inport, outport("x"), Some(outport("x"))));
    assert!(!connections.can_connect(inport, outport("x"), Some(outport("y"))));
}
