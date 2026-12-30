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

//! Labels: each wire through one counts as the direct wire.

mod common;

use common::flat::{output, report, with_graph};
use common::labels::{Tags, with_labels};
use common::nested::{Nested, SOURCES, lines, project as nested};
use common::projects::{Files, complete, load, project, servo_wave, texts};
use common::scenarios::loop_files;
use nf_core::compile::{compile, computed, execution_order, param_quantities};

/// Returns the example projects that compile, with the name of the project file.
fn examples() -> [(&'static str, Files); 6] {
    [
        ("bench.nfproj", project("bench")),
        ("bench-lib.nfproj", project("bench-lib")),
        ("servo-wave.nfproj", servo_wave()),
        ("loop-sim.nfproj", loop_sim()),
        ("sim.nfproj", complete("sim")),
        ("free.nfproj", complete("free")),
    ]
}

/// Returns the project `loop-sim` with the catalog of the simulation.
fn loop_sim() -> Files {
    let files = loop_files().into_iter();
    files
        .filter_map(|(path, bytes)| Some((path.strip_prefix("../")?.to_owned(), bytes)))
        .collect()
}

/// Output files by name. The manifest is without the digests of the graph files.
fn outputs(files: &Files, name: &str) -> (Vec<(String, String)>, Vec<String>) {
    let project = load(files, name).unwrap_or_else(|errors| panic!("{errors:#?}"));
    let compiled = compile(&project);
    let compiled = compiled.unwrap_or_else(|errors| panic!("{:#?}", texts(&errors)));
    let outputs = compiled.files.into_iter().map(|file| {
        let text = String::from_utf8(file.bytes).expect("output is UTF-8");
        let is_graph = |line: &&str| line.starts_with("source ") && line.contains(".nfgraph\" ");
        let text = match file.name.ends_with(".nfman") {
            true => {
                let (graphs, others): (Vec<_>, Vec<_>) = text.lines().partition(is_graph);
                assert!(!graphs.is_empty());
                others.join("\n")
            }
            false => text,
        };
        (file.name, text)
    });
    let outputs = outputs.collect();
    (outputs, messages(&texts(&compiled.diagnostics)))
}

/// Returns the lines of diagnostics without their positions, sorted.
fn messages(lines: &[String]) -> Vec<String> {
    let without_position = |line: &String| {
        let mut parts = line.splitn(4, ':');
        let path = parts.next().expect("line has a path").to_owned();
        path + parts.last().expect("line has a message")
    };
    let mut lines: Vec<_> = lines.iter().map(without_position).collect();
    lines.sort();
    lines
}

#[test]
fn examples_with_labels_give_the_output_of_the_direct_wires() {
    for (name, files) in examples() {
        let direct = load(&files, name).expect("project loads");
        for tags in [Tags::PerReader, Tags::Shared] {
            let (files_with_labels, count) = with_labels(&files, tags);
            assert!(count > 0, "{name}");
            let (found, expected) = (outputs(&files_with_labels, name), outputs(&files, name));
            assert_eq!(found, expected, "{name} {tags:?}");

            let labelled = load(&files_with_labels, name).expect("project loads");
            assert_eq!(computed(&labelled), computed(&direct), "{name}");
            assert_eq!(execution_order(&labelled), execution_order(&direct));
            assert_eq!(param_quantities(&labelled), param_quantities(&direct));
        }
    }
}

const TIME: &str = "block time module=elapsed { at 0 0; arg s=fast; }\n";

/// Reports the project with `nodes` after the sources of the schedules; line 6 is the
/// first one.
fn found(nodes: &str, graphs: &[(&str, &str)]) -> (bool, Vec<String>) {
    report(&nested(nodes, graphs))
}

/// Checks the findings of a project that does not compile.
fn refused(nodes: &str, expected: &[&str]) {
    let (compiles, found) = found(nodes, &[]);
    assert_eq!(found, expected, "{nodes}");
    assert!(!compiles, "{nodes}");
}

#[test]
fn a_label_closes_a_feedback_loop() {
    let top = "label back from=\"b.out\" { at 0 0; tag t1 { at 0 0; }; tag t2 { at 0 0; }; }
block a module=sum { at 0 0; arg s=fast; input a from=\"back.t1\"; }
block b module=sum { at 0 0; arg s=fast; input a from=\"a.out\"; input b from=\"back.t2\"; }
";
    let files = nested(top, &[]);
    let info = |place: &str| format!("top.nfgraph:{place} reads b.out of the previous run");
    let infos = vec![
        info("7:42: info: [feedback info]: a.a"),
        info("8:64: info: [feedback info]: b.b"),
    ];
    assert_eq!(report(&files), (true, infos));
    assert_eq!(
        lines(&files, "flat.nfnet", &["feedback", "mod"]),
        [
            "mod clock clock fast 1000",
            "feedback a b.out",
            "mod a sum fast b.out - -",
            "feedback b b.out",
            "mod b sum fast a.out b.out -",
            "mod divide divide fast slow 100",
        ]
    );
}

#[test]
fn a_label_keeps_the_rates_of_its_source_and_readers() {
    let top = "label l from=\"time.t\" { at 0 0; tag t { at 0 0; }; }
block r module=wait { at 0 0; arg s=slow; input t from=\"l.t\"; }
block time module=elapsed { at 0 0; arg s=fast; }
";
    let rates = lines(&nested(top, &[]), "flat.nfnet", &["rate", "mod"]);
    assert_eq!(
        rates,
        [
            "mod clock clock fast 1000",
            "mod time elapsed fast",
            "mod divide divide fast slow 100",
            "rate t time.t fast 1000 slow 100",
            "mod r wait slow time.t",
        ]
    );
}

#[test]
fn a_label_belongs_to_no_stage() {
    let top = format!(
        "{SOURCES}label l from=\"time.t\" {{ at 0 0; tag t {{ at 0 0; }}; }}
block r module=wait {{ at 0 0; arg s=fast; input t from=\"l.t\"; }}
{TIME}"
    );
    let staged = |block: &str| {
        let stages = format!("stage one\nstage two {{ include {block}; }}");
        let nested = Nested {
            lists: "",
            stages: &stages,
            top: &top,
            files: &[],
        };
        nested.files()
    };
    assert_eq!(report(&staged("r")), (true, vec![]));
    assert_eq!(
        report(&staged("time")),
        (
            false,
            vec![
                "top.nfgraph:7:43: error: [stage error]: Invalid read of time.t in stage one, defined in later stage two"
                    .to_owned()
            ]
        )
    );
}

/// Graph with labels behind its inport and in front of its outports.
const PART: &str = "schedule run
inport in { at 0 0; }
outport out from=\"done.t\" { at 0 0; }
outport same from=\"in_label.t2\" { at 0 0; }
label done from=\"sum.out\" { at 0 0; tag t { at 0 0; }; }
label in_label from=\"in\" { at 0 0; tag t1 { at 0 0; }; tag t2 { at 0 0; }; }
block sum module=sum { at 0 0; arg s=run; input a from=\"in_label.t1\"; }
";

#[test]
fn labels_work_at_the_ports_of_nested_graphs() {
    let top = "label l from=\"p.same\" { at 0 0; tag t { at 0 0; }; }
label m from=\"p.out\" { at 0 0; tag t { at 0 0; }; }
label time_label from=\"time.t\" { at 0 0; tag t { at 0 0; }; }
block p graph=\"wrap\" { at 0 0; arg run=fast; input in from=\"time_label.t\"; }
block r module=wait { at 0 0; arg s=fast; input t from=\"l.t\"; }
block s module=wait { at 0 0; arg s=fast; input t from=\"m.t\"; }
block time module=elapsed { at 0 0; arg s=fast; }
";
    let wrap = "schedule run
inport in { at 0 0; }
outport out from=\"l.t\" { at 0 0; }
outport same from=\"part.same\" { at 0 0; }
label i from=\"in\" { at 0 0; tag t { at 0 0; }; }
label l from=\"part.out\" { at 0 0; tag t { at 0 0; }; }
block part graph=\"part\" { at 0 0; arg run=run; input in from=\"i.t\"; }
";
    let expected = [
        "mod clock clock fast 1000",
        "mod time elapsed fast",
        "mod p/part/sum sum fast time.t - -",
        "mod r wait fast time.t",
        "mod s wait fast p/part/sum.out",
        "mod divide divide fast slow 100",
    ];
    let own = nested(top, &[("part", PART), ("wrap", wrap)]);
    assert_eq!(report(&own), (true, vec![]));
    assert_eq!(lines(&own, "flat.nfnet", &["mod"]), expected);

    let library = Nested {
        lists: "library lib path=\"lib\" version=\"1.0\"",
        stages: "",
        top: &format!("{SOURCES}{}", top.replace("\"wrap\"", "\"lib/wrap\"")),
        files: &[
            (
                "lib/lib.nflib",
                "name lib\nversion \"1.0.0\"\ngraph part \"part.nfgraph\"\ngraph wrap \"wrap.nfgraph\"\n",
            ),
            ("lib/part.nfgraph", PART),
            ("lib/wrap.nfgraph", wrap),
        ],
    };
    let library = library.files();
    assert_eq!(report(&library), (true, vec![]));
    assert_eq!(lines(&library, "flat.nfnet", &["mod"]), expected);
}

#[test]
fn a_loop_of_wires_through_labels_is_an_error() {
    let part = "inport in { at 0 0; }
outport out from=\"l.t\" { at 0 0; }
label l from=\"in\" { at 0 0; tag t { at 0 0; }; }
";
    let top = "label back from=\"p.out\" { at 0 0; tag t { at 0 0; }; }
block p graph=part { at 0 0; input in from=\"back.t\"; }
";
    assert_eq!(
        found(top, &[("part", part)]),
        (
            false,
            vec!["top.nfgraph:7:39: error: [graph error]: Recursive wire p.out".to_owned()]
        )
    );
}

#[test]
fn an_error_of_a_wire_is_at_the_reader_and_names_the_source() {
    let label = "label l from=\"flag.high\" { at 0 0; tag t { at 0 0; }; }\n";
    let flag = "block flag module=every { at 0 0; arg count=3; }\n";
    refused(
        &format!(
            "{label}{flag}block r module=wait {{ at 0 0; arg s=fast; input t from=\"l.t\"; }}\n"
        ),
        &["top.nfgraph:8:51: error: [type error]: Expected float for t, found bool of flag.high"],
    );
}

#[test]
fn a_label_without_a_source_is_an_error_once_something_reads_it() {
    let label = "label l { at 0 0; tag t1 { at 0 0; }; tag t2 { at 0 0; }; }\n";
    refused(
        &format!(
            "{label}block r module=sum {{ at 0 0; arg s=fast; input a from=\"l.t1\"; input b from=\"l.t2\"; }}\n"
        ),
        &["top.nfgraph:6:7: error: [graph error]: Missing source of label l"],
    );
    let unread = "top.nfgraph:6:7: info: [label info]: Unused label l".to_owned();
    assert_eq!(found(label, &[]), (true, vec![unread]));
}

#[test]
fn a_label_and_a_block_have_different_names() {
    refused(
        &format!(
            "label time from=\"time.t\" {{ at 0 0; tag t1 {{ at 0 0; }}; }}
{TIME}block r module=wait {{ at 0 0; arg s=fast; input t from=\"time.t1\"; }}\n"
        ),
        &["top.nfgraph:6:7: error: [name error]: Duplicate label time, also block"],
    );
    // The other items of a graph have names of their own.
    let part = "schedule l
param l type=float quantity=\"1\" default=1
inport l quantity=\"time\" { at 0 0; }
outport l from=\"l.l\" { at 0 0; }
label l from=\"l\" { at 0 0; tag l { at 0 0; }; }
block r module=wait { at 0 0; arg s=l; input t from=\"l.l\"; }
block k module=gain { at 0 0; arg s=l; input in from=\"l\"; input k param=l; }
";
    let top =
        format!("{TIME}block p graph=part {{ at 0 0; arg l=fast; input l from=\"time.t\"; }}\n");
    assert_eq!(found(&top, &[("part", part)]), (true, vec![]));
}

/// Each later label has the error, whether something reads the labels or not.
#[test]
fn a_signal_has_one_label() {
    let labels = "label a from=\"time.t\" { at 0 0; }
label b from=\"time.t\" { at 0 0; tag t { at 0 0; }; }
label c from=\"time.t\" { at 0 0; }
";
    let readers =
        "block r module=sum { at 0 0; arg s=fast; input a from=\"b.t\"; input b from=\"b.t\"; }\n";
    for readers in ["", readers] {
        let (compiles, found) = found(&format!("{labels}{readers}{TIME}"), &[]);
        assert!(!compiles);
        let found: Vec<_> = { found.iter() }
            .filter(|own| own.contains("error"))
            .collect();
        assert_eq!(
            found,
            [
                "top.nfgraph:7:7: error: [graph error]: Duplicate label b of time.t, has label a",
                "top.nfgraph:8:7: error: [graph error]: Duplicate label c of time.t, has label a",
            ]
        );
    }
    // The label of each graph names its own signal.
    let part = "inport in { at 0 0; }\nlabel a from=\"in\" { at 0 0; }\n";
    let top = format!(
        "label a from=\"time.t\" {{ at 0 0; }}
block p graph=part {{ at 0 0; input in from=\"time.t\"; }}\n{TIME}"
    );
    assert!(found(&top, &[("part", part)]).0);
}

#[test]
fn a_label_feeds_no_label() {
    let reader = "block r module=wait { at 0 0; arg s=fast; input t from=\"b.t\"; }\n";
    let first = "label a from=\"time.t\" { at 0 0; tag t { at 0 0; }; }\n";
    for (source, headline) in [
        ("a.t", "Invalid source a.t of label b, names label"),
        ("a.no", "Invalid source a.no of label b, names label"),
        ("b.t", "Invalid source b.t of label b, names label"),
    ] {
        let second = format!("label b from=\"{source}\" {{ at 0 0; tag t {{ at 0 0; }}; }}\n");
        let use_of_first = "block s module=wait { at 0 0; arg s=fast; input t from=\"a.t\"; }\n";
        refused(
            &format!("{first}{second}{reader}{use_of_first}{TIME}"),
            &[&format!(
                "top.nfgraph:7:9: error: [graph error]: {headline}"
            )],
        );
    }
}

#[test]
fn unknown_sources_and_tags_are_errors_of_the_wire_that_names_them() {
    let reader = |from: &str| {
        format!(
            "block r module=sum {{ at 0 0; arg s=fast; input a from=\"{from}\"; input b from=\"{from}\"; }}\n"
        )
    };
    let label =
        |from: &str| format!("label l from=\"{from}\" {{ at 0 0; tag t {{ at 0 0; }}; }}\n");
    for source in ["no.t", "no", "time.no"] {
        refused(
            &format!("{}{}{TIME}", label(source), reader("l.t")),
            &[&format!(
                "top.nfgraph:6:9: error: [reference error]: Unknown source {source}"
            )],
        );
    }
    for source in ["l.no", "l"] {
        let used = "block u module=wait { at 0 0; arg s=fast; input t from=\"l.t\"; }\n";
        refused(
            &format!("{}{}{TIME}{used}", label("time.t"), reader(source)),
            &[
                &format!("top.nfgraph:7:50: error: [reference error]: Unknown source {source}"),
                &format!(
                    "top.nfgraph:7:{}: error: [reference error]: Unknown source {source}",
                    67 + source.len()
                ),
            ],
        );
    }
}

#[test]
fn a_label_that_nothing_reads_counts_as_no_reader() {
    let label = "label l from=\"time.t\" { at 0 0; tag t { at 0 0; }; }\n";
    let info = "top.nfgraph:6:7: info: [label info]: Unused label l";
    let nodes = format!("{label}{TIME}");
    assert_eq!(found(&nodes, &[]), (true, vec![info.to_owned()]));
    // The output has nothing of it.
    let text = |nodes: &str| output(&nested(nodes, &[]), "flat.nfnet");
    assert_eq!(text(&nodes), text(TIME));
    // One read tag is enough for the label.
    let nodes = "label l from=\"time.t\" { at 0 0; tag t { at 0 0; }; tag u { at 0 0; }; }
block r module=wait { at 0 0; arg s=fast; input t from=\"l.u\"; }
";
    assert_eq!(found(&format!("{nodes}{TIME}"), &[]), (true, vec![]));
}

#[test]
fn an_inport_behind_an_unread_label_is_unread() {
    let top = |part: &str| {
        let block = "block p graph=part { at 0 0; input in from=\"time.t\"; }\n";
        found(&format!("{TIME}{block}"), &[("part", part)])
    };
    let direct = top("inport in { at 0 0; }\n");
    let (compiles, mut labelled) =
        top("inport in { at 0 0; }\nlabel l from=\"in\" { at 0 0; tag t { at 0 0; }; }\n");
    let info = "part.nfgraph:3:7: info: [label info]: Unused label l".to_owned();
    assert!(labelled.contains(&info), "{labelled:?}");
    labelled.retain(|line| *line != info);
    assert_eq!((compiles, labelled), direct);
}

#[test]
fn an_unused_library_graph_has_no_info_of_its_labels() {
    let files = Nested {
        lists: "library lib path=\"lib\" version=\"1.0\"",
        stages: "",
        top: SOURCES,
        files: &[
            (
                "lib/lib.nflib",
                "name lib\nversion \"1.0.0\"\ngraph part \"part.nfgraph\"\n",
            ),
            (
                "lib/part.nfgraph",
                "inport in { at 0 0; }\nlabel l from=\"in\" { at 0 0; tag t { at 0 0; }; }\n",
            ),
        ],
    };
    assert_eq!(report(&files.files()), (true, vec![]));
}

#[test]
fn a_label_of_the_top_graph_reads_no_inport() {
    let files = with_graph("label l from=\"in\" { at 0 0; tag t { at 0 0; }; }\n");
    assert_eq!(
        report(&files),
        (
            false,
            vec![
                "top.nfgraph:2:7: info: [label info]: Unused label l".to_owned(),
                "top.nfgraph:2:9: error: [reference error]: Unknown source in".to_owned(),
            ]
        )
    );
}
