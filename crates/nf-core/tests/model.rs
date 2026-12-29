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

//! Typed models and the canonical form of the project formats.

mod common;

use common::descriptions::file;
use common::projects::{assert_same_model, format, model_text, sources};
use nf_core::format::Format;
use nf_core::model::{
    Access, ArgumentValue, BlockKind, Digest, Graph, Hardware, Manifest, ManifestComments,
    MovedOutput, Name, Named, Orientation, ParamKind, Point, Project, ScheduleRole, Side, Source,
    SourceFile, Variables, WireReference, canonical, check,
};

fn text(file: &SourceFile) -> &str {
    std::str::from_utf8(&file.bytes).expect("file is UTF-8")
}

/// Returns `text` without its comments, which are on lines of their own.
fn without_comments(text: &str) -> String {
    let lines = text.split_inclusive('\n');
    lines
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect()
}

/// Returns the canonical form, and checks that it is a fixed point with the
/// same model.
fn formatted(name: &str, text: &str) -> String {
    let source = file(name, text);
    let form = format(&source);
    let printed = canonical(&source, form).unwrap_or_else(|errors| panic!("{errors:?}"));
    let result = file(name, &printed);
    assert_eq!(canonical(&result, form).as_ref(), Ok(&printed));
    assert_same_model(&source, &result);
    printed
}

#[test]
fn fixtures_are_valid_and_canonical() {
    for source in sources() {
        assert_eq!(check(&source, format(&source)), [], "{}", source.name);
        assert_eq!(formatted(&source.name, text(&source)), text(&source));
        let written = model_text(&source).expect("fixture has a model");
        assert_eq!(written, without_comments(text(&source)), "{}", source.name);
    }
}

#[test]
fn a_graph_has_typed_blocks_and_params() {
    let path = common::root().join("examples/loop-sim/system.nfgraph");
    let source = file(
        "g.nfgraph",
        &std::fs::read_to_string(path).expect("fixture"),
    );
    let graph = Graph::parse(&source).expect("fixture is valid");
    let schedule = graph.schedules.get("loop").expect("schedule exists");
    let ScheduleRole::Definition { priority } = schedule.role else {
        panic!("schedule has a priority");
    };
    assert_eq!(priority.value, 4);

    let sensor = graph.blocks.get("sensor").expect("block exists");
    assert_eq!(sensor.orientation, Orientation::Left);
    assert_eq!(sensor.position, Point { x: 560, y: 180 });
    let BlockKind::Graph { reference, .. } = &sensor.kind else {
        panic!("block is an instance of a graph");
    };
    assert_eq!(reference.value.to_string(), "wave/lowpass1");
    let argument = sensor.arguments.get("loop").expect("argument exists");
    assert_eq!(argument.value.value, ArgumentValue::Text("loop".to_owned()));
    let Source::Wire { from, side, via } = &sensor.inputs.as_slice()[0].source else {
        panic!("input is a wire");
    };
    assert!(
        matches!(&from.value, WireReference::Output { block, output }
        if *block == "plant" && *output == "out")
    );
    assert_eq!((*side, via.len()), (Side::Left, 2));
    // The place of a property is its key.
    let start = from.span.expect("wire has a place").start;
    assert!(text(&source)[start..].starts_with("from=\"plant.out\" {"));
    let start = sensor.node.span.expect("block has a place").start;
    assert!(text(&source)[start..].starts_with("block sensor"));
}

#[test]
fn params_have_the_values_of_their_type() {
    let graph = Graph::parse(&file(
        "g.nfgraph",
        "nodeflight-graph version=1
param f type=float quantity=\"1/time\" default=1 min=-1e1 max=0.10000000001e2
param i type=int quantity=\"1\" default=0x10
param b type=bool default=#true",
    ))
    .expect("graph is valid");
    let kind = |name| &graph.params.get(name).expect("param exists").kind;
    let ParamKind::Float(float) = kind("f") else {
        panic!("f is a float");
    };
    assert_eq!(float.quantity.text().value.quantity().to_string(), "1/time");
    assert_eq!(float.default.value.get(), 1.0);
    assert_eq!(float.bounds().to_string(), "-10 to 10");
    let limits = float.limits.as_ref().expect("f has limits");
    assert_eq!(limits.max.value.to_string(), "10.000000001");
    let ParamKind::Int(int) = kind("i") else {
        panic!("i is an int");
    };
    assert_eq!((int.default.value, &int.limits), (16, &None));
    assert!(matches!(kind("b"), ParamKind::Bool { default } if default.value));
}

#[test]
fn a_disturbed_project_becomes_canonical() {
    let disturbed = "\r\n\r\nai default=\"read\" {\r
  lock \"b.nfgraph\" sha256=\"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"
  level \"z\" edit; level \"a\" \"read\" }
// output
output dir=\"/ext/nf\" { // open

  stage \"first\"; stage second { include c \"a\" b; } // second
  // last in output
} // close
graph g2 \"g2.nfgraph\";graph \"g1\" \"g1.nfgraph\"
library wave version=\"0.1\" path=\"lib\"

variables \"b.nfvars\"
variables \"a.nfvars\"
top \"system.nfgraph\"
catalog catalog


// name, line 1
// name, line 2
name \"p\"
// header
nodeflight-project version=0x1
doc \"tab\\t and \\\"quote\\\"\"
// end";
    let expected = "// header
nodeflight-project version=1
// name, line 1
// name, line 2
name p
doc \"tab\\t and \\\"quote\\\"\"

catalog \"catalog\"
top \"system.nfgraph\"
variables \"b.nfvars\"
variables \"a.nfvars\"

library wave path=\"lib\" version=\"0.1\"
graph g1 \"g1.nfgraph\"
graph g2 \"g2.nfgraph\"

// output
output dir=\"/ext/nf\" { // open
    stage first
    stage second {
        include a b c
    } // second
    // last in output
} // close

ai default=read {
    level \"a\" read
    level \"z\" edit
    lock \"b.nfgraph\" sha256=\"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"
}
// end
";
    // The format node comes first in every file.
    let header = "// header\nnodeflight-project version=0x1\n";
    let disturbed = format!("{header}{}", disturbed.replacen(header, "", 1));
    assert_eq!(formatted("p.nfproj", &disturbed), expected);
}

#[test]
fn a_disturbed_graph_becomes_canonical() {
    let disturbed = "nodeflight-graph version=1; note x { at 1 2; }
block b module=m { input \"in\" from=a; // wire
  arg s=\"a b\" name=\"plant\" dash=\"a-b\" n=+1e1 on=#true
  // position
  at 0x10 -0 orient=right
  show n s // values
}
block \"a\" graph=g { // open
  show i \"q\" unknown; param q from=p; input i { via 1 2; via 0 0 } from=\"b.out\"
  size 10 20; at 1 2 orient=\"left\"; doc d }";
    // Properties come before the child block in KDL.
    let disturbed = disturbed.replace(
        "input i { via 1 2; via 0 0 } from=\"b.out\"",
        "input i from=\"b.out\" { via 1 2; via 0 0 }",
    );
    let disturbed = format!(
        "{disturbed}
outport o from=\"b.out\" {{ doc O; at 0 0 }}
inport a quantity=x {{ at 0 0 }}
param p max=2 type=float min=0.10 default=1.50 quantity=\"1\"
schedule port
schedule fast priority=4
doc \"Graph\"
"
    );
    let expected = "nodeflight-graph version=1
doc \"Graph\"

schedule fast priority=4

schedule port
param p type=float quantity=\"1\" default=1.5 min=0.1 max=2
inport a quantity=\"x\" {
    at 0 0
}
outport o from=\"b.out\" {
    at 0 0
    doc \"O\"
}

block a graph=\"g\" { // open
    at 1 2 orient=left
    size 10 20
    doc \"d\"
    show i q unknown
    param q from=p
    input i from=\"b.out\" {
        via 1 2
        via 0 0
    }
}
block b module=m {
    // position
    at 16 0
    arg s=\"a b\" name=plant dash=\"a-b\" n=10.0 on=#true
    show n s // values
    input in from=\"a\" // wire
}

note \"x\" {
    at 1 2
}
";
    assert_eq!(formatted("g.nfgraph", &disturbed), expected);
}

#[test]
fn a_disturbed_label_becomes_canonical() {
    let disturbed = "nodeflight-graph version=1; note x { at 1 2; }
block b module=m { at 0 0; input in from=\"armed.t2\"; }
label \"zeta\" { tag a orient=up { at 1 2; }; at 5 6 }
";
    let errors = Graph::parse(&file("g.nfgraph", disturbed)).expect_err("tag has no orient");
    assert_eq!(errors[0].headline, "Unknown property orient");

    let disturbed = "nodeflight-graph version=1; note x { at 1 2; }
block b module=m { at 0 0; input in from=\"armed.t2\"; }
label \"zeta\" { at 5 6 }
// armed, for every motor
label armed from=\"gate.out\" { // open
  tag t2 { at 30 40 orient=\"right\"; } // second
  tag \"t1\" { at 0x10 -0 orient=\"down\"; }
  via 1 2; doc \"Permit.\"; via 0 0; at 1 2 orient=\"left\"; }
outport o from=\"armed.t1\" { at 0 0; }
";
    let expected = "nodeflight-graph version=1

outport o from=\"armed.t1\" {
    at 0 0
}

// armed, for every motor
label armed from=\"gate.out\" { // open
    at 1 2 orient=left
    doc \"Permit.\"
    via 1 2
    via 0 0
    tag t2 {
        at 30 40
    } // second
    tag t1 {
        at 16 0 orient=down
    }
}
label zeta {
    at 5 6
}

block b module=m {
    at 0 0
    input in from=\"armed.t2\"
}

note \"x\" {
    at 1 2
}
";
    assert_eq!(formatted("g.nfgraph", disturbed), expected);
    let model = Graph::parse(&file("g.nfgraph", expected)).expect("graph is valid");
    let names: Vec<_> = model.labels.iter().map(Named::name).collect();
    assert_eq!(names, ["armed", "zeta"]);
    let label = model.labels.get("armed").expect("label exists");
    let tags: Vec<_> = label.tags.iter().map(Named::name).collect();
    assert_eq!(tags, ["t2", "t1"]);
    let direct = |text: &str| {
        let (block, output) = text.split_once('.').expect("text has a dot");
        let name = |text: &str| Name::new(text).expect("text is a name");
        let reference = WireReference::Output {
            block: name(block),
            output: name(output),
        };
        model.direct(&reference).to_string()
    };
    assert_eq!(direct("armed.t1"), "gate.out");
    assert_eq!(direct("armed.no"), "armed.no");
    assert_eq!(direct("b.t1"), "b.t1");
    // The model has all of the file but the comments.
    let without_comments = expected
        .replace("// armed, for every motor\n", "")
        .replace(" // open", "")
        .replace(" // second", "");
    assert_eq!(model.to_text(), without_comments);
}

#[test]
fn sides_are_written_when_they_are_not_the_default() {
    let graph = |children: &str| {
        format!("nodeflight-graph version=1\n\nblock b module=m {{\n    at 0 0\n{children}}}\n")
    };
    let sides = "    input a from=\"b.o\"
    input b from=\"b.o\" side=right
    input c from=\"b.o\" side=top {
        via 1 2
    }
    input d from=\"b.o\" side=bottom
    input e param=p
    output z side=left
    output o side=top
    output p side=bottom
";
    // Every order of nodes and properties, with the defaults written out.
    let disturbed = "output z side=\"left\"; output x side=right; output o side=top; output y
        input a side=left from=\"b.o\"; input b side=right from=\"b.o\"
        input c side=top from=\"b.o\" { via 1 2; }; output p side=bottom
        input d from=\"b.o\" side=bottom; input e param=p\n";
    assert_eq!(formatted("g.nfgraph", &graph(disturbed)), graph(sides));
    let plain = "    input a from=\"b.o\"\n";
    assert_eq!(
        formatted(
            "g.nfgraph",
            &graph("input a from=\"b.o\" side=left; output o side=right\n")
        ),
        graph(plain)
    );

    let source = file("g.nfgraph", &graph(sides));
    let model = Graph::parse(&source).expect("graph is valid");
    assert_eq!(model.to_text(), graph(sides));
    let block = model.blocks.get("b").expect("block exists");
    let sides = block.inputs.iter().map(|input| match &input.source {
        Source::Wire { side, .. } => Some(*side),
        Source::Param(_) | Source::Open => None,
    });
    let expected = [
        Some(Side::Left),
        Some(Side::Right),
        Some(Side::Top),
        Some(Side::Bottom),
        None,
    ];
    assert_eq!(sides.collect::<Vec<_>>(), expected);
    let side = |output| block.output_side(output);
    assert_eq!(
        ["z", "o", "p", "x"].map(side),
        [Side::Left, Side::Top, Side::Bottom, Side::Right]
    );
    let name = || Name::new("o").expect("text is a name").into();
    assert_eq!(MovedOutput::new(name(), Side::Right), None);
    assert!(MovedOutput::new(name(), Side::Top).is_some());
}

#[test]
fn defaults_and_sorted_nodes_have_one_form() {
    let hardware = "nodeflight-hw version=1
peripheral b pin_rx=pin_none dma=dma_none pin_tx=\"pin_a\" instance=uart1
peripheral a instance=\"tim1\" other=none
";
    assert_eq!(
        formatted("h.nfhw", hardware),
        "nodeflight-hw version=1

peripheral a instance=tim1 other=none
peripheral b instance=uart1 pin_tx=pin_a
"
    );
    let model = Hardware::parse(&file("h.nfhw", hardware)).expect("file is valid");
    let tag = model.peripherals.get("b").expect("tag exists");
    assert_eq!(
        tag.slots.get("pin_tx").map(|s| s.resource.value.as_str()),
        Some("pin_a")
    );

    let variables =
        "nodeflight-vars version=1;value b #false;value \"a/b\" 2.50;value a -0;value B 1e2";
    assert_eq!(
        formatted("t.nfvars", variables),
        "nodeflight-vars version=1

value B 100.0
value a 0
value \"a/b\" 2.5
value b #false
"
    );
    assert_eq!(
        formatted(
            "l.nflib",
            "nodeflight-library version=1;graph b \"b.nfgraph\";library z version=\"1.2.3\"
graph a \"a.nfgraph\";version \"0.1.0\";library y version=\"0.1\";name \"l\""
        ),
        "nodeflight-library version=1
name l
version \"0.1.0\"

library y version=\"0.1\"
library z version=\"1.2.3\"
graph a \"a.nfgraph\"
graph b \"b.nfgraph\"
"
    );
}

#[test]
fn formats_without_a_table_keep_their_order() {
    let source = file(
        "m.nfmod",
        "nodeflight-modules version=1\r\n\n\n  b \"x\" 1e1 ;a\n",
    );
    let expected = "nodeflight-modules version=1\n\nb \"x\" 1e1\na\n";
    assert_eq!(canonical(&source, Format::Modules).as_deref(), Ok(expected));
    let wrong = canonical(&source, Format::Units).expect_err("format differs");
    assert_eq!(
        wrong[0].to_string(),
        "m.nfmod:1:1: error: [format error]: Expected nodeflight-units, found nodeflight-modules"
    );
}

#[test]
fn a_manifest_is_written_with_its_comments() {
    let path = common::root().join("examples/bench/build/main.nfman");
    let expected = std::fs::read_to_string(path).expect("fixture");
    let mut manifest = Manifest::parse(&file("main.nfman", &expected)).expect("fixture is valid");
    assert_eq!(manifest.files.len(), 3);
    assert_ne!(manifest.config_digest, Digest::of(""));
    manifest.sources.reverse();
    let comments = ManifestComments {
        header: "Written by nfbuild; do not edit",
        digests: "Over /int/boot.nfnet, /int/defaults.nfnet and the files below, as the \
                  firmware computes it",
        sources: "Every input file, relative to bench.nfproj, sorted by path; no commit, no \
                  time stamp.",
    };
    assert_eq!(manifest.to_text_with(&comments), expected);
}

#[test]
fn the_longest_level_gives_the_access() {
    let project = Project::parse(&file(
        "p.nfproj",
        "nodeflight-project version=1;name p;catalog c;top \"t.nfgraph\";output dir=\"/ext\"
ai default=edit { level lib read; level \"lib/a\" edit; level \"lib/a/x\" read }",
    ))
    .expect("project is valid");
    let ai = project.ai.expect("project has ai");
    for (path, expected) in [
        ("lib/a/y", Access::Edit),
        ("lib/a/x", Access::Read),
        ("lib/ab", Access::Read),
        ("library", Access::Edit),
    ] {
        let path = nf_core::model::ProjectPath::new(path).expect("path is valid");
        assert_eq!(ai.access(&path), expected, "{path}");
    }
}

#[test]
fn an_empty_variables_file_is_valid() {
    let source = file("t.nfvars", "nodeflight-vars version=1\n");
    let variables = Variables::parse(&source).expect("file is valid");
    assert!(variables.values.is_empty());
    assert_eq!(variables.to_text(), "nodeflight-vars version=1\n");
}
