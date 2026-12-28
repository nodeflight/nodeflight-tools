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

//! Permits, classes and warnings of modules.

mod support;

use nf_app::{Origin, Snapshot};
use nf_core::catalog::{LinkType, ValueType};
use nf_core::diagnostic::Severity;
use serde_json::{Value, json};
use support::common::arming::{GATE, project};
use support::{Files, flat, open, open_for_ai};

const TOP: &str = "top.nfgraph";

const PART: &str = r#"schedule run
inport permit { at 0 0; }
outport same from="permit" { at 0 0; }
outport own from="always.out" { at 0 0; }
block m module=motor { at 0 0; arg schedule=run; input armed from="permit"; }
block always module=arming_always { at 0 0; arg schedule=run; }
"#;

const OUTER: &str = r#"schedule run
block a graph=part { at 0 0; arg run=run; input permit from="b.own"; }
block b graph=part { at 0 0; arg run=run; input permit from="a.own"; }
block odd module=experiment { at 0 0; }
"#;

const BLOCKS: &str = r#"block o graph=outer { at 0 0; arg run=fast; }
block p graph=part { at 0 0; arg run=fast; input permit from="gate.out"; }
block note module=notice { at 0 0; }
"#;

fn files() -> Files {
    let graphs = [("part", PART), ("outer", OUTER)];
    project(&format!("{GATE}{BLOCKS}"), &graphs)
}

fn snapshot(files: &Files) -> Snapshot {
    open(files, flat::NAME).snapshot().expect("project loads")
}

/// Lists module, warning and path of the flagged blocks of a graph.
fn flagged(project: &Snapshot, path: &str) -> Vec<String> {
    let found = project.flagged_blocks(path).into_iter();
    let line = found.map(|block| {
        let names: Vec<_> = block.path.iter().map(|name| name.as_str()).collect();
        let class = block.module.class.map_or("-", |class| class.as_str());
        let warning = block.module.warning.as_deref().unwrap_or("-");
        format!(
            "{} {} {class} {warning}",
            names.join("/"),
            block.module.name
        )
    });
    line.collect()
}

#[test]
fn flagged_blocks_are_found_at_any_depth() {
    let project = snapshot(&files());
    let always = "arming_always dangerous Permit without an arming sequence: motors and other outputs can start as soon as the netlist is loaded.";
    assert_eq!(
        flagged(&project, TOP),
        [
            "note notice - Needs a \"cooled\" board.".to_owned(),
            "o/odd experiment dangerous -".to_owned(),
            // One of the three instances of the file, with the shortest path.
            format!("p/always {always}"),
        ]
    );
    assert_eq!(
        flagged(&project, "outer.nfgraph"),
        [
            "odd experiment dangerous -".to_owned(),
            format!("a/always {always}")
        ]
    );
    assert_eq!(flagged(&project, "none.nfgraph"), [""; 0]);
    let harmless = snapshot(&support::common::arming::project(GATE, &[]));
    assert_eq!(flagged(&harmless, TOP), [""; 0]);
}

#[test]
fn a_graph_that_contains_itself_has_an_end() {
    let ring = "schedule run
block next graph=back { at 0 0; arg run=run; }
block own graph=ring { at 0 0; arg run=run; }
block odd module=experiment { at 0 0; }
";
    let back = "schedule run
block next graph=ring { at 0 0; arg run=run; }
block lost graph=none { at 0 0; }
block gone module=none { at 0 0; }
block note module=notice { at 0 0; }
";
    let graphs = [("ring", ring), ("back", back)];
    let top = "block r graph=ring { at 0 0; arg run=fast; }\n";
    let project = snapshot(&project(top, &graphs));
    assert_eq!(
        flagged(&project, TOP),
        [
            "r/odd experiment dangerous -",
            "r/next/note notice - Needs a \"cooled\" board."
        ]
    );
    let loops = "inport i { at 0 0; }
outport o from=\"next.o\" { at 0 0; }
block next graph=ring { at 0 0; input i from=\"i\"; }
";
    let project = snapshot(&support::common::arming::project("", &[("ring", loops)]));
    assert_eq!(project.output_type("ring.nfgraph", "next", "o"), None);
    assert_eq!(project.inport_type("ring.nfgraph", "i"), None);
}

#[test]
fn a_port_has_the_type_of_its_module() {
    let project = snapshot(&files());
    let arming = Some(LinkType::Arming);
    let bool = Some(LinkType::Value(ValueType::Bool));
    assert_eq!(project.output_type(TOP, "gate", "out"), arming);
    assert_eq!(project.output_type(TOP, "switch", "high"), bool);
    assert_eq!(project.output_type(TOP, "p", "same"), arming);
    assert_eq!(project.output_type(TOP, "p", "own"), arming);
    assert_eq!(project.input_type(TOP, "p", "permit"), arming);
    assert_eq!(project.input_type(TOP, "gate", "arm"), bool);
    assert_eq!(project.input_type(TOP, "gate", "schedule"), None);
    assert_eq!(project.inport_type("part.nfgraph", "permit"), arming);
    assert_eq!(project.output_type(TOP, "gate", "none"), None);
}

#[test]
fn an_answer_has_type_class_and_warning() {
    let workspace = open(&files(), flat::NAME);
    let view = workspace.view(Origin::User);
    let query = view.query().expect("project is readable");
    let module = |name| {
        let answer = query.module(name).expect("module exists");
        serde_json::to_value(answer.module).expect("answer has a JSON form")
    };
    assert_eq!(
        module("arming_from_bool"),
        json!({
            "name": "arming_from_bool",
            "doc": "Grants the permit while a bool is true.",
            "class": "dangerous",
            "warning": "Permit in one step, without an arming sequence: a switch that is on when the netlist is loaded or the receiver connects can start motors and other outputs at once.",
            "arg": [
                {"name": "schedule", "kind": "scheduler", "dir": "in", "doc": "Schedule."},
                {"name": "in", "kind": "link", "type": "bool", "doc": "Permit."}
            ],
            "output": [{"name": "out", "type": "arming", "doc": "Permit."}]
        })
    );
    let motor = module("motor");
    assert_eq!((motor.get("class"), motor.get("warning")), (None, None));
    assert_eq!(motor["arg"][1]["type"], "arming");
    let every = module("every");
    let flag =
        json!({"name": "flag", "kind": "const", "type": "bool", "default": true, "doc": "Flag."});
    assert_eq!(every["arg"][2], flag);

    let catalog = serde_json::to_value(query.catalog().expect("catalog is known"));
    let catalog: Value = catalog.expect("answer has a JSON form");
    let entries = catalog["module"].as_array().expect("modules are a list");
    let entry = |name| entries.iter().find(|entry| entry["name"] == name);
    assert_eq!(
        entry("notice").expect("module is listed"),
        &json!({"name": "notice", "doc": "Has a warning only.", "warning": "Needs a \"cooled\" board."})
    );
}

#[test]
fn a_view_has_the_warning_and_no_error() {
    let files = files();
    let user = open(&files, flat::NAME);
    // The finding depends on no value of a param, so it is told beside a hidden file.
    let ai = open_for_ai(
        &files,
        flat::NAME,
        "ai default=read { level \"a.nfvars\" off; }",
    );
    for (workspace, origin) in [(&user, Origin::User), (&ai, Origin::Ai)] {
        let findings = workspace.view(origin).diagnostics();
        assert_eq!(findings.has_hidden_files, origin == Origin::Ai);
        let found = findings.diagnostics;
        assert!(found.iter().all(|d| d.severity == Severity::Warning));
        let warnings = found.iter().filter(|d| d.headline.contains(" uses "));
        assert_eq!(warnings.count(), 2, "{origin:?} {found:?}");
    }
}

#[test]
fn a_part_and_a_graph_have_a_caution() {
    let project = snapshot(&files());
    let parts = project.parts();
    let found = parts.iter().filter_map(|part| {
        let caution = part.caution.as_ref()?;
        let first: String = caution.text.chars().take(24).collect();
        Some(format!("{} {} {first}", part.name, caution.is_dangerous))
    });
    assert_eq!(
        found.collect::<Vec<_>>(),
        [
            "arming_always true Permit without an arming",
            "arming_from_bool true Permit in one step, with",
            "experiment true Dangerous module",
            "notice false Needs a \"cooled\" board.",
            "outer true odd (experiment): Danger",
            "part true always (arming_always): ",
        ]
    );
    // The dangerous ones come first, at any depth.
    let caution = project
        .caution(TOP)
        .expect("graph has blocks to know about");
    let lines: Vec<_> = caution
        .text
        .lines()
        .map(|line| line.split(':').next())
        .collect();
    assert_eq!(
        lines,
        [
            Some("o/odd (experiment)"),
            Some("p/always (arming_always)"),
            Some("note (notice)")
        ]
    );
    assert!(caution.is_dangerous);
    assert_eq!(project.caution("none.nfgraph"), None);

    let blocks: String = (0..7)
        .map(|n| format!("block n{n} module=notice {{ at 0 0; }}\n"))
        .collect();
    let project = snapshot(&support::common::arming::project(&blocks, &[]));
    let caution = project
        .caution(TOP)
        .expect("graph has blocks to know about");
    assert!(!caution.is_dangerous);
    assert_eq!(caution.text.lines().count(), 5);
    assert!(caution.text.ends_with("\nand 3 more"));
}

/// The drawing has the signs of the blocks and the look of the wires, also from an
/// instance and for an inport.
#[test]
fn a_drawing_has_signs_and_permits() {
    let workspace = open(&files(), flat::NAME);
    let view = workspace.view(Origin::User);
    let query = view.query().expect("files are readable");
    let count = |graph: Option<&str>, part: &str| {
        let svg = query.drawing(graph).expect("graph is drawn");
        svg.matches(part).count()
    };
    let (sign, permit) = ("fill=\"#ffc107\"", "stroke=\"#c80a9a\"");
    // Two instances with a dangerous block, and the entry of the legend.
    assert_eq!(count(None, sign), 3);
    assert!(count(None, permit) >= 2);
    assert_eq!(count(Some("part"), sign), 2);
    assert!(count(Some("part"), permit) >= 4);
    assert!(count(Some("outer"), permit) >= 3);
    let harmless = open(&support::common::arming::project("", &[]), flat::NAME);
    let view = harmless.view(Origin::User);
    let query = view.query().expect("files are readable");
    let svg = query.drawing(None).expect("graph is drawn");
    assert!(!svg.contains("ffc107") && !svg.contains("c80a9a"));
}

/// A graph with a dangerous block in a hidden graph looks like one without.
#[test]
fn a_drawing_for_an_ai_client_has_nothing_of_hidden_graphs() {
    let ai = "ai default=edit { level \"part.nfgraph\" off; }";
    let workspace = open_for_ai(&files(), flat::NAME, ai);
    let view = workspace.view(Origin::Ai);
    let query = view.query().expect("files are readable");
    let svg = query.drawing(Some("top.nfgraph")).expect("graph is drawn");
    assert!(!svg.contains("arming_always"));
    assert!(svg.contains("o: graph outer"));
    // One of its own.
    assert!(svg.contains("odd (experiment): Dangerous module"));
}
