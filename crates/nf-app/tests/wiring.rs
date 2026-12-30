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

use std::collections::{BTreeMap, BTreeSet};

use nf_app::Origin;
use nf_core::compile::{Mismatch, WireTarget, Wiring, compile};
use nf_core::diagnostic::Severity;
use nf_core::model::{BlockKind, Name, Source, WireReference};
use nf_layout::{CanConnect, NodeId, PortId, WireId};
use support::common::{arming, filters};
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

/// Returns the answer for a wire that adds an error, or none.
fn answer(is_allowed: bool) -> CanConnect {
    if is_allowed {
        CanConnect::Yes
    } else {
        CanConnect::Mismatch
    }
}

/// Returns the word for a kind of mismatch.
fn kind(mismatch: &Mismatch) -> &'static str {
    match mismatch {
        Mismatch::Type(_) => "type",
        Mismatch::Quantity(_) => "quantity",
        Mismatch::Undriven => "undriven",
        Mismatch::LaterStage => "stage",
        Mismatch::OtherSchedule => "schedule",
        Mismatch::Named(_) => "label",
    }
}

/// Wires of a kind that the output of the compiler is checked with, per project.
const BUILDS: usize = 5;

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
/// another end, and every pair of a source and a label. Returns the numbers of accepted
/// pairs, and of the others by the kind of their mismatch. No such wire gives a file.
fn compare(name: &str, files: &Files) -> (usize, BTreeMap<&'static str, usize>) {
    let name = if name == "vectors" {
        support::flat::NAME
    } else {
        name
    };
    let mut workspace = support::open(files, name);
    let before = errors(&workspace);
    let mut accepted = 0;
    let mut mismatches = BTreeMap::new();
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
                answer(is_allowed),
                "{path}: {source} to {target:?}"
            );
            let mismatch = connections.mismatch(source_end(source), target_end(target), moved_end);
            assert_eq!(
                mismatch.is_none(),
                is_allowed,
                "{path}: {source} to {target:?}: {mismatch:?}"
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
                match &mismatch {
                    None => accepted += 1,
                    Some(mismatch) => count(&mut mismatches, mismatch, workspace),
                }
            });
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
            let change = format!(
                r#"{{"op":"change_label","in":"{path}","name":"{label}","from":"{source}"}}"#
            );
            let named = wiring.label_from(source).filter(|own| own != label);
            if let Some(own) = named {
                let answer = connections.can_connect(source_end(source), end, None);
                assert_eq!(answer, CanConnect::Mismatch, "{path}: {source} to {label}");
                let mismatch = connections.mismatch(source_end(source), end, None);
                assert_eq!(mismatch, Some(Mismatch::Named(own.clone())));
                let refused = commands(&format!("[{change}]"));
                let error = workspace.apply(Origin::User, "Wire", &refused);
                let error = error.expect_err("signal has a label").to_string();
                let expected =
                    format!("[edit error]: Duplicate label {label} of {source}, has label {own}");
                assert_eq!(error, expected);
                *mismatches.entry("label").or_default() += 1;
                continue;
            }
            assert_eq!(
                connections.can_connect(source_end(source), end, None) == CanConnect::Yes,
                is_allowed,
                "{path}: {source} to label {label}"
            );
            if labels
                .iter()
                .any(|label| source.to_string().starts_with(&format!("{label}.")))
            {
                let answer = connections.can_connect(source_end(source), end, None);
                assert_eq!(answer, CanConnect::No, "{path}: {source} to label {label}");
                continue;
            }
            let mismatch = connections.mismatch(source_end(source), end, None);
            assert_eq!(mismatch.is_none(), is_allowed, "{source} to label {label}");
            with(&mut workspace, &[change], |workspace| {
                let new: Vec<_> = errors(workspace).difference(&before).cloned().collect();
                assert_eq!(
                    is_allowed,
                    new.is_empty(),
                    "{path}: {source} to label {label}: {new:?}"
                );
                match &mismatch {
                    None => accepted += 1,
                    Some(mismatch) => count(&mut mismatches, mismatch, workspace),
                }
            });
        }
    }
    (accepted, mismatches)
}

/// Counts a mismatch. The compiler returns no file for the first ones of each kind.
fn count(mismatches: &mut BTreeMap<&'static str, usize>, mismatch: &Mismatch, workspace: &Memory) {
    let count = mismatches.entry(kind(mismatch)).or_default();
    *count += 1;
    if *count <= BUILDS {
        let project = workspace.loaded().expect("project loads");
        assert!(compile(project).is_err(), "{mismatch}");
    }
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
        let mut total = (0, BTreeMap::new());
        for (name, run) in runs {
            let (accepted, mismatches) = run.join().expect("no pair differs");
            println!("{name}: {accepted} accepted, {mismatches:?}");
            total.0 += accepted;
            for (kind, count) in mismatches {
                *total.1.entry(kind).or_insert(0) += count;
            }
        }
        assert!(total.0 > 200, "{total:?}");
        for kind in ["type", "quantity", "undriven", "stage", "schedule", "label"] {
            assert!(total.1.contains_key(kind), "{kind} in {total:?}");
        }
    });
}

/// The reader of the outport is in another graph, and has no value because of the type.
#[test]
fn a_wire_fits_an_outport_when_it_corrects_the_error() {
    let part = r#"inport permit { at 0 0; }
outport same from="source.high" { at 400 0; }
schedule s
block source module=every { at 200 100; arg count=3; }
block other module=every { at 200 200; arg count=4; }
block time module=elapsed { at 200 300; arg s=s; }
"#;
    let top = "block p graph=part { at 400 0; arg s=fast; input permit from=\"gate.out\"; }
block m module=motor { at 600 0; arg schedule=fast; input armed from=\"p.same\"; }
";
    let files = arming::project(&format!("{}{top}", arming::GATE), &[("part", part)]);
    let mut workspace = support::open(&files, support::flat::NAME);
    assert_eq!(errors(&workspace).len(), 1);
    let path = "part.nfgraph";
    let snapshot = workspace.snapshot().expect("project loads");
    let connections = snapshot.connections(path).expect("graph exists");
    let wiring = Wiring::of(snapshot.project(), path).expect("graph exists");
    let target = WireTarget::Outport(Name::new("same").expect("name is valid"));
    let mut fitting = Vec::new();
    for source in wiring.all_sources() {
        let ends = (source_end(source), target_end(&target));
        let fits = connections.can_connect(ends.0, ends.1, None) == CanConnect::Yes;
        assert_eq!(connections.mismatch(ends.0, ends.1, None).is_none(), fits);
        with(
            &mut workspace,
            &[connect(path, source, &target)],
            |workspace| {
                assert_eq!(errors(workspace).is_empty(), fits, "{source}");
            },
        );
        fitting.extend(fits.then(|| source.to_string()));
    }
    assert_eq!(fitting, ["permit"]);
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
        assert_eq!(is_allowed, answer(expected), "{source} to {target:?}");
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
    let input = |block, port| end(block, PortId::Input(port));
    let output = end("g", PortId::Output("out"));
    let inport = WireId::new(NodeId::Inport("a"), PortId::Output("a"));
    let label = WireId::new(NodeId::Label("l"), PortId::Input("l"));
    for (source, target, expected) in [
        (bool, input("g", "in"), CanConnect::Yes),
        (output, input("w", "t"), CanConnect::Yes),
        (bool, input("w", "t"), CanConnect::Mismatch),
        (time, input("w", "t"), CanConnect::Yes),
        // An input is no start of a wire, and an output no end.
        (input("w", "t"), input("w", "t"), CanConnect::No),
        (input("w", "t"), label, CanConnect::No),
        (bool, output, CanConnect::No),
        (bool, inport, CanConnect::No),
    ] {
        let answer = connections.can_connect(source, target, None);
        assert_eq!(answer, expected, "{source:?} to {target:?}");
    }
}

/// The outport stays without a source.
#[test]
fn the_wire_of_an_outport_moves_to_another_end() {
    let workspace = support::open(&passes(), support::flat::NAME);
    let snapshot = workspace.snapshot().expect("project loads");
    let connections = snapshot.connections("pass.nfgraph").expect("graph exists");
    let outport = |name| WireId::new(NodeId::Outport(name), PortId::Input(name));
    let inport = WireId::new(NodeId::Inport("a"), PortId::Output("a"));
    let moved = |from| connections.can_connect(inport, outport("x"), Some(outport(from)));
    assert_eq!(moved("x"), CanConnect::Yes);
    assert_eq!(moved("y"), CanConnect::Yes);
}

/// The label that loses the wire leaves the signal to the other one.
#[test]
fn the_wire_of_a_label_moves_to_another_label() {
    let mut files = passes();
    let labels = "label l from=\"t.t\" { at 0 0; }\nlabel free { at 0 0; }\nblock p ";
    projects::edit(&mut files, "top.nfgraph", "block p ", labels);
    let workspace = support::open(&files, support::flat::NAME);
    let snapshot = workspace.snapshot().expect("project loads");
    let connections = snapshot.connections("top.nfgraph").expect("graph exists");
    let time = WireId::new(NodeId::Block("t"), PortId::Output("t"));
    let label = |name| WireId::new(NodeId::Label(name), PortId::Input(name));
    let answer = |replaced| connections.can_connect(time, label("free"), replaced);
    assert_eq!(answer(None), CanConnect::Mismatch);
    assert_eq!(answer(Some(label("l"))), CanConnect::Yes);
    let mismatch = connections.mismatch(time, label("free"), None);
    let text = mismatch.expect("signal has a label").to_string();
    assert_eq!(text, "Signal has label l");
    assert_eq!(
        connections.mismatch(time, label("free"), Some(label("l"))),
        None
    );
    assert_eq!(
        connections.can_connect(time, label("l"), None),
        CanConnect::Yes
    );
}

#[test]
fn an_end_without_a_source_takes_every_wire_of_the_format() {
    let mut files = passes();
    projects::edit(
        &mut files,
        "pass.nfgraph",
        "outport y from=\"b\"",
        "outport y",
    );
    let unused = "unused.nfgraph";
    projects::edit(&mut files, unused, "input t from=\"a\"", "input t");
    let workspace = support::open(&files, support::flat::NAME);
    let snapshot = workspace.snapshot().expect("project loads");
    let answer = |path, source, target| {
        let connections = snapshot.connections(path).expect("graph exists");
        let source = WireId::new(NodeId::Inport(source), PortId::Output(source));
        connections.can_connect(source, target, None)
    };
    let outport = WireId::new(NodeId::Outport("y"), PortId::Input("y"));
    assert_eq!(answer("pass.nfgraph", "b", outport), CanConnect::Yes);
    let input = WireId::new(NodeId::Block("w"), PortId::Input("t"));
    assert_eq!(answer(unused, "a", input), CanConnect::Yes);
    let high = WireId::new(NodeId::Block("e"), PortId::Output("high"));
    let connections = snapshot.connections(unused).expect("graph exists");
    let mismatch = connections.can_connect(high, input, None);
    assert_eq!(mismatch, CanConnect::Mismatch);
}
