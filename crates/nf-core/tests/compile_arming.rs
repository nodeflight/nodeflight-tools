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

//! Permits and warnings of modules in projects, scenarios and netlists.

mod common;

use common::arming::{GATE, MODULES, PATH, project};
use common::descriptions::file;
use common::flat::{NAME, output, report};
use common::projects::{Files, edit, texts};
use common::scenarios::{add, load};
use nf_core::catalog::Descriptions;
use nf_core::compile::bench::build;
use nf_core::compile::{compile, scenario::resolve};
use nf_core::netlist::{PathMap, check};

const NONE: [&str; 0] = [];

/// Reports the project with `nodes` after the block `gate`; line 8 is the first.
fn found(nodes: &str, graphs: &[(&str, &str)]) -> (bool, Vec<String>) {
    report(&project(&format!("{GATE}{nodes}"), graphs))
}

fn refused(nodes: &str, graphs: &[(&str, &str)], expected: &[&str]) {
    let (compiles, found) = found(nodes, graphs);
    assert_eq!(found, expected, "{nodes}");
    assert!(!compiles, "{nodes}");
}

#[test]
fn a_permit_feeds_permits() {
    let top = r#"block m module=motor { at 0 0; arg schedule=fast; input armed from="gate.out"; }
block l module=lamp { at 0 0; arg schedule=fast; }
block s module=arming_to_bool { at 0 0; arg schedule=fast; input in from="gate.out"; }
block e module=every { at 0 0; arg count=3; input on from="s.out"; }
block p graph=part { at 0 0; arg run=fast; input permit from="gate.out"; }
block after module=motor { at 0 0; arg schedule=fast; input armed from="p.same"; }
"#;
    let part = r#"schedule run
inport permit { at 0 0; }
outport same from="permit" { at 0 0; }
block m module=motor { at 0 0; arg schedule=run; input armed from="permit"; }
"#;
    let files = project(&format!("{GATE}{top}"), &[("part", part)]);
    assert_eq!(report(&files), (true, vec![]));
    let text = output(&files, "flat.nfnet");
    for line in [
        "mod gate arming_gate fast switch.high switch.high switch.high switch.high",
        "mod m motor fast gate.out -",
        "mod l lamp fast -",
        "mod p/m motor fast gate.out -",
        "mod after motor fast gate.out -",
    ] {
        assert!(text.lines().any(|found| found == line), "{line}\n{text}");
    }
}

#[test]
fn a_label_carries_a_permit() {
    let motor =
        "block m module=motor { at 0 0; arg schedule=fast; input armed from=\"armed.t\"; }\n";
    let label = |from: &str| {
        format!("label armed from=\"{from}\" {{ at 0 0; tag t {{ at 0 0; }}; }}\n{motor}")
    };
    assert_eq!(found(&label("gate.out"), &[]), (true, vec![]));
    let text = output(
        &project(&format!("{GATE}{}", label("gate.out")), &[]),
        "flat.nfnet",
    );
    assert!(text.contains("\nmod m motor fast gate.out -\n"), "{text}");
    refused(
        &label("switch.high"),
        &[],
        &[
            "top.nfgraph:9:63: error: [type error]: Expected arming for armed, found bool of switch.high, expected arming_gate between",
        ],
    );
}

#[test]
fn a_permit_comes_from_a_permit_only() {
    let motor = |input: &str| {
        format!("block m module=motor {{ at 0 0; arg schedule=fast; input armed {input}; }}\n")
    };
    refused(
        &motor("from=\"switch.high\""),
        &[],
        &[
            "top.nfgraph:8:63: error: [type error]: Expected arming for armed, found bool of switch.high, expected arming_gate between",
        ],
    );
    let time = "block time module=elapsed { at 0 0; arg s=fast; }\n";
    refused(
        &format!("{}{time}", motor("from=\"time.t\"")),
        &[],
        &[
            "top.nfgraph:8:63: error: [type error]: Expected arming for armed, found float of time.t",
        ],
    );
    let param = "param go type=bool default=#true\n";
    refused(
        &format!("{param}{}", motor("param=go")),
        &[],
        &[
            "top.nfgraph:9:63: error: [type error]: Expected arming for armed, found bool of go, expected arming_gate between",
        ],
    );
    refused(
        "block m module=motor { at 0 0; arg schedule=fast; }\n",
        &[],
        &["top.nfgraph:8:1: error: [argument error]: Missing input armed of m"],
    );
    refused(
        "block m module=motor { at 0 0; arg schedule=fast armed=#true; }\n",
        &[],
        &["top.nfgraph:8:50: error: [reference error]: Unknown argument armed of m"],
    );
}

#[test]
fn a_permit_feeds_nothing_else() {
    refused(
        "block e module=every { at 0 0; arg count=3; input on from=\"gate.out\"; }\n",
        &[],
        &[
            "top.nfgraph:8:54: error: [type error]: Expected bool for on, found arming of gate.out, expected arming_to_bool between",
        ],
    );
    refused(
        "block v module=show { at 0 0; arg s=fast; input in from=\"gate.out\"; }\n",
        &[],
        &["top.nfgraph:8:52: error: [type error]: Expected float for in, found arming of gate.out"],
    );
}

#[test]
fn the_type_passes_the_ports_of_graphs() {
    let part = r#"schedule run
inport permit { at 0 0; }
outport state from="switch.high" { at 0 0; }
block switch module=every { at 0 0; arg count=3; }
block m module=motor { at 0 0; arg schedule=run; input armed from="permit"; }
"#;
    let instance = |input: &str| {
        format!("block p graph=part {{ at 0 0; arg run=fast; input permit {input}; }}\n")
    };
    refused(
        &instance("from=\"switch.high\""),
        &[("part", part)],
        &[
            "top.nfgraph:8:57: error: [type error]: Expected arming for permit, found bool of switch.high, expected arming_gate between",
        ],
    );
    refused(
        &format!("param go type=bool default=#true\n{}", instance("param=go")),
        &[("part", part)],
        &[
            "top.nfgraph:9:57: error: [type error]: Expected arming for permit, found bool of go, expected arming_gate between",
        ],
    );
    let motor =
        "block m module=motor { at 0 0; arg schedule=fast; input armed from=\"p.state\"; }\n";
    refused(
        &format!("{}{motor}", instance("from=\"gate.out\"")),
        &[("part", part)],
        &[
            "top.nfgraph:9:63: error: [type error]: Expected arming for armed, found bool of p.state, expected arming_gate between",
        ],
    );
}

#[test]
fn a_param_has_no_permit() {
    let files = project("param go type=arming\n", &[]);
    let errors = common::projects::load(&files, NAME).expect_err("type is no type of a param");
    assert_eq!(
        errors,
        [
            "top.nfgraph:6:10: error: [schema error]: Invalid keyword arming, expected float, int, bool"
        ]
    );
}

const ALWAYS: &str = "block always module=arming_always { at 0 0; arg schedule=run; }\n";

#[test]
fn a_warning_is_given_once_per_block_of_a_file() {
    let part = format!("schedule run\n{ALWAYS}");
    let outer = "schedule run
block a graph=part { at 0 0; arg run=run; }
block b graph=part { at 0 0; arg run=run; }
";
    let top = r#"block p graph=outer { at 0 0; arg run=fast; }
block q graph=outer { at 0 0; arg run=slow; }
block force module=arming_from_bool { at 0 0; arg schedule=fast; input in from="switch.high"; }
block other module=notice { at 0 0; }
block silent module=experiment { at 0 0; }
"#;
    let graphs = [("part", part.as_str()), ("outer", outer), ("unused", &part)];
    assert_eq!(
        found(top, &graphs),
        (
            true,
            vec![
                "part.nfgraph:3:7: warning: [module warning]: always uses arming_always: Permit without an arming sequence: motors and other outputs can start as soon as the netlist is loaded.".to_owned(),
                "top.nfgraph:10:7: warning: [module warning]: force uses arming_from_bool: Permit in one step, without an arming sequence: a switch that is on when the netlist is loaded or the receiver connects can start motors and other outputs at once.".to_owned(),
                "top.nfgraph:11:7: warning: [module warning]: other uses notice: Needs a \"cooled\" board.".to_owned(),
                "unused.nfgraph:3:7: warning: [module warning]: always uses arming_always: Permit without an arming sequence: motors and other outputs can start as soon as the netlist is loaded.".to_owned(),
            ]
        )
    );
}

#[test]
fn a_warning_stays_beside_an_error() {
    let top = "block always module=arming_always { at 0 0; }\n";
    refused(
        top,
        &[],
        &[
            "top.nfgraph:8:1: error: [argument error]: Missing argument schedule of always",
            "top.nfgraph:8:7: warning: [module warning]: always uses arming_always: Permit without an arming sequence: motors and other outputs can start as soon as the netlist is loaded.",
        ],
    );
}

/// Returns a project with a library of the graphs `used` and `spare`, of which
/// it uses `graph`.
fn with_library(graph: &str) -> Files {
    let part = format!("nodeflight-graph version=1\nschedule run\n{ALWAYS}");
    let top = format!("block p graph=\"lib/{graph}\" {{ at 0 0; arg run=fast; }}\n");
    let mut files = project(&top, &[("own", "schedule run\n")]);
    let library = "nodeflight-library version=1\nname lib\nversion \"0.1.0\"\ngraph used \"used.nfgraph\"\ngraph spare \"spare.nfgraph\"\n";
    files.insert("lib/l.nflib".to_owned(), library.into());
    files.insert("lib/used.nfgraph".to_owned(), part.clone().into_bytes());
    files.insert("lib/spare.nfgraph".to_owned(), part.into_bytes());
    let own = "graph own \"own.nfgraph\";";
    edit(
        &mut files,
        "flat.nfproj",
        own,
        "library lib path=\"lib\" version=\"0.1\"",
    );
    files
}

#[test]
fn a_library_gives_the_warnings_of_the_graphs_in_use() {
    assert_eq!(
        report(&with_library("used")),
        (
            true,
            vec!["lib/used.nfgraph:3:7: warning: [module warning]: always uses arming_always: Permit without an arming sequence: motors and other outputs can start as soon as the netlist is loaded.".to_owned()]
        )
    );
}

/// Returns the findings of a scenario with the nodes `scenario` on the project, or
/// those of its bench.
fn simulated(top: &str, scenario: &str) -> Vec<String> {
    let mut files = project(&format!("{GATE}{top}"), &[]);
    let mut modules = Files::new();
    add(&mut modules, "sim/catalog/modules", "modules");
    for name in ["sim_in", "sim_out", "sch_sim", "sch_decim"] {
        let path = format!("modules/{name}.nfmod");
        files.insert(format!("catalog/{path}"), modules[&path].clone());
    }
    // Only modules of the simulation can drive the schedules.
    for (from, to) in [
        (
            "module=clock { at 0 0; arg s=fast f=1000; }",
            "module=sch_sim { at 0 0; arg schedule=fast frequency=1000; }",
        ),
        (
            "module=divide { at 0 0; arg in=fast out=slow f=100; }",
            "module=sch_decim { at 0 0; arg schedule_in=fast schedule_out=slow decimation_factor=10 out_frequency=100; }",
        ),
    ] {
        edit(&mut files, "top.nfgraph", from, to);
    }
    let scenario = format!(
        "nodeflight-scenario version=1\nproject \"flat.nfproj\"\ncatalog \"catalog\"\nduration 1.0\n{scenario}"
    );
    files.insert("s.nfscen".to_owned(), scenario.into_bytes());
    let loaded = load(&files, "s.nfscen").unwrap_or_else(|errors| panic!("{errors:#?}"));
    let bench = resolve(&loaded).and_then(|resolved| build(&loaded, &resolved));
    match bench.and_then(|bench| compile(&bench.project)) {
        Ok(compiled) => texts(&compiled.diagnostics),
        Err(errors) => texts(&errors),
    }
}

#[test]
fn a_permit_is_not_simulated() {
    let motor = "block time module=elapsed { at 0 0; arg s=fast; }
block m module=motor { at 0 0; arg schedule=fast; input armed from=\"gate.out\"; }\n";
    assert_eq!(simulated(motor, "record \"time.t\"\n"), NONE);
    assert_eq!(
        simulated(motor, "record \"gate.out\"\n"),
        ["s.nfscen:5:8: error: [type error]: Expected float or bool for gate.out, found arming"]
    );
    assert_eq!(
        simulated(motor, "check \"gate.out\" { range max=1; }\n"),
        ["s.nfscen:5:7: error: [type error]: Expected float or bool for gate.out, found arming"]
    );
    assert_eq!(
        simulated(
            motor,
            "cut gate\nstimulus \"gate.out\" { constant 1; }\nrecord \"time.t\"\n"
        ),
        ["s.nfscen:6:10: error: [type error]: Expected float or bool for gate.out, found arming"]
    );
    // A stimulus is no way out, so none is asked for.
    assert_eq!(
        simulated(motor, "cut gate\nrecord \"time.t\"\n"),
        ["s.nfscen:1:1: error: [type error]: Expected float or bool for gate.out, found arming"]
    );
}

#[test]
fn a_simulation_gives_the_warnings() {
    let top = "block time module=elapsed { at 0 0; arg s=fast; }
block other module=notice { at 0 0; }\n";
    assert_eq!(
        simulated(top, "record \"time.t\"\n"),
        [
            "top.nfgraph:9:7: warning: [module warning]: other uses notice: Needs a \"cooled\" board."
        ]
    );
}

/// Checks the lines of a stage after `begin`.
fn netlist(lines: &str) -> Vec<String> {
    let files = project("", &[]);
    let modules = ["catalog/modules/m.nfmod", PATH];
    let modules = modules.map(|path| {
        let text = std::str::from_utf8(&files[path]).expect("file is UTF-8");
        file(path, text)
    });
    let mut descriptions = modules.to_vec();
    let units = std::str::from_utf8(&files["catalog/units.nfunits"]).expect("file is UTF-8");
    descriptions.push(file("units.nfunits", units));
    let descriptions = Descriptions::read(&descriptions).expect("descriptions are valid");
    let catalog = descriptions
        .into_catalog(None)
        .expect("no target is needed");
    let text = format!("begin s 0.1\n{lines}end s\n");
    let found = check(file("main", &text), &PathMap::default(), Some(&catalog));
    found.iter().map(ToString::to_string).collect()
}

#[test]
fn a_netlist_links_permits() {
    let sources = "sch fast 1
mod c clock fast 1000
var go bool true
mod switch every 0.5 3 true - -
mod gate arming_gate fast switch.high switch.high switch.high switch.high
";
    let found = |line: &str| netlist(&format!("{sources}{line}\n"));
    assert_eq!(found("mod - motor fast gate.out -"), NONE);
    assert_eq!(found("mod - lamp fast -"), NONE);
    assert_eq!(
        found("mod - motor fast switch.high -"),
        ["main:7:18: error: [link error]: Bad type switch.high, need arming_gate"]
    );
    assert_eq!(
        found("mod - motor fast @go -"),
        ["main:7:18: error: [link error]: Bad type @go, need arming_gate"]
    );
    assert_eq!(
        found("mod e every 0.5 3 true - gate.out"),
        ["main:7:26: error: [link error]: Bad type gate.out, need arming_to_bool"]
    );
    assert_eq!(
        found("mod - show fast gate.out -"),
        ["main:7:17: error: [link error]: Bad type gate.out"]
    );
    assert_eq!(found("mod - motor fast - -").len(), 1);
    assert_eq!(found("mod - motor fast true -").len(), 1);
    assert_eq!(
        found("var x arming true"),
        ["main:7:7: error: [config error]: Unknown type arming"]
    );
}

#[test]
fn a_netlist_gives_a_warning_per_line() {
    assert_eq!(
        netlist(
            "sch fast 1\nmod c clock fast 1000\nmod a arming_always fast\nmod - arming_always fast\nmod - experiment\nmod n notice\n"
        ),
        [
            "main:4:1: warning: [module warning]: a uses arming_always: Permit without an arming sequence: motors and other outputs can start as soon as the netlist is loaded.",
            "main:5:1: warning: [module warning]: Unnamed block uses arming_always: Permit without an arming sequence: motors and other outputs can start as soon as the netlist is loaded.",
            "main:7:1: warning: [module warning]: n uses notice: Needs a \"cooled\" board.",
        ]
    );
    // A line with an error has it as well.
    let found = netlist("mod a arming_always slow\n");
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(MODULES.contains("Permit without"));
}
