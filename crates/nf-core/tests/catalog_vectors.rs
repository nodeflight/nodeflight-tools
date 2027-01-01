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

//! Vectors in module descriptions: the property `size`.

mod common;

use common::descriptions::{Case, check, errors, file, replace};
use nf_core::catalog::{
    ArgumentKind, Catalog, Descriptions, LinkType, Modules, Presence, Signal, ValueType, VectorSize,
};

const NAME: &str = "m.nfmod";

const FULL: &str = r#"nodeflight-modules version=2
module m {
    doc "M."
    arg a kind=link type=float size=2 quantity="time" optional=#true { doc "A."; }
    arg b kind=link type=float quantity="time" { doc "B."; }
    arg c kind=const type=float quantity="time" { doc "C."; }
    arg s kind=scheduler dir=in { doc "S."; }
    output o type=float size=16 quantity="x/time" { doc "O."; }
    output p type=float quantity="x" { doc "P."; }
    output q type=bool { doc "Q."; }
    output r type=arming { doc "R."; }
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

fn vector(size: u8) -> LinkType {
    LinkType::Floats(VectorSize::new(size).expect("size is valid"))
}

#[test]
fn a_link_and_an_output_have_a_size() {
    let catalog = read(FULL);
    let module = modules(&catalog).get("m").expect("module exists");
    let ArgumentKind::Link {
        signal, presence, ..
    } = &module.arguments[0].kind
    else {
        panic!("{:?}", module.arguments[0]);
    };
    assert_eq!(*presence, Presence::Optional);
    assert_eq!(signal.link_type(), vector(2));
    let quantity = signal.quantity().map(ToString::to_string);
    assert_eq!(quantity.as_deref(), Some("time"));
    assert_eq!(module.outputs[0].signal.link_type(), vector(16));
    assert!(matches!(module.outputs[1].signal, Signal::Float(_)));
}

#[test]
fn a_size_is_an_integer_from_2_to_16() {
    let invalid =
        |code: &str, shown: &str| format!("8:25: [{code}]: Invalid size {shown}, expected 2 to 16");
    for (value, code, shown) in [
        ("0", "range error", "0"),
        ("1", "range error", "1"),
        ("17", "range error", "17"),
        ("258", "range error", "258"),
        ("-4", "range error", "-4"),
        (
            "99999999999999999999",
            "range error",
            "99999999999999999999",
        ),
        ("4.0", "schema error", "4.0"),
        ("#true", "schema error", "#true"),
        ("\"4\"", "schema error", "4"),
    ] {
        let text = replace(FULL, "size=16", &format!("size={value}"));
        assert_eq!(errors(NAME, &text), [invalid(code, shown)], "{value}");
    }
    for size in 2..=16 {
        let text = replace(FULL, "size=16", &format!("size={size}"));
        assert_eq!(errors(NAME, &text), [""; 0], "{size}");
    }
    let accepted = (0..=u8::MAX).filter_map(VectorSize::new);
    let accepted: Vec<u8> = accepted.map(VectorSize::get).collect();
    assert_eq!(accepted, (2..=16).collect::<Vec<u8>>());
}

#[test]
fn a_size_excludes_other_properties() {
    let cases: &[Case<'_>] = &[
        (
            "size=2",
            "size=2 min=0",
            &["4:39: [schema error]: Unexpected min beside size of arg a"],
        ),
        (
            "size=16",
            "min=0 max=1.0 size=16",
            &[
                "8:25: [schema error]: Unexpected min beside size of output o",
                "8:31: [schema error]: Unexpected max beside size of output o",
            ],
        ),
        (
            "size=2",
            "size=2 downsample=#true",
            &["4:39: [schema error]: Unexpected downsample beside size of arg a"],
        ),
        (
            "size=2 quantity=\"time\"",
            "size=2",
            &["4:5: [schema error]: Missing property quantity"],
        ),
        (
            "type=float quantity=\"time\" { doc \"B.",
            "type=int size=4 quantity=\"time\" { doc \"B.",
            &["5:30: [schema error]: Unexpected size on int arg b"],
        ),
        (
            "output q type=bool",
            "output q type=bool size=4",
            &["10:24: [schema error]: Unexpected size on bool output q"],
        ),
        (
            "output r type=arming",
            "output r type=arming size=4",
            &["11:26: [schema error]: Unexpected size on arming output r"],
        ),
        (
            "kind=const type=float",
            "kind=const type=float size=4",
            &["6:33: [schema error]: Unknown property size"],
        ),
        (
            "kind=scheduler dir=in",
            "kind=scheduler dir=in size=4",
            &["7:33: [schema error]: Unknown property size"],
        ),
    ];
    check(NAME, FULL, cases);
    // The default of the property, as without it.
    let text = replace(FULL, "size=2", "size=2 downsample=#false");
    assert_eq!(errors(NAME, &text), [""; 0]);
}

#[test]
fn version_1_has_no_size() {
    let text = replace(FULL, "    output r type=arming { doc \"R.\"; }\n", "");
    assert_eq!(
        errors(NAME, &replace(&text, "version=2", "version=1")),
        [
            "4:32: [schema error]: Unexpected size in version 1, expected version 2",
            "8:25: [schema error]: Unexpected size in version 1, expected version 2",
        ]
    );
}

#[test]
fn compatibility_counts_the_size() {
    let own = read(FULL);
    let found = |from: &str, to: &str| {
        let other = read(&replace(FULL, from, to));
        let errors = modules(&own).check_compatible(modules(&other), ["m"]);
        errors.iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    assert_eq!(found("", ""), [""; 0]);
    assert_eq!(
        found("size=2 ", ""),
        [
            "m.nfmod:4:9: error: [compatibility error]: Expected a link float size 2 optional as argument 1 of m, found a link float optional"
        ]
    );
    assert_eq!(
        found("size=16", "size=15"),
        [
            "m.nfmod:8:12: error: [compatibility error]: Expected o float size 16 as output 1 of m, found o float size 15"
        ]
    );
    let other = read(&replace(FULL, "x/time", "x"));
    let errors = modules(&own).check_quantities(modules(&other), ["m"]);
    assert_eq!(errors.len(), 1, "{errors:?}");
}

#[test]
fn only_a_float_takes_a_size() {
    let size = VectorSize::new(4).expect("size is valid");
    for link_type in LinkType::ALL {
        let is_float = link_type == LinkType::Value(ValueType::Float);
        let expected = is_float.then_some(vector(4));
        assert_eq!(link_type.with_size(size), expected);
        assert_eq!(link_type.size(), None);
    }
    assert_eq!(vector(4).with_size(size), None);
    assert_eq!(vector(4).to_string(), "float size 4");
    assert_eq!(vector(4).as_str(), "float");
}

#[test]
fn the_filters_of_the_firmware_are_valid() {
    let files = common::files("firmware/src/fundamentals/filter", "nfmod");
    let files = files
        .into_iter()
        .chain(common::files("firmware/src/core", "nfunits"));
    let files: Vec<_> = files
        .map(|path| {
            file(
                &path.display().to_string(),
                &std::fs::read_to_string(&path).expect("fixture is readable"),
            )
        })
        .collect();
    let descriptions = Descriptions::read(&files).expect("fixtures are valid");
    let catalog = descriptions
        .into_catalog(None)
        .expect("no target is needed");
    let types = ["lowpass2_apply_f", "notch_apply_f", "bandpass_apply_f"].map(|name| {
        let module = modules(&catalog).get(name).expect("module exists");
        let coef = module.links().find(|argument| argument.name == "coef");
        match coef.map(|coef| &coef.kind) {
            Some(ArgumentKind::Link { signal, .. }) => signal.link_type(),
            other => panic!("{other:?}"),
        }
    });
    assert_eq!(types, [vector(3), vector(4), vector(4)]);
}
