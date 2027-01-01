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

//! Semantic difference: every kind of change with its text.

mod common;

use common::read_model;
use nf_core::diff::{self, GraphVersion};
use nf_core::model::{Graph, Hardware, Library, Manifest, Project, Variables};
use nf_core::netlist::Netlist;

fn text(changes: &[impl ToString]) -> Vec<String> {
    changes.iter().map(ToString::to_string).collect()
}

/// Returns the lines of the meaning and those of the layout.
fn graph_lines(old: &str, new: &str) -> (Vec<String>, Vec<String>) {
    let (old, new) = (read_model(old, Graph::parse), read_model(new, Graph::parse));
    let [old, new] = [old, new].map(GraphVersion::from);
    let diff = diff::graph(Some(&old), Some(&new));
    let lines = diff.changes.iter().map(|change| {
        let marker = if diff.is_interface(change) {
            "interface "
        } else {
            ""
        };
        format!("{marker}{change}")
    });
    (lines.collect(), text(&diff.layout))
}

#[track_caller]
fn assert_graph(old: &str, new: &str, expected: &[&str]) {
    let format = "nodeflight-graph version=1\n";
    let (lines, _) = graph_lines(&format!("{format}{old}"), &format!("{format}{new}"));
    assert_eq!(lines, expected);
}

#[track_caller]
fn assert_layout(old: &str, new: &str, expected: &[&str]) {
    let format = "nodeflight-graph version=1\n";
    let (lines, layout) = graph_lines(&format!("{format}{old}"), &format!("{format}{new}"));
    assert_eq!(lines, [""; 0]);
    assert_eq!(layout, expected);
}

/// Writes a block; `rest` holds the nodes after `at`.
fn block(name: &str, kind: &str, rest: &str) -> String {
    format!("block {name} {kind} {{ at 0 0; {rest}; }}\n")
}

#[test]
fn documentation_is_reported_without_its_text() {
    let port = "inport i { at 0 0; doc a; }\noutport o from=i { at 0 0; doc a; }\n";
    let old = format!(
        "doc a\nschedule s {{ doc a; }}\nparam p type=bool default=#true\n{port}{}",
        block("b", "module=m", "doc a")
    );
    let new = format!(
        "doc b\nschedule s\nparam p type=bool default=#true {{ doc a; }}\n{}{}",
        port.replace("doc a", "doc b"),
        block("b", "module=m", "doc b")
    );
    assert_graph(
        &old,
        &new,
        &[
            "doc: changed",
            "schedule s doc: removed",
            "param p doc: added",
            "inport i doc: changed",
            "outport o doc: changed",
            "block b doc: changed",
        ],
    );
}

#[test]
fn schedules() {
    assert_graph(
        "schedule a priority=1\nschedule b priority=2\nschedule c priority=3",
        "schedule d priority=0\nschedule c\nschedule a priority=5",
        &[
            "schedule a priority: 1 -> 5",
            "schedule b: removed priority 2",
            "schedule c priority: removed 3",
            "schedule d: added priority 0",
        ],
    );
    assert_graph(
        "schedule a",
        "schedule b",
        &[
            "interface schedule a: removed",
            "interface schedule b: added",
        ],
    );
}

const PARAMS: [&str; 2] = [
    "param a type=float quantity=x default=1.0 min=0.0 max=2.0\n\
     param b type=float quantity=x default=1.0 min=0.0 max=2.0\n\
     param c type=int quantity=x default=1\n\
     param d type=bool default=#true\n\
     param e type=int quantity=x default=1\n",
    "param a type=float quantity=\"x/y\" default=1.5 min=0.0 max=3.0\n\
     param b type=float quantity=x default=1.0\n\
     param c type=int quantity=x default=1 min=0 max=9\n\
     param e type=bool default=#false\n\
     param f type=bool default=#false\n",
];

#[test]
fn params_of_a_control_loop_are_its_interface() {
    let expected = [
        "param a quantity: x -> x/y",
        "param a default: 1.0 -> 1.5",
        "param a range: 0.0 to 2.0 -> 0.0 to 3.0",
        "param b range: removed 0.0 to 2.0",
        "param c range: added 0 to 9",
        "param d: removed bool, default #true",
        "param e type: int -> bool",
        "param e quantity: removed x",
        "param e default: 1 -> #false",
        "param f: added bool, default #false",
    ];
    let marked = expected.map(|line| format!("interface {line}"));
    let marked: Vec<&str> = marked.iter().map(String::as_str).collect();
    assert_graph(PARAMS[0], PARAMS[1], &marked);
    // A schedule with a priority marks the top graph, also in one version.
    let top = format!("{}schedule s priority=1", PARAMS[1]);
    let mut lines = vec!["schedule s: added priority 1"];
    lines.extend(expected);
    assert_graph(PARAMS[0], &top, &lines);
}

#[test]
fn ports() {
    assert_graph(
        "inport a quantity=x { at 0 0; }\ninport b quantity=x { at 0 0; }\n\
         inport c { at 0 0; }\noutport o from=a { at 0 0; }\noutport p from=a { at 0 0; }\n",
        "inport a quantity=y { at 0 0; }\ninport c quantity=x { at 0 0; }\n\
         inport d { at 0 0; }\noutport o from=\"m.out\" { at 0 0; }\noutport q from=a { at 0 0; }\n",
        &[
            "interface inport a quantity: x -> y",
            "interface inport b: removed quantity x",
            "interface inport c quantity: added x",
            "interface inport d: added",
            "outport o: a -> m.out",
            "interface outport p: removed a",
            "interface outport q: added a",
        ],
    );
}

#[test]
fn blocks() {
    let old = [
        block(
            "a",
            "module=m",
            "arg s=slow k=1 t=\"a b\" u=#true; input i from=\"x.out\"; input j param=p; input k from=\"x.out\"",
        ),
        block(
            "b",
            "graph=\"l/g\"",
            "arg s=slow; param p from=q; param r from=q",
        ),
        block("c", "module=m", ""),
        block("d", "module=m", "arg s=slow"),
        block("e", "graph=g", ""),
    ];
    let new = [
        block(
            "a",
            "module=n",
            "arg s=fast k=2 t=\"true\" v=0.5; input i from=\"y.out\"; input j from=\"x.out\"; input n param=p",
        ),
        block(
            "b",
            "graph=\"l/h\"",
            "arg s=slow; param p from=t; param u from=q",
        ),
        block("c", "graph=g", ""),
        block("e", "graph=g", ""),
        block(
            "f",
            "graph=\"l/g\"",
            "arg s=slow; input i from=in; param p from=q",
        ),
    ];
    assert_graph(
        &old.concat(),
        &new.concat(),
        &[
            "block a module: m -> n",
            "block a arg k: 1 -> 2",
            "block a arg s: slow -> fast",
            "block a arg t: \"a b\" -> \"true\"",
            "block a arg u: removed #true",
            "block a arg v: added 0.5",
            "a.i: x.out -> y.out",
            "a.j: @p -> x.out",
            "a.k: removed x.out",
            "a.n: added @p",
            "block b graph: l/g -> l/h",
            "block b param p: @q -> @t",
            "block b param r: removed @q",
            "block b param u: added @q",
            "block c: m -> graph g",
            "block d: removed m(s=slow)",
            "block f: added graph l/g(s=slow, param p=@q, i=in)",
        ],
    );
}

#[test]
fn order_comments_and_spelling_do_not_count() {
    let old = "param p type=float quantity=\"x*y\" default=10 min=0.0 max=16777216.0\n\
               param q type=int quantity=\"1\" default=1\n\
               inport i quantity=\"time*x/time\" { at 0 0; }\n\
               inport j { at 0 0; }\n\
               block a module=m { at 0 0; arg k=1e1 l=0.1; input i from=i; input j param=p; }\n\
               block b module=m { at 1 2; }\n";
    let new = "// comment\n\
               block b module=m { at 1 2 orient=right; }\n\
               block \"a\" module=m { input j param=p; at 0 0; arg l=0.10000000001 k=10; input i from=i; }\n\
               inport j { at 0 0; }\n\
               inport i quantity=x { at 0 0; }\n\
               param q default=0x1 type=int quantity=\"1\"\n\
               param p type=float quantity=\"y*x\" default=1e1 min=0 max=16777217\n";
    assert_layout(old, new, &[]);
    assert_layout(new, old, &[]);
}

#[test]
fn numbers_that_differ_in_the_netlist_differ() {
    // Whether an argument is an integer is unknown without the catalog.
    let old = block("a", "module=m", "arg k=16777216 z=0.0");
    let new = block("a", "module=m", "arg k=16777217 z=-0.0");
    assert_graph(
        &old,
        &new,
        &[
            "block a arg k: 16777216 -> 16777217",
            "block a arg z: 0.0 -> -0.0",
        ],
    );
}

#[test]
fn layout_is_apart_from_the_meaning() {
    let old = "inport i { at 0 0; }\noutport o from=i { at 0 0; }\n\
               block a module=m { at 0 0; size 60 40; input x from=i { via 1 2; via 3 4; }; input y from=i; input z from=i { via 5 6; }; }\n\
               block b module=m { at 0 0; }\n\
               note moved { at 0 0; }\nnote gone { at 1 1; }\nnote twice { at 0 0; }\nnote twice { at 9 9; }\n";
    let new = "inport i { at 1 0; }\noutport o from=i { at 0 2; }\n\
               block a module=m { at 0 -3 orient=left; input x from=i { via 1 2; }; input y from=i { via 7 8; }; input z from=i; }\n\
               block b module=m { at 0 0; size 1 2; }\n\
               note moved { at 5 5; }\nnote \"new\\n\" { at 2 2; }\nnote twice { at 9 9; }\nnote twice { at 3 3; }\nnote twice { at 4 4; }\n";
    assert_layout(
        old,
        new,
        &[
            "inport i at: 0 0 -> 1 0",
            "outport o at: 0 0 -> 0 2",
            "block a at: 0 0 -> 0 -3",
            "block a size: removed 60 40",
            "block a orient: right -> left",
            "a.x via: 1 2, 3 4 -> 1 2",
            "a.y via: added 7 8",
            "a.z via: removed 5 6",
            "block b size: added 1 2",
            "note \"gone\": removed 1 1",
            "note \"moved\": 0 0 -> 5 5",
            "note \"new\\n\": added 2 2",
            "note \"twice\": removed 0 0",
            "note \"twice\": added 3 3",
            "note \"twice\": added 4 4",
        ],
    );
    assert_layout(old, old, &[]);
}

/// The order of the names has no meaning, since the drawing has its own.
#[test]
fn shown_names_are_layout() {
    let block = |name: &str, show: &str| format!("block {name} module=m {{ at 0 0; {show} }}\n");
    let graph = |shows: [&str; 4]| {
        let names = ["a", "b", "c", "d"].into_iter();
        names
            .zip(shows)
            .map(|(name, show)| block(name, show))
            .collect::<String>()
    };
    let old = graph(["", "show x y;", "show x y;", "show x y;"]);
    let new = graph(["show y x;", "", "show z x;", "show y x;"]);
    assert_layout(
        &old,
        &new,
        &[
            "block a show: added y, x",
            "block b show: removed x, y",
            "block c show: x, y -> z, x",
        ],
    );
}

#[test]
fn sides_are_layout() {
    let old = [
        block(
            "a",
            "module=m",
            "input x from=i; input y from=i side=top; input z from=i side=top { via 1 2; }; input w param=p; output o side=top; output p side=left; output q",
        ),
        block("b", "module=m", ""),
    ];
    let new = [
        block(
            "a",
            "module=m",
            "output q side=bottom; output p side=left; input x from=i side=bottom; input y from=i side=left; input z from=i side=right { via 1 3; }; input w param=p; output o side=right",
        ),
        block("b", "module=m", "output o side=top"),
    ];
    let expected = [
        "a.x side: left -> bottom",
        "a.y side: top -> left",
        "a.z side: top -> right",
        "a.z via: 1 2 -> 1 3",
        "block a output o side: top -> right",
        "block a output q side: right -> bottom",
        "block b output o side: right -> top",
    ];
    assert_layout(&old.concat(), &new.concat(), &expected);

    // A side takes part in no change of the meaning.
    let format = "nodeflight-graph version=1\n";
    let versions = |old: &str, new: &str| {
        let version = |rest| format!("{format}{}", block("a", "module=m", rest));
        graph_lines(&version(old), &version(new))
    };
    let (lines, layout) = versions("input x param=p", "input x from=i side=top");
    assert_eq!((lines, layout), (vec!["a.x: @p -> i".to_owned()], vec![]));
    let (lines, layout) = versions("", "input x from=i side=top; output o side=top");
    assert_eq!(lines, ["a.x: added i"]);
    assert_eq!(layout, ["block a output o side: right -> top"]);
    // A new block has the whole drawing.
    let (old, new) = (format.to_owned(), format!("{format}{}", new[1]));
    let (lines, layout) = graph_lines(&old, &new);
    assert_eq!(
        (lines, layout),
        (vec!["block b: added m".to_owned()], vec![])
    );
}

/// Loop of three blocks, with a reader outside.
fn ring(names: [&str; 3]) -> String {
    let [a, b, c] = names;
    [
        block(
            a,
            "module=sub",
            &format!("input x from=in; input y from=\"{c}.out\""),
        ),
        block(
            b,
            "module=mul",
            &format!("input x from=\"{a}.out\"; input y param=p"),
        ),
        block(c, "module=int", &format!("input x from=\"{b}.out\"")),
        block("log", "module=print", &format!("input x from=\"{c}.out\"")),
        format!("outport o from=\"{b}.out\" {{ at 0 0; }}\n"),
    ]
    .concat()
}

/// Two sources and the blocks that read them, `r` and `s`, by the references.
fn read_by(references: [&str; 2]) -> String {
    let source = |name: &str| block(name, "module=m", &format!("arg n={name}"));
    let reader = |name: &str, from: &str| {
        block(
            name,
            &format!("module={name}"),
            &format!("input in from=\"{from}\""),
        )
    };
    let [first, second] = references;
    source("a") + &source("b") + &reader("r", first) + &reader("s", second)
}

/// Writes a label with its tags at `0 0`; `rest` holds the nodes after `at`.
fn label(name: &str, properties: &str, rest: &str, tags: &[&str]) -> String {
    let tags = tags.iter().map(|tag| format!("tag {tag} {{ at 0 0; }}; "));
    let tags: String = tags.collect();
    format!("label {name} {properties} {{ at 0 0; {rest}{tags}}}\n")
}

#[test]
fn a_wire_that_becomes_a_label_changes_the_drawing_alone() {
    let direct = read_by(["a.out", "a.out"]);
    let labelled = label("l", "from=\"a.out\"", "", &["t", "u"]) + &read_by(["l.t", "l.u"]);
    assert_layout(
        &direct,
        &labelled,
        &[
            "label l: added a.out",
            "r.in from: a.out -> l.t",
            "s.in from: a.out -> l.u",
        ],
    );
    assert_layout(
        &labelled,
        &direct,
        &[
            "label l: removed a.out",
            "r.in from: l.t -> a.out",
            "s.in from: l.u -> a.out",
        ],
    );
    assert_layout(&labelled, &labelled, &[]);
    // A label without a source or a reader has no other line.
    assert_layout(
        &direct,
        &(label("l", "", "doc D; ", &[]) + &direct),
        &["label l: added"],
    );
}

#[test]
fn the_items_of_a_label_have_lines_of_their_own() {
    let old = label("l", "from=\"a.out\"", "via 1 2; ", &["t", "u"]) + &read_by(["l.t", "l.t"]);
    let new = "label l from=\"a.out\" { at 5 6 orient=up; via 3 4; tag t { at 7 8 orient=left; }; tag v { at 0 0; }; }\n"
        .to_owned()
        + &read_by(["l.t", "l.v"]);
    assert_layout(
        &old,
        &new,
        &[
            "label l via: 1 2 -> 3 4",
            "label l at: 0 0 -> 5 6",
            "label l orient: right -> up",
            "label l tag t at: 0 0 -> 7 8",
            "label l tag t orient: right -> left",
            "label l tag u: removed",
            "label l tag v: added",
            "s.in from: l.t -> l.v",
        ],
    );
}

/// The readers of a label have the change of the meaning.
#[test]
fn another_source_of_a_label_changes_its_readers() {
    let format = "nodeflight-graph version=1\n";
    let version = |properties: &str| {
        format!("{format}{}", label("l", properties, "", &["t"])) + &read_by(["l.t", "a.out"])
    };
    let (from_a, from_b) = (version("from=\"a.out\""), version("from=\"b.out\""));
    let (meaning, layout) = graph_lines(&from_a, &from_b);
    assert_eq!(meaning, ["r.in: a.out -> b.out"]);
    assert_eq!(layout, ["label l from: a.out -> b.out"]);
    let (meaning, layout) = graph_lines(&from_a, &version(""));
    assert_eq!(meaning, ["r.in: a.out -> l.t"]);
    assert_eq!(layout, ["label l from: removed a.out"]);
    // Without a reader, the netlist is the same.
    let unread = |from: &str| label("l", from, "", &["t"]) + &read_by(["a.out", "a.out"]);
    assert_layout(
        &unread(""),
        &unread("from=\"b.out\""),
        &["label l from: added b.out"],
    );
}

#[test]
fn a_reader_without_a_source_is_reported() {
    let port = |from: &str| format!("outport o {from} {{ at 0 0; }}\n");
    let block =
        |c: &str| format!("block x module=all {{ at 0 0; input a from=i; input c {c}; }}\n");
    let inport = "inport i { at 0 0; }\n";
    let connected = format!("{inport}{}{}", port("from=i"), block("from=i side=top"));
    let open = format!("{inport}{}{}", port(""), block(""));
    assert_graph(
        &connected,
        &open,
        &["outport o from: removed i", "x.c: i -> no source"],
    );
    assert_graph(
        &open,
        &connected,
        &["outport o from: added i", "x.c: no source -> i"],
    );
    assert_graph(&open, &open, &[]);
    assert_graph(
        inport,
        &open,
        &[
            "interface outport o: added",
            "block x: added all(a=i, c=no source)",
        ],
    );
    // A renamed block with an open input is the same block.
    let other = open.replace("block x", "block y");
    assert_graph(&open, &other, &["block x: renamed to y"]);
}

#[test]
fn a_reader_of_another_label_is_reported() {
    let labels =
        |second: &str| label("l", "from=\"a.out\"", "", &["t"]) + &label("m", second, "", &["t"]);
    // The same source.
    let same = labels("from=\"a.out\"");
    let port = |from: &str| format!("outport o from=\"{from}\" {{ at 0 0; }}\n");
    assert_layout(
        &(port("l.t") + &same + &read_by(["l.t", "l.t"])),
        &(port("m.t") + &same + &read_by(["m.t", "l.t"])),
        &["outport o from: l.t -> m.t", "r.in from: l.t -> m.t"],
    );
    let format = "nodeflight-graph version=1\n";
    let other = format!("{format}{}", labels("from=\"b.out\""));
    let read = |references| format!("{other}{}", read_by(references));
    let (meaning, layout) = graph_lines(&read(["l.t", "l.t"]), &read(["m.t", "l.t"]));
    assert_eq!(meaning, ["r.in: a.out -> b.out"]);
    assert_eq!(layout, ["r.in from: l.t -> m.t"]);
}

#[test]
fn a_renamed_label_is_one_change() {
    let named = |name: &str, properties: &str| {
        let tag = format!("{name}.t");
        label(name, properties, "", &["t"]) + &read_by([&tag, &tag])
    };
    let source = "from=\"a.out\"";
    let old = named("l", source);
    assert_layout(&old, &named("k", source), &["label l: renamed to k"]);
    // Also while the label has no source.
    assert_layout(&named("l", ""), &named("k", ""), &["label l: renamed to k"]);
    // Its source and its readers can have another name as well.
    let blocks = |text: &str| {
        text.replace("block a ", "block c ")
            .replace("a.out", "c.out")
            .replace("block r ", "block q ")
    };
    assert_graph(
        &old,
        &blocks(&named("k", source)),
        &["block a: renamed to c", "block r: renamed to q"],
    );
    let (_, layout) = graph_lines(
        &format!("nodeflight-graph version=1\n{old}"),
        &format!(
            "nodeflight-graph version=1\n{}",
            blocks(&named("k", source))
        ),
    );
    assert_eq!(layout, ["label l: renamed to k"]);
    // One reader stays at the source.
    let partly = label("k", source, "", &["t"]) + &read_by(["k.t", "a.out"]);
    assert_layout(
        &old,
        &partly,
        &[
            "label k: added a.out",
            "label l: removed a.out",
            "r.in from: l.t -> k.t",
            "s.in from: l.t -> a.out",
        ],
    );
    // Two labels fit.
    let unread = |names: &[&str]| -> String {
        let labels = names.iter().map(|name| label(name, source, "", &[]));
        labels.collect::<String>() + &read_by(["a.out", "a.out"])
    };
    assert_layout(
        &unread(&["l"]),
        &unread(&["j", "k"]),
        &[
            "label j: added a.out",
            "label k: added a.out",
            "label l: removed a.out",
        ],
    );
}

#[test]
fn the_documentation_of_a_label_is_reported() {
    let version = |name: &str, doc: &str| {
        label(name, "from=\"a.out\"", doc, &[]) + &read_by(["a.out", "a.out"])
    };
    assert_graph(
        &version("l", "doc A; "),
        &version("l", "doc B; "),
        &["label l doc: changed"],
    );
    assert_graph(
        &version("l", ""),
        &version("k", "doc B; "),
        &["label k doc: added"],
    );
}

#[test]
fn renamed_blocks() {
    let old = ring(["a", "b", "c"]);
    assert_graph(&old, &ring(["a", "b", "z"]), &["block c: renamed to z"]);
    // Every block of a loop, each certain through the others.
    assert_graph(
        &old,
        &ring(["x", "y", "z"]),
        &[
            "block a: renamed to x",
            "block b: renamed to y",
            "block c: renamed to z",
        ],
    );
    // The layout and the documentation of a renamed block may change.
    let format = "nodeflight-graph version=1\n";
    let (lines, layout) = graph_lines(
        &format!("{format}{}", block("a", "module=m", "")),
        &format!("{format}block b module=m {{ at 5 5; doc x; }}"),
    );
    assert_eq!(lines, ["block a: renamed to b", "block b doc: added"]);
    assert_eq!(layout, ["block b at: 0 0 -> 5 5"]);
    let version = |a: &str, b: &str, sides: [&str; 2]| {
        let inner = block(a, "module=m", &format!("input x from=i{}", sides[0]));
        let input = format!("input x from=\"{a}.o\"{}; output o{}", sides[0], sides[1]);
        format!("{format}{inner}{}", block(b, "module=n", &input))
    };
    let (lines, layout) = graph_lines(
        &version("a", "b", ["", ""]),
        &version("y", "z", [" side=top", " side=left"]),
    );
    assert_eq!(lines, ["block a: renamed to y", "block b: renamed to z"]);
    let expected = [
        "y.x side: left -> top",
        "z.x side: left -> top",
        "block z output o side: right -> left",
    ];
    assert_eq!(layout, expected);
}

#[test]
fn a_new_reader_does_not_hide_a_rename() {
    let old = block("a", "module=gen", "");
    let new =
        block("b", "module=gen", "") + &block("log", "module=print", "input x from=\"b.out\"");
    assert_graph(
        &old,
        &new,
        &["block a: renamed to b", "block log: added print(x=b.out)"],
    );
}

#[test]
fn an_uncertain_rename_is_removed_and_added() {
    let gain = |name: &str, rest: &str| block(name, "module=mul", rest);
    // Two candidates, on either side.
    let one = gain("a", "input x from=in");
    let two = gain("b", "input x from=in") + &gain("c", "input x from=in");
    assert_graph(
        &one,
        &two,
        &[
            "block a: removed mul(x=in)",
            "block b: added mul(x=in)",
            "block c: added mul(x=in)",
        ],
    );
    assert_graph(
        &two,
        &one,
        &[
            "block a: added mul(x=in)",
            "block b: removed mul(x=in)",
            "block c: removed mul(x=in)",
        ],
    );
    // Another argument, another set of inputs, another source.
    for (old, new) in [
        ("arg k=1", "arg k=2"),
        ("input x from=in", "input x from=in; input y from=in"),
        ("input x from=in", "input x param=in"),
        ("input x from=\"s.out\"", "input x from=\"s.out2\""),
    ] {
        let format = "nodeflight-graph version=1\n";
        let (lines, _) = graph_lines(
            &format!("{format}{}", gain("a", old)),
            &format!("{format}{}", gain("b", new)),
        );
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].starts_with("block a: removed") && lines[1].starts_with("block b: added"));
    }
    // The reader of both versions reads something else afterwards.
    let log = |source: &str| block("log", "module=print", &format!("input x from=\"{source}\""));
    assert_graph(
        &(gain("a", "") + &log("a.out")),
        &(gain("b", "") + &log("in.out")),
        &[
            "block a: removed mul",
            "block b: added mul",
            "log.x: a.out -> in.out",
        ],
    );
    assert_graph(
        &(gain("a", "") + &log("a.out")),
        &(gain("b", "") + &log("b.other")),
        &[
            "block a: removed mul",
            "block b: added mul",
            "log.x: a.out -> b.other",
        ],
    );
}

#[test]
fn a_reader_of_an_ambiguous_block_is_ambiguous() {
    let pair = |a: &str, b: &str, reader: &str| {
        block(a, "module=gen", "")
            + &block(b, "module=gen", "")
            + &block(reader, "module=print", &format!("input x from=\"{a}.out\""))
    };
    assert_graph(
        &pair("a1", "a2", "log"),
        &pair("b1", "b2", "out"),
        &[
            "block a1: removed gen",
            "block a2: removed gen",
            "block b1: added gen",
            "block b2: added gen",
            "block log: removed print(x=a1.out)",
            "block out: added print(x=b1.out)",
        ],
    );
}

#[test]
fn swapped_names_change_both_blocks() {
    let pair = |a: &str, b: &str| {
        block(a, "module=mul", "input x from=in")
            + &block(b, "module=add", "input x from=in")
            + &block("log", "module=print", &format!("input x from=\"{a}.out\""))
    };
    assert_graph(
        &pair("a", "b"),
        &pair("b", "a"),
        &[
            "block a module: mul -> add",
            "block b module: add -> mul",
            "log.x: a.out -> b.out",
        ],
    );
}

#[test]
fn variables_apply_in_order() {
    let file = |text: &str| {
        let text = format!("nodeflight-vars version=1\n{text}");
        read_model(&text, Variables::parse)
    };
    let old = file("value a 1.0; value b #true; value c 1; value \"x/y\" 2.5");
    let new = file("value \"x/y\" 25e-1; value c 2; value b #false; value d 3");
    assert_eq!(
        text(&diff::variables(&[&old], &[&new])),
        [
            "value a: removed 1.0",
            "value b: #true -> #false",
            "value c: 1 -> 2",
            "value d: added 3",
        ]
    );
    let last = file("value a 5.0; value c 2");
    assert_eq!(
        text(&diff::variables(&[&old, &last], &[&last, &old])),
        ["value a: 5.0 -> 1.0", "value c: 2 -> 1"]
    );
    assert!(diff::variables(&[&old], &[&file("value c 9"), &old]).is_empty());
}

#[test]
fn hardware() {
    let file = |text: &str| {
        let text = format!("nodeflight-hw version=1\n{text}");
        read_model(&text, Hardware::parse)
    };
    let old = file(
        "peripheral a instance=uart3 rx=pin_a tx=pin_b dma=dma_1\n\
         peripheral b instance=tim1\nperipheral c instance=tim2 pin=pin_none",
    );
    let new = file(
        "doc x\nperipheral c instance=tim2\n\
         peripheral a instance=uart4 dma=dma_none tx=pin_c rx=pin_a cts=pin_d\n\
         peripheral d instance=spi1 sck=pin_e miso=pin_f",
    );
    assert_eq!(
        text(&diff::hardware(Some(&old), Some(&new))),
        [
            "doc: added",
            "peripheral a instance: uart3 -> uart4",
            "peripheral a slot cts: added pin_d",
            "peripheral a slot dma: removed dma_1",
            "peripheral a slot tx: pin_b -> pin_c",
            "peripheral b: removed tim1",
            "peripheral d: added spi1(miso=pin_f, sck=pin_e)",
        ]
    );
}

#[test]
fn library() {
    let file = |text: &str| {
        let text = format!("nodeflight-library version=1\n{text}");
        read_model(&text, Library::parse)
    };
    let old = file(
        "name a; version \"0.1.0\"; library l version=\"1.2\"; library m version=\"1.0\"\n\
         library n version=\"1.0\"; graph g \"g.nfgraph\"; graph h \"h.nfgraph\"",
    );
    let new = file(
        "name b; version \"0.2.0\"; library l version=\"1.2.0\"; library m version=\"1.1\"\n\
         library o version=\"2.0.1\"; graph g \"sub/g.nfgraph\"; graph i \"i.nfgraph\"",
    );
    assert_eq!(
        text(&diff::library(Some(&old), Some(&new))),
        [
            "name: a -> b",
            "version: 0.1.0 -> 0.2.0",
            "library m version: 1.0 -> 1.1",
            "library n version: removed 1.0",
            "library o version: added 2.0.1",
            "graph g path: g.nfgraph -> sub/g.nfgraph",
            "graph h: removed h.nfgraph",
            "graph i: added i.nfgraph",
        ]
    );
}

fn project(text: &str) -> Project {
    let text = format!("nodeflight-project version=1\n{text}");
    read_model(&text, Project::parse)
}

#[test]
fn projects() {
    let [one, two] = ["1", "2"].map(|digit| digit.repeat(64));
    let old = project(&format!(
        "name a; catalog c; top \"t.nfgraph\"; hardware \"h.nfhw\"\n\
         variables \"a.nfvars\"; variables \"b.nfvars\"\n\
         library l path=\"lib/l\" version=\"0.1\"; library m path=m version=\"0.1\"\n\
         graph g \"g.nfgraph\"\n\
         output dir=\"/ext/nf\" {{ stage s; stage t {{ include a b; }}; stage u {{ include c; }}; }}\n\
         ai default=edit {{ level d edit; level e read; lock f sha256=\"{one}\"; }}"
    ));
    let new = project(&format!(
        "name b; doc x; catalog d; top \"u.nfgraph\"\n\
         variables \"b.nfvars\"; variables \"a.nfvars\"\n\
         library l path=\"lib/k\" version=\"0.2\"; library n path=n version=\"0.1\"\n\
         graph g \"h.nfgraph\"\n\
         output dir=\"/ext\" {{ stage s; stage v {{ include c d; }}; stage t {{ include b e; }}; }}\n\
         ai default=read {{ level d read; lock f sha256=\"{two}\"; }}"
    ));
    assert_eq!(
        text(&diff::project(Some(&old), Some(&new))),
        [
            "name: a -> b",
            "doc: added",
            "catalog path: c -> d",
            "top path: t.nfgraph -> u.nfgraph",
            "hardware path: removed h.nfhw",
            "variables paths: a.nfvars, b.nfvars -> b.nfvars, a.nfvars",
            "library l path: lib/l -> lib/k",
            "library l required: 0.1 -> 0.2",
            "library m: removed m, version 0.1",
            "library n: added n, version 0.1",
            "graph g path: g.nfgraph -> h.nfgraph",
            "output dir: /ext/nf -> /ext",
            "stages: s, t, u -> s, v, t",
            "stage t block a: removed",
            "stage t block e: added",
            "stage u: removed c",
            "stage v: added c, d",
            "ai default: edit -> read",
            "ai level d: edit -> read",
            "ai level e: removed read",
            "ai lock f: changed",
        ]
    );
}

#[test]
fn the_order_of_stages_counts() {
    let file = |stages: &str| {
        project(&format!(
            "name a; catalog c; top t; output dir=\"/ext\" {{ {stages}; }}"
        ))
    };
    let lines = |old: &str, new: &str| {
        let (old, new) = (file(old), file(new));
        text(&diff::project(Some(&old), Some(&new)))
    };
    assert_eq!(
        lines("stage s; stage t", "stage t; stage s"),
        ["stages: s, t -> t, s"]
    );
    assert_eq!(
        lines("", "stage s; stage t { include x; }"),
        ["stages: added s, t", "stage s: added", "stage t: added x"]
    );
    assert_eq!(
        lines("stage s", "stage t"),
        ["stage s: removed", "stage t: added"]
    );
    // A project without the node gives every file the level read.
    let ai = project("name a; catalog c; top t; output dir=\"/ext\"; ai default=read");
    assert!(diff::project(Some(&file("")), Some(&ai)).is_empty());
}

#[test]
fn manifests() {
    let root = common::root().join("examples/bench/build/main.nfman");
    let old = std::fs::read_to_string(root).expect("fixture is readable");
    let digest = read_model(&old, Manifest::parse).config_digest.to_string();
    let new = old
        .replace("nucleo-f746zg", "other")
        .replace(&digest, &"0".repeat(64))
        .replace("sha256=\"9d8b", "sha256=\"0000");
    let (old, new) = (
        read_model(&old, Manifest::parse),
        read_model(&new, Manifest::parse),
    );
    assert_eq!(
        text(&diff::manifest(Some(&old), Some(&new))),
        [
            "catalog deployment: nucleo-f746zg -> other",
            "config-digest: changed",
            "source bench.nfhw: changed",
        ]
    );
}

fn line_changes(old: &str, new: &str) -> Vec<String> {
    let (old, new) = (Netlist::parse(old), Netlist::parse(new));
    text(&diff::netlist(Some(&old), Some(&new)))
}

#[test]
fn netlists_differ_in_lines() {
    let old = "# old\nbegin s 0.1\nmod a m x\nmod b m \"p q\"\nmod c m\nend s\n";
    let new = "begin s 0.1\n\nmod  c m\n# new\nmod a m y\nmod b m p q\nend s";
    // `mod c m` stays, and the changes are around it.
    assert_eq!(
        line_changes(old, new),
        [
            "line: removed mod a m x",
            "line: removed mod b m \"p q\"",
            "line: added mod a m y",
            "line: added mod b m p q",
        ]
    );
    assert_eq!(
        line_changes(
            old,
            "begin  s 0.1\nmod a m x\nmod b m \"p q\"\nmod c m\nend s"
        ),
        [""; 0]
    );
    // The order is the one of the execution.
    assert_eq!(
        line_changes("mod a m\nmod b m\nmod c m", "mod b m\nmod c m\nmod a m"),
        ["line: removed mod a m", "line: added mod a m"]
    );
}

#[test]
fn a_version_without_a_file_has_no_items() {
    let text =
        "nodeflight-graph version=1\nschedule s\nblock a module=m { at 0 0; }\nnote n { at 0 0; }";
    let graph = GraphVersion::from(read_model(text, Graph::parse));
    let added = diff::graph(None, Some(&graph));
    assert_eq!(
        self::text(&added.changes),
        ["schedule s: added", "block a: added m"]
    );
    assert!(added.layout.is_empty());
    assert_eq!(diff::graph(Some(&graph), None).changes.len(), 2);
    assert!(diff::graph(None, None).changes.is_empty());
}
