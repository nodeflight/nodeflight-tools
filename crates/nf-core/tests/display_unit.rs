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

//! Units of angular velocities: the property `unit`, entries and texts.

mod common;

use common::descriptions::{Case, check, errors, file, replace};
use common::{flat, nested, read_model};
use nf_core::catalog::{Bounds, Catalog, Descriptions, DisplayUnit, Measure, Modules, Quantity};
use nf_core::diff::{self, GraphVersion};
use nf_core::format::Format;
use nf_core::model::{FloatQuantity, Graph, ParamKind, QuantityText, SourceFile, canonical};

const NAME: &str = "m.nfmod";

const FULL: &str = r#"nodeflight-modules version=2
module m {
    doc "M."
    arg a kind=const type=float quantity="angle/time" unit="Hz" default=628.31854 { doc "A."; }
    arg b kind=link type=float quantity="angle/time" unit=rpm { doc "B."; }
    arg c kind=const type=float quantity="1/time" { doc "C."; }
    arg n kind=const type=int quantity="angle/time" { doc "N."; }
    arg s kind=scheduler dir=in { doc "S."; }
    arg x kind=link type=float quantity="x" { doc "X."; }
    output o type=float size=2 quantity="angle/time" unit="Hz" { doc "O."; }
    output p type=float quantity="1/time*angle" unit="rpm" { doc "P."; }
    output q type=bool { doc "Q."; }
}
"#;

fn read(text: &str) -> Catalog {
    let files = [file(NAME, text)];
    let descriptions = Descriptions::read(&files).expect("descriptions are valid");
    let catalog = descriptions.into_catalog(None);
    catalog.expect("no target is needed")
}

fn modules(catalog: &Catalog) -> &Modules {
    catalog.modules().expect("catalog has modules")
}

#[test]
fn constants_links_and_outputs_have_a_unit() {
    let catalog = read(FULL);
    let module = modules(&catalog).get("m").expect("module exists");
    let arguments = module.arguments.iter();
    let arguments = arguments.map(|own| own.kind.measure().and_then(Measure::unit));
    let hertz = Some(DisplayUnit::Hertz);
    let rpm = Some(DisplayUnit::Rpm);
    let found: Vec<_> = arguments.collect();
    assert_eq!(found, [hertz, rpm, None, None, None, None]);
    let outputs = module.outputs.iter();
    let outputs = outputs.map(|own| own.signal.measure().and_then(Measure::unit));
    assert_eq!(outputs.collect::<Vec<_>>(), [hertz, rpm, None]);
    for quantity in [
        module.arguments[0].kind.quantity(),
        module.arguments[1].kind.quantity(),
        module.outputs[0].signal.quantity(),
        module.outputs[1].signal.quantity(),
    ] {
        let quantity = quantity.map(ToString::to_string);
        assert_eq!(quantity.as_deref(), Some("angle/time"));
    }
}

#[test]
fn a_unit_needs_a_float_with_the_quantity() {
    let cases: &[Case<'_>] = &[
        (
            "quantity=\"1/time\"",
            "quantity=\"1/time\" unit=Hz",
            &[
                "6:51: [schema error]: Unexpected unit beside quantity 1/time of arg c, expected angle/time",
            ],
        ),
        (
            "quantity=\"x\"",
            "unit=rpm quantity=\"x\"",
            &[
                "9:32: [schema error]: Unexpected unit beside quantity x of arg x, expected angle/time",
            ],
        ),
        (
            "type=int quantity=\"angle/time\"",
            "type=int quantity=\"angle/time\" unit=\"Hz\"",
            &["7:53: [schema error]: Unexpected unit on int arg n"],
        ),
        (
            "type=bool",
            "type=bool unit=\"Hz\"",
            &["12:24: [schema error]: Unexpected unit on bool output q"],
        ),
        (
            "dir=in",
            "dir=in unit=\"Hz\"",
            &["8:33: [schema error]: Unknown property unit"],
        ),
        (
            "unit=rpm {",
            "unit=hz {",
            &["5:54: [schema error]: Invalid keyword hz, expected Hz, rpm"],
        ),
        (
            "unit=rpm {",
            "unit=1 {",
            &["5:54: [schema error]: Invalid keyword 1, expected Hz, rpm"],
        ),
    ];
    check(NAME, FULL, cases);
}

#[test]
fn version_1_has_no_unit() {
    let text = "nodeflight-modules version=1
module m {
    doc \"M.\"
    arg a kind=link type=float quantity=\"angle/time\" unit=\"Hz\" { doc \"A.\"; }
}
";
    assert_eq!(
        errors(NAME, text),
        ["4:54: [schema error]: Unexpected unit in version 1, expected version 2"]
    );
}

/// The firmware does not know the unit, and the values are the same.
#[test]
fn compatibility_does_not_count_the_unit() {
    let own = read(FULL);
    let other = replace(FULL, " unit=\"Hz\" default", " unit=\"rpm\" default");
    let other = read(&replace(&other, " unit=rpm", ""));
    for (a, b) in [(&own, &other), (&other, &own)] {
        assert_eq!(modules(a).check_compatible(modules(b), ["m"]), []);
        assert_eq!(modules(a).check_quantities(modules(b), ["m"]), []);
    }
}

const TURN: &str = r#"nodeflight-modules version=2
module turn {
    doc "Rotation."
    arg s kind=scheduler dir=in { doc "S."; }
    arg rate kind=link type=float quantity="angle/time" unit="Hz" { doc "Rate."; }
    arg top kind=const type=float quantity="angle/time" unit="rpm" default=100 { doc "Top."; }
    output out type=float quantity="angle/time" unit="Hz" { doc "Out."; }
}
"#;

/// Units of the param, the instance and the module differ along the way.
const INNER: &str = r#"schedule run
param k type=float quantity="angle/time" unit="rpm" default=5
inport in quantity="angle/time" { at 0 0; }
outport out from="b.out" { at 0 0; }
block a module=turn { at 0 0; arg s=run; input rate param=k; }
block b module=turn { at 0 0; arg s=run; input rate from="in"; }
"#;

const OUTER: &str = r#"param p type=float quantity="angle/time" unit="Hz" default=628.31854 min=0 max=1000
block t module=turn { at 0 0; arg s=fast top=10; input rate param=p; }
block i graph=inner { at 0 0; arg run=fast; param k from=p; input in from="t.out"; }
"#;

/// Units differ between a param and its readers without a message, and the netlist is the
/// one of a project without units.
#[test]
fn a_netlist_has_no_unit() {
    let plain = |text: &str| {
        let text = text.replace(" unit=\"Hz\"", "");
        text.replace(" unit=\"rpm\"", "")
    };
    let netlists = |turn: &str, outer: &str, inner: &str| {
        let mut files = nested::project(outer, &[("inner", inner)]);
        files.insert("catalog/modules/turn.nfmod".to_owned(), turn.into());
        let compiled = flat::build(&files).expect("project compiles");
        assert_eq!(compiled.diagnostics, []);
        let files = compiled.files.into_iter();
        let files = files.filter(|file| file.name.ends_with(".nfnet"));
        let files = files.map(|file| String::from_utf8_lossy(&file.bytes).into_owned());
        files.collect::<Vec<_>>()
    };
    let found = netlists(TURN, OUTER, INNER);
    assert_eq!(found, netlists(&plain(TURN), &plain(OUTER), &plain(INNER)));
    assert!(
        found.iter().any(|text| text.contains("628.31854")),
        "{found:?}"
    );
}

fn graph(content: &str) -> SourceFile {
    file(
        "g.nfgraph",
        &format!("nodeflight-graph version=1\n\n{content}"),
    )
}

#[test]
fn a_param_has_a_unit_at_its_place() {
    let text =
        "param p max=1000 min=0 default=628.31854 unit=rpm type=float quantity=\"angle/time\"\n";
    let file = graph(text);
    let expected = "nodeflight-graph version=1\n\n\
        param p type=float quantity=\"angle/time\" unit=\"rpm\" default=628.31854 min=0 max=1000\n";
    let found = canonical(&file, Format::Graph).expect("file is valid");
    assert_eq!(found, expected);
    let model = read_model(expected, Graph::parse);
    assert_eq!(
        model.params.as_slice()[0].kind.unit(),
        Some(DisplayUnit::Rpm)
    );
    // The text of a new file.
    assert_eq!(model.to_text(), expected);
}

#[test]
fn a_param_needs_a_float_with_the_quantity() {
    for (content, expected) in [
        (
            "param p type=float quantity=\"1/time\" default=1 unit=\"Hz\"",
            "3:48: error: [schema error]: Unexpected unit beside quantity 1/time on param p, expected angle/time",
        ),
        (
            "param p type=float quantity=x default=1 unit=\"Hz\"",
            "3:41: error: [schema error]: Unexpected unit beside quantity x on param p, expected angle/time",
        ),
        (
            "param p type=int quantity=\"angle/time\" default=1 unit=\"Hz\"",
            "3:50: error: [schema error]: Unexpected unit on int parameter p",
        ),
        (
            "param p type=bool default=#true unit=\"Hz\"",
            "3:33: error: [schema error]: Unexpected unit on bool parameter p",
        ),
        (
            "param p type=float quantity=\"angle/time\" default=1 unit=\"kHz\"",
            "3:52: error: [schema error]: Invalid keyword kHz, expected Hz, rpm",
        ),
        (
            "inport p quantity=\"angle/time\" unit=\"Hz\" { at 0 0; }",
            "3:32: error: [schema error]: Unknown property unit",
        ),
    ] {
        let errors = Graph::parse(&graph(content)).expect_err("graph has an error");
        let errors: Vec<_> = errors.iter().map(ToString::to_string).collect();
        assert_eq!(errors, [format!("g.nfgraph:{expected}")]);
    }
    let text = QuantityText::new("time").expect("expression is valid");
    assert_eq!(
        FloatQuantity::new(text.into(), Some(DisplayUnit::Hertz.into())),
        None
    );
}

#[test]
fn a_difference_names_the_unit() {
    let lines = |old: &str, new: &str| -> Vec<String> {
        let versions = [old, new].map(|unit| {
            let text = format!(
                "nodeflight-graph version=1\nparam p type=float quantity=\"angle/time\" {unit} default=1"
            );
            GraphVersion::from(read_model(&text, Graph::parse))
        });
        let diff = diff::graph(Some(&versions[0]), Some(&versions[1]));
        assert!(diff.changes.iter().all(|change| diff.is_interface(change)));
        diff.changes.iter().map(ToString::to_string).collect()
    };
    assert_eq!(lines("", "unit=Hz"), ["param p unit: added Hz"]);
    assert_eq!(lines("unit=Hz", ""), ["param p unit: removed Hz"]);
    assert_eq!(
        lines("unit=Hz", "unit=\"rpm\""),
        ["param p unit: Hz -> rpm"]
    );
    assert_eq!(lines("unit=Hz", "unit=\"Hz\""), [""; 0]);
    let new =
        "nodeflight-graph version=1\nparam p type=float quantity=\"angle/time\" unit=Hz default=1";
    let new = GraphVersion::from(read_model(new, Graph::parse));
    let added = diff::graph(None, Some(&new));
    assert_eq!(
        added.changes[0].to_string(),
        "param p: added float, quantity angle/time, unit Hz, default 1"
    );
}

const FREE: Bounds<f32> = Bounds {
    min: None,
    max: None,
};

fn measure(expression: &str, unit: Option<DisplayUnit>) -> Measure {
    let quantity = Quantity::parse(expression).expect("expression is valid");
    Measure::new(quantity, unit).expect("quantity has the unit")
}

fn entry(measure: &Measure, text: &str, range: &Bounds<f32>) -> String {
    match measure.read("p", text, range) {
        Ok(value) => value.to_string(),
        Err(error) => error.to_string(),
    }
}

#[test]
fn a_number_alone_has_the_unit_of_the_field() {
    let radians = measure("angle/time", None);
    let hertz = measure("angle/time", Some(DisplayUnit::Hertz));
    let rpm = measure("angle/time", Some(DisplayUnit::Rpm));
    for (text, expected) in [
        ("100", ["100", "628.31854", "10.471975"]),
        (" 1e2 ", ["100.0", "628.31854", "10.471975"]),
        ("0x64", ["100", "628.31854", "10.471975"]),
        (
            "0.10000000001",
            ["0.10000000001", "0.62831855", "0.010471975"],
        ),
    ] {
        let found = [&radians, &hertz, &rpm].map(|own| entry(own, text, &FREE));
        assert_eq!(found, expected, "{text}");
    }
    // A unit counts in every field.
    for (text, expected) in [
        ("100 Hz", "628.31854"),
        ("100Hz", "628.31854"),
        ("1e2Hz", "628.31854"),
        ("0x64 Hz", "628.31854"),
        ("6000 rpm", "628.31854"),
        ("  6000   rpm ", "628.31854"),
        ("-6000rpm", "-628.31854"),
        ("628.3 rad/s", "628.3"),
        ("628rad/s", "628"),
        // Beyond binary32 as a number, but not as a value.
        ("3e39 rpm", "314159270000000000000000000000000000000.0"),
    ] {
        for own in [&radians, &hertz, &rpm] {
            assert_eq!(entry(own, text, &FREE), expected, "{text}");
        }
    }
}

#[test]
fn an_entry_without_a_value_has_an_error() {
    let hertz = measure("angle/time", Some(DisplayUnit::Hertz));
    for (text, expected) in [
        ("", "[type error]: Expected float for p, found "),
        ("a", "[type error]: Expected float for p, found a"),
        ("Hz", "[type error]: Expected float for p, found Hz"),
        ("1,5 Hz", "[type error]: Expected float for p, found 1,5 Hz"),
        ("1 2", "[type error]: Expected float for p, found 1 2"),
        (
            "1e39 Hz",
            "[type error]: Expected float for p, found 1e39 Hz",
        ),
        ("inf", "[type error]: Expected float for p, found inf"),
        ("true", "[type error]: Expected float for p, found true"),
        (
            "100 hz",
            "[quantity error]: Unknown unit hz of p, expected rad/s, Hz, rpm",
        ),
        (
            "100 RPM",
            "[quantity error]: Unknown unit RPM of p, expected rad/s, Hz, rpm",
        ),
        (
            "2kHz",
            "[quantity error]: Unknown unit kHz of p, expected rad/s, Hz, rpm",
        ),
        (
            "2 k Hz",
            "[quantity error]: Unknown unit k Hz of p, expected rad/s, Hz, rpm",
        ),
        (
            "5 deg/s",
            "[quantity error]: Unknown unit deg/s of p, expected rad/s, Hz, rpm",
        ),
        (
            "5 Hz Hz",
            "[quantity error]: Unknown unit Hz Hz of p, expected rad/s, Hz, rpm",
        ),
    ] {
        assert_eq!(entry(&hertz, text, &FREE), expected, "{text}");
    }
    let rate = measure("1/time", None);
    for (text, expected) in [
        ("5", "5"),
        ("5.50", "5.5"),
        ("5 Hz", "[quantity error]: Unexpected unit Hz of p"),
        ("5 rad/s", "[quantity error]: Unexpected unit rad/s of p"),
        ("5 V", "[quantity error]: Unexpected unit V of p"),
        ("1e39", "[type error]: Expected float for p, found 1e39"),
    ] {
        assert_eq!(entry(&rate, text, &FREE), expected, "{text}");
    }
}

/// The range is compared in rad/s, and the message has it in the unit of the field.
#[test]
fn a_range_has_the_unit_of_the_field() {
    let limit = |text: &str| {
        let hertz = measure("angle/time", Some(DisplayUnit::Hertz));
        let value = hertz.read("p", text, &FREE).expect("text is a value");
        value.to_f32()
    };
    let range = Bounds {
        min: limit("1"),
        max: limit("1000"),
    };
    let hertz = measure("angle/time", Some(DisplayUnit::Hertz));
    let rpm = measure("angle/time", Some(DisplayUnit::Rpm));
    let radians = measure("angle/time", None);
    for (own, text, expected) in [
        (&hertz, "1000", "6283.1855"),
        (&hertz, "60000 rpm", "6283.1855"),
        (
            &hertz,
            "1000.1",
            "[range error]: Invalid value 1000.1 Hz of p, range 1 to 1000 Hz",
        ),
        (
            &hertz,
            "0.5",
            "[range error]: Invalid value 0.5 Hz of p, range 1 to 1000 Hz",
        ),
        (
            &hertz,
            "6 rpm",
            "[range error]: Invalid value 6 rpm of p, range 1 to 1000 Hz",
        ),
        (
            &rpm,
            "6",
            "[range error]: Invalid value 6 rpm of p, range 60 to 60000 rpm",
        ),
        (
            &radians,
            "1",
            "[range error]: Invalid value 1 rad/s of p, range 6.2831855 to 6283.1855 rad/s",
        ),
    ] {
        assert_eq!(entry(own, text, &range), expected);
    }
    let above = Bounds { max: None, ..range };
    assert_eq!(
        entry(&hertz, "-1", &above),
        "[range error]: Invalid value -1 Hz of p, range 1 to inf Hz"
    );
    let plain = Bounds {
        min: Some(0.0),
        max: Some(10.0),
    };
    assert_eq!(
        entry(&measure("1", None), "11", &plain),
        "[range error]: Invalid value 11 of p, range 0 to 10"
    );
}

/// Without a chosen unit, a value keeps its spelling.
#[test]
fn a_text_is_an_entry_of_the_field() {
    for (kind, expected) in [
        ("quantity=\"angle/time\" unit=Hz default=628.31854", "100"),
        ("quantity=\"angle/time\" unit=rpm default=628.31854", "6000"),
        ("quantity=\"angle/time\" unit=Hz default=10", "1.5915494"),
        ("quantity=\"angle/time\" default=628.31850", "628.3185"),
        ("quantity=\"angle/time\" default=10.0", "10.0"),
        ("quantity=\"1\" default=0.10000000001", "0.10000000001"),
    ] {
        let text = format!("nodeflight-graph version=1\nparam p type=float {kind}");
        let model = read_model(&text, Graph::parse);
        let ParamKind::Float(param) = &model.params.as_slice()[0].kind else {
            panic!("param is a float");
        };
        let measure = param.quantity.measure();
        let found = measure.text(param.default.value.literal());
        assert_eq!(found, expected, "{kind}");
        let back = measure.read("p", &found, &FREE).expect("text is an entry");
        assert_eq!(back.to_f32(), Some(param.default.value.get()), "{kind}");
    }
}
