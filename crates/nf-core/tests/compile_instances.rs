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

//! Instances of graphs in compiled projects.

mod common;

use std::collections::BTreeMap;

use common::flat::{build, output, report};
use common::nested::{Nested, SOURCES, lines, project};
use common::projects::{Files, load};
use nf_core::compile::{computed, param_quantities};

fn put(files: &mut Files, path: &str, text: &str) {
    files.insert(path.to_owned(), text.as_bytes().to_vec());
}

fn errors(files: &Files) -> Vec<String> {
    let (compiles, found) = report(files);
    assert!(!compiles, "{found:#?}");
    let is_error = |line: &&String| line.contains(" error: ");
    assert!(found.iter().all(|line| is_error(&line)), "{found:#?}");
    found
}

/// Returns the `mod` lines of a project that compiles, with the annotations of
/// delays.
fn mods(files: &Files) -> Vec<String> {
    let lines = lines(files, "flat.nfnet", &["mod", "feedback"]);
    let is_source = |line: &String| line.starts_with("mod clock") || line.starts_with("mod divide");
    lines.into_iter().filter(|line| !is_source(line)).collect()
}

/// Sum of an input and a param.
const OFFSET: &str = "schedule loop
param by type=float quantity=\"x\" default=1 min=-10 max=10
inport in { at 0 0; }
outport out from=\"add.out\" { at 0 0; }
block add module=sum { at 0 0; arg s=loop; input a from=\"in\"; input b param=by; }
";

#[test]
fn three_levels_get_hierarchical_names() {
    let middle = "schedule run
param by type=float quantity=\"x\" default=2 min=-5 max=5
inport in { at 0 0; }
outport out from=\"second.out\" { at 0 0; }
block first graph=offset { at 0 0; arg loop=run; param by from=by; input in from=\"in\"; }
block second graph=offset { at 0 0; arg loop=run; input in from=\"first.out\"; }
";
    let outer = "schedule a
schedule b
outport out from=\"twice.out\" { at 0 0; }
block t module=elapsed { at 0 0; arg s=b; }
block twice graph=middle { at 0 0; arg run=a; input in from=\"t.t\"; }
";
    let top = "block m graph=outer { at 0 0; arg a=fast b=slow; }
block n graph=outer { at 0 0; arg a=slow b=slow; }
block view module=show { at 0 0; arg s=fast; input in from=\"m.out\"; }
";
    let mut files = project(
        top,
        &[("middle", middle), ("offset", OFFSET), ("outer", outer)],
    );
    put(
        &mut files,
        "a.nfvars",
        "nodeflight-vars version=1
value \"m/twice/by\" 3
value \"m/twice/second/by\" 4
value \"n/twice/first/by\" 5
",
    );
    put(
        &mut files,
        "b.nfvars",
        "nodeflight-vars version=1\nvalue \"m/twice/by\" -3.5\n",
    );
    assert_eq!(
        mods(&files),
        [
            "mod m/t elapsed slow",
            "mod n/t elapsed slow",
            "mod n/twice/first/add sum slow n/t.t @n/twice/by -",
            "mod n/twice/second/add sum slow n/twice/first/add.out @n/twice/second/by -",
            "mod m/twice/first/add sum fast m/t.t @m/twice/by -",
            "mod m/twice/second/add sum fast m/twice/first/add.out @m/twice/second/by -",
            "mod view show fast m/twice/second/add.out -",
        ]
    );
    assert_eq!(
        output(&files, "vars.nfnet")
            .lines()
            .skip(4)
            .collect::<Vec<_>>(),
        [
            "#@ origin middle.nfgraph param=by instance=m/twice",
            "var m/twice/by float -3.5 -5 5",
            "#@ origin offset.nfgraph param=by instance=m/twice/second",
            "var m/twice/second/by float 4 -10 10",
            "#@ origin middle.nfgraph param=by instance=n/twice",
            "var n/twice/by float 2 -5 5",
            "#@ origin offset.nfgraph param=by instance=n/twice/second",
            "var n/twice/second/by float 1 -10 10",
            "end vars",
        ]
    );
    let text = output(&files, "flat.nfnet");
    let first = "#@ origin offset.nfgraph block=add instance=m/twice/first\n";
    assert!(text.contains(first), "{text}");
    // A bound param has no name of its own.
    let (_, found) = report(&files);
    assert_eq!(
        found,
        [
            "a.nfvars:4:7: warning: [variables warning]: Unknown parameter n/twice/first/by",
            "offset.nfgraph:6:44: info: [rate info]: m/twice/first/add.a reads m/t.t at 1000 Hz from 100 Hz",
        ]
    );

    let computed = computed(&load(&files, "flat.nfproj").expect("project loads"));
    let mut instances = Vec::new();
    for (path, of_graph) in &computed.instances {
        for instance in of_graph {
            let schedules = instance.schedules.iter();
            let schedules = schedules.map(|(port, schedule)| format!(" {port}={schedule}"));
            let params = instance.params.iter();
            let params = params
                .map(|(param, name)| format!(" {param}={name}={}", computed.values[name.as_str()]));
            let names: String = schedules.chain(params).collect();
            instances.push(format!("{path} {}{names}", instance.name));
        }
    }
    assert_eq!(
        instances,
        [
            "middle.nfgraph m/twice run=fast by=m/twice/by=-3.5",
            "middle.nfgraph n/twice run=slow by=n/twice/by=2",
            "offset.nfgraph m/twice/first loop=fast by=m/twice/by=-3.5",
            "offset.nfgraph m/twice/second loop=fast by=m/twice/second/by=4",
            "offset.nfgraph n/twice/first loop=slow by=n/twice/by=2",
            "offset.nfgraph n/twice/second loop=slow by=n/twice/second/by=1",
            "outer.nfgraph m a=fast b=slow",
            "outer.nfgraph n a=slow b=slow",
        ]
    );
}

#[test]
fn feedback_closes_inside_and_through_instances() {
    // Inside of an instance.
    let inner = "schedule loop
inport in { at 0 0; }
outport out from=\"b.out\" { at 0 0; }
block a module=sum { at 0 0; arg s=loop; input a from=\"in\"; input b from=\"b.out\"; }
block b module=sum { at 0 0; arg s=loop; input a from=\"a.out\"; }
";
    let top = "block f graph=inner { at 0 0; arg loop=fast; input in from=\"s.out\"; }
block s module=sum { at 0 0; arg s=fast; }
";
    assert_eq!(
        mods(&project(top, &[("inner", inner)])),
        [
            "mod s sum fast - - -",
            "feedback b f/b.out",
            "mod f/a sum fast s.out f/b.out -",
            "mod f/b sum fast f/a.out - -",
        ]
    );
    // Across the boundary: the block outside takes the delay, as its driver
    // is furthest from the source.
    let top = "block f graph=offset { at 0 0; arg loop=fast; input in from=\"g.out\"; }
block g module=sum { at 0 0; arg s=fast; input a from=\"s.out\"; input b from=\"f.out\"; }
block s module=sum { at 0 0; arg s=fast; }
";
    assert_eq!(
        mods(&project(top, &[("offset", OFFSET)])),
        [
            "mod s sum fast - - -",
            "feedback b f/add.out",
            "mod g sum fast s.out f/add.out -",
            "mod f/add sum fast g.out @f/by -",
        ]
    );
    // Through two instances, without a source: the lowest name takes it.
    let top = "block f graph=offset { at 0 0; arg loop=fast; input in from=\"g.out\"; }
block g graph=offset { at 0 0; arg loop=fast; input in from=\"f.out\"; }
";
    let files = project(top, &[("offset", OFFSET)]);
    assert_eq!(
        mods(&files),
        [
            "feedback a g/add.out",
            "mod f/add sum fast g/add.out @f/by -",
            "mod g/add sum fast f/add.out @g/by -",
        ]
    );
    assert_eq!(
        report(&files).1,
        ["offset.nfgraph:6:44: info: [feedback info]: f/add.a reads g/add.out of the previous run"]
    );
}

/// Graph whose outport `same` is its inport.
const PASS: &str = "inport in { at 0 0; }
outport same from=\"in\" { at 0 0; }
";

#[test]
fn inports_and_outports_cost_no_module() {
    // Through two levels without a block, one of them twice, from an output
    // and from a param.
    let deep = "inport in { at 0 0; }
inport spare { at 0 0; }
outport out from=\"q.same\" { at 0 0; }
outport unused from=\"spare\" { at 0 0; }
block p graph=pass { at 0 0; input in from=\"in\"; }
block q graph=pass { at 0 0; input in from=\"p.same\"; }
";
    let top = "param k type=float quantity=\"1\" default=1
block d graph=deep { at 0 0; input in from=\"t.t\"; input spare param=k; }
block e graph=deep { at 0 0; input in param=k; input spare from=\"d.out\"; }
block t module=elapsed { at 0 0; arg s=fast; }
block v module=show { at 0 0; arg s=fast; input in from=\"d.out\"; }
block w module=show { at 0 0; arg s=fast; input in from=\"e.out\"; }
block x module=show { at 0 0; arg s=fast; input in from=\"e.unused\"; }
";
    let files = project(top, &[("deep", deep), ("pass", PASS)]);
    assert_eq!(
        mods(&files),
        [
            "mod t elapsed fast",
            "mod v show fast t.t -",
            "mod w show fast @k -",
            "mod x show fast t.t -",
        ]
    );
    assert_eq!(report(&files), (true, Vec::new()));
}

#[test]
fn graphs_without_blocks_give_nothing() {
    let top = "block a graph=none { at 0 0; }\nblock b graph=ports { at 0 0; arg s=slow; }\n";
    let files = project(top, &[("none", ""), ("ports", "schedule s\n")]);
    assert_eq!(report(&files), (true, Vec::new()));
    assert_eq!(mods(&files), [""; 0]);
}

#[test]
fn libraries_use_libraries() {
    let lists = "library outer path=\"lib/outer-1\" version=\"1.0\"
library inner path=\"../shared/inner\" version=\"0.2\"
graph own \"sub/own.nfgraph\"";
    let nested = Nested {
        lists,
        stages: "",
        top: &format!(
            "{SOURCES}block o graph=\"outer/both\" {{ at 0 0; arg loop=fast; }}\nblock p graph=own {{ at 0 0; arg loop=slow; }}\n"
        ),
        files: &[
            (
                "lib/outer-1/a.nflib",
                "name outer\nversion \"1.2.3\"\nlibrary inner version=\"0.2.0\"\ngraph both \"g/both.nfgraph\"\ngraph one \"one.nfgraph\"\n",
            ),
            (
                "lib/outer-1/g/both.nfgraph",
                "schedule loop
block far graph=\"inner/one\" { at 0 0; arg loop=loop; }
block near graph=one { at 0 0; arg loop=loop; }
",
            ),
            (
                "lib/outer-1/one.nfgraph",
                "schedule loop\nblock near module=elapsed { at 0 0; arg s=loop; }\n",
            ),
            (
                "../shared/inner/b.nflib",
                "name inner\nversion \"0.2.1\"\ngraph one \"one.nfgraph\"\n",
            ),
            (
                "../shared/inner/one.nfgraph",
                "schedule loop\nblock far module=sum { at 0 0; arg s=loop; }\n",
            ),
            (
                "sub/own.nfgraph",
                "schedule loop\nblock i graph=\"inner/one\" { at 0 0; arg loop=loop; }\n",
            ),
        ],
    };
    let files = nested.files();
    let found = lines(&files, "flat.nfnet", &["origin", "mod"]);
    assert_eq!(
        found[2..],
        [
            "origin inner/one.nfgraph block=far instance=o/far",
            "mod o/far/far sum fast - - -",
            "origin outer-1/one.nfgraph block=near instance=o/near",
            "mod o/near/near elapsed fast",
            "origin top.nfgraph block=divide",
            "mod divide divide fast slow 100",
            "origin inner/one.nfgraph block=far instance=p/i",
            "mod p/i/far sum slow - - -",
        ]
    );

    // The library does not list the library that it uses.
    let mut other = files.clone();
    common::projects::edit(
        &mut other,
        "lib/outer-1/a.nflib",
        "library inner version=\"0.2.0\"\n",
        "",
    );
    let place = "lib/outer-1/g/both.nfgraph:3:11";
    assert_eq!(
        errors(&other),
        [format!(
            "{place}: error: [reference error]: Unknown graph inner/one"
        )]
    );
    // The project does not list it: one error, and none at the reference.
    let mut other = files.clone();
    common::projects::edit(
        &mut other,
        "flat.nfproj",
        "library inner path=\"../shared/inner\" version=\"0.2\"\n",
        "",
    );
    assert_eq!(
        errors(&other),
        [
            "flat.nfproj:1:1: error: [library error]: Missing library inner, used by outer",
            "sub/own.nfgraph:3:9: error: [reference error]: Unknown graph inner/one",
        ]
    );
}

#[test]
fn library_graphs_without_a_use_need_no_module_of_the_board() {
    let library = "name l\nversion \"1.0.0\"\ngraph used \"used.nfgraph\"\ngraph inner \"inner.nfgraph\"\ngraph other \"other.nfgraph\"\ngraph deep \"deep.nfgraph\"\n";
    let missing = "schedule s\nblock x module=nothing { at 0 0; arg s=s; }\n";
    let nested = Nested {
        lists: "library l path=\"lib/l\" version=\"1.0\"\ngraph own \"own.nfgraph\"",
        stages: "",
        top: &format!("{SOURCES}block a graph=\"l/used\" {{ at 0 0; arg s=fast; }}\n"),
        files: &[
            ("lib/l/l.nflib", library),
            (
                "lib/l/used.nfgraph",
                "schedule s\nblock i graph=inner { at 0 0; arg s=s; }\n",
            ),
            (
                "lib/l/inner.nfgraph",
                "schedule s\nblock t module=elapsed { at 0 0; arg s=s; }\n",
            ),
            (
                "lib/l/other.nfgraph",
                "schedule s\nblock x module=nothing { at 0 0; arg s=s; }\nblock d graph=deep { at 0 0; arg s=s; }\n",
            ),
            ("lib/l/deep.nfgraph", missing),
            ("own.nfgraph", "schedule s\n"),
        ],
    };
    let files = nested.files();
    assert_eq!(mods(&files), ["mod a/i/t elapsed fast"]);

    // Used through another graph, and by a graph that has no instance itself.
    let unknown = |path: &str| format!("{path}: error: [reference error]: Unknown module nothing");
    let mut used = files.clone();
    put(
        &mut used,
        "lib/l/inner.nfgraph",
        &format!("nodeflight-graph version=1\n{missing}"),
    );
    assert_eq!(errors(&used), [unknown("lib/l/inner.nfgraph:3:9")]);
    let mut used = files.clone();
    put(
        &mut used,
        "own.nfgraph",
        "nodeflight-graph version=1\nschedule s\nblock o graph=\"l/other\" { at 0 0; arg s=s; }\n",
    );
    assert_eq!(
        errors(&used),
        [
            unknown("lib/l/deep.nfgraph:3:9"),
            unknown("lib/l/other.nfgraph:3:9"),
        ]
    );
    // A graph of the project needs no use.
    let mut own = files.clone();
    put(
        &mut own,
        "own.nfgraph",
        &format!("nodeflight-graph version=1\n{missing}"),
    );
    assert_eq!(errors(&own), [unknown("own.nfgraph:3:9")]);
    // These rules need no catalog.
    let mut limits = files;
    put(
        &mut limits,
        "lib/l/deep.nfgraph",
        "nodeflight-graph version=1\nschedule s priority=1\nblock x graph=none { at 0 0; }\n",
    );
    assert_eq!(
        errors(&limits),
        [
            "lib/l/deep.nfgraph:2:12: error: [graph error]: Invalid priority of schedule s in control loop",
            "lib/l/deep.nfgraph:3:9: error: [reference error]: Unknown graph none",
        ]
    );
}

/// Checks the errors of projects: top graph, graphs and expected lines.
type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], &'a [&'a str]);

fn check(cases: &[Case<'_>]) {
    for (top, graphs, expected) in cases {
        assert_eq!(errors(&project(top, graphs)), *expected, "{top}");
    }
}

#[test]
fn references_name_graphs_without_loops() {
    check(&[
        (
            "block a graph=none { at 0 0; }\nblock b graph=\"lib/none\" { at 0 0; }\nblock v module=show { at 0 0; arg s=fast; input in from=\"a.x\"; }\n",
            &[],
            &[
                "top.nfgraph:6:9: error: [reference error]: Unknown graph none",
                "top.nfgraph:7:9: error: [reference error]: Unknown graph lib/none",
            ],
        ),
        // Used twice, reported once.
        (
            "block i graph=a { at 0 0; }\nblock j graph=a { at 0 0; }\n",
            &[("a", "block x graph=a { at 0 0; }\n")],
            &["a.nfgraph:2:9: error: [graph error]: Recursive graph a"],
        ),
        (
            "block i graph=b { at 0 0; }\n",
            &[
                ("a", "block x graph=b { at 0 0; }\n"),
                ("b", "block y graph=c { at 0 0; }\n"),
                ("c", "block z graph=a { at 0 0; }\n"),
            ],
            &["a.nfgraph:2:9: error: [graph error]: Recursive graph b"],
        ),
        // Without an instance.
        (
            "",
            &[("a", "block x graph=a { at 0 0; }\n")],
            &["a.nfgraph:2:9: error: [graph error]: Recursive graph a"],
        ),
    ]);
}

#[test]
fn deep_and_wide_nesting_has_limits() {
    // A chain of files, longer than a stack of calls takes.
    let count = 20_000;
    let names: Vec<String> = (0..count).map(|index| format!("g{index}")).collect();
    let texts: Vec<String> = (1..count)
        .map(|index| format!("block i graph=g{index} {{ at 0 0; }}\n"))
        .chain([String::new()])
        .collect();
    let graphs = names.iter().map(String::as_str);
    let graphs: Vec<_> = graphs.zip(texts.iter().map(String::as_str)).collect();
    let found = errors(&project("block i graph=g19990 { at 0 0; }\n", &graphs));
    // The graphs that use the one beyond the limit have no error of their own.
    let expected = "error: [graph error]: Expected at most 10000 blocks, found 10001";
    assert_eq!(found, [format!("g9998.nfgraph:1:1: {expected}")]);

    // The top graph has the clock and the divider beside the instance.
    let graphs = &graphs[graphs.len() - 9_999..];
    let found = errors(&project("block i graph=g10001 { at 0 0; }\n", graphs));
    assert_eq!(found, [format!("top.nfgraph:1:1: {expected}")]);

    // Two instances per level.
    let names: Vec<String> = (0..80).map(|index| format!("g{index}")).collect();
    let texts: Vec<String> = (1..80)
        .map(|index| {
            format!("block a graph=g{index} {{ at 0 0; }}\nblock b graph=g{index} {{ at 0 0; }}\n")
        })
        .chain([String::new()])
        .collect();
    let graphs = names.iter().map(String::as_str);
    let graphs: Vec<_> = graphs.zip(texts.iter().map(String::as_str)).collect();
    let found = errors(&project("block i graph=g0 { at 0 0; }\n", &graphs));
    assert!(
        found
            .iter()
            .all(|line| line.contains(": Expected at most 10000 blocks, found "))
    );
}

#[test]
fn names_have_at_most_64_bytes() {
    let long = "n".repeat(31);
    let graph = format!(
        "param {long} type=bool default=#true
param {long}m type=bool default=#true
block {long}s module=every {{ at 0 0; arg count=1; }}
block {long} module=every {{ at 0 0; arg count=1; }}
block {long}ss graph=none {{ at 0 0; }}
"
    );
    // 32 bytes, a slash and 31 bytes are 64.
    let top = format!("block {long}i graph=a {{ at 0 0; }}\n");
    let none = "block x module=every { at 0 0; arg count=1; }\n";
    let found = errors(&project(&top, &[("a", &graph), ("none", none)]));
    let error = |line, count, name: &str| {
        format!(
            "a.nfgraph:{line}:7: error: [name error]: Expected at most 64 bytes, found {count} in {long}i/{long}{name}"
        )
    };
    assert_eq!(
        found,
        [error(3, 65, "m"), error(4, 65, "s"), error(6, 66, "ss")]
    );
}

#[test]
fn names_of_instances_differ_from_those_of_the_device() {
    let mut files = project(
        "block f graph=offset { at 0 0; arg loop=fast; input in from=\"s.out\"; }\nblock s module=sum { at 0 0; arg s=fast; }\n",
        &[("offset", OFFSET)],
    );
    let boot = "catalog/int/boot.nfnet";
    let lines = "begin boot 0.1\nsch own 1\nmod c clock own 10\nmod f/add elapsed own\nvar f/by float 1\nend boot\ninc /ext/nf/main.nfnet\n";
    put(&mut files, boot, lines);
    assert_eq!(
        errors(&files),
        [
            "offset.nfgraph:3:7: error: [name error]: Duplicate param f/by, also catalog/int/boot.nfnet",
            "offset.nfgraph:6:7: error: [name error]: Duplicate block f/add, also catalog/int/boot.nfnet",
        ]
    );
}

#[test]
fn control_loops_hold_no_hardware() {
    let instance =
        "block i graph=a { at 0 0; arg s=fast; }\nblock j graph=a { at 0 0; arg s=fast; }\n";
    check(&[
        (
            instance,
            &[(
                "a",
                "schedule s\nblock p module=send { at 0 0; arg port=ser; }\n",
            )],
            &["a.nfgraph:3:7: error: [graph error]: Invalid hardware block p in control loop"],
        ),
        (
            instance,
            &[(
                "a",
                "schedule s\nblock c module=clock { at 0 0; arg s=s f=10; }\n",
            )],
            &["a.nfgraph:3:7: error: [graph error]: Invalid schedule source c in control loop"],
        ),
        (
            instance,
            &[("a", "schedule s priority=3\n")],
            &[
                "a.nfgraph:2:12: error: [graph error]: Invalid priority of schedule s in control loop",
            ],
        ),
    ]);
}

#[test]
fn instances_connect_every_port() {
    let graphs = [("offset", OFFSET)];
    let instance = |text: &str| {
        format!(
            "block f graph=offset {{ at 0 0; {text}; }}\nblock s module=sum {{ at 0 0; arg s=fast; }}\nblock e module=every {{ at 0 0; arg count=1; }}\nparam k type=float quantity=\"1\" default=0 min=0 max=1\nparam w type=float quantity=\"1\" default=0\nparam i type=int quantity=\"1\" default=0 min=0 max=1\n"
        )
    };
    for (text, expected) in [
        (
            "input in from=\"s.out\"",
            &["top.nfgraph:6:1: error: [argument error]: Missing argument loop of f"][..],
        ),
        (
            "arg loop=fast",
            &["top.nfgraph:6:1: error: [argument error]: Missing input in of f"],
        ),
        (
            "arg loop=fast lop=fast; input im from=\"s.out\"",
            &[
                "top.nfgraph:6:46: error: [reference error]: Unknown argument lop of f",
                "top.nfgraph:6:62: error: [reference error]: Unknown input im of f",
            ],
        ),
        // An unknown output says nothing about the missing input.
        (
            "arg loop=fast; output on side=top",
            &[
                "top.nfgraph:6:1: error: [argument error]: Missing input in of f",
                "top.nfgraph:6:54: error: [reference error]: Unknown output on of f",
            ],
        ),
        (
            "arg loop=1; input in from=\"s.out\"",
            &["top.nfgraph:6:36: error: [type error]: Expected name for loop, found 1"],
        ),
        (
            "arg loop=quick; input in from=\"s.out\"",
            &["top.nfgraph:6:36: error: [reference error]: Unknown schedule quick"],
        ),
        (
            "arg loop=fast; input in from=\"s.on\"",
            &["top.nfgraph:6:56: error: [reference error]: Unknown source s.on"],
        ),
        (
            "arg loop=fast; input in from=\"f.on\"",
            &["top.nfgraph:6:56: error: [reference error]: Unknown source f.on"],
        ),
        (
            "arg loop=fast; input in from=\"e.high\"",
            &["top.nfgraph:6:56: error: [type error]: Expected float for in, found bool of e.high"],
        ),
        (
            "arg loop=fast; input in param=i",
            &["top.nfgraph:6:56: error: [type error]: Expected float for in, found int of i"],
        ),
        (
            "arg loop=fast; input in from=\"s.out\"; param bye from=k; param by from=l",
            &[
                "top.nfgraph:6:76: error: [reference error]: Unknown parameter bye",
                "top.nfgraph:6:97: error: [reference error]: Unknown parameter l",
            ],
        ),
        (
            "arg loop=fast; input in from=\"s.out\"; param by from=i",
            &["top.nfgraph:6:79: error: [type error]: Expected float for by, found int of i"],
        ),
        (
            "arg loop=fast; input in from=\"s.out\"; param by from=w",
            &["top.nfgraph:6:79: error: [range error]: Invalid range -inf to inf of w"],
        ),
    ] {
        assert_eq!(
            errors(&project(&instance(text), &graphs)),
            expected,
            "{text}"
        );
    }
    let valid = instance("arg loop=fast; input in from=\"s.out\"; param by from=k");
    assert_eq!(report(&project(&valid, &graphs)), (true, Vec::new()));
}

#[test]
fn faults_of_a_graph_are_reported_once() {
    let top = "block i graph=a { at 0 0; arg s=fast; input in from=\"e.high\"; }
block j graph=a { at 0 0; arg s=slow; input in from=\"e.high\"; }
block e module=every { at 0 0; arg count=1; }
";
    let graph = |text: &str| {
        format!(
            "schedule s\ninport in {{ at 0 0; }}\nblock k module=every {{ at 0 0; arg count=1; input on from=\"in\"; }}\n{text}"
        )
    };
    for (text, expected) in [
        (
            "block x module=nothing { at 0 0; }\n",
            "5:9: error: [reference error]: Unknown module nothing",
        ),
        (
            "block x module=every { at 0 0; arg count=11; }\n",
            "5:36: error: [range error]: Invalid value 11 of count, range 1 to 10",
        ),
        (
            "block x module=show { at 0 0; arg s=t; }\n",
            "5:1: error: [argument error]: Missing input in of x",
        ),
        // `k` reads the inport as a bool.
        (
            "block x module=sum { at 0 0; arg s=s; input a from=\"in\"; }\n",
            "5:47: error: [type error]: Expected float for a, found bool of in",
        ),
        (
            "outport o from=\"k.low\" { at 0 0; }\n",
            "5:11: error: [reference error]: Unknown source k.low",
        ),
        (
            "outport o from=\"out\" { at 0 0; }\n",
            "5:11: error: [reference error]: Unknown source out",
        ),
        (
            "param p type=float quantity=\"weight\" default=1\n",
            "5:20: error: [reference error]: Unknown quantity weight",
        ),
        (
            "inport q quantity=\"weight\" { at 0 0; }\n",
            "5:10: error: [reference error]: Unknown quantity weight",
        ),
        (
            "param p type=int quantity=\"1\" default=-2147483648\n",
            "5:31: error: [range error]: Invalid value -2147483648 of p, range -2147483647 to 2147483647",
        ),
    ] {
        let mut found = errors(&project(top, &[("a", &graph(text))]));
        // Beside the fault, the case with an unknown schedule has another
        // error, and an inport asks for an input.
        found.retain(|line| line.starts_with("a.nfgraph"));
        let expected = format!("a.nfgraph:{expected}");
        assert!(found.contains(&expected), "{found:#?}");
        let same = found.iter().filter(|line| **line == expected);
        assert_eq!(same.count(), 1);
    }
}

#[test]
fn types_pass_through_instances() {
    let top = "block e module=every { at 0 0; arg count=1; }
block p graph=pass { at 0 0; input in from=\"e.high\"; }
block v module=show { at 0 0; arg s=fast; input in from=\"p.same\"; }
";
    let typed = "inport in { at 0 0; }
outport out from=\"p.same\" { at 0 0; }
block k module=every { at 0 0; arg count=1; input on from=\"p.same\"; }
block p graph=pass { at 0 0; input in from=\"in\"; }
";
    let wrong = "param f type=float quantity=\"1\" default=1
block t graph=typed { at 0 0; input in param=f; }
";
    check(&[
        (
            top,
            &[("pass", PASS)],
            &["top.nfgraph:8:52: error: [type error]: Expected float for in, found bool of p.same"],
        ),
        (
            wrong,
            &[("pass", PASS), ("typed", typed)],
            &["top.nfgraph:7:40: error: [type error]: Expected bool for in, found float of f"],
        ),
    ]);
}

#[test]
fn wires_have_a_driver() {
    let twice = "inport in { at 0 0; }
outport out from=\"b.same\" { at 0 0; }
block a graph=pass { at 0 0; input in from=\"in\"; }
block b graph=pass { at 0 0; input in from=\"a.same\"; }
";
    check(&[
        (
            "block p graph=pass { at 0 0; input in from=\"p.same\"; }\nblock v module=show { at 0 0; arg s=fast; input in from=\"p.same\"; }\n",
            &[("pass", PASS)],
            &["top.nfgraph:6:39: error: [graph error]: Recursive wire p.same"],
        ),
        // One error for the loop, at its first block.
        (
            "block x graph=pass { at 0 0; input in from=\"z.out\"; }\nblock y graph=pass { at 0 0; input in from=\"x.same\"; }\nblock z graph=twice { at 0 0; input in from=\"y.same\"; }\nblock a graph=pass { at 0 0; input in from=\"y.same\"; }\n",
            &[("pass", PASS), ("twice", twice)],
            &["top.nfgraph:6:39: error: [graph error]: Recursive wire z.out"],
        ),
    ]);
}

#[test]
fn quantities_agree_across_instances() {
    let reader = "schedule s
inport t { at 0 0; }
block w module=wait { at 0 0; arg s=s; input t from=\"t\"; }
";
    let declared = "schedule s
inport a quantity=\"x\" { at 0 0; }
inport b quantity=\"x*time\" { at 0 0; }
outport o from=\"g.out\" { at 0 0; }
block g module=sum { at 0 0; arg s=s; input a from=\"a\"; }
";
    let faulty = "schedule s
param p type=float quantity=\"1\" default=1
block w module=wait { at 0 0; arg s=s; input t param=p; }
";
    let bound = "schedule s
param p type=float quantity=\"y\" default=1
param q type=float quantity=\"y\" default=1
";
    let base = "param one type=float quantity=\"1\" default=1
param sec type=float quantity=\"time\" default=1
block t module=elapsed { at 0 0; arg s=fast; }
";
    let graphs = [("bound", bound), ("declared", declared), ("reader", reader)];
    let check = |text: &str, expected: &[&str]| {
        let found = errors(&project(&format!("{base}{text}"), &graphs));
        assert_eq!(found, expected, "{text}");
    };
    // The graph is right, the instance is not. The inport declares nothing, so
    // its reader gives the quantity.
    check(
        "block a graph=reader { at 0 0; arg s=fast; input t from=\"t.t\"; }\nblock b graph=reader { at 0 0; arg s=fast; input t param=one; }\n",
        &["top.nfgraph:10:52: error: [quantity error]: Expected time for t, found 1 of one"],
    );
    // `x` is 1 for one instance and time for the other.
    let two =
        "block a graph=declared { at 0 0; arg s=fast; input a param=one; input b from=\"t.t\"; }
block c graph=declared { at 0 0; arg s=fast; input a from=\"t.t\"; input b from=\"g.out\"; }
block g module=gain { at 0 0; arg s=fast; input in from=\"t.t\"; input k param=sec; }
";
    let files = project(&format!("{base}{two}"), &graphs);
    assert_eq!(report(&files), (true, Vec::new()));
    check(
        &format!("{two}block w module=wait {{ at 0 0; arg s=fast; input t from=\"a.o\"; }}\n"),
        &[
            "top.nfgraph:12:51: error: [quantity error]: Expected time for t, found 1 of a.o, given by a.a",
        ],
    );
    check(
        "block a graph=declared { at 0 0; arg s=fast; input a from=\"t.t\"; input b from=\"t.t\"; }\n",
        &[
            "top.nfgraph:9:74: error: [quantity error]: Expected time*time for b, given by a.a, found time of t.t",
        ],
    );
    check(
        "block a graph=bound { at 0 0; arg s=fast; param p from=one; param q from=sec; }\n",
        &["top.nfgraph:9:69: error: [quantity error]: Expected 1 for q, found time of sec"],
    );
    // A binding has the giver too when that is an input.
    check(
        "param any type=float quantity=\"z\" default=1
block a module=sum { at 0 0; arg s=fast; input a param=any; input b from=\"t.t\"; }
block b graph=bound { at 0 0; arg s=fast; param p from=one; param q from=any; }
",
        &[
            "top.nfgraph:11:69: error: [quantity error]: Expected 1 for q, found time of any, given by a.b",
        ],
    );
    // The fault of the graph itself is found in its file, once, also when no
    // instance uses it.
    let expected =
        ["faulty.nfgraph:4:48: error: [quantity error]: Expected time for t, found 1 of p"];
    let twice = "block a graph=faulty { at 0 0; arg s=fast; }\nblock b graph=faulty { at 0 0; arg s=fast; }\n";
    for top in [twice, ""] {
        assert_eq!(errors(&project(top, &[("faulty", faulty)])), expected);
    }
}

/// The graph of an instance names its own blocks, and the graph around it names
/// them through the instance.
#[test]
fn a_quantity_names_its_giver_in_each_graph() {
    let base = "param one type=float quantity=\"1\" default=1
block t module=elapsed { at 0 0; arg s=fast; }
";
    let inner = "schedule s
param p type=float quantity=\"1\" default=1
outport o from=\"g.out\" { at 0 0; }
block g module=sum { at 0 0; arg s=s; input a param=p; }
";
    let of = |inner: &str, top: &str| {
        let top = format!("{base}block i graph=inner {{ at 0 0; arg s=fast; }}\n{top}");
        errors(&project(&top, &[("inner", inner)]))
    };
    assert_eq!(
        of(
            inner,
            "block w module=wait { at 0 0; arg s=fast; input t from=\"i.o\"; }\n"
        ),
        [
            "top.nfgraph:9:51: error: [quantity error]: Expected time for t, found 1 of i.o, given by i/g.a"
        ]
    );
    let wait = "block w module=wait { at 0 0; arg s=s; input t from=\"g.out\"; }\n";
    assert_eq!(
        of(&format!("{inner}{wait}"), ""),
        [
            "inner.nfgraph:6:48: error: [quantity error]: Expected time for t, found 1 of g.out, given by g.a"
        ]
    );
}

#[test]
fn values_below_an_unknown_instance_are_not_reported() {
    let mut files = project("block lp graph=none { at 0 0; }\n", &[]);
    let values = "nodeflight-vars version=1\nvalue \"lp/gain\" 1\n";
    put(&mut files, "a.nfvars", values);
    assert_eq!(
        errors(&files),
        ["top.nfgraph:6:10: error: [reference error]: Unknown graph none"]
    );
    let mut files = project("block lp graph=a { at 0 0; }\n", &[("a", "")]);
    put(&mut files, "a.nfvars", values);
    assert_eq!(
        report(&files),
        (
            true,
            vec![
                "a.nfvars:2:7: warning: [variables warning]: Unknown parameter lp/gain".to_owned()
            ]
        )
    );
}

#[test]
fn values_of_instances_match_the_declaration() {
    let top = "block f graph=offset { at 0 0; arg loop=fast; input in from=\"s.out\"; }\nblock s module=sum { at 0 0; arg s=fast; }\n";
    let mut files = project(top, &[("offset", OFFSET)]);
    let values = |value| format!("nodeflight-vars version=1\nvalue \"f/by\" {value}\n");
    put(&mut files, "a.nfvars", &values("11"));
    put(&mut files, "b.nfvars", &values("#true"));
    assert_eq!(
        errors(&files),
        [
            "a.nfvars:2:14: error: [range error]: Invalid value 11 of f/by, range -10 to 10",
            "b.nfvars:2:14: error: [type error]: Expected float for f/by, found #true",
        ]
    );
}

#[test]
fn values_of_projects_with_errors_are_computed() {
    let reader = "schedule s
param p type=float quantity=\"1\" default=1
inport t quantity=\"x\" { at 0 0; }
block w module=sum { at 0 0; arg s=s; input a from=\"t\"; input b param=p; }
";
    // The quantities disagree at `b`; the rest is known.
    let top = "param sec type=float quantity=\"1\" default=1
block a graph=reader { at 0 0; arg s=slow; input t from=\"t.t\"; param p from=sec; }
block t module=elapsed { at 0 0; arg s=slow; }
";
    let files = project(top, &[("reader", reader)]);
    assert!(build(&files).is_err());
    let project = load(&files, "flat.nfproj").expect("project loads");
    let found = computed(&project);
    assert_eq!(found.rates.len(), 2);
    assert_eq!(found.places["a/w"].place, 2);
    assert_eq!(
        found
            .quantities
            .keys()
            .map(|(b, i)| format!("{b}.{i}"))
            .collect::<Vec<_>>(),
        ["a.t", "a/w.a", "a/w.b"]
    );
    // What the inputs ask of the param that `p` is bound to.
    let quantities = param_quantities(&project);
    let quantities: Vec<_> = quantities.iter().map(|(n, q)| format!("{n} {q}")).collect();
    assert_eq!(quantities, ["sec time"]);
}

#[test]
fn the_order_of_the_blocks_in_a_file_has_no_meaning() {
    let base = "param one type=float quantity=\"1\" default=1
block t module=elapsed { at 0 0; arg s=fast; }
";
    let read = "schedule s
inport t { at 0 0; }
block w module=wait { at 0 0; arg s=s; input t from=\"t\"; }
block v module=sum { at 0 0; arg s=s; input a from=\"t\"; }
";
    // `c` reads a time from `d`, so the input of `d` is wrong.
    let blocks = [
        "block a module=sum { at 0 0; arg s=fast; input a from=\"b.same\"; }\n",
        "block b graph=pass { at 0 0; input in param=one; }\n",
        "block c graph=read { at 0 0; arg s=fast; input t from=\"d.out\"; }\n",
        "block d module=sum { at 0 0; arg s=fast; input a param=one; }\n",
        "block e graph=pass { at 0 0; input in from=\"f.same\"; }\n",
        "block f graph=pass { at 0 0; input in from=\"e.same\"; }\n",
    ];
    let messages = |blocks: &[&str]| -> Vec<String> {
        let top = format!("{base}{}", blocks.concat());
        let files = project(&top, &[("pass", PASS), ("read", read)]);
        let lines = errors(&files).into_iter();
        let messages = lines.map(|line| line.split_once(" error: ").unwrap().1.to_owned());
        messages.collect()
    };
    let mut reversed = blocks;
    reversed.reverse();
    let expected = [
        "[graph error]: Recursive wire f.same",
        "[quantity error]: Expected time for a, given by c.t, found 1 of one",
    ];
    for blocks in [blocks, reversed] {
        let mut found = messages(&blocks);
        found.sort();
        assert_eq!(found, expected);
    }
}

/// Returns the inports with a reader inside at a lower rate, each with the
/// readers. Checks that every reader has the warning of `check`.
fn lowered(files: &Files) -> BTreeMap<String, Vec<String>> {
    let (compiles, found) = report(files);
    assert!(compiles, "{found:#?}");
    let computed = computed(&load(files, "flat.nfproj").expect("project loads"));
    let lowered = computed
        .lowered
        .iter()
        .map(|((instance, inport), readers)| {
            let readers = readers.iter().map(|key| {
                assert!(computed.transfers.contains_key(key), "{key:?}");
                let reader = format!("{}.{}", key.0, key.1);
                let warning = format!("[rate warning]: {reader} reads ");
                assert!(
                    found.iter().any(|line| line.contains(&warning)),
                    "{found:#?}"
                );
                reader
            });
            (format!("{instance}.{inport}"), readers.collect())
        });
    lowered.collect()
}

fn expected(lowered: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
    let texts = |list: &[&str]| list.iter().map(|text| (*text).to_owned()).collect();
    let lowered = lowered.iter();
    lowered
        .map(|(inport, readers)| ((*inport).to_owned(), texts(readers)))
        .collect()
}

const READER: &str = "schedule loop
inport in quantity=\"time\" { at 0 0; }
block r module=wait { at 0 0; arg s=loop; input t from=\"in\"; }
";

/// Two sources, on `fast` and on `slow`.
const TIMES: &str = "block f module=elapsed { at 0 0; arg s=fast; }
block s module=elapsed { at 0 0; arg s=slow; }
";

/// Each instance has the result of its own schedules, and each level around the
/// reader has one.
#[test]
fn inports_lead_to_readers_at_a_lower_rate() {
    let outer = "schedule a
schedule b
inport x quantity=\"time\" { at 0 0; }
inport y quantity=\"time\" { at 0 0; }
block deep graph=reader { at 0 0; arg loop=b; input in from=\"x\"; }
block near module=wait { at 0 0; arg s=a; input t from=\"y\"; }
block again module=wait { at 0 0; arg s=a; input t from=\"y\"; }
";
    let instance = |name: &str, [a, b, x, y]: [&str; 4]| {
        format!(
            "block {name} graph=outer {{ at 0 0; arg a={a} b={b}; \
             input x from=\"{x}.t\"; input y from=\"{y}.t\"; }}\n"
        )
    };
    let top = [
        TIMES.to_owned(),
        instance("equal", ["fast", "slow", "s", "f"]),
        instance("higher", ["fast", "fast", "s", "s"]),
        instance("lower", ["slow", "slow", "f", "f"]),
        instance("mixed", ["slow", "fast", "f", "f"]),
    ];
    let files = project(&top.concat(), &[("outer", outer), ("reader", READER)]);
    assert_eq!(
        lowered(&files),
        expected(&[
            ("lower.x", &["lower/deep/r.t"]),
            ("lower.y", &["lower/again.t", "lower/near.t"]),
            ("lower/deep.in", &["lower/deep/r.t"]),
            ("mixed.y", &["mixed/again.t", "mixed/near.t"]),
        ])
    );
}

/// Only an instance that holds the reader has it inside.
#[test]
fn a_wire_through_an_instance_marks_the_inport_of_the_reader() {
    let both = "schedule loop
inport a quantity=\"time\" { at 0 0; }
inport b quantity=\"time\" { at 0 0; }
outport out from=\"a\" { at 0 0; }
block r module=wait { at 0 0; arg s=loop; input t from=\"b\"; }
";
    let within = "schedule a
schedule b
block t module=elapsed { at 0 0; arg s=a; }
block r graph=reader { at 0 0; arg loop=b; input in from=\"t.t\"; }
";
    let top = "block back graph=both { at 0 0; arg loop=slow; input a from=\"f.t\"; input b from=\"back.out\"; }
block pass graph=both { at 0 0; arg loop=fast; input a from=\"f.t\"; input b from=\"f.t\"; }
block view module=wait { at 0 0; arg s=slow; input t from=\"pass.out\"; }
block within graph=within { at 0 0; arg a=fast b=slow; }
";
    let files = project(
        &format!("{TIMES}{top}"),
        &[("both", both), ("reader", READER), ("within", within)],
    );
    assert_eq!(
        lowered(&files),
        expected(&[
            ("back.b", &["back/r.t"]),
            ("within/r.in", &["within/r/r.t"])
        ])
    );
}

#[test]
fn an_unknown_rate_is_not_lower() {
    let reader = READER.replace("time", "1").replace("wait", "show");
    let reader = reader.replace("input t", "input in");
    let top = "schedule own priority=3
block source module=trigger { at 0 0; arg p=ser s=own; }
block i graph=reader { at 0 0; arg loop=slow; input in from=\"source.n\"; }
";
    let mut files = Nested {
        lists: "hardware \"flat.nfhw\"\ngraph reader \"reader.nfgraph\"",
        stages: "",
        top: &format!("{SOURCES}{top}"),
        files: &[("reader.nfgraph", &reader)],
    }
    .files();
    let hardware = "nodeflight-hw version=1\nperipheral ser instance=uart2 pin_tx=pin_a02\n";
    put(&mut files, "flat.nfhw", hardware);
    assert_eq!(lowered(&files), BTreeMap::new());
    let (_, found) = report(&files);
    let info = "i/r.in reads source.n at 100 Hz from unknown rate";
    assert!(found.iter().any(|line| line.contains(info)), "{found:#?}");
}
