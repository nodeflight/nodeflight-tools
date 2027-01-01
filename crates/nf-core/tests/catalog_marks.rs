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

//! Marks of module descriptions: `downsample` of a link, `rate` and `any_stage` of a schedule,
//! `instance` of a string.

mod common;

use common::descriptions::{Case, check, errors, file, replace};
use nf_core::catalog::{
    ArgumentKind, Catalog, Descriptions, Direction, Modules, RateSource, SchedulePort,
};

const NAME: &str = "m.nfmod";

/// Module with both marks, and one without them. The version is replaced.
const FULL: &str = r#"nodeflight-modules version=2
module m {
    doc "M."
    arg fast kind=scheduler dir=out rate=8000 { doc "F."; }
    arg slow kind=scheduler dir=out rate=111.1 optional=#true { doc "S."; }
    arg by kind=scheduler dir=in { doc "B."; }
    arg cut kind=const type=float quantity="1/time" { doc "C."; }
    arg in kind=link type=float quantity="x" downsample=#true { doc "I."; }
    arg on kind=link type=bool downsample=#true optional=#true { doc "O."; }
    arg number kind=link type=int quantity="1" downsample=#false { doc "N."; }
    output o type=bool { doc "O."; }
}
module plain {
    doc "P."
    arg fast kind=scheduler dir=out { doc "F."; }
    arg cut kind=const type=float quantity="1/time" { doc "C."; }
    arg in kind=link type=bool { doc "I."; }
}
"#;

fn read(text: &str) -> Catalog {
    let files = [file(NAME, text)];
    let descriptions = Descriptions::read(&files).expect("descriptions are valid");
    descriptions
        .into_catalog(None)
        .expect("no target is needed")
}

fn modules(catalog: &Catalog) -> &Modules {
    catalog.modules().expect("catalog has modules")
}

/// Returns the marks of the arguments that can have one.
fn marks(catalog: &Catalog, module: &str) -> Vec<String> {
    let module = modules(catalog).get(module).expect("module exists");
    let arguments = module.arguments.iter();
    let marks = arguments.filter_map(|argument| {
        let mark = match &argument.kind {
            ArgumentKind::Link { downsample, .. } => downsample.to_string(),
            ArgumentKind::Schedule { port, .. } => match port {
                SchedulePort::In { any_stage: false } => "in".to_owned(),
                SchedulePort::In { any_stage: true } => "in, any stage".to_owned(),
                SchedulePort::Out { rate: Some(rate) } => format!("{rate} Hz"),
                SchedulePort::Out { rate: None } => "out".to_owned(),
            },
            _ => return None,
        };
        Some(format!("{}: {mark}", argument.name))
    });
    marks.collect()
}

#[test]
fn both_versions_have_the_marks() {
    for version in ["version=1", "version=2"] {
        let catalog = read(&replace(FULL, "version=2", version));
        assert_eq!(
            marks(&catalog, "m"),
            [
                "fast: 8000 Hz",
                "slow: 111.1 Hz",
                "by: in",
                "in: true",
                "on: true",
                "number: false"
            ]
        );
        assert_eq!(marks(&catalog, "plain"), ["fast: out", "in: false"]);
    }
    let arming = replace(FULL, "type=bool downsample", "type=arming downsample");
    assert_eq!(errors(NAME, &arming), [""; 0]);
}

#[test]
fn a_rate_is_a_number_above_0() {
    let rate = |text: &str| {
        let text = replace(FULL, "rate=8000", &format!("rate={text}"));
        marks(&read(&text), "m").swap_remove(0)
    };
    for (text, expected) in [
        ("1", "1"),
        ("8000.0", "8000"),
        ("0.5", "0.5"),
        ("1e3", "1000"),
        ("0x10", "16"),
        ("3000000000", "3000000000"),
    ] {
        assert_eq!(rate(text), format!("fast: {expected} Hz"));
    }
    let invalid = |text: &str| format!("4:37: [schema error]: Invalid float {text}");
    let range =
        |text: &str| format!("4:37: [range error]: Invalid value {text} of rate, expected above 0");
    let cases = [
        ("0", range("0")),
        ("0.0", range("0.0")),
        ("-0.0", range("-0.0")),
        ("-8000", range("-8000")),
        ("-0.5", range("-0.5")),
        ("\"8000\"", invalid("8000")),
        ("fast", invalid("fast")),
        ("#true", invalid("#true")),
        ("1e400", invalid("1e400")),
        // The firmware has the rate as binary32.
        ("1e39", invalid("1e39")),
        ("1e-50", range("1e-50")),
        (
            "#nan",
            "4:42: [kdl error]: Unsupported KDL: keyword #nan".to_owned(),
        ),
        (
            "#inf",
            "4:42: [kdl error]: Unsupported KDL: keyword #inf".to_owned(),
        ),
        (
            "#-inf",
            "4:42: [kdl error]: Unsupported KDL: keyword #-inf".to_owned(),
        ),
    ];
    for (text, expected) in cases {
        let text = format!("rate={text}");
        check(NAME, FULL, &[("rate=8000", &text, &[&expected])]);
    }
}

#[test]
fn only_the_source_of_a_schedule_has_a_rate() {
    let by = "arg by kind=scheduler dir=in";
    let cases: &[Case<'_>] = &[
        (
            by,
            "arg by kind=scheduler dir=in rate=100",
            &["6:34: [schema error]: Unexpected rate on dir=in arg by"],
        ),
        (
            by,
            "arg by kind=scheduler rate=100",
            &["6:5: [schema error]: Missing property dir"],
        ),
    ];
    check(NAME, FULL, cases);
    for (kind, column) in [
        ("kind=link type=bool", 32),
        ("kind=const type=bool", 33),
        ("kind=string", 24),
    ] {
        let to = format!("arg by {kind} rate=100");
        let expected = format!("6:{column}: [schema error]: Unknown property rate");
        check(NAME, FULL, &[(by, &to, &[&expected])]);
    }
    // A timer has a rate, and no other peripheral.
    let to = "arg by kind=peripheral type=any rate=100";
    let expected = "6:37: [schema error]: Unexpected rate on type any of arg by";
    check(NAME, FULL, &[(by, to, &[expected])]);
    check(
        NAME,
        FULL,
        &[(
            "output o type=bool",
            "output o type=bool rate=100",
            &["11:24: [schema error]: Unknown property rate"],
        )],
    );
}

#[test]
fn only_a_link_has_downsample() {
    let by = "arg by kind=scheduler dir=in";
    for (kind, column) in [
        ("kind=scheduler dir=in", 34),
        ("kind=const type=bool", 33),
        ("kind=string", 24),
        ("kind=peripheral type=any", 37),
    ] {
        let to = format!("arg by {kind} downsample=#true");
        let expected = format!("6:{column}: [schema error]: Unknown property downsample");
        check(NAME, FULL, &[(by, &to, &[&expected])]);
    }
    check(
        NAME,
        FULL,
        &[(
            "output o type=bool",
            "output o type=bool downsample=#true",
            &["11:24: [schema error]: Unknown property downsample"],
        )],
    );
    for (value, shown) in [("1", "1"), ("\"true\"", "true"), ("yes", "yes")] {
        let to = format!("\"x\" downsample={value}");
        let expected = format!("8:46: [schema error]: Invalid bool {shown}");
        check(NAME, FULL, &[("\"x\" downsample=#true", &to, &[&expected])]);
    }
}

/// The rate of the argument counts, also beside a frequency.
#[test]
fn a_module_tells_where_its_rate_is() {
    let catalog = read(FULL);
    let source = |module: &str, argument: &str| {
        let module = modules(&catalog).get(module).expect("module exists");
        let mut arguments = module.arguments.iter();
        let argument = arguments.find(|own| own.name == argument);
        module.rate_source(argument.expect("argument exists"))
    };
    let fixed = |module, argument| match source(module, argument) {
        Some(RateSource::Module(rate)) => rate.hertz(),
        other => panic!("{other:?}"),
    };
    assert_eq!(fixed("m", "fast"), 8000.0);
    assert_eq!(fixed("m", "slow"), 111.1);
    assert_eq!(source("m", "by"), None);
    assert_eq!(source("m", "cut"), None);
    assert_eq!(source("plain", "fast"), Some(RateSource::Argument(1)));
    let module = modules(&catalog).get("m").expect("module exists");
    let directions = module.arguments.iter().map(|a| a.kind.direction());
    let directions: Vec<_> = directions.take(4).collect();
    let (input, output) = (Some(Direction::In), Some(Direction::Out));
    assert_eq!(directions, [output, output, input, None]);
}

/// The firmware does not contain the marks.
#[test]
fn the_marks_do_not_count_for_the_compatibility() {
    let marked = read(FULL);
    let bare = FULL
        .replace(" rate=8000", "")
        .replace(" rate=111.1", "")
        .replace(" downsample=#true", "");
    let bare = read(&bare);
    for (own, other) in [(&marked, &bare), (&bare, &marked)] {
        assert_eq!(modules(own).check_compatible(modules(other), ["m"]), []);
    }
}

#[test]
fn a_schedule_of_any_stage_has_a_mark() {
    let plain = "arg by kind=scheduler dir=in {";
    let with = |property: &str| {
        replace(
            FULL,
            plain,
            &format!("arg by kind=scheduler dir=in {property} {{"),
        )
    };
    for (property, mark, confines) in [
        ("", "by: in", false),
        ("any_stage=#false", "by: in", false),
        ("any_stage=#true", "by: in, any stage", true),
        ("any_stage=#true optional=#true", "by: in, any stage", true),
    ] {
        let catalog = read(&with(property));
        assert_eq!(marks(&catalog, "m")[2], mark, "{property}");
        assert_eq!(modules(&catalog).confines_stages(), confines, "{property}");
    }
    let cases: &[Case<'_>] = &[
        (
            plain,
            "arg by kind=scheduler dir=in any_stage=1 {",
            &["6:34: [schema error]: Invalid bool 1"],
        ),
        (
            "dir=out rate=8000 {",
            "dir=out any_stage=#true {",
            &["4:37: [schema error]: Unexpected any_stage on dir=out arg fast"],
        ),
        (
            "arg cut kind=const type=float quantity=\"1/time\" { doc \"C.\"; }\n    arg in kind=link type=float",
            "arg cut kind=const type=float quantity=\"1/time\" { doc \"C.\"; }\n    arg in kind=link any_stage=#true type=float",
            &["8:22: [schema error]: Unknown property any_stage"],
        ),
    ];
    check(NAME, FULL, cases);
    let first = replace(&with("any_stage=#true"), "version=2", "version=1");
    assert_eq!(
        errors(NAME, &first),
        ["6:34: [schema error]: Unexpected any_stage in version 1, expected version 2"]
    );
}

#[test]
fn a_string_that_names_a_block_has_the_module() {
    let plain = "arg by kind=scheduler dir=in {";
    let with = |kind: &str| replace(FULL, plain, &format!("arg by {kind} {{"));
    let kind = |catalog: &Catalog| {
        let module = modules(catalog).get("m").expect("module exists");
        module.arguments[2].kind.clone()
    };
    let marked = read(&with("kind=string instance=plain"));
    let module = "plain".to_owned();
    assert_eq!(kind(&marked), ArgumentKind::Instance { module });
    let bare = read(&with("kind=string"));
    assert_eq!(kind(&bare), ArgumentKind::Text { optional: false });
    for (own, other) in [(&marked, &bare), (&bare, &marked)] {
        assert_eq!(modules(own).check_compatible(modules(other), ["m"]), []);
    }

    let other = |shown: &str| {
        format!("[reference error]: Invalid instance {shown}, expected another module of the file")
    };
    for (kind, column, expected) in [
        ("kind=string instance=none", 24, other("none")),
        ("kind=string instance=m", 24, other("m")),
        (
            "kind=string instance=1",
            24,
            "[schema error]: Invalid name 1".to_owned(),
        ),
        (
            "kind=string instance=plain optional=#true",
            24,
            "[schema error]: Unexpected optional beside instance of arg by".to_owned(),
        ),
        (
            "kind=link type=bool instance=plain",
            32,
            "[schema error]: Unknown property instance".to_owned(),
        ),
    ] {
        let expected = format!("6:{column}: {expected}");
        assert_eq!(errors(NAME, &with(kind)), [expected], "{kind}");
    }
    let first = replace(
        &with("kind=string instance=plain"),
        "version=2",
        "version=1",
    );
    assert_eq!(
        errors(NAME, &first),
        ["6:24: [schema error]: Unexpected instance in version 1, expected version 2"]
    );
}

/// The line of a naming block comes after all groups of the stage.
#[test]
fn a_module_that_names_a_block_has_no_schedule_and_no_name() {
    let name = "kind=string instance=plain {";
    let plain = "arg by kind=scheduler dir=in {";
    let with = replace(FULL, plain, &format!("arg by {name}"));
    let run = replace(
        &with,
        "arg slow kind=scheduler dir=out rate=111.1 optional=#true",
        "arg slow kind=scheduler dir=in optional=#true",
    );
    assert_eq!(
        errors(NAME, &run),
        ["6:24: [reference error]: Unexpected instance in m, runs on schedule"]
    );
    let chain = format!(
        "{with}module other {{\n    doc \"O.\"\n    arg m kind=string instance=m {{ doc \"M.\"; }}\n}}\n"
    );
    assert_eq!(
        errors(NAME, &chain),
        ["21:23: [reference error]: Invalid instance m, has argument with instance"]
    );
}
