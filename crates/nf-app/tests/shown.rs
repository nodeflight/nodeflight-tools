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

//! Values of params in the drawings of a project.

mod support;

use nf_app::{Origin, Scope};
use nf_layout::{Annotations, GraphDiagram, render_svg};
use support::common::flat;
use support::common::projects::Files;
use support::{levels, open, open_for_ai};

/// Returns the project of three levels, whose blocks show their params.
fn files() -> Files {
    let mut files = levels();
    for (path, from, to) in [
        (
            "outer.nfgraph",
            "param k from=gain",
            "param k from=gain; show c k",
        ),
        ("outer.nfgraph", "arg run=b;", "arg run=b; show k c;"),
        (
            "sub/inner.nfgraph",
            "input k param=k;",
            "input k param=k; show k;",
        ),
        ("top.nfgraph", "arg run=fast;", "arg run=fast; show k c;"),
        (
            "top.nfgraph",
            "input x param=level;",
            "input x param=level; show gain x;",
        ),
    ] {
        let bytes = files.get_mut(path).expect("file exists");
        let text = String::from_utf8(bytes.clone()).expect("file is UTF-8");
        assert_eq!(text.matches(from).count(), 1, "{path}: {from}");
        *bytes = text.replace(from, to).into_bytes();
    }
    files
}

/// Returns the lines of values of a drawing, in the order of the drawing.
fn lines(diagram: &GraphDiagram<'_>) -> Vec<String> {
    let texts = diagram.bodies().into_iter().flat_map(|body| {
        let texts = body.inside.into_iter().chain(body.beside);
        texts.map(|text| text.text)
    });
    texts.filter(|text| text.contains(" = ")).collect()
}

#[test]
fn params_have_the_values_of_the_shown_instances() {
    let workspace = open(&files(), flat::NAME);
    let project = workspace.snapshot().expect("project loads");
    let of = |path: &str, root: &str, instance: &str| {
        let diagram = project.diagram_in(path, Scope { root, instance });
        lines(&diagram.expect("graph exists"))
    };
    let (top, outer, inner) = ("top.nfgraph", "outer.nfgraph", "sub/inner.nfgraph");
    assert_eq!(
        of(top, top, ""),
        ["k = 1", "c = 5", "x = level = 2", "gain = level = 2"]
    );
    // `one/gain` and `one/i/c` have values, and `two/gain` follows `level`.
    assert_eq!(
        of(outer, top, "one"),
        ["k = gain = 4", "c = 1.5", "k = 2", "c = 5"]
    );
    assert_eq!(
        of(outer, top, "two"),
        ["k = gain = 2", "c = 5", "k = 7", "c = 5"]
    );
    let several = [
        "k = gain = several values",
        "c = several values",
        "k = several values",
        "c = 5",
    ];
    assert_eq!(of(outer, outer, ""), several);
    let whole = project.diagram(outer).expect("graph exists");
    assert_eq!(lines(&whole), several);

    // Through two bindings, and at one place in every instance of the graph between.
    assert_eq!(of(inner, top, "two/i"), ["k = k = 2", "c = c"]);
    assert_eq!(of(inner, top, "two/j"), ["k = k = 7", "c = c"]);
    assert_eq!(of(inner, outer, "i"), ["k = k = several values", "c = c"]);
}

/// A graph without an instance has the defaults of its params.
#[test]
fn a_graph_without_an_instance_has_its_defaults() {
    let mut files = files();
    let top = files.get_mut("top.nfgraph").expect("file exists");
    *top = b"nodeflight-graph version=1\n".to_vec();
    let workspace = open(&files, flat::NAME);
    let project = workspace.snapshot().expect("project loads");
    let diagram = project.diagram("outer.nfgraph").expect("graph exists");
    let found = lines(&diagram);
    assert_eq!(found, ["k = gain = 3", "c = 5", "k = 2", "c = 5"]);
}

/// The drawing of a query has the values of the one of the editor, for the user and for
/// an AI client.
#[test]
fn a_query_draws_the_values() {
    let files = files();
    let workspace = open_for_ai(&files, flat::NAME, "ai default=read");
    let draw = |origin: Origin| {
        let view = workspace.view(origin).expect("access is on");
        let drawing = view.query().drawing(Some("outer"));
        drawing.expect("graph is known")
    };
    let user = draw(Origin::User);
    let project = workspace.snapshot().expect("project loads");
    let diagram = project.diagram("outer.nfgraph").expect("graph exists");
    let of_snapshot = render_svg(&diagram, &Annotations::default());
    let values = |svg: &str| -> Vec<String> {
        let lines = svg.lines().filter(|line| line.contains(" = "));
        lines.map(str::to_owned).collect()
    };
    assert_eq!(values(&user), values(&of_snapshot));
    assert_eq!(draw(Origin::Ai), user);
}

/// A variables file with an error can have any value.
#[test]
fn a_broken_variables_file_leaves_the_values_unknown() {
    let mut files = files();
    files.insert("b.nfvars".to_owned(), b"broken\n".to_vec());
    let workspace = open(&files, flat::NAME);
    let view = workspace.view(Origin::User).expect("access is on");
    let drawing = view.query().drawing(Some("outer"));
    let drawing = drawing.expect("graph is known");
    assert!(drawing.contains("k = gain = unknown"), "{drawing}");
    assert!(drawing.contains(">c = unknown<"), "{drawing}");
    assert!(!drawing.contains("several values"), "{drawing}");
}

/// A variable of the module is no unit, since the wires of the block decide on it.
#[test]
fn a_value_has_the_unit_of_the_catalog() {
    let mut files = flat::files();
    for (path, from, to) in [
        (
            "top.nfgraph",
            "arg s=fast f=1000;",
            "arg s=fast f=1000; show f;",
        ),
        (
            "top.nfgraph",
            "arg count=3;",
            "arg count=3; show count real;",
        ),
        (
            "catalog/modules/m.nfmod",
            "arg count kind=const type=int quantity=\"1\"",
            "arg count kind=const type=int quantity=\"x\"",
        ),
    ] {
        let text = String::from_utf8(files[path].clone()).expect("file is UTF-8");
        assert_eq!(text.matches(from).count(), 1, "{path}: {from}");
        files.insert(path.to_owned(), text.replace(from, to).into_bytes());
    }
    let workspace = open(&files, flat::NAME);
    let project = workspace.snapshot().expect("project loads");
    let diagram = project.diagram("top.nfgraph").expect("graph exists");
    let mut found = lines(&diagram);
    found.sort();
    assert_eq!(
        found,
        ["count = 3", "f = 1000 1/s", "k = level", "real = 0.5"]
    );
}
