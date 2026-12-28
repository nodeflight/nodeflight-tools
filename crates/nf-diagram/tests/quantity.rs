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

//! Quantities of wires, with the results of the compiler.

mod support;

use egui_flowgraph::geom::Diagram;
use nf_app::Workspace;
use nf_core::catalog::{LinkType, VectorSize};
use nf_diagram::{ItemId, Picture, PortId, WireId};
use support::common::nested::project;
use support::common::projects::Files;
use support::common::{arming, filters, flat};

const TOP: &str = r#"block time module=elapsed { at 0 0; arg s=fast; }
block pulse module=every { at 0 100; arg count=3; }
block chained module=every { at 200 100; arg count=3; input on from="pulse.high"; }
block ratio module=gain { at 200 0; arg s=fast; input in from="time.t"; input k from="time.t"; }
block first module=show { at 400 0; arg s=fast; input in from="ratio.out"; }
block a graph=part { at 600 0; arg s=fast; input in from="time.t"; input on from="pulse.high"; }
block b graph=part { at 600 200; arg s=fast; input in from="ratio.out"; input on from="a.high"; }
block last module=every { at 800 0; arg count=3; input on from="b.high"; }
block one module=show { at 800 100; arg s=fast; input in from="a.one"; }
"#;

const PART: &str = r#"schedule s
param unit type=float quantity="1" default=1.0
inport in { at 0 0; }
inport on { at 0 100; }
outport high from="chained.high" { at 600 100; }
outport other from="time.t" { at 600 300; }
outport one from="same.out" { at 600 0; }
outport straight from="on" { at 600 200; }
block chained module=every { at 200 100; arg count=3; input on from="on"; }
block view module=show { at 200 0; arg s=s; input in from="in"; }
block time module=elapsed { at 0 200; arg s=s; }
block other module=show { at 200 200; arg s=s; input in from="time.t"; }
block one module=sum { at 200 300; arg s=s; input a param=unit; }
block same module=sum { at 400 300; arg s=s; input a from="one.out"; }
"#;

/// Returns the wires of a graph with their label and the description of their quantity.
fn wires(top: &str, path: &str) -> Vec<String> {
    wires_of(project(top, &[("part", PART)]), path)
}

fn wires_of(files: Files, path: &str) -> Vec<String> {
    let workspace = Workspace::open(files, flat::NAME).expect("project opens");
    assert_eq!(workspace.load_errors(), []);
    let snapshot = workspace.snapshot().expect("project loads");
    let computed = snapshot.analyse().computed;
    let annotations = snapshot.annotations(path, &computed);
    let picture = Picture::new(&snapshot, path, &annotations).expect("graph exists");
    let lines = picture.wires().map(|wire| {
        let quantity = picture.quantity(&wire.id).expect("wire exists");
        let label = wire.label().unwrap_or("-");
        format!("{}: {label} | {quantity}", name(&wire.id))
    });
    let mut lines: Vec<String> = lines.collect();
    lines.sort();
    lines
}

fn name(end: &WireId) -> String {
    let (PortId::Input(port) | PortId::Output(port)) = &end.port;
    match &end.block {
        ItemId::Block(name) => format!("{name}.{port}"),
        ItemId::Outport(name) => format!("outport {name}"),
        ItemId::Label(name) => format!("label {name}"),
        ItemId::Inport(_) | ItemId::Tag { .. } | ItemId::Note(_) => {
            unreachable!("a wire ends at an input")
        }
    }
}

#[test]
fn a_number_without_a_unit_has_no_label() {
    let expected = [
        "a.in: time | time",
        "a.on: - | none, bool",
        "b.in: time*time | time*time",
        "b.on: - | none, bool",
        "chained.on: - | none, bool",
        "first.in: time*time | time*time",
        "last.on: - | none, bool",
        "one.in: - | 1",
        "ratio.in: time | time",
        "ratio.k: time | time",
    ];
    assert_eq!(wires(TOP, "top.nfgraph"), expected);
}

#[test]
fn a_wire_in_a_graph_with_instances_names_every_quantity() {
    let expected = [
        "chained.on: - | none, bool",
        "other.in: time | time",
        "outport high: - | none, bool",
        "outport one: - | unknown",
        "outport other: - | time",
        "outport straight: - | none, bool",
        "same.a: - | 1",
        "view.in: - | different between instances: time, time*time",
    ];
    assert_eq!(wires(TOP, "part.nfgraph"), expected);
}

/// The compiler does not visit a graph without an instance.
#[test]
fn a_wire_without_a_result_is_unknown() {
    let expected = [
        "chained.on: - | none, bool",
        "other.in: - | unknown",
        "outport high: - | none, bool",
        "outport one: - | unknown",
        "outport other: - | unknown",
        "outport straight: - | none, bool",
        "same.a: - | unknown",
        "view.in: - | unknown",
    ];
    assert_eq!(wires("", "part.nfgraph"), expected);
}

#[test]
fn a_permit_has_no_quantity() {
    let part = r#"schedule run
inport permit { at 0 0; }
outport same from="permit" { at 0 0; }
block m module=motor { at 0 0; arg schedule=run; input armed from="permit"; }
"#;
    let top = r#"block p graph=part { at 0 0; arg run=fast; input permit from="gate.out"; }
block m module=motor { at 0 0; arg schedule=fast; input armed from="p.same"; }
"#;
    let files = arming::project(&format!("{}{top}", arming::GATE), &[("part", part)]);
    assert_eq!(
        wires_of(files.clone(), "top.nfgraph")[3..],
        ["m.armed: - | none, arming", "p.permit: - | none, arming"]
    );
    assert_eq!(
        wires_of(files, "part.nfgraph"),
        [
            "m.armed: - | none, arming",
            "outport same: - | none, arming"
        ]
    );
}

#[test]
fn a_wire_with_a_vector_has_its_type() {
    let nodes = [
        filters::COEF,
        filters::TIME,
        &filters::notch("n", "fast", "p.same"),
        "block p graph=pass { at 0 0; input coef from=\"nc.coef\"; }\n",
        "label l from=\"nc.coef\" { at 0 0; tag t { at 0 0; }; }\n",
        "outport out from=\"l.t\" { at 0 0; }\n",
        &filters::notch("m", "fast", "l.t"),
    ]
    .concat();
    let pass = "inport coef { at 0 0; }\noutport same from=\"coef\" { at 0 0; }\n";
    let files = filters::project(&nodes, &[("pass", pass)]);
    let workspace = Workspace::open(files, flat::NAME).expect("project opens");
    let snapshot = workspace.snapshot().expect("project loads");
    let annotations = snapshot.annotations("top.nfgraph", &snapshot.analyse().computed);
    let picture = Picture::new(&snapshot, "top.nfgraph", &annotations).expect("graph exists");
    let wires = picture.wires().map(|wire| {
        let quantity = picture.quantity(&wire.id).expect("wire exists");
        (
            name(&wire.id),
            quantity.to_string(),
            picture.vector(&wire.id),
        )
    });
    let mut wires: Vec<_> = wires.collect();
    wires.sort_by(|a, b| a.0.cmp(&b.0));
    let coef = || "notch_coef".to_owned();
    let vector = VectorSize::new(4).map(LinkType::Floats);
    assert_eq!(
        wires,
        [
            ("label l".to_owned(), coef(), vector),
            ("m.coef".to_owned(), coef(), vector),
            ("m.in".to_owned(), "time".to_owned(), None),
            ("n.coef".to_owned(), coef(), vector),
            ("n.in".to_owned(), "time".to_owned(), None),
            ("outport out".to_owned(), coef(), vector),
            ("p.coef".to_owned(), coef(), vector),
        ]
    );
}
