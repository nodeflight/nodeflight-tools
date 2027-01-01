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

//! Ranges of the values on the wires, and what the compiler reports about inputs that do
//! not take all of them.

mod common;

use common::flat::{NAME, report};
use common::nested;
use common::projects::{Files, load};
use nf_core::compile::{Computed, Span, computed};
use nf_core::model::HierarchicalName;

/// Readers and sources with ranges, on the catalog of the other projects.
const MODULES: &str = r#"nodeflight-modules version=1
module actuator {
    doc "Takes -1 to 1."
    arg s kind=scheduler dir=in { doc "S."; }
    arg value kind=link type=float quantity="1" min=-1 max=1 { doc "Value."; }
}
module positive {
    doc "Takes values from 0."
    arg s kind=scheduler dir=in { doc "S."; }
    arg value kind=link type=float quantity="1" min=0 { doc "Value."; }
}
module stick {
    doc "Gives -1 to 1."
    arg s kind=scheduler dir=in { doc "S."; }
    output out type=float quantity="1" min=-1 max=1 { doc "Out."; }
}
"#;

/// Params, and two sources on `fast`.
const SOURCES: &str = r#"param small type=float quantity="1" default=0.1 min=0 max=0.5
param large type=float quantity="1" default=0.1 min=0 max=3
param free type=float quantity="1" default=0
param one type=float quantity="1" default=1 min=1 max=1
param minus type=float quantity="1" default=-1 min=-1 max=-1
block a module=stick { at 0 0; arg s=fast; }
block b module=stick { at 0 0; arg s=fast; }
"#;

fn add(mut files: Files) -> Files {
    let source = "firmware/src/fundamentals/math/arithmetic.nfmod";
    let bytes = std::fs::read(common::root().join(source)).expect("fixture is readable");
    files.insert("catalog/modules/arithmetic.nfmod".to_owned(), bytes);
    let ranges = MODULES.as_bytes().to_vec();
    files.insert("catalog/modules/ranges.nfmod".to_owned(), ranges);
    files
}

fn project(nodes: &str) -> Files {
    add(nested::project(&format!("{SOURCES}{nodes}"), &[]))
}

/// Returns a block on `fast`. An input is `<name>=<source>`, where a source without an output
/// is a param.
fn block(name: &str, module: &str, inputs: &str) -> String {
    on("fast", name, module, inputs)
}

fn on(schedule: &str, name: &str, module: &str, inputs: &str) -> String {
    let argument = match module {
        "actuator" | "positive" | "stick" => "s",
        _ => "schedule",
    };
    let mut text = format!("block {name} module={module} {{ at 0 0; arg {argument}={schedule};");
    for input in inputs.split_whitespace() {
        let (input, source) = input.split_once('=').expect("input has a source");
        text += &match source.contains('.') {
            true => format!(" input {input} from=\"{source}\";"),
            false => format!(" input {input} param={source};"),
        };
    }
    text + " }\n"
}

/// Returns the findings about ranges without the path and the position. The project compiles.
fn found(nodes: &str) -> Vec<String> {
    let (compiles, found) = report(&project(nodes));
    assert!(compiles, "{found:#?}");
    let found = found.iter().filter_map(|line| {
        let (_, finding) = line.split_once("[range ")?;
        Some(finding.to_owned())
    });
    found.collect()
}

fn values(files: &Files) -> Computed {
    computed(&load(files, NAME).expect("project loads"))
}

fn span(computed: &Computed, block: &str, input: &str) -> Option<String> {
    let name = HierarchicalName::new(block).expect("name is valid");
    let range = computed.ranges.get(&(name, input.to_owned()));
    range.map(Span::to_string)
}

/// Returns the range of the output `x.out` of the nodes.
fn range(nodes: &str) -> Option<String> {
    let reader = block("reader", "neg_f", "in=x.out");
    span(
        &values(&project(&format!("{nodes}{reader}"))),
        "reader",
        "in",
    )
}

const NONE: [&str; 0] = [];

#[test]
fn a_value_that_can_leave_the_range_of_an_input_is_a_warning() {
    let scaled = |by: &str| {
        let product = block("x", "mul_f", &format!("a=a.out b={by}"));
        format!("{product}{}", block("m", "actuator", "value=x.out"))
    };
    assert_eq!(found(&scaled("small")), NONE);
    assert_eq!(
        found(&scaled("large")),
        ["warning]: m.value takes -1 to 1, x.out spans -3 to 3 by the range of large"]
    );
    let (_, mut lines) = report(&project(&scaled("large")));
    lines.retain(|line| line.starts_with("top.nfgraph"));
    assert_eq!(lines.len(), 1);
    let warning = "top.nfgraph:14:47: warning: [range warning]: ";
    assert!(
        lines.iter().any(|line| line.starts_with(warning)),
        "{lines:#?}"
    );
}

#[test]
fn a_value_without_a_known_range_is_an_info() {
    assert_eq!(
        found(&block("m", "actuator", "value=free")),
        ["info]: m.value takes -1 to 1, range of free not known"]
    );
    // An input without limits takes any value.
    assert_eq!(found(&block("m", "neg_f", "in=free")), NONE);
}

/// Only the limit that the input has counts.
#[test]
fn an_input_can_have_one_limit() {
    let reader = block("m", "positive", "value=x.out");
    let product = block("x", "mul_f", "a=free b=free");
    assert_eq!(
        found(&format!("{product}{reader}")),
        ["info]: m.value takes 0 to inf, range of x.out not known"]
    );
    let larger = block("x", "max_f", "a=free b=small");
    assert_eq!(range(&larger).as_deref(), Some("0 to inf"));
    assert_eq!(found(&format!("{larger}{reader}")), NONE);
    assert_eq!(
        found(&block("m", "positive", "value=a.out")),
        ["warning]: m.value takes 0 to inf, a.out spans -1 to 1"]
    );
}

/// The correction is at most the throttle times a part, so the difference of both stays
/// above 0, which the ranges alone do not tell.
#[test]
fn inputs_of_a_sum_with_a_common_part_are_no_warning() {
    let throttle = block("t", "max_f", "a=a.out b=small");
    let part = block("p", "mul_f", "a=t.out b=small");
    let rest = block("x", "sub_f", "pos=t.out neg=p.out");
    let nodes = format!("{throttle}{part}{rest}");
    assert_eq!(range(&nodes).as_deref(), Some("0 to 1"));
    // A value less itself is 0.
    assert_eq!(
        range(&block("x", "sub_f", "pos=a.out neg=a.out")).as_deref(),
        Some("0 to 0")
    );
    // Two outputs with the same range are not the same value.
    assert_eq!(
        range(&block("x", "sub_f", "pos=a.out neg=b.out")).as_deref(),
        Some("-2 to 2")
    );
}

/// A param can change between two reads.
#[test]
fn a_param_is_independent_at_each_input() {
    let nodes = block("x", "sub_f", "pos=large neg=large");
    assert_eq!(range(&nodes).as_deref(), Some("-3 to 3"));
}

/// Another schedule can write the output between two reads, and it is 0 before its first run.
#[test]
fn a_value_of_another_schedule_is_independent_and_can_be_0() {
    let source = on("slow", "s", "add_f", "one=one");
    let nodes = format!("{source}{}", block("x", "sub_f", "pos=s.out neg=s.out"));
    assert_eq!(range(&nodes).as_deref(), Some("-1 to 1"));
}

#[test]
fn a_loop_is_known_only_behind_a_limit() {
    let sum = |from: &str| block("s", "add_f", &format!("first=a.out second={from}"));
    let growing = format!("{}{}", sum("s.out"), block("x", "neg_f", "in=s.out"));
    assert_eq!(range(&growing), None);
    let limit = block("x", "clamp_f", "in=s.out min=minus max=one");
    let limited = format!("{}{limit}", sum("x.out"));
    assert_eq!(range(&limited).as_deref(), Some("-1 to 1"));
    let computed = values(&project(&limited));
    assert_eq!(span(&computed, "x", "in").as_deref(), Some("-2 to 2"));
}

#[test]
fn a_division_is_known_without_0_in_the_divisor() {
    let by = |divisor: &str| block("x", "div_f", &format!("num=a.out den={divisor}"));
    assert_eq!(range(&by("one")).as_deref(), Some("-1 to 1"));
    assert_eq!(range(&by("large")), None);
}

/// A warning names at most three params, and none behind a value without a limit.
#[test]
fn a_warning_names_the_params_that_widen_the_range() {
    let params = ["k1", "k2", "k3", "k4"]
        .map(|name| format!("param {name} type=float quantity=\"1\" default=1 min=0 max=2\n"));
    let product = |name: &str, a: &str, b: &str| block(name, "mul_f", &format!("a={a} b={b}"));
    let nodes = [
        params.concat(),
        product("p", "a.out", "k1"),
        product("q", "p.out", "k2"),
        product("r", "q.out", "k3"),
        product("x", "r.out", "k4"),
        block("m", "actuator", "value=q.out"),
        block("n", "actuator", "value=x.out"),
    ];
    assert_eq!(
        found(&nodes.concat()),
        [
            "warning]: m.value takes -1 to 1, q.out spans -4 to 4 by the ranges of k1 and k2",
            "warning]: n.value takes -1 to 1, x.out spans -16 to 16 by the ranges of k1, k2, k3 and 1 more",
        ]
    );
}

/// 0.1 times 10 is not exactly 1 as a `float`.
#[test]
fn rounding_is_no_warning() {
    let params = "param tenth type=float quantity=\"1\" default=0.1 min=0.1 max=0.1
param ten type=float quantity=\"1\" default=10 min=10 max=10.00001\n";
    let nodes = [
        params.to_owned(),
        block("p", "mul_f", "a=a.out b=tenth"),
        block("x", "mul_f", "a=p.out b=ten"),
        block("m", "actuator", "value=x.out"),
    ];
    assert_eq!(found(&nodes.concat()), NONE);
}

/// An instance has ranges of its own, at its blocks, its inports and its outports.
#[test]
fn each_instance_has_its_ranges() {
    let graph = "schedule loop
inport in quantity=\"1\" { at 0 0; }
outport out from=\"double.out\" { at 0 0; }
block double module=add_f { at 0 0; arg schedule=loop; input one from=\"in\"; input two from=\"in\"; }
";
    let instance = |name: &str, source: &str| {
        format!("block {name} graph=twice {{ at 0 0; arg loop=fast; input in {source}; }}\n")
    };
    let top = [
        SOURCES,
        &instance("x", "from=\"a.out\""),
        &instance("y", "param=large"),
        &instance("z", "param=free"),
        &block("m", "actuator", "value=x.out"),
    ];
    let files = add(nested::project(&top.concat(), &[("twice", graph)]));
    let computed = values(&files);
    let at = |block: &str, input: &str| span(&computed, block, input);
    assert_eq!(at("x", "in").as_deref(), Some("-1 to 1"));
    assert_eq!(at("x/double", "one").as_deref(), Some("-1 to 1"));
    assert_eq!(at("y", "in").as_deref(), Some("0 to 3"));
    assert_eq!(at("y/double", "two").as_deref(), Some("0 to 3"));
    assert_eq!(at("z", "in"), None);
    assert_eq!(at("m", "value").as_deref(), Some("-2 to 2"));
    let outports = computed.outport_ranges.iter();
    let outports = outports.map(|((name, port), range)| format!("{name}.{port}: {range}"));
    let outports: Vec<String> = outports.collect();
    assert_eq!(outports, ["x.out: -2 to 2", "y.out: 0 to 6"]);
}
