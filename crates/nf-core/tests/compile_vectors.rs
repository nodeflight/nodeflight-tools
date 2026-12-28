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

//! Vectors on the wires of projects: size, quantity and schedule.

mod common;

use common::descriptions::file;
use common::filters::{COEF, TIME, notch, project};
use common::flat::{output, report};
use common::nested::lines;
use common::projects::{Files, edit, texts};
use common::scenarios::{add, load};
use nf_core::catalog::Descriptions;
use nf_core::compile::bench::build;
use nf_core::compile::{compile, scenario::resolve};
use nf_core::netlist::{PathMap, check};

/// Library graph with one source of coefficients for two filters. Its coefficients
/// leave it, and those of `more` enter.
const AXES: &str = r#"schedule run
schedule other
param speed type=float quantity="angle/time" default=1257
inport in quantity="x" { at 0 0; }
inport more { at 0 0; }
outport coef from="c.coef" { at 0 0; }
outport same from="more" { at 0 0; }
block c module=notch_coef_f { at 0 0; arg schedule=run width=126 min=300; input frequency param=speed; }
block x module=notch_apply_f { at 0 0; arg schedule=run; input in from="in"; input coef from="c.coef"; }
block y module=notch_apply_f { at 0 0; arg schedule=other; input in from="in"; input coef from="more"; }
"#;

fn axes(name: &str, run: &str, other: &str, more: &str) -> String {
    format!(
        "block {name} graph=axes {{ at 0 0; arg run={run} other={other}; input in from=\"time.t\"; input more {more}; }}\n"
    )
}

/// Reports a project with `COEF` and `TIME` before `nodes`, which start on line 9.
fn found(nodes: &str) -> (bool, Vec<String>) {
    let top = format!("{COEF}{TIME}{nodes}");
    report(&project(&top, &[("axes", AXES)]))
}

fn refused(nodes: &str, expected: &[&str]) {
    let (compiles, found) = found(nodes);
    assert_eq!(found, expected, "{nodes}");
    assert!(!compiles, "{nodes}");
}

#[test]
fn one_source_feeds_three_filters() {
    let nodes: String = ["nx", "ny", "nz"]
        .map(|name| notch(name, "fast", "nc.coef"))
        .concat();
    assert_eq!(found(&nodes), (true, vec![]));
    let files = project(&format!("{COEF}{TIME}{nodes}"), &[]);
    let expected = [
        "nc notch_coef_f fast @speed 126 300",
        "nx notch_apply_f fast time.t nc.coef",
        "ny notch_apply_f fast time.t nc.coef",
        "nz notch_apply_f fast time.t nc.coef",
    ];
    let mods = lines(&files, "flat.nfnet", &["mod"]);
    let mods: Vec<_> = mods
        .iter()
        .map(|line| line.trim_start_matches("mod "))
        .filter(|line| line.starts_with('n'))
        .collect();
    assert_eq!(mods, expected);
    assert!(!output(&files, "flat.nfnet").contains("size"));
}

#[test]
fn a_vector_passes_the_ports_of_graphs() {
    let nodes = [
        axes("a", "fast", "fast", "from=\"nc.coef\""),
        axes("b", "fast", "fast", "from=\"a.coef\""),
        axes("c", "slow", "fast", "from=\"b.same\""),
        notch("after", "slow", "c.coef"),
        notch("last", "fast", "c.same"),
    ]
    .concat();
    let (compiles, texts) = found(&nodes);
    assert!(compiles, "{texts:#?}");
    let files = project(&format!("{COEF}{TIME}{nodes}"), &[("axes", AXES)]);
    let mods = lines(&files, "flat.nfnet", &["mod"]);
    for line in [
        "mod a/x notch_apply_f fast time.t a/c.coef",
        "mod a/y notch_apply_f fast time.t nc.coef",
        "mod b/y notch_apply_f fast time.t a/c.coef",
        "mod c/y notch_apply_f fast time.t a/c.coef",
        "mod after notch_apply_f slow time.t c/c.coef",
        "mod last notch_apply_f fast time.t a/c.coef",
    ] {
        assert!(mods.iter().any(|found| found == line), "{line}\n{mods:#?}");
    }
}

/// Returns a project whose top graph and whose library graph `axes` have
/// filters. The one of the library runs `run` and `other`.
fn with_library(run: &str, other: &str) -> Files {
    let used =
        axes("a", run, other, "from=\"nc.coef\"").replace("graph=axes", "graph=\"lib/axes\"");
    let top = format!("{COEF}{TIME}{used}{}", notch("n", "fast", "a.same"));
    let mut files = project(&top, &[("own", "")]);
    let library =
        "nodeflight-library version=1\nname lib\nversion \"0.1.0\"\ngraph axes \"axes.nfgraph\"\n";
    files.insert("lib/l.nflib".to_owned(), library.into());
    let graph = format!("nodeflight-graph version=1\n{AXES}");
    files.insert("lib/axes.nfgraph".to_owned(), graph.into_bytes());
    let list = "library lib path=\"lib\" version=\"0.1\"";
    edit(
        &mut files,
        "flat.nfproj",
        "graph own \"own.nfgraph\";",
        list,
    );
    files
}

#[test]
fn a_library_graph_takes_and_gives_vectors() {
    let files = with_library("fast", "fast");
    assert_eq!(report(&files), (true, vec![]));
    let mods = lines(&files, "flat.nfnet", &["mod"]);
    for line in [
        "mod a/x notch_apply_f fast time.t a/c.coef",
        "mod a/y notch_apply_f fast time.t nc.coef",
        "mod n notch_apply_f fast time.t nc.coef",
    ] {
        assert!(mods.iter().any(|found| found == line), "{line}\n{mods:#?}");
    }
    let (compiles, found) = report(&with_library("fast", "slow"));
    assert!(!compiles);
    let expected = "lib/axes.nfgraph:11:80: error: [schedule error]: Invalid vector between schedules, a/y.coef on slow reads nc.coef on fast";
    assert!(found.iter().any(|text| text == expected), "{found:#?}");
}

/// The filter reads whole coefficients, those of the previous run.
#[test]
fn a_feedback_on_one_schedule_is_valid() {
    let nodes = "block a module=notch_apply_f { at 0 0; arg schedule=fast; input in from=\"time.t\"; input coef from=\"loop.coef\"; }
block turn module=gain { at 0 0; arg s=fast; input in from=\"a.out\"; input k param=back; }
param back type=float quantity=\"angle/time/time\" default=1
block loop module=notch_coef_f { at 0 0; arg schedule=fast width=126 min=300; input frequency from=\"turn.out\"; }
";
    let (compiles, texts) = found(nodes);
    assert!(compiles, "{texts:#?}");
    let feedback: Vec<_> = texts
        .iter()
        .filter(|text| text.contains("feedback info"))
        .collect();
    assert_eq!(feedback.len(), 1, "{texts:#?}");
    assert!(
        feedback[0].contains("a.coef reads loop.coef of the previous run"),
        "{feedback:?}"
    );
}

#[test]
fn both_ends_have_one_size() {
    let lowpass = "block lc module=lowpass2_coef_f { at 0 0; arg schedule=fast min=300; input cutoff param=speed; }\n";
    let apply = |coef: &str| notch("n", "fast", coef);
    refused(
        &format!("{}{lowpass}", apply("lc.coef")),
        &[
            "top.nfgraph:9:94: error: [type error]: Expected float size 4 for coef, found float size 3 of lc.coef",
        ],
    );
    refused(
        &apply("time.t"),
        &[
            "top.nfgraph:9:94: error: [type error]: Expected float size 4 for coef, found float of time.t",
        ],
    );
    refused(
        "block v module=show { at 0 0; arg s=fast; input in from=\"nc.coef\"; }\n",
        &[
            "top.nfgraph:9:52: error: [type error]: Expected float for in, found float size 4 of nc.coef",
        ],
    );
    refused(
        "block n module=notch_apply_f { at 0 0; arg schedule=fast; input in from=\"time.t\"; input coef param=speed; }\n",
        &[
            "top.nfgraph:9:94: error: [type error]: Expected float size 4 for coef, found float of speed",
        ],
    );
    // Through the ports of an instance.
    refused(
        &axes("a", "fast", "fast", "param=speed"),
        &[
            "top.nfgraph:9:90: error: [type error]: Expected float size 4 for more, found float of speed",
        ],
    );
    refused(
        &format!(
            "{}block v module=show {{ at 0 0; arg s=fast; input in from=\"a.same\"; }}\n",
            axes("a", "fast", "fast", "from=\"nc.coef\"")
        ),
        &[
            "top.nfgraph:10:52: error: [type error]: Expected float for in, found float size 4 of a.same",
        ],
    );
}

#[test]
fn an_inport_has_one_size() {
    let part = "schedule run
inport coef { at 0 0; }
inport in quantity=\"x\" { at 0 0; }
block a module=notch_apply_f { at 0 0; arg schedule=run; input in from=\"in\"; input coef from=\"coef\"; }
block b module=lowpass2_apply_f { at 0 0; arg schedule=run; input in from=\"in\"; input coef from=\"coef\"; }
";
    assert_eq!(
        report(&project("", &[("part", part)])),
        (
            false,
            vec!["part.nfgraph:6:92: error: [type error]: Expected float size 3 for coef, found float size 4 of coef".to_owned()]
        )
    );
}

/// Both have the size 4 and the symbol `1`.
#[test]
fn the_quantity_tells_the_filter() {
    let band = "block b module=bandpass_apply_f { at 0 0; arg schedule=fast; input in from=\"time.t\"; input coef from=\"nc.coef\"; }\n";
    refused(
        band,
        &[
            "top.nfgraph:9:97: error: [quantity error]: Expected bandpass_coef for coef, found notch_coef of nc.coef",
        ],
    );
}

#[test]
fn both_ends_have_one_schedule() {
    refused(
        &notch("n", "slow", "nc.coef"),
        &[
            "top.nfgraph:9:83: error: [schedule error]: Invalid vector between schedules, n.coef on slow reads nc.coef on fast",
        ],
    );
    // The error is at the reading block in its graph, once per instance.
    refused(
        &[
            axes("a", "slow", "slow", "from=\"nc.coef\""),
            axes("b", "fast", "slow", "from=\"b.coef\""),
            axes("c", "slow", "fast", "from=\"nc.coef\""),
        ]
        .concat(),
        &[
            "axes.nfgraph:11:80: error: [schedule error]: Invalid vector between schedules, a/y.coef on slow reads nc.coef on fast",
            "axes.nfgraph:11:80: error: [schedule error]: Invalid vector between schedules, b/y.coef on slow reads b/c.coef on fast",
        ],
    );
    // A single value stays valid.
    let single = "block v module=show { at 0 0; arg s=slow; input in from=\"time.t\"; }\n";
    let (compiles, texts) = found(single);
    assert!(compiles, "{texts:#?}");
}

#[test]
fn a_label_passes_a_vector() {
    let label = "label l from=\"nc.coef\" { at 0 0; tag t { at 0 0; }; }\n";
    let nodes = |schedule| format!("{label}{}", notch("n", schedule, "l.t"));
    assert_eq!(found(&nodes("fast")), (true, vec![]));
    let (compiles, texts) = found(&nodes("slow"));
    assert!(!compiles);
    assert_eq!(texts.len(), 1, "{texts:#?}");
    let reason =
        "[schedule error]: Invalid vector between schedules, n.coef on slow reads nc.coef on fast";
    assert!(texts[0].ends_with(reason), "{texts:#?}");
}

/// The error of the argument stands alone.
#[test]
fn an_unknown_schedule_gives_no_second_error() {
    refused(
        &notch("n", "none", "nc.coef"),
        &["top.nfgraph:9:44: error: [reference error]: Unknown schedule none"],
    );
}

/// Returns the findings of a scenario, or those of its bench, on a project with
/// one filter.
fn simulated(scenario: &str) -> Vec<String> {
    let top = format!("{COEF}{TIME}{}", notch("n", "fast", "nc.coef"));
    let mut files = project(&top, &[]);
    let mut modules = Files::new();
    add(&mut modules, "sim/catalog/modules", "modules");
    for name in ["sim_in", "sim_out", "sch_sim", "sch_decim"] {
        let path = format!("modules/{name}.nfmod");
        files.insert(format!("catalog/{path}"), modules[&path].clone());
    }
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
fn a_vector_is_no_signal_of_a_scenario() {
    let refused = |place: &str| {
        format!(
            "s.nfscen:{place}: error: [type error]: Expected float or bool for nc.coef, found float size 4"
        )
    };
    assert_eq!(simulated("record \"n.out\"\n"), [""; 0]);
    assert_eq!(simulated("record \"nc.coef\"\n"), [refused("5:8")]);
    let check = "check \"nc.coef\" { range max=1; }\n";
    assert_eq!(simulated(check), [refused("5:7")]);
    let cut = "cut nc\nstimulus \"nc.coef\" { constant 1; }\nrecord \"n.out\"\n";
    assert_eq!(simulated(cut), [refused("6:10")]);
    assert_eq!(simulated("cut nc\nrecord \"n.out\"\n"), [refused("1:1")]);
}

/// The loader checks the size, and neither the quantity nor the schedule.
#[test]
fn a_netlist_has_the_rules_of_the_loader() {
    let files = project("", &[]);
    let paths = files.keys();
    let descriptions: Vec<_> = paths
        .filter(|path| path.ends_with(".nfmod") || path.ends_with(".nfunits"))
        .map(|path| {
            file(
                path,
                std::str::from_utf8(&files[path]).expect("file is UTF-8"),
            )
        })
        .collect();
    let catalog = Descriptions::read(&descriptions).expect("descriptions are valid");
    let catalog = catalog.into_catalog(None).expect("no target is needed");
    let found = |line: &str| {
        let text = format!(
            "begin s 0.1\nsch fast 2\nsch slow 1\nmod c clock fast 1000\nmod d divide fast slow 100\nmod time elapsed fast\nmod nc notch_coef_f fast time.t 126 300\n{line}\nend s\n"
        );
        let netlist = file("s.nfnet", &text);
        let found = check(netlist, &PathMap::default(), Some(&catalog));
        texts(&found)
    };
    assert_eq!(found("mod n notch_apply_f slow time.t nc.coef"), [""; 0]);
    assert_eq!(found("mod n bandpass_apply_f fast time.t nc.coef"), [""; 0]);
    for line in [
        "mod n lowpass2_apply_f fast time.t nc.coef",
        "mod n notch_apply_f fast time.t time.t",
    ] {
        let found = found(line);
        assert_eq!(found.len(), 1, "{line}: {found:?}");
        assert!(found[0].contains("Bad type"), "{found:?}");
    }
}
