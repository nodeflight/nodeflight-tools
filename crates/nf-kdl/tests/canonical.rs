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

//! The canonical form, with the rules of the project formats as a table.
//!
//! The table covers order, groups and spelling of `docs/formats/`, reduced to
//! what the printer asks for. It shows that a [`Form`] can express them.

mod common;

use nf_kdl::{
    Form, Node, NodeForm, Order, PropertyForm, Slot, Spanned, TextForm, Value, Word, parse,
};

/// Row of the node table: path of the node, group of a top-level node, order
/// of the nodes, indices of the quoted arguments.
type Row = (&'static str, usize, Order, &'static [usize]);

/// Rows of one format in canonical order.
struct Table(&'static [Row]);

const FILE: Order = Order::File;
const SORTED: Order = Order::Sorted;
const BARE: &[usize] = &[];

const PROJECT: Table = Table(&[
    ("nodeflight-project", 0, FILE, BARE),
    ("name", 0, FILE, BARE),
    ("doc", 0, FILE, &[0]),
    ("catalog", 1, FILE, &[0]),
    ("top", 1, FILE, &[0]),
    ("hardware", 1, FILE, &[0]),
    ("variables", 1, FILE, &[0]),
    ("library", 2, SORTED, BARE),
    ("graph", 2, SORTED, &[1]),
    ("output", 3, FILE, BARE),
    ("output/stage", 3, FILE, BARE),
    ("output/stage/include", 3, FILE, BARE),
    ("ai", 4, FILE, BARE),
    ("ai/level", 4, SORTED, &[0]),
    ("ai/lock", 4, SORTED, &[0]),
]);
const LIBRARY: Table = Table(&[
    ("nodeflight-library", 0, FILE, BARE),
    ("name", 0, FILE, BARE),
    ("version", 0, FILE, &[0]),
    ("doc", 0, FILE, &[0]),
    ("library", 1, SORTED, BARE),
    ("graph", 1, SORTED, &[1]),
]);
const GRAPH: Table = Table(&[
    ("nodeflight-graph", 0, FILE, BARE),
    ("doc", 0, FILE, &[0]),
    ("schedule", 1, FILE, BARE),
    ("param", 2, FILE, BARE),
    ("inport", 2, FILE, BARE),
    ("outport", 2, FILE, BARE),
    ("block", 3, SORTED, BARE),
    ("note", 4, FILE, &[0]),
    ("*/at", 0, FILE, BARE),
    ("*/size", 0, FILE, BARE),
    ("*/doc", 0, FILE, &[0]),
    ("*/arg", 0, FILE, BARE),
    ("*/param", 0, FILE, BARE),
    ("*/input", 0, FILE, BARE),
    ("*/output", 0, FILE, BARE),
    ("*/*/via", 0, FILE, BARE),
]);
const HARDWARE: Table = Table(&[
    ("nodeflight-hw", 0, FILE, BARE),
    ("doc", 0, FILE, &[0]),
    ("peripheral", 1, SORTED, BARE),
]);
const VARIABLES: Table = Table(&[
    ("nodeflight-vars", 0, FILE, BARE),
    ("value", 1, SORTED, BARE),
]);
const MANIFEST: Table = Table(&[
    ("nodeflight-manifest", 0, FILE, BARE),
    ("project", 0, FILE, BARE),
    ("tool", 0, FILE, BARE),
    ("catalog", 0, FILE, BARE),
    ("config-digest", 1, FILE, &[0]),
    ("param-digest", 1, FILE, &[0]),
    ("file", 2, FILE, &[0]),
    ("source", 3, SORTED, &[0]),
]);
const CATALOG: Table = Table(&[
    ("nodeflight-catalog", 0, FILE, BARE),
    ("deployment", 0, FILE, BARE),
    ("target", 0, FILE, BARE),
    ("format", 0, FILE, &[0]),
    ("firmware", 0, FILE, BARE),
]);

/// Properties with a fixed place, in canonical order; others keep theirs.
const PROPERTIES: [&str; 20] = [
    "path",
    "version",
    "deployment",
    "firmware-commit",
    "commit",
    "date",
    "build-id",
    "priority",
    "type",
    "quantity",
    "default",
    "min",
    "max",
    "module",
    "graph",
    "dir",
    "sha256",
    "orient",
    "from",
    "side",
];
const QUOTED: [&str; 11] = [
    "version",
    "firmware-commit",
    "commit",
    "date",
    "build-id",
    "quantity",
    "graph",
    "path",
    "dir",
    "sha256",
    "from",
];

impl Table {
    fn row(&self, parents: &[&Node], node: &Node) -> (usize, &Row) {
        let nodes = parents.iter().copied().chain([node]);
        let names: Vec<&str> = nodes.map(|n| n.name().value.as_str()).collect();
        let matches = |path: &str| {
            let parts: Vec<&str> = path.split('/').collect();
            parts.len() == names.len()
                && parts
                    .iter()
                    .zip(&names)
                    .all(|(part, name)| *part == "*" || part == name)
        };
        let mut rows = self.0.iter().enumerate();
        rows.find(|(_, row)| matches(row.0))
            .unwrap_or_else(|| panic!("no row for {names:?}"))
    }
}

impl Form for Table {
    fn group(&self, node: &Node) -> usize {
        let is_port = node.name().value.as_str() == "schedule" && node.prop("priority").is_none();
        self.row(&[], node).1.1 + usize::from(is_port)
    }

    fn node(&self, parents: &[&Node], node: &Node) -> NodeForm {
        let (row, (path, _, order, _)) = self.row(parents, node);
        let is_port = *path == "schedule" && node.prop("priority").is_none();
        let is_default = |(key, value): (&Spanned<Word>, &Spanned<Value>)| {
            let place = self.property(parents, node, key.value.as_str(), &value.value);
            place == PropertyForm::Omitted
        };
        NodeForm {
            row: 2 * row + usize::from(is_port),
            order: *order,
            arguments: if path.ends_with("include") {
                SORTED
            } else {
                FILE
            },
            is_omitted: *path == "*/output" && node.props().all(is_default),
        }
    }

    fn property(&self, _: &[&Node], node: &Node, key: &str, value: &Value) -> PropertyForm {
        let default = match (node.name().value.as_str(), key) {
            ("at", "orient") | ("output", "side") => Some("right"),
            ("input", "side") => Some("left"),
            _ => None,
        };
        if default.is_some() && value.as_text().as_deref() == default {
            return PropertyForm::Omitted;
        }
        if node.name().value.as_str() == "arg" {
            return PropertyForm::Row(0);
        }
        let place = PROPERTIES.iter().position(|k| *k == key);
        PropertyForm::Row(place.unwrap_or(PROPERTIES.len()))
    }

    fn text(&self, parents: &[&Node], node: &Node, slot: Slot<'_>, _: &str) -> TextForm {
        let quoted = match slot {
            Slot::Argument(index) => self.row(parents, node).1.3.contains(&index),
            // `from` of a bound param is a name, elsewhere a wire.
            Slot::Property("from") => node.name().value.as_str() != "param",
            Slot::Property(key) => QUOTED.contains(&key),
        };
        if quoted {
            TextForm::Quoted
        } else {
            TextForm::Bare
        }
    }
}

/// Prints the canonical form and checks that it is a fixed point.
fn canonical(text: &str, form: &dyn Form) -> String {
    let print = |text: &str| {
        let document = parse(text).into_result().expect("text is valid");
        document.to_canonical(form)
    };
    let printed = print(text);
    assert_eq!(print(&printed), printed, "second pass of {text:?}");
    printed
}

#[test]
fn project_fixtures_are_canonical() {
    for (suffix, form) in [
        ("nfproj", PROJECT),
        ("nflib", LIBRARY),
        ("nfgraph", GRAPH),
        ("nfhw", HARDWARE),
        ("nfvars", VARIABLES),
        ("nfman", MANIFEST),
        ("nfcat", CATALOG),
    ] {
        for fixture in common::fixtures(&[suffix]) {
            assert_eq!(
                canonical(&fixture.text, &form),
                fixture.text,
                "{:?}",
                fixture.path
            );
        }
    }
}

#[test]
fn nodes_are_ordered_and_grouped_with_their_comments() {
    let text = "note x { at 1 2; } // note
// end of file header

block b module=m { input \"in\" from=a; // wire
  // position
  at 0x10 -0 orient=right
}

block \"a\" graph=g { // open
  arg z=1e1 a=\"q\"; at 1 2 orient=left }
param p min=0.10 type=float
schedule port
schedule fast priority=4

nodeflight-graph version=1
// last
";
    let expected = "nodeflight-graph version=1

schedule fast priority=4

schedule port
param p type=float min=0.1

block a graph=\"g\" { // open
    at 1 2 orient=left
    arg z=10.0 a=q
}
// end of file header
block b module=m {
    // position
    at 16 0
    input in from=\"a\" // wire
}

note \"x\" {
    at 1 2
} // note
// last
";
    assert_eq!(canonical(text, &GRAPH), expected);
}

#[test]
fn sorting_is_bytewise_and_stable() {
    let text = "value b 1;value \"a/b\" 2;value a 3;value B 4;value \"b\" 5;value a_b 6";
    let expected = "value B 4\nvalue a 3\nvalue \"a/b\" 2\nvalue a_b 6\nvalue b 1\nvalue b 5\n";
    assert_eq!(canonical(text, &VARIABLES), expected);
}

#[test]
fn arguments_are_sorted_when_the_form_says_so() {
    let text = "output dir=\"/ext\" { stage s { include c \"a\" b; }; stage a; }";
    let expected =
        "output dir=\"/ext\" {\n    stage s {\n        include a b c\n    }\n    stage a\n}\n";
    assert_eq!(canonical(text, &PROJECT), expected);
}

#[test]
fn numbers_are_sorted_by_their_canonical_spelling() {
    let text = "output dir=\"/ext\" { stage s { include +6 4 0x10; }; }";
    let expected = "output dir=\"/ext\" {\n    stage s {\n        include 16 4 6\n    }\n}\n";
    assert_eq!(canonical(text, &PROJECT), expected);
    assert_eq!(canonical(expected, &PROJECT), expected);

    let expected = "value 16 1\nvalue 6 2\n";
    assert_eq!(canonical("value +6 2;value 0x10 1", &VARIABLES), expected);
}

/// Table whose nodes `t` are in the order of their property `at`.
const TIMES: Table = Table(&[("t", 0, Order::ByNumber("at"), BARE)]);

#[test]
fn nodes_are_sorted_by_the_number_of_a_property() {
    let text = "t 1 at=10;t 2 at=9.5;t 3 at=0x9;t 4 at=1e1;t 5 at=-1;t 6;t 7 at=-0.0;t 8 at=0";
    let expected =
        "t 6\nt 5 at=-1\nt 7 at=-0.0\nt 8 at=0\nt 3 at=9\nt 2 at=9.5\nt 1 at=10\nt 4 at=10.0\n";
    assert_eq!(canonical(text, &TIMES), expected);
    assert_eq!(canonical(expected, &TIMES), expected);
}

#[test]
fn values_have_one_spelling() {
    for (value, expected) in [
        ("+007", "7"),
        ("0xff", "255"),
        ("-0", "0"),
        ("-0.0", "-0.0"),
        ("2.5E+3", "2500.0"),
        ("+1e400", "+1e400"),
        ("#true", "#true"),
        ("\"name\"", "name"),
        ("\"true\"", "\"true\""),
        ("\"1\"", "\"1\""),
        ("\"a\tb\"", "\"a\\tb\""),
    ] {
        let printed = canonical(&format!("value a {value}"), &VARIABLES);
        assert_eq!(printed, format!("value a {expected}\n"));
    }
}

#[test]
fn a_node_that_says_nothing_is_left_out() {
    let print = |children: &str| {
        let text = format!("block a module=m {{ {children}\n}}");
        canonical(&text, &GRAPH)
    };
    for children in [
        "",
        "output o",
        "output o side=right; output p { }",
        "output o side=\"right\"",
    ] {
        assert_eq!(print(children), "block a module=m\n", "{children}");
    }
    // A comment that belongs to the node stays with it.
    assert_eq!(
        print("output o side=top; output p side=right // why\n// above\noutput q\noutput r\n"),
        "block a module=m {
    output o side=top
    output p // why
    // above
    output q
}
"
    );
    assert_eq!(
        print("output o side=right { // open\n}\noutput p {\n// in\n}"),
        "block a module=m {
    output o { // open
    }
    output p {
        // in
    }
}
"
    );
    assert_eq!(
        print("output o\n// last"),
        "block a module=m {\n    // last\n}\n"
    );
}
