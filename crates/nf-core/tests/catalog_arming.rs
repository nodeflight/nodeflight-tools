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

//! Version 2 of module descriptions: the type `arming`, class and warning, and `privileged`.

mod common;

use common::arming::MODULES;
use common::descriptions::{Case, check, errors, file, replace};
use nf_core::catalog::{
    ArgumentKind, Catalog, Class, Constant, Descriptions, LinkType, Modules, Presence, ValueType,
};

const NAME: &str = "m.nfmod";

/// Module with every item of version 2.
const FULL: &str = r#"nodeflight-modules version=2
module m {
    doc "M."
    class dangerous
    warning "Mind the propeller."
    arg a kind=link type=arming optional=#true { doc "A."; }
    arg c kind=const type=bool { doc "C."; }
    output o type=arming { doc "O."; }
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

#[test]
fn a_module_has_class_warning_and_permits() {
    let catalog = read(FULL);
    let module = modules(&catalog).get("m").expect("module exists");
    assert_eq!(module.class, Some(Class::Dangerous));
    assert_eq!(module.warning.as_deref(), Some("Mind the propeller."));
    let ArgumentKind::Link {
        signal, presence, ..
    } = &module.arguments[0].kind
    else {
        panic!("{:?}", module.arguments[0]);
    };
    assert_eq!(signal.link_type(), LinkType::Arming);
    assert_eq!(signal.quantity(), None);
    assert_eq!(*presence, Presence::Optional);
    assert!(matches!(
        module.arguments[1].kind,
        ArgumentKind::Const(Constant::Bool { .. })
    ));
    assert_eq!(module.outputs[0].signal.link_type(), LinkType::Arming);
}

#[test]
fn class_and_warning_are_independent() {
    let catalog = read(MODULES);
    let flags = |name| {
        let module = modules(&catalog).get(name).expect("module exists");
        (module.class, module.warning.as_deref())
    };
    assert_eq!(flags("motor"), (None, None));
    assert_eq!(flags("experiment"), (Some(Class::Dangerous), None));
    assert_eq!(flags("notice"), (None, Some("Needs a \"cooled\" board.")));
}

#[test]
fn version_1_has_no_item_of_version_2() {
    let old = |from: &str, to: &str| {
        let text = replace(FULL, "version=2", "version=1");
        errors(NAME, &replace(&text, from, to))
    };
    let class = "    class dangerous\n";
    let warning = "    warning \"Mind the propeller.\"\n";
    assert_eq!(
        old("", ""),
        [
            "4:5: [schema error]: Unexpected class in version 1, expected version 2",
            "5:5: [schema error]: Unexpected warning in version 1, expected version 2",
            "6:21: [schema error]: Unexpected type arming in version 1, expected version 2",
            "8:14: [schema error]: Unexpected type arming in version 1, expected version 2",
        ]
    );
    let text = replace(FULL, &format!("{class}{warning}"), "");
    let text = text.replace("type=arming", "type=bool");
    assert_eq!(errors(NAME, &text), [""; 0]);
    assert_eq!(
        errors(NAME, &replace(&text, "version=2", "version=1")),
        [""; 0]
    );
    // The word stays unknown for a constant, whatever the version.
    assert_eq!(
        old("kind=const type=bool", "kind=const type=arming")[3],
        "7:22: [schema error]: Invalid keyword arming, expected float, bool, int"
    );
}

#[test]
fn privileged_is_a_bool_without_an_effect() {
    let plain = "module m {";
    let with = |property: &str| replace(FULL, plain, &format!("module m {property} {{"));
    let own = read(FULL);
    let module = |catalog: &Catalog| {
        let mut module = modules(catalog).get("m").expect("module exists").clone();
        module.location = modules(&own)
            .get("m")
            .expect("module exists")
            .location
            .clone();
        module
    };
    for value in ["#true", "#false"] {
        let other = read(&with(&format!("privileged={value}")));
        assert_eq!(module(&other), module(&own));
        let errors = modules(&own).check_compatible(modules(&other), ["m"]);
        assert!(errors.is_empty(), "{errors:?}");
    }
    let cases: &[Case<'_>] = &[
        (
            plain,
            "module m privileged=1 {",
            &["2:10: [schema error]: Invalid bool 1"],
        ),
        (
            plain,
            "module m privileged=\"#true\" {",
            &["2:10: [schema error]: Invalid bool #true"],
        ),
        (
            plain,
            "module m privilege=#true {",
            &["2:10: [schema error]: Unknown property privilege"],
        ),
        (
            "arg c kind",
            "arg c privileged=#true kind",
            &["7:11: [schema error]: Unknown property privileged"],
        ),
    ];
    check(NAME, FULL, cases);
    let text = "nodeflight-modules version=1\nmodule m privileged=#true {\n    doc \"M.\"\n}\n";
    assert_eq!(
        errors(NAME, text),
        ["2:10: [schema error]: Unexpected privileged in version 1, expected version 2"]
    );
}

#[test]
fn only_modules_have_a_version_2() {
    check(
        NAME,
        FULL,
        &[(
            "version=2",
            "version=3",
            &["1:20: [format error]: Unknown version 3, expected 1 or 2"],
        )],
    );
}

#[test]
fn a_permit_is_no_value() {
    let cases: &[Case<'_>] = &[
        (
            "kind=const type=bool",
            "kind=const type=arming",
            &["7:22: [schema error]: Invalid keyword arming, expected float, bool, int"],
        ),
        (
            "output o type=arming",
            "output o type=arming quantity=\"1\"",
            &["8:26: [schema error]: Unexpected quantity on arming output o"],
        ),
        (
            "output o type=arming",
            "output o type=arming min=0",
            &["8:26: [schema error]: Unexpected min on arming output o"],
        ),
        (
            "type=arming optional",
            "type=arming max=1 optional",
            &["6:33: [schema error]: Unexpected max on arming arg a"],
        ),
        (
            "type=arming optional",
            "type=permit optional",
            &[
                "6:21: [schema error]: Unknown link type permit, expected float, bool, int, arming, heartbeat or newer tools",
            ],
        ),
    ];
    check(NAME, FULL, cases);
}

#[test]
fn an_invalid_class_is_not_dropped() {
    let expected =
        |at: &str| format!("{at}: [schema error]: Invalid keyword risky, expected dangerous");
    let cases: &[Case<'_>] = &[
        ("class dangerous", "class risky", &[&expected("4:11")]),
        (
            "class dangerous",
            "class",
            &["4:5: [schema error]: Expected 1 arguments, found 0"],
        ),
        (
            "class dangerous",
            "class dangerous dangerous",
            &["4:5: [schema error]: Expected 1 arguments, found 2"],
        ),
        (
            "class dangerous",
            "class dangerous\n    class dangerous",
            &["5:5: [schema error]: Duplicate node class"],
        ),
        (
            "class dangerous",
            "class dangerous x=1",
            &["4:21: [schema error]: Unknown property x"],
        ),
        (
            "class dangerous",
            "class dangerous { doc \"D.\"; }",
            &["4:23: [schema error]: Unknown node doc"],
        ),
    ];
    check(NAME, FULL, cases);
}

#[test]
fn a_warning_is_one_line_with_text() {
    let warning = "warning \"Mind the propeller.\"";
    let missing: &[&str] = &["5:13: [schema error]: Missing text of warning"];
    let control: &[&str] = &["5:13: [schema error]: Unexpected control character in warning"];
    let cases: &[Case<'_>] = &[
        (warning, "warning \"\"", missing),
        (warning, "warning \"  \"", missing),
        (warning, "warning \"a\\nb\"", control),
        (warning, "warning \"a\\n\"", control),
        // KDL has no escape for it here, so it cannot reach the text.
        (
            warning,
            "warning \"a\\rb\"",
            &["5:15: [kdl error]: Unsupported KDL: escape \\r"],
        ),
        (warning, "warning \"a\\tb\"", control),
        (warning, "warning \"a\u{7}b\"", control),
        (warning, "warning \"a\u{7f}b\"", control),
        (warning, "warning \"a\u{85}b\"", control),
        (warning, "warning \"a\u{2028}b\"", control),
        (
            warning,
            "warning 1",
            &["5:13: [schema error]: Invalid text 1"],
        ),
        (
            warning,
            "warning",
            &["5:5: [schema error]: Expected 1 arguments, found 0"],
        ),
        (
            warning,
            "warning \"A.\"\n    warning \"B.\"",
            &["6:5: [schema error]: Duplicate node warning"],
        ),
        (
            warning,
            "warning \"A.\" x=1",
            &["5:18: [schema error]: Unknown property x"],
        ),
    ];
    check(NAME, FULL, cases);
}

#[test]
fn the_items_have_an_order() {
    let class = "    class dangerous\n";
    let warning = "    warning \"Mind the propeller.\"\n";
    let doc = "    doc \"M.\"\n";
    let swapped = |a: &str, b: &str| replace(FULL, &format!("{a}{b}"), &format!("{b}{a}"));
    assert_eq!(
        errors(NAME, &swapped(class, warning)),
        ["5:5: [schema error]: Invalid order of class, expected before warning"]
    );
    assert_eq!(
        errors(NAME, &swapped(doc, class)),
        ["4:5: [schema error]: Invalid order of doc, expected before class"]
    );
    let late = replace(
        &replace(FULL, warning, ""),
        "}\n}\n",
        &format!("}}\n{warning}}}\n"),
    );
    assert_eq!(
        errors(NAME, &late),
        ["8:5: [schema error]: Invalid order of warning, expected before output"]
    );
}

#[test]
fn compatibility_counts_the_type_and_not_the_flags() {
    let own = read(FULL);
    let found = |from: &str, to: &str| {
        let other = read(&replace(FULL, from, to));
        let errors = modules(&own).check_compatible(modules(&other), ["m"]);
        errors.iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    let flags = "    class dangerous\n    warning \"Mind the propeller.\"\n";
    assert_eq!(found(flags, ""), [""; 0]);
    assert_eq!(found("Mind the propeller.", "Other."), [""; 0]);
    let compared = found("output o type=arming", "output o type=bool");
    assert_eq!(compared.len(), 1, "{compared:?}");
    assert!(
        compared[0].ends_with("Expected o arming as output 1 of m, found o bool"),
        "{compared:?}"
    );
    let compared = found("kind=link type=arming", "kind=link type=bool");
    assert!(
        compared[0].ends_with(
            "Expected a link arming optional as argument 1 of m, found a link bool optional"
        ),
        "{compared:?}"
    );
}

#[test]
fn every_type_is_read_from_its_word() {
    for link_type in LinkType::ALL {
        assert_eq!(LinkType::parse(link_type.as_str()), Some(link_type));
    }
    assert_eq!(
        LinkType::WORDS,
        ["float", "bool", "int", "arming", "heartbeat"]
    );
    assert_eq!(ValueType::WORDS, ["float", "bool", "int"]);
    assert_eq!(ValueType::parse("arming"), None);
    assert_eq!(LinkType::parse("Arming"), None);
}

#[test]
fn a_heartbeat_is_a_type_like_a_permit() {
    let text = FULL.replace("type=arming", "type=heartbeat");
    let catalog = read(&text);
    let module = modules(&catalog).get("m").expect("module exists");
    let output = &module.outputs[0].signal;
    assert_eq!(output.link_type(), LinkType::Heartbeat);
    assert_eq!((output.quantity(), output.measure()), (None, None));

    let cases: &[Case<'_>] = &[
        (
            "output o type=heartbeat",
            "output o type=heartbeat quantity=\"1\"",
            &["8:29: [schema error]: Unexpected quantity on heartbeat output o"],
        ),
        (
            "kind=const type=bool",
            "kind=const type=heartbeat",
            &["7:22: [schema error]: Invalid keyword heartbeat, expected float, bool, int"],
        ),
    ];
    check(NAME, &text, cases);
    let old = replace(&text, "version=2", "version=1");
    let expected =
        "8:14: [schema error]: Unexpected type heartbeat in version 1, expected version 2";
    assert!(errors(NAME, &old).contains(&expected.to_owned()));
}
