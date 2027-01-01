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
use nf_core::catalog::symbol::{
    self, Border, Bubble, Figure, Height, ParamLinks, Point, Shape, Size, Stance, Straight,
};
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
    let rectangle = Straight::Rectangle {
        from: Point { x: -30.0, y: -20.0 },
        to: Point { x: 30.0, y: 20.0 },
        radius: 4.0,
    };
    let border = Border::Straight(rectangle, Height::Fixed);
    assert_eq!(*symbol.outline().border(), border);
    assert_eq!(symbol.outline().bubble(), None);
    assert_eq!(symbol.origin(), Point { x: 5.0, y: 0.0 });
    assert_eq!(symbol.drawing().len(), 7);
    assert!(matches!(
        &symbol.drawing()[3],
        Shape::Figure(Figure::Line(line), Stance::Upright) if line.as_slice().len() == 2
    ));
    let port = symbol.port("a").expect("port exists");
    assert_eq!((port.sign(), port.side()), (Some("+"), Some(Side::Bottom)));
    assert_eq!(symbol.ports().count(), 1);

    let symbols = symbol::read(&file(NAME, SYMBOLS)).expect("symbols are valid");
    assert_eq!(
        *symbols["product"].outline().border(),
        Border::Circle {
            centre: Point::ZERO,
            radius: 20.0
        }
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
        "2:1: [schema error]: Missing outline, expected circle, rectangle, polygon or path first";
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

const OUTLINE: &str = "rectangle -30 -20 30 20 radius=4";

#[test]
fn an_outline_touches_all_sides_and_is_crossed_twice() {
    let touch =
        "3:5: [range error]: Invalid outline, expected to touch all sides of 60 x 40 around 0 0";
    let crossed = "3:5: [range error]: Invalid outline, expected two crossings at every height and centre inside";
    let mut cases = vec![
        ("rectangle -30 -20 30 19", touch),
        ("rectangle -20 -20 40 20", touch),
        ("circle 0 0 radius=20", touch),
        ("polygon -30 -20 -30 20 29 0", touch),
    ];
    for polygon in [
        // The centre is outside, and on the line.
        "polygon -30 -20 5 0 -30 20 30 0",
        "polygon -30 -20 0 0 -30 20 30 0",
        // A star, a bow tie, and a notch in the upper side.
        "polygon 0 -20 18 20 -30 -5 30 -5 -18 20",
        "polygon -30 -20 30 -20 -30 20 30 20",
        "polygon -30 -20 0 10 30 -20 30 20 -30 20",
        // A level edge between the sides, and an edge that runs back along a side.
        "polygon -30 -20 30 -20 30 0 20 0 20 20 -30 20",
        "polygon -30 -20 30 -20 10 -20 30 20 -30 20",
        // A repeated point.
        "polygon -30 -20 -30 -20 30 -20 30 20 -30 20",
        "polygon -30 -20 30 -20 30 20 -30 20 -30 -20",
    ] {
        cases.push((polygon, crossed));
    }
    let cases: Vec<_> = cases
        .iter()
        .map(|(to, error)| (OUTLINE, *to, *error))
        .collect();
    check(FULL, &cases);
    for valid in [
        "polygon -30 -20 -30 20 30 0",
        "polygon 30 0 -30 20 -30 -20",
        // Straight corners, and a concave back.
        "polygon -30 -20 0 -20 30 -20 0 20",
        "polygon -30 -20 30 -20 30 0 30 20 -30 20",
        "polygon -30 -20 30 0 -30 20 -5 0",
    ] {
        assert_eq!(errors(&replace(FULL, OUTLINE, valid)), [""; 0], "{valid}");
    }
}

/// Outline with a node of each kind in it.
const PATH_OUTLINE: &str = "path -30 -20 {
        line 0 -20
        curve 20 -20 30 -10 30 0
        curve 30 10 20 20 0 20
        line -30 20
    }";

#[test]
fn a_path_counts_as_a_polygon() {
    let full = replace(FULL, OUTLINE, PATH_OUTLINE);
    let corners = |text: &str| {
        let symbols = symbol::read(&file(NAME, text)).expect("symbols are valid");
        match symbols["s"].outline().border() {
            Border::Straight(Straight::Polygon(polygon), Height::Fixed) => {
                polygon.corners().to_vec()
            }
            other => panic!("{other:?}"),
        }
    };
    let open = corners(&full);
    assert_eq!(open.len(), 2 + 16 + 16 + 1);
    // The end can be the start, which is no other corner.
    let closed = replace(
        &full,
        "line -30 20\n",
        "line -30 20\n        line -30 -20\n",
    );
    assert_eq!(corners(&closed), open);

    let count = |text: &str, found: usize| {
        let expected = format!("3:5: [schema error]: Expected 2 to 64 nodes, found {found}");
        assert_eq!(errors(&replace(FULL, OUTLINE, text)), [expected], "{text}");
    };
    count("path -30 -20", 0);
    count("path -30 -20 { line 30 0; }", 1);
    // A line down the back in steps.
    let steps = |count: u32| {
        let steps = (1..=count - 2).map(|step| {
            let y = 20.0 - 40.0 * f64::from(step) / f64::from(count - 1);
            format!("line -30 {y}; ")
        });
        let steps: String = steps.collect();
        format!("path -30 -20 {{ line 30 0; line -30 20; {steps}}}")
    };
    assert_eq!(errors(&replace(FULL, OUTLINE, &steps(64))), [""; 0]);
    count(&steps(65), 65);
}

#[test]
fn a_path_has_an_error_at_its_place() {
    let crossed = "3:5: [range error]: Invalid outline, expected two crossings at every height and centre inside";
    check(
        &replace(FULL, OUTLINE, PATH_OUTLINE),
        &[
            (
                "path -30 -20",
                "path -30 -20 0 0",
                "3:5: [schema error]: Expected 2 arguments, found 4",
            ),
            (
                "path -30 -20",
                "path -30 -20 radius=4",
                "3:18: [schema error]: Unknown property radius",
            ),
            (
                "line 0 -20",
                "line 0 -20 0 0",
                "4:9: [schema error]: Expected 2 arguments, found 4",
            ),
            (
                "line 0 -20",
                "line 0 a",
                "4:16: [schema error]: Invalid number a",
            ),
            (
                "line 0 -20",
                "line 0 -20 radius=4",
                "4:20: [schema error]: Unknown property radius",
            ),
            (
                "line 0 -20",
                "line 0 -20 { a; }",
                "4:22: [schema error]: Unknown node a",
            ),
            (
                "curve 20 -20 30 -10 30 0",
                "curve 20 -20 30 -10",
                "5:9: [schema error]: Expected 6 arguments, found 4",
            ),
            (
                "line 0 -20",
                "text 0 0 \"a\"",
                "4:9: [schema error]: Unknown node text",
            ),
            ("line 0 -20", "line -30 -20", crossed),
            // The control points reach the side, and the curve does not.
            (
                "curve 20 -20 30 -10 30 0\n        curve 30 10 20 20 0 20",
                "curve 30 -20 30 20 0 20",
                "3:5: [range error]: Invalid outline, expected to touch all sides of 60 x 40 around 0 0",
            ),
            (
                "    origin 5 0",
                "    origin 5 0\n    path 0 0 { line 1 0; line 0 1; }",
                "10:5: [schema error]: Unexpected path in drawing, expected as outline only",
            ),
        ],
    );
}

#[test]
fn a_bubble_belongs_to_the_outline() {
    let bubble = "polygon -30 -20 20 0 -30 20\n    bubble 25 radius=5";
    let full = replace(FULL, OUTLINE, bubble);
    let touch =
        "3:5: [range error]: Invalid outline, expected to touch all sides of 60 x 40 around 0 0";
    check(
        &full,
        &[
            (
                "bubble 25 radius=5",
                "bubble 25",
                "4:5: [schema error]: Missing property radius",
            ),
            (
                "bubble 25 radius=5",
                "bubble 25 0 radius=5",
                "4:5: [schema error]: Expected 1 arguments, found 2",
            ),
            (
                "bubble 25 radius=5",
                "bubble 25 radius=0",
                "4:15: [range error]: Invalid value 0 of radius, expected above 0",
            ),
            (
                "bubble 25 radius=5",
                "bubble a radius=5",
                "4:12: [schema error]: Invalid number a",
            ),
            (
                "bubble 25 radius=5",
                "bubble 25 radius=5 { a; }",
                "4:26: [schema error]: Unknown node a",
            ),
            ("bubble 25 radius=5", "bubble 25 radius=6", touch),
            ("bubble 25 radius=5", "bubble 24 radius=5", touch),
            ("bubble 25 radius=5", "bubble 5 radius=25", touch),
            (
                "bubble 25 radius=5",
                "bubble 26 radius=4",
                "4:5: [range error]: Invalid bubble, expected no gap to outline",
            ),
            (
                "bubble 25 radius=5",
                "bubble 25 radius=5\n    bubble 25 radius=5",
                "5:5: [schema error]: Duplicate node bubble",
            ),
            (
                "    origin 5 0",
                "    origin 5 0\n    bubble 25 radius=5",
                "6:5: [schema error]: Invalid order of bubble, expected before origin",
            ),
            (
                "polygon -30 -20 20 0 -30 20\n    ",
                "",
                "2:1: [schema error]: Missing outline, expected circle, rectangle, polygon or path first",
            ),
        ],
    );
    // A circle or a rectangle beside the centre of the block.
    for (outline, x, radius) in [
        (
            "circle -10 0 radius=20\n    bubble 20 radius=10",
            20.0,
            10.0,
        ),
        (
            "rectangle -20 -20 30 20\n    bubble -25 radius=5",
            -25.0,
            5.0,
        ),
    ] {
        let symbols = symbol::read(&file(NAME, &replace(FULL, OUTLINE, outline)));
        let symbols = symbols.expect("symbols are valid");
        let bubble = Bubble { x, radius };
        assert_eq!(symbols["s"].outline().bubble(), Some(bubble));
        assert_eq!(symbols["s"].size().to_string(), "60 x 40");
    }
}

#[test]
fn only_a_straight_outline_is_stretched() {
    let height = |text: &str| {
        let symbols = symbol::read(&file(NAME, text)).expect("symbols are valid");
        symbols["s"].outline().height()
    };
    let with = |value: &str| replace(FULL, "height=40", &format!("height=40 stretch={value}"));
    assert_eq!(height(FULL), Height::Fixed);
    assert_eq!(height(&with("#false")), Height::Fixed);
    assert_eq!(height(&with("#true")), Height::Stretched);
    let polygon = replace(&with("#true"), OUTLINE, PATH_OUTLINE);
    assert_eq!(height(&polygon), Height::Stretched);
    assert_eq!(errors(&with("1")), ["2:29: [schema error]: Invalid bool 1"]);
    let circle = |value: &str| {
        let text = replace(
            SYMBOLS,
            "symbol product width=40 height=40",
            "symbol product width=40 height=40 stretch=VALUE",
        );
        errors(&text.replace("VALUE", value))
    };
    assert_eq!(circle("#false"), [""; 0]);
    assert_eq!(
        circle("#true"),
        ["4:35: [schema error]: Unexpected stretch with circle as outline"]
    );
}

/// The symbols of the firmware are in the fixtures.
#[test]
fn the_symbols_of_the_gates_are_valid() {
    let text = include_str!("../../../tests/fixtures/sim/catalog/modules/logic.nfsym");
    let symbols = symbol::read(&file(NAME, text)).expect("symbols are valid");
    let looks = ["and_gate", "or_gate", "not_gate"].map(|name| {
        let symbol = &symbols[name];
        let outline = symbol.outline();
        (
            symbol.size().to_string(),
            outline.height(),
            outline.bubble(),
        )
    });
    let size = || "60 x 40".to_owned();
    let bubble = Bubble {
        x: 25.0,
        radius: 5.0,
    };
    assert_eq!(
        looks,
        [
            (size(), Height::Stretched, None),
            (size(), Height::Stretched, None),
            (size(), Height::Fixed, Some(bubble)),
        ]
    );
    let canonical = model::canonical(&file(NAME, text), Format::Symbols);
    assert_eq!(canonical.as_deref(), Ok(text));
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

/// A shape that turns with the block needs room in one direction only.
#[test]
fn a_shape_can_turn_with_the_block() {
    let shapes = [
        ("line", "line 0 0 24 0", "24 0"),
        ("circle", "circle 20 0 radius=4", "24 4"),
        ("rectangle", "rectangle 16 -5 24 5 radius=1", "24 5"),
        ("polygon", "polygon 16 0 24 0 20 5", "24 0"),
        ("curve", "curve 0 0 24 0 24 1 24 2", "24 0"),
    ];
    for (name, shape, point) in shapes {
        let with = |turn: &str| replace(FULL, "line -5 -5 5 5", &format!("{shape}{turn}"));
        assert_eq!(errors(&with(" turn=#true")), [""; 0], "{name}");
        let symbols = symbol::read(&file(NAME, &with(" turn=#true"))).expect("symbols are valid");
        let drawing = symbols["s"].drawing();
        assert!(
            matches!(drawing[3], Shape::Figure(_, Stance::Turning)),
            "{name}"
        );
        for turn in ["", " turn=#false"] {
            let expected = format!(
                "8:5: [range error]: Invalid point {point} of {name}, outside 40 x 60 facing up"
            );
            assert_eq!(errors(&with(turn)), [expected], "{name}{turn}");
        }
    }
    check(
        FULL,
        &[
            (
                "line -5 -5 5 5",
                "line 0 0 26 0 turn=#true",
                "8:5: [range error]: Invalid point 26 0 of line, outside 60 x 40 facing right",
            ),
            (
                "line -5 -5 5 5",
                "line -5 -5 5 5 turn=1",
                "8:20: [schema error]: Invalid bool 1",
            ),
            (
                "text 0 0 \"+\"",
                "text 0 0 \"+\" turn=#true",
                "10:18: [schema error]: Unknown property turn",
            ),
            (
                "param-name 0 0",
                "param-name 0 0 turn=#true",
                "11:20: [schema error]: Unknown property turn",
            ),
            (
                "30 20 radius=4",
                "30 20 radius=4 turn=#true",
                "3:38: [schema error]: Unknown property turn",
            ),
        ],
    );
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
