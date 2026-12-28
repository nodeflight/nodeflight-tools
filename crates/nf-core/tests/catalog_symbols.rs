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

//! Symbols of modules: the rules of their files, and their part in a catalog
//! and a project.

mod common;

use common::descriptions::{file, lines, replace};
use common::flat;
use common::projects::{Files, edit, load, texts};
use common::symbols::{MODULES, PATH, SYMBOLS, files};
use nf_core::catalog::symbol::{self, Outline, ParamLinks, Point, Shape, Size};
use nf_core::catalog::{Catalog, Descriptions};
use nf_core::format::Format;
use nf_core::model::{self, LoadedProject, Side};
use nf_core::netlist::{ReadError, SourceFile};

const NAME: &str = "m.nfsym";

/// Symbol with every node.
const FULL: &str = r#"nodeflight-symbols version=1
symbol s width=60 height=40 {
    rectangle -30 -20 30 20 radius=4
    origin 5 0
    circle 0 0 radius=10
    rectangle -9 -9 9 9
    polygon -5 -5 0 0 5 -5 0 5
    line -5 -5 5 5
    curve 0 0 1 1 2 2 3 3
    text 0 0 "+"
    param-name 0 0
    port a text="+" side=bottom
}
"#;

fn errors(text: &str) -> Vec<String> {
    let file = file(NAME, text);
    let errors = symbol::read(&file).err().unwrap_or_default();
    assert_eq!(model::check(&file, Format::Symbols), errors);
    lines(NAME, &errors)
}

/// Checks the only error of each change of a base.
fn check(base: &str, cases: &[(&str, &str, &str)]) {
    assert_eq!(errors(base), [""; 0]);
    for (from, to, expected) in cases {
        assert_eq!(
            errors(&replace(base, from, to)),
            [*expected],
            "{from} => {to}"
        );
    }
}

#[test]
fn a_symbol_has_outline_drawing_and_ports() {
    let symbols = symbol::read(&file(NAME, FULL)).expect("symbols are valid");
    let symbol = &symbols["s"];
    let size = Size {
        width: 60.0,
        height: 40.0,
    };
    assert_eq!(symbol.size(), size);
    assert_eq!(*symbol.outline(), Outline::Rectangle { size, radius: 4.0 });
    assert_eq!(symbol.origin(), Point { x: 5.0, y: 0.0 });
    assert_eq!(symbol.drawing().len(), 7);
    assert!(matches!(&symbol.drawing()[3], Shape::Line(line) if line.as_slice().len() == 2));
    let port = symbol.port("a").expect("port exists");
    assert_eq!((port.sign(), port.side()), (Some("+"), Some(Side::Bottom)));
    assert_eq!(symbol.ports().count(), 1);

    let symbols = symbol::read(&file(NAME, SYMBOLS)).expect("symbols are valid");
    assert_eq!(
        *symbols["product"].outline(),
        Outline::Circle { radius: 20.0 }
    );
    let port = symbols["product"].port("k").expect("port exists");
    assert_eq!((port.sign(), port.side()), (None, Some(Side::Bottom)));
    let port = symbols["sum"].port("a").expect("port exists");
    assert_eq!((port.sign(), port.side()), (Some("+"), None));
    let size = symbols["amplifier"].size();
    assert_eq!((size.width, size.height), (80.0, 40.0));
    assert_eq!(symbols["product"].origin(), Point::ZERO);
}

#[test]
fn a_file_has_symbols_with_unique_names() {
    let start = "nodeflight-symbols version=1\n";
    assert_eq!(errors(start), ["1:1: [schema error]: Missing node symbol"]);
    let twice = format!(
        "{FULL}{}",
        FULL.strip_prefix(start).expect("file has a header")
    );
    assert_eq!(errors(&twice), ["14:1: [name error]: Duplicate symbol s"]);
    check(
        FULL,
        &[
            (
                "nodeflight-symbols",
                "nodeflight-units",
                "1:1: [format error]: Expected nodeflight-symbols, found nodeflight-units",
            ),
            (
                "version=1",
                "version=2",
                "1:20: [format error]: Unknown version 2, expected 1",
            ),
            (
                "symbol s",
                "sign s",
                "2:1: [schema error]: Unknown node sign",
            ),
            (
                "symbol s",
                "symbol \"1s\"",
                "2:8: [schema error]: Invalid name 1s",
            ),
            (
                "symbol s",
                "symbol",
                "2:1: [schema error]: Expected 1 arguments, found 0",
            ),
        ],
    );
}

#[test]
fn a_size_is_a_multiple_of_20() {
    check(
        FULL,
        &[
            (
                "width=60",
                "width=50",
                "2:10: [range error]: Invalid value 50 of width, expected multiple of 20 up to 200",
            ),
            (
                "width=60",
                "width=220",
                "2:10: [range error]: Invalid value 220 of width, expected multiple of 20 up to 200",
            ),
            (
                "height=40",
                "height=0",
                "2:19: [range error]: Invalid value 0 of height, expected multiple of 20 up to 200",
            ),
            (
                "height=40",
                "height=-20",
                "2:19: [range error]: Invalid value -20 of height, expected multiple of 20 up to 200",
            ),
            (
                "width=60",
                "width=60.0",
                "2:10: [schema error]: Invalid int 60.0",
            ),
            (
                " width=60",
                "",
                "2:1: [schema error]: Missing property width",
            ),
            (
                "width=60",
                "width=60 depth=1",
                "2:19: [schema error]: Unknown property depth",
            ),
        ],
    );
}

#[test]
fn the_nodes_of_a_symbol_have_an_order() {
    let outline = "    rectangle -30 -20 30 20 radius=4\n";
    let origin = "    origin 5 0\n";
    let port = "    port a text=\"+\" side=bottom\n";
    let missing =
        "2:1: [schema error]: Missing outline, expected circle, rectangle or polygon first";
    check(
        FULL,
        &[
            (outline, "", missing),
            (
                origin,
                &format!("{origin}{origin}"),
                "5:5: [schema error]: Duplicate node origin",
            ),
            (
                port,
                &format!("{origin}{port}"),
                "12:5: [schema error]: Invalid order of origin, expected before param-name",
            ),
            (
                port,
                &format!("{port}    line 0 0 1 1\n"),
                "13:5: [schema error]: Invalid order of line, expected before port",
            ),
            (
                port,
                &format!("    param-name 0 0\n{port}"),
                "12:5: [schema error]: Duplicate node param-name",
            ),
            (
                port,
                &format!("{port}{port}"),
                "13:5: [name error]: Duplicate port a",
            ),
            (
                port,
                "    arc 0 0\n",
                "12:5: [schema error]: Unknown node arc",
            ),
        ],
    );
    // A misplaced outline gives one error.
    let swapped = replace(
        FULL,
        &format!("{outline}{origin}"),
        &format!("{origin}{outline}"),
    );
    assert_eq!(errors(&swapped), [missing]);
    let nodes = |count: usize| {
        let lines = "    line 0 0 1 1\n".repeat(count - 10);
        errors(&replace(FULL, port, &format!("{lines}{port}")))
    };
    assert_eq!(nodes(64), [""; 0]);
    assert_eq!(
        nodes(65),
        ["2:1: [schema error]: Expected at most 64 nodes, found 65"]
    );
}

#[test]
fn shapes_have_their_points() {
    let points = |count: usize| "0 0 ".repeat(count);
    let few = "8:5: [schema error]: Expected 2 to 64 points, found";
    check(
        FULL,
        &[
            (
                "circle 0 0 ",
                "circle 0 ",
                "5:5: [schema error]: Expected 2 arguments, found 1",
            ),
            (
                "circle 0 0 radius=10",
                "circle 0 0",
                "5:5: [schema error]: Missing property radius",
            ),
            (
                "radius=10",
                "radius=0",
                "5:16: [range error]: Invalid value 0 of radius, expected above 0",
            ),
            (
                "radius=10",
                "radius=x",
                "5:16: [schema error]: Invalid number x",
            ),
            (
                "radius=10",
                "radius=10 { a; }",
                "5:28: [schema error]: Unknown node a",
            ),
            (
                "-9 -9 9 9",
                "9 -9 -9 9",
                "6:5: [range error]: Invalid rectangle, expected upper left corner first",
            ),
            (
                "-9 -9 9 9",
                "-9 -9 9 9 radius=9.5",
                "6:25: [range error]: Invalid value 9.5 of radius, range 0 to 9",
            ),
            (
                "-9 -9 9 9",
                "-9 -9 9 9 radius=-1",
                "6:25: [range error]: Invalid value -1 of radius, range 0 to 9",
            ),
            (
                "-9 -9 9 9",
                "-9 -9 9",
                "6:5: [schema error]: Expected 4 arguments, found 3",
            ),
            (
                "polygon -5 -5 0 0 5 -5 0 5",
                "polygon 0 0 1 1",
                "7:5: [schema error]: Expected 3 to 64 points, found 2",
            ),
            (
                "line -5 -5 5 5",
                "line -5 -5 5",
                "8:5: [schema error]: Expected pairs of x and y, found 3 arguments",
            ),
            ("line -5 -5 5 5", "line 0 0", &format!("{few} 1")),
            ("line -5 -5 5 5", "line", &format!("{few} 0")),
            (
                "line -5 -5 5 5",
                &format!("line {}", points(65)),
                &format!("{few} 65"),
            ),
            (
                "line -5 -5 5 5",
                "line -5 a 5 5",
                "8:13: [schema error]: Invalid number a",
            ),
            (
                "line -5 -5 5 5",
                "line -5 1e400 5 5",
                "8:13: [schema error]: Invalid number 1e400",
            ),
            (
                "line -5 -5 5 5",
                "line -5 -5 5 5 x=1",
                "8:20: [schema error]: Unknown property x",
            ),
            (
                "curve 0 0 1 1 2 2 3 3",
                "curve 0 0 1 1",
                "9:5: [schema error]: Expected 8 arguments, found 4",
            ),
            (
                "text 0 0 \"+\"",
                "text 0 0",
                "10:5: [schema error]: Expected 3 arguments, found 2",
            ),
            (
                "text 0 0 \"+\"",
                "text 0 0 1",
                "10:14: [schema error]: Invalid text 1",
            ),
            (
                "text 0 0 \"+\"",
                "text 0 0 \" \"",
                "10:14: [schema error]: Invalid text  , expected 1 to 16 characters",
            ),
            (
                "text 0 0 \"+\"",
                "text 0 0 \"12345678901234567\"",
                "10:14: [schema error]: Invalid text 12345678901234567, expected 1 to 16 characters",
            ),
            (
                "param-name 0 0",
                "param-name 0",
                "11:5: [schema error]: Expected 2 arguments, found 1",
            ),
            (
                "origin 5 0",
                "origin 5",
                "4:5: [schema error]: Expected 2 arguments, found 1",
            ),
        ],
    );
    let most = format!("line {}", points(64));
    assert_eq!(errors(&replace(FULL, "line -5 -5 5 5", &most)), [""; 0]);
    let text = "text 0 0 \"−−−−−−−−−−−−−−−−\"";
    assert_eq!(errors(&replace(FULL, "text 0 0 \"+\"", text)), [""; 0]);
}

#[test]
fn an_outline_touches_all_sides_and_is_convex() {
    let outline = "rectangle -30 -20 30 20 radius=4";
    let touch =
        "3:5: [range error]: Invalid outline, expected to touch all sides of 60 x 40 around 0 0";
    let convex =
        "3:5: [range error]: Invalid polygon, expected convex outline without straight corner";
    check(
        FULL,
        &[
            (outline, "rectangle -30 -20 30 19", touch),
            (outline, "rectangle -20 -20 40 20", touch),
            (outline, "circle 0 0 radius=20", touch),
            (outline, "polygon -30 -20 -30 20 29 0", touch),
            (outline, "polygon -30 -20 0 0 -30 20 30 0", convex),
            (outline, "polygon -30 -20 0 -20 30 -20 0 20", convex),
        ],
    );
    for valid in ["polygon -30 -20 -30 20 30 0", "polygon 30 0 -30 20 -30 -20"] {
        assert_eq!(errors(&replace(FULL, outline, valid)), [""; 0], "{valid}");
    }
}

#[test]
fn a_drawing_fits_in_all_directions() {
    let point = |line: usize, point: &str, name: &str, size: &str, turn: &str| {
        format!(
            "{line}:5: [range error]: Invalid point {point} of {name}, outside {size} facing {turn}"
        )
    };
    check(
        FULL,
        &[
            // Only a block that faces right leaves no room at the right side.
            (
                "line -5 -5 5 5",
                "line -5 0 26 0",
                &point(8, "26 0", "line", "60 x 40", "right"),
            ),
            (
                "line -5 -5 5 5",
                "line -26 0 5 0",
                &point(8, "-26 0", "line", "60 x 40", "left"),
            ),
            (
                "line -5 -5 5 5",
                "line 0 0 21 0",
                &point(8, "21 0", "line", "40 x 60", "up"),
            ),
            // The extent of a circle counts, and both corners of a rectangle.
            (
                "radius=10",
                "radius=20.5",
                &point(5, "-20.5 -20.5", "circle", "60 x 40", "right"),
            ),
            (
                "-9 -9 9 9",
                "-9 -9 9 21",
                &point(6, "9 21", "rectangle", "60 x 40", "right"),
            ),
            // So do the control points of a curve.
            (
                "1 1 2 2 3 3",
                "1 30 2 2 3 3",
                &point(9, "1 30", "curve", "60 x 40", "right"),
            ),
            (
                "text 0 0",
                "text 0 21",
                &point(10, "0 21", "text", "60 x 40", "right"),
            ),
            (
                "param-name 0 0",
                "param-name 0 -21",
                &point(11, "0 -21", "param-name", "60 x 40", "right"),
            ),
        ],
    );
    // The origin 14 0 is at 0 14 in a block that faces down, at 0 -14 up.
    let turned = replace(FULL, "origin 5 0", "origin 14 0");
    for (y, turn) in [("17", "down"), ("-17", "up")] {
        let text = replace(&turned, "line -5 -5 5 5", &format!("line 0 0 0 {y}"));
        let expected = point(8, &format!("0 {y}"), "line", "40 x 60", turn);
        assert_eq!(errors(&text), [expected]);
    }
}

#[test]
fn a_port_has_a_sign_or_a_side() {
    let port = "port a text=\"+\" side=bottom";
    check(
        FULL,
        &[
            (
                port,
                "port a",
                "12:5: [schema error]: Missing text or side of port",
            ),
            (
                port,
                "port \"a b\" side=top",
                "12:10: [schema error]: Invalid name a b",
            ),
            (
                port,
                "port a side=up",
                "12:12: [schema error]: Invalid keyword up, expected left, right, top, bottom",
            ),
            (
                port,
                "port a text=\"\"",
                "12:12: [schema error]: Invalid text \"\", expected 1 to 16 characters",
            ),
            (
                port,
                "port a text=\"+\" x=1",
                "12:21: [schema error]: Unknown property x",
            ),
        ],
    );
}

#[test]
fn the_layout_form_keeps_the_nodes() {
    let text = "nodeflight-symbols version=1\n\n\n  symbol s width=40 height=40 { circle 0 0 radius=20; }\n";
    let canonical = model::canonical(&file(NAME, text), Format::Symbols);
    assert_eq!(
        canonical.as_deref(),
        Ok(
            "nodeflight-symbols version=1\n\nsymbol s width=40 height=40 {\n    circle 0 0 radius=20\n}\n"
        )
    );
    let canonical = model::canonical(&file(NAME, SYMBOLS), Format::Symbols);
    assert_eq!(canonical.as_deref(), Ok(SYMBOLS));
}

/// Module file with both symbols.
const NAMED: &str = r#"nodeflight-modules version=2
module m {
    doc "M."
    symbol a
    symbol b when=param
    arg in kind=link type=bool { doc "In."; }
}
"#;

#[test]
fn a_module_names_one_symbol_per_case() {
    let read = |text: &str| Descriptions::read(&[file("m.nfmod", text)]);
    let found = |text: &str| lines("m.nfmod", &read(text).err().unwrap_or_default());
    // Descriptions without a catalog directory have no symbols, and no finding.
    let catalog = read(NAMED).expect("descriptions are valid");
    let catalog = catalog.into_catalog(None).expect("no target is needed");
    let module = catalog.modules().and_then(|modules| modules.get("m"));
    let names = module.and_then(|module| module.symbols.as_ref());
    let names = names.expect("module names symbols");
    assert_eq!(names.otherwise.name, "a");
    assert_eq!(
        names.param.as_ref().map(|named| named.name.as_str()),
        Some("b")
    );
    assert_eq!(catalog.symbol("m", ParamLinks::Other), None);
    assert_eq!(catalog.symbol_findings(), []);

    for (from, to, expected) in [
        (
            "symbol a",
            "symbol",
            "4:5: [schema error]: Expected 1 arguments, found 0",
        ),
        (
            "symbol a",
            "symbol \"a b\"",
            "4:12: [schema error]: Invalid name a b",
        ),
        (
            "symbol a",
            "symbol a x=1",
            "4:14: [schema error]: Unknown property x",
        ),
        (
            "symbol a",
            "symbol a { x; }",
            "4:16: [schema error]: Unknown node x",
        ),
        (
            "when=param",
            "when=wire",
            "5:14: [schema error]: Invalid keyword wire, expected param",
        ),
        (
            "symbol a\n",
            "symbol a\n    symbol c\n",
            "5:5: [schema error]: Duplicate symbol without when",
        ),
        (
            "symbol a",
            "symbol a when=param",
            "5:5: [schema error]: Duplicate symbol with when=param",
        ),
        (
            "    symbol a\n",
            "",
            "4:5: [schema error]: Missing symbol without when",
        ),
        (
            "    doc \"M.\"\n    symbol a\n",
            "    symbol a\n    doc \"M.\"\n",
            "4:5: [schema error]: Invalid order of doc, expected before symbol",
        ),
        (
            "version=2",
            "version=1",
            "4:5: [schema error]: Unexpected symbol in version 1, expected version 2",
        ),
    ] {
        assert_eq!(
            found(&replace(NAMED, from, to)),
            [expected],
            "{from} => {to}"
        );
    }
}

fn open(files: &Files) -> LoadedProject {
    load(files, flat::NAME).expect("project loads")
}

/// Returns the findings of the project, which compiles to the output of one
/// without symbols.
fn findings(files: &Files) -> Vec<String> {
    let output = |files: &Files| flat::output(files, "flat.nfnet");
    assert_eq!(output(files), output(&flat::files()));
    flat::report(files).1
}

fn has(files: &Files, module: &str, links: ParamLinks) -> bool {
    open(files).catalog().symbol(module, links).is_some()
}

#[test]
fn a_block_has_the_symbol_of_its_params() {
    let project = open(&files());
    let catalog = project.catalog();
    let width = |module, count| {
        let symbol = catalog.symbol(module, ParamLinks::of_count(count));
        symbol.map(|symbol| symbol.size().width)
    };
    assert_eq!(
        [0, 1, 2].map(|n| width("gain", n)),
        [Some(40.0), Some(80.0), Some(40.0)]
    );
    assert_eq!([0, 1].map(|n| width("sum", n)), [Some(60.0); 2]);
    assert_eq!(width("show", 0), None);
    assert_eq!(width("unknown", 0), None);
    assert_eq!(findings(&files()), [""; 0]);
}

/// The inputs of the block decide, whatever its arguments are.
#[test]
fn a_block_has_the_symbol_of_its_inputs() {
    let width = |inputs: &str| {
        let mut files = files();
        edit(
            &mut files,
            "top.nfgraph",
            "input in from=\"time.t\"; input k param=level;",
            inputs,
        );
        let project = open(&files);
        let graph = project.top().content();
        let block = graph.blocks.get("scaled").expect("graph has the block");
        project
            .catalog()
            .symbol_of(block)
            .map(|symbol| symbol.size().width)
    };
    assert_eq!(
        width("input in from=\"time.t\"; input k param=level;"),
        Some(80.0)
    );
    assert_eq!(width("input in param=level;"), Some(80.0));
    assert_eq!(
        width("input in param=level; input k param=level;"),
        Some(40.0)
    );
    assert_eq!(
        width("input in from=\"time.t\"; input k from=\"time.t\";"),
        Some(40.0)
    );
    assert_eq!(width(""), Some(40.0));

    let project = open(&files());
    let graph = project.top().content();
    let symbol = |name| {
        project
            .catalog()
            .symbol_of(graph.blocks.get(name).expect("block"))
    };
    assert!(symbol("view").is_none());
}

/// The size stays without a meaning and changes nothing in the netlist.
#[test]
fn a_size_beside_a_symbol_is_an_info() {
    let sized = |mut files: Files| {
        for module in ["gain", "show"] {
            let from = format!("module={module} {{ at 0 0;");
            edit(
                &mut files,
                "top.nfgraph",
                &from,
                &format!("{from} size 120 60;"),
            );
        }
        files
    };
    assert_eq!(
        findings(&sized(files())),
        ["top.nfgraph:6:36: info: [symbol info]: Unused size of scaled, fixed by symbol of gain"]
    );
    // Without a symbol, the size counts.
    assert_eq!(findings(&sized(flat::files())), [""; 0]);
}

#[test]
fn a_missing_file_is_a_warning_per_name() {
    let mut files = files();
    files.remove(PATH);
    let line = |line: usize, name: &str| {
        format!(
            "{MODULES}:{line}:12: warning: [symbol warning]: Unknown symbol {name}, expected in catalog/modules/m.nfsym"
        )
    };
    assert_eq!(
        findings(&files),
        [line(26, "product"), line(27, "amplifier"), line(35, "sum")]
    );
    assert!(!has(&files, "gain", ParamLinks::One));
}

#[test]
fn a_faulty_symbol_leaves_the_others() {
    let mut faulty = files();
    edit(
        &mut faulty,
        PATH,
        "circle 0 0 radius=20",
        "circle 0 0 radius=19",
    );
    assert_eq!(
        findings(&faulty),
        [format!(
            "{PATH}:5:5: warning: [symbol warning]: Invalid outline, expected to touch all sides of 40 x 40 around 0 0"
        )]
    );
    assert!(!has(&faulty, "gain", ParamLinks::Other));
    assert!(has(&faulty, "gain", ParamLinks::One) && has(&faulty, "sum", ParamLinks::Other));
    // A missing symbol for one case is no reason to draw the one of the other.
    let mut faulty = files();
    edit(&mut faulty, PATH, "param-name 0 0", "param-name 0");
    assert_eq!(findings(&faulty).len(), 1);
    assert!(!has(&faulty, "gain", ParamLinks::One) && has(&faulty, "gain", ParamLinks::Other));
}

#[test]
fn a_file_with_a_text_error_gives_one_warning() {
    for (text, expected) in [
        ("symbol {", "1:9: warning: [symbol warning]: Missing }"),
        (
            "nodeflight-symbols version=2\n",
            "1:20: warning: [symbol warning]: Unknown version 2, expected 1",
        ),
    ] {
        let mut files = files();
        files.insert(PATH.to_owned(), text.as_bytes().to_vec());
        let found = findings(&files);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with(&format!("{PATH}:")), "{found:?}");
        assert!(
            found[0].contains(": warning: [symbol warning]: "),
            "{found:?}"
        );
        if text.starts_with("node") {
            assert_eq!(found[0], format!("{PATH}:{expected}"));
        }
        assert!(!has(&files, "sum", ParamLinks::Other));
    }
}

#[test]
fn a_symbol_fits_each_module_that_names_it() {
    let mut other = files();
    edit(&mut other, PATH, "port k side", "port s side");
    assert_eq!(
        findings(&other),
        [format!(
            "{PATH}:8:10: warning: [symbol warning]: Unknown port s, no link argument of module gain"
        )]
    );
    assert!(!has(&other, "gain", ParamLinks::Other));

    // One of two modules has the ports.
    let mut shared = files();
    edit(
        &mut shared,
        MODULES,
        "    doc \"Reader without outputs.\"\n",
        "    doc \"Reader without outputs.\"\n    symbol sum\n",
    );
    let found = findings(&shared);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].ends_with("Unknown port a, no link argument of module show"));
    assert!(!has(&shared, "show", ParamLinks::Other) && has(&shared, "sum", ParamLinks::Other));

    let mut plain = files();
    edit(&mut plain, MODULES, "symbol sum", "symbol amplifier");
    assert_eq!(
        findings(&plain),
        [
            format!(
                "{MODULES}:35:12: warning: [symbol warning]: Invalid symbol amplifier without when=param, has param-name"
            ),
            format!("{PATH}:17:8: warning: [symbol warning]: Unused symbol sum"),
        ]
    );
    assert!(!has(&plain, "sum", ParamLinks::Other) && has(&plain, "gain", ParamLinks::One));
}

#[test]
fn a_symbol_file_is_no_input() {
    let project = open(&files());
    assert!(project.inputs().all(|file| file.name != PATH));
    assert!(project.files().any(|file| file.name == PATH));
    let manifest = flat::output(&files(), "main.nfman");
    assert!(!manifest.contains("nfsym"));
    let mut changed = files();
    changed.remove(PATH);
    assert_eq!(flat::output(&changed, "main.nfman"), manifest);
    // A file without descriptions beside it has no effect.
    let mut alone = files();
    alone.insert("catalog/modules/z.nfsym".to_owned(), b"?".to_vec());
    assert_eq!(findings(&alone), [""; 0]);
}

/// Files of which one cannot be read.
struct Broken(Files);

impl nf_core::netlist::Files for Broken {
    fn name(&self, path: &str) -> String {
        path.to_owned()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        if path == PATH {
            return Err(ReadError::Unreadable);
        }
        nf_core::netlist::Files::read(&self.0, path)
    }
}

impl nf_core::catalog::Listing for Broken {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        self.0.list(directory)
    }
}

#[test]
fn an_unreadable_file_is_a_warning() {
    let files = files();
    let start = SourceFile {
        name: flat::NAME.to_owned(),
        bytes: files[flat::NAME].clone(),
    };
    let project = LoadedProject::load(start, &Broken(files)).expect("project loads");
    assert_eq!(
        texts(project.catalog().symbol_findings()),
        [format!(
            "{PATH}:1:1: warning: [symbol warning]: Cannot read {PATH}"
        )]
    );
}

#[test]
fn compatibility_ignores_symbols() {
    let own = open(&files());
    let device = open(&flat::files());
    let names = ["gain", "sum"];
    let (own, device) = (&own.catalog().modules, &device.catalog().modules);
    assert_eq!(own.check_compatible(device, names), []);
    assert_eq!(device.check_compatible(own, names), []);
    // A device has the names of the symbols and not their file.
    let modules = String::from_utf8(files()[MODULES].clone()).expect("file is UTF-8");
    let found = Descriptions::read(&[file("int/modules/m.nfmod", &modules)]);
    let found = found.expect("descriptions are valid").into_catalog(None);
    let found: Catalog = found.expect("no target is needed");
    assert_eq!(found.symbol_findings(), []);
    let found = found.modules().expect("a module is described");
    assert_eq!(own.check_compatible(found, names), []);
}
