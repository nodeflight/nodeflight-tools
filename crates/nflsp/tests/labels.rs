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

//! Labels of a graph and their tags in every feature.

mod common;

use common::core::{arming, filters, nested};
use common::{add, cursor, flat, opened, shown, snapshot, text};
use nf_core::Span;
use nflsp::language::complete::{CompletionKind, complete};
use nflsp::language::diagnostics::check;
use nflsp::language::edit::apply;
use nflsp::language::hint::hints;
use nflsp::language::hover::hover;
use nflsp::language::navigate::{definition, highlights, references};
use nflsp::language::outline::outline;
use nflsp::language::rename::{prepare, rename};
use nflsp::language::storage::Memory;
use nflsp::language::symbol::Role;
use nflsp::language::tokens::{WordKind, tokens};

const TOP: &str = "/w/top.nfgraph";

/// Label `now` of the block `time`, which two inputs and an outport read, and `idle`
/// without a source, on lines 2 to 4 of the graph.
const LABELS: &str = "label now from=\"time.t\" { at 0 0; doc \"Time of all.\"; tag a { at 0 0; }; tag b { at 0 0; }; }
label idle { at 0 0; tag a { at 0 0; }; }
outport passed from=\"now.b\" { at 0 0; }
";

/// Returns the small flat design with the labels.
fn labelled() -> Memory {
    let mut memory = flat();
    let format = "nodeflight-graph version=1\n";
    common::edit(&mut memory, TOP, format, &format!("{format}{LABELS}"));
    let wire = "input in from=\"time.t\"";
    common::edit(&mut memory, TOP, wire, "input in from=\"now.a\"");
    let last = "arg count=3; }\n";
    let wait = "block wait module=wait { at 0 0; arg s=fast; input t from=\"now.a\"; }\n";
    common::edit(&mut memory, TOP, last, &format!("{last}{wait}"));
    memory
}

fn project(files: common::core::projects::Files) -> Memory {
    let mut memory = Memory::new();
    add(&mut memory, "/w", files);
    memory
}

fn defined(memory: &Memory, pattern: &str) -> Vec<String> {
    let state = snapshot(memory);
    shown(
        &state,
        &definition(&state, TOP, cursor(memory, TOP, pattern)),
    )
}

fn used(memory: &Memory, pattern: &str) -> Vec<String> {
    let state = snapshot(memory);
    let places = references(&state, TOP, cursor(memory, TOP, pattern), false);
    shown(&state, &places)
}

fn hovered(memory: &Memory, path: &str, pattern: &str) -> String {
    let state = snapshot(memory);
    let hover = hover(&state, path, cursor(memory, path, pattern));
    hover
        .unwrap_or_else(|| panic!("no hover at {pattern}"))
        .text
}

fn renamed(memory: &Memory, pattern: &str, new: &str) -> Result<Memory, String> {
    let state = snapshot(memory);
    let edits = rename(&state, TOP, cursor(memory, TOP, pattern), new);
    let mut result = memory.clone();
    for (path, edits) in edits.map_err(|refusal| refusal.to_string())?.edits {
        let text = apply(&text(memory, &path), &edits);
        result.insert(path, text.into_bytes());
    }
    Ok(result)
}

/// Returns the suggestions for a block or label after the others.
fn suggested(memory: &Memory, line: &str) -> Vec<(String, String, CompletionKind)> {
    let last = "arg count=3; }\n";
    let (state, cursor) = opened(memory, TOP, last, &format!("{last}{line}"));
    let items = complete(&state, TOP, cursor).into_iter();
    items
        .map(|item| (item.label, item.detail, item.kind))
        .collect()
}

#[test]
fn a_wire_is_offered_the_tags() {
    let memory = labelled();
    let sources = ["time.t", "scaled.out", "const.high"];
    let names = |line: &str| -> Vec<String> {
        let mut names: Vec<_> = suggested(&memory, line)
            .into_iter()
            .map(|(label, ..)| label)
            .collect();
        names.sort();
        names
    };
    let sorted = |own: &[&'static str]| {
        let mut names = [&sources[..], own].concat();
        names.sort_unstable();
        names
    };
    // The tag of a label without a source is no source.
    for line in ["outport o from=|", "outport o from=\"no|\""] {
        assert_eq!(names(line), sorted(&["now.a", "now.b"]), "{line}");
    }
    let own = "block x module=gain { input in from=|";
    assert_eq!(names(own), sorted(&["now.a", "now.b", "x.out"]));
    // A label feeds no label.
    assert_eq!(names("label x from=|"), sorted(&[]));

    let found = suggested(&memory, own);
    let expected = (
        "now.a".to_owned(),
        "label from time.t".to_owned(),
        CompletionKind::Name,
    );
    assert!(found.contains(&expected), "{found:?}");
    let last = "arg count=3; }\n";
    let (state, cursor) = opened(&memory, TOP, last, &format!("{last}outport o from=now|"));
    let items = complete(&state, TOP, cursor);
    let item = items.iter().find(|item| item.label == "now.a");
    let item = item.expect("tag is suggested");
    assert_eq!(item.edit.text, "\"now.a\"");
    assert_eq!(item.documentation, "Time of all.");
}

#[test]
fn the_nodes_of_a_label_are_offered() {
    let memory = labelled();
    let names = |line: &str| -> Vec<String> {
        let found = suggested(&memory, line).into_iter();
        found.map(|(label, ..)| label).collect()
    };
    assert!(names("|").contains(&"label".to_owned()));
    for (line, expected) in [
        ("label x |", &["from"][..]),
        ("label x {\n  |", &["at", "doc", "tag"]),
        // Bends belong to a wire.
        (
            "label x from=\"time.t\" {\n  |",
            &["at", "doc", "via", "tag"],
        ),
        ("label x { at 0 0; tag a { at 0 0; }; |", &["doc", "tag"]),
        ("label x { at 0 0 |", &["orient"]),
        (
            "label x { at 0 0 orient=|",
            &["right", "left", "up", "down"],
        ),
        ("label x { tag a { |", &["at"]),
        ("label x { tag a { at 0 0 |", &["orient"]),
    ] {
        assert_eq!(names(line), expected, "{line}");
    }
}

#[test]
fn a_reference_leads_to_the_label_and_its_tag() {
    let memory = labelled();
    let label = "/w/top.nfgraph:2:7 now";
    let tag = "/w/top.nfgraph:2:59 a";
    assert_eq!(defined(&memory, "input in from=\"n|ow.a"), [label]);
    assert_eq!(defined(&memory, "input in from=\"now.|a"), [tag]);
    assert_eq!(defined(&memory, "passed from=\"no|w.b"), [label]);
    assert_eq!(defined(&memory, "label no|w"), [label]);
    // The wire to the label.
    let block = defined(&memory, "now from=\"ti|me.t");
    assert!(block[0].ends_with(" time"), "{block:?}");
    // The tag of the other label has the same name.
    assert_eq!(
        defined(&memory, "idle { at 0 0; tag |a"),
        ["/w/top.nfgraph:3:26 a"]
    );
}

#[test]
fn a_label_has_its_uses() {
    let mut memory = labelled();
    let of_label = used(&memory, "label n|ow");
    assert_eq!(of_label.len(), 3, "{of_label:?}");
    assert!(of_label.iter().all(|place| place.ends_with(" now")));
    assert_eq!(used(&memory, "input in from=\"n|ow"), of_label);
    let of_tag = used(&memory, "tag |a { at 0 0; }; tag b");
    assert_eq!(of_tag.len(), 2, "{of_tag:?}");
    assert!(of_tag.iter().all(|place| place.ends_with(" a")));
    assert_eq!(used(&memory, "tag |b { at"), ["/w/top.nfgraph:4:26 b"]);
    assert_eq!(used(&memory, "label id|le"), [""; 0]);
    // The label is a use of the block and of its output.
    let source = "/w/top.nfgraph:2:17 time".to_owned();
    assert!(used(&memory, "block ti|me ").contains(&source));
    let output = "/w/top.nfgraph:2:22 t".to_owned();
    assert!(used(&memory, "now from=\"time.|t").contains(&output));

    let state = snapshot(&memory);
    let marked = highlights(&state, TOP, cursor(&memory, TOP, "label n|ow"));
    let roles: Vec<Role> = marked.into_iter().map(|(_, role)| role).collect();
    assert_eq!(
        roles,
        [
            Role::Definition,
            Role::Reference,
            Role::Reference,
            Role::Reference
        ]
    );

    // An inport may have the name of a label.
    let port = "label idle from=now { at 0 0; ";
    common::edit(&mut memory, TOP, "label idle { at 0 0; ", port);
    let inport = "inport now { at 0 0; }\noutport passed";
    common::edit(&mut memory, TOP, "outport passed", inport);
    assert_eq!(used(&memory, "inport no|w"), ["/w/top.nfgraph:3:17 now"]);
    assert_eq!(
        used(&memory, "label no|w"),
        [
            "/w/top.nfgraph:5:22 now",
            "/w/top.nfgraph:10:63 now",
            "/w/top.nfgraph:14:60 now",
        ]
    );
}

#[test]
fn a_label_gets_a_name_in_every_reader() {
    let memory = labelled();
    let before = text(&memory, TOP);
    let errors = |memory: &Memory| -> usize {
        let found = check(&snapshot(memory));
        found.values().map(Vec::len).sum()
    };
    let expected = before
        .replace("label now ", "label clock_time ")
        .replace("\"now.", "\"clock_time.");
    for pattern in [
        "label n|ow",
        "input in from=\"n|ow.a",
        "passed from=\"now|.b",
    ] {
        let after = renamed(&memory, pattern, "clock_time").expect("name can change");
        assert_eq!(text(&after, TOP), expected, "{pattern}");
        assert_eq!(errors(&after), errors(&memory));
    }
    let expected = before
        .replace("tag a { at 0 0; }; tag b", "tag front { at 0 0; }; tag b")
        .replace("\"now.a\"", "\"now.front\"");
    for pattern in ["tag |a { at 0 0; }; tag b", "input in from=\"now.a|"] {
        let after = renamed(&memory, pattern, "front").expect("name can change");
        assert_eq!(text(&after, TOP), expected, "{pattern}");
    }
    let state = snapshot(&memory);
    let (span, name) =
        prepare(&state, TOP, cursor(&memory, TOP, "passed from=\"now.b|")).expect("tag");
    assert_eq!((span.end - span.start, name.as_str()), (1, "b"));

    // An error in another file hides no use of a label.
    let mut memory = memory;
    memory.insert("/w/a.nfvars".to_owned(), b"value {".to_vec());
    assert!(renamed(&memory, "label n|ow", "other").is_ok());
    assert!(renamed(&memory, "block ti|me ", "other").is_err());
}

#[test]
fn labels_and_blocks_share_their_names() {
    let mut memory = labelled();
    let port = "inport level_in { at 0 0; }\noutport passed";
    common::edit(&mut memory, TOP, "outport passed", port);
    for (pattern, new, expected) in [
        ("label n|ow", "idle", "Duplicate label idle"),
        ("label n|ow", "scaled", "Duplicate block scaled"),
        ("block ti|me ", "now", "Duplicate label now"),
        ("block ti|me ", "view", "Duplicate block view"),
        ("tag |a { at 0 0; }; tag b", "b", "Duplicate tag b"),
        (
            "label n|ow",
            "a b",
            "Invalid name a b, expected identifier of at most 64 bytes",
        ),
    ] {
        let found = renamed(&memory, pattern, new).expect_err("name is refused");
        assert_eq!(found, format!("[rename error]: {expected}"), "{pattern}");
    }
    // Ports, params and schedules have names of their own.
    for new in ["level_in", "passed", "level", "fast"] {
        assert!(renamed(&memory, "label n|ow", new).is_ok(), "{new}");
    }
    assert!(renamed(&memory, "inport leve|l_in", "now").is_ok());
    // Unknown names.
    let unknown = "outport other from=\"now.z\" { at 0 0; }\noutport passed";
    common::edit(&mut memory, TOP, "outport passed", unknown);
    let found = renamed(&memory, "now.|z", "y").expect_err("name is refused");
    assert_eq!(found, "[rename error]: Unknown tag z");
    assert!(renamed(&memory, "other from=\"no|w.z", "y").is_ok());
}

/// The compiler takes the label when it has the tag, else the block.
#[test]
fn a_label_with_the_name_of_a_block_keeps_its_readers() {
    let mut memory = labelled();
    common::edit(&mut memory, TOP, "block view ", "block now ");
    let port = "outport other from=\"now.out\" { at 0 0; }\noutport passed";
    common::edit(&mut memory, TOP, "outport passed", port);
    assert_eq!(
        defined(&memory, "input in from=\"n|ow.a"),
        ["/w/top.nfgraph:2:7 now"]
    );
    let found = defined(&memory, "other from=\"n|ow.out");
    assert_eq!(found.len(), 1);
    assert_ne!(found, ["/w/top.nfgraph:2:7 now"]);
}

#[test]
fn a_hover_shows_what_a_label_carries() {
    let memory = labelled();
    let label = "**label** `now`\n\nfrom `time.t`, float, time [s]\n\nTime of all.";
    let tag = |name: &str| {
        format!(
            "**tag** `now.{name}`\n\nof label `now`, from `time.t`, float, time [s]\n\nTime of all."
        )
    };
    assert_eq!(hovered(&memory, TOP, "label n|ow"), label);
    assert_eq!(hovered(&memory, TOP, "passed from=\"n|ow.b"), label);
    assert_eq!(hovered(&memory, TOP, "passed from=\"now.b|"), tag("b"));
    assert_eq!(hovered(&memory, TOP, "tag |a { at 0 0; }; tag b"), tag("a"));
    // An input has its quantity as well.
    let input = "\n\n---\n\n**input** `scaled.in`\n\ntime [s]";
    assert_eq!(
        hovered(&memory, TOP, "input in from=\"now.|a"),
        tag("a") + input
    );
    assert_eq!(
        hovered(&memory, TOP, "label id|le"),
        "**label** `idle`\n\nwithout source"
    );
    // Without a reader, the module gives the quantity.
    let (state, at) = opened(
        &memory,
        TOP,
        "label idle {",
        "label i|dle from=\"const.high\" {",
    );
    let found = hover(&state, TOP, at).expect("label has a hover");
    assert_eq!(found.text, "**label** `idle`\n\nfrom `const.high`, bool");
    let (state, at) = opened(
        &memory,
        TOP,
        "label idle {",
        "label i|dle from=\"time.x\" {",
    );
    let found = hover(&state, TOP, at).expect("label has a hover");
    assert_eq!(found.text, "**label** `idle`\n\nfrom `time.x`");
}

#[test]
fn a_hover_shows_vectors_and_permits() {
    let label =
        |from: &str| format!("label l from=\"{from}\" {{ at 0 0; tag t {{ at 0 0; }}; }}\n");
    let top = [
        filters::COEF,
        filters::TIME,
        &label("nc.coef"),
        &filters::notch("n", "fast", "l.t"),
    ]
    .concat();
    let memory = project(filters::project(&top, &[]));
    assert_eq!(
        hovered(&memory, TOP, "label |l"),
        "**label** `l`\n\nfrom `nc.coef`, float size 4, notch_coef [1]"
    );
    let motor = "block m module=motor { at 0 0; arg schedule=fast; input armed from=\"l.t\"; }\n";
    let top = [arming::GATE, &label("gate.out"), motor].concat();
    let memory = project(arming::project(&top, &[]));
    for (pattern, expected) in [
        ("label |l", "**label** `l`\n\nfrom `gate.out`, arming"),
        (
            "armed from=\"l.|t",
            "**tag** `l.t`\n\nof label `l`, from `gate.out`, arming",
        ),
    ] {
        assert_eq!(hovered(&memory, TOP, pattern), expected);
    }
}

/// A label of an inport or of the output of an instance carries what the instances of
/// the graph get.
#[test]
fn a_hover_follows_instances() {
    let inner = "schedule loop\ninport raw { at 0 0; }\nlabel in from=raw { at 0 0; tag t { at 0 0; }; }\noutport out from=\"in.t\" { at 0 0; }\nblock view module=show { at 0 0; arg s=loop; input in from=\"in.t\"; }\n";
    let top = "param level type=float quantity=\"1\" default=1
block time module=elapsed { at 0 0; arg s=fast; }
block first graph=inner { at 0 0; arg loop=fast; input raw from=\"time.t\"; }
label l from=\"first.out\" { at 0 0; tag t { at 0 0; }; }
block wait module=wait { at 0 0; arg s=fast; input t from=\"l.t\"; }
";
    let second = "block second graph=inner { at 0 0; arg loop=fast; input raw param=level; }\n";
    let memory = project(nested::project(top, &[("inner", inner)]));
    let path = "/w/inner.nfgraph";
    assert_eq!(
        hovered(&memory, TOP, "label |l"),
        "**label** `l`\n\nfrom `first.out`, float, time [s]"
    );
    assert_eq!(
        hovered(&memory, path, "label i|n"),
        "**label** `in`\n\nfrom `raw`, float, time [s]"
    );
    let memory = project(nested::project(
        &(top.to_owned() + second),
        &[("inner", inner)],
    ));
    assert_eq!(
        hovered(&memory, path, "label i|n"),
        "**label** `in`\n\nfrom `raw`, float\n\nQuantity per instance:\n\n- `first`: time [s]\n- `second`: 1"
    );
    // A graph that contains itself has no end.
    let looped = inner.to_owned()
        + "block a graph=inner { at 0 0; arg loop=loop; input raw from=\"in.t\"; }\nblock b graph=inner { at 0 0; arg loop=loop; input raw from=\"in.t\"; }\n";
    let looped = looped.replace("block view module=show", "block view module=other");
    let memory = project(nested::project(top, &[("inner", &looped)]));
    assert!(hovered(&memory, path, "label i|n").starts_with("**label** `in`\n\nfrom `raw`"));
}

#[test]
fn words_and_lists_have_labels() {
    let memory = labelled();
    let state = snapshot(&memory);
    let document = state.document(TOP).expect("file exists");
    let kinds = |line: &str| -> Vec<(String, WordKind, bool)> {
        let start = document.text().find(line).expect("line exists");
        let end = start + line.len();
        let tokens = tokens(&state, &document).into_iter();
        let inside = tokens.filter(|t| t.span.start >= start && t.span.end <= end);
        let names = inside.filter(|t| matches!(t.kind, WordKind::Block | WordKind::Property));
        names
            .map(|t| (document.slice(t.span).to_owned(), t.kind, t.is_definition))
            .collect()
    };
    let word = |text: &str, kind, is_definition| (text.to_owned(), kind, is_definition);
    assert_eq!(
        kinds("label now from=\"time.t\""),
        [
            word("now", WordKind::Block, true),
            word("from", WordKind::Property, false),
            word("time", WordKind::Block, false),
            word("t", WordKind::Property, false),
        ]
    );
    assert_eq!(kinds("tag a"), [word("a", WordKind::Property, true)]);
    assert_eq!(
        kinds("from=\"now.b\""),
        [
            word("from", WordKind::Property, false),
            word("now", WordKind::Block, false),
            word("b", WordKind::Property, false),
        ]
    );

    let items = outline(&document);
    let now = items.iter().find(|item| item.name == "now");
    let now = now.expect("label is listed");
    assert_eq!(now.kind, "label");
    let tags = now.items.iter();
    let tags: Vec<_> = tags
        .map(|item| (item.kind.as_str(), item.name.as_str()))
        .collect();
    assert_eq!(tags, [("tag", "a"), ("tag", "b")]);

    let all = Span {
        start: 0,
        end: usize::MAX,
    };
    let at = |pattern: &str| cursor(&memory, TOP, pattern);
    let found = hints(&state, TOP, all);
    let found: Vec<_> = found
        .iter()
        .filter(|hint| hint.label == "time [s]")
        .map(|hint| hint.offset)
        .collect();
    assert_eq!(
        found,
        [
            at("now from=\"time.t\"|"),
            at("input in from=\"now.a\"|"),
            // The gain is 1.
            at("input in from=\"scaled.out\"|"),
            at("input t from=\"now.a\"|"),
        ]
    );
}
