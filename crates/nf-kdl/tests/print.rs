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

//! The three printed forms, and changes of the tree.

mod common;

use nf_kdl::{Document, Float, Integer, Node, Text, Value, Word, parse};

fn valid(text: &str) -> Document {
    parse(text).into_result().expect("text is valid")
}

/// Prints the layout-only form and checks that it is a fixed point.
fn layout(text: &str) -> String {
    let printed = valid(text).to_layout();
    assert_eq!(
        valid(&printed).to_layout(),
        printed,
        "second pass of {text:?}"
    );
    printed
}

fn word(text: &str) -> Word {
    Word::new(text).expect("text is an identifier")
}

fn number(value: i64) -> Value {
    Value::Integer(Integer::from(value))
}

#[test]
fn fixtures_keep_their_bytes() {
    let suffixes = [&common::LAYOUT_ONLY[..], &common::PROJECT[..]].concat();
    for fixture in common::fixtures(&suffixes) {
        assert_eq!(
            valid(&fixture.text).to_source(),
            fixture.text,
            "{:?}",
            fixture.path
        );
    }
}

#[test]
fn fixtures_are_fixed_points_of_the_layout() {
    let suffixes = [&common::LAYOUT_ONLY[..], &common::PROJECT[..]].concat();
    for fixture in common::fixtures(&suffixes) {
        assert_eq!(
            valid(&fixture.text).to_layout(),
            fixture.text,
            "{:?}",
            fixture.path
        );
    }
}

#[test]
fn source_is_kept() {
    for text in [
        "",
        "\n",
        "  \t",
        ";",
        "a",
        "a  \"b\"\t0x10  k = +1.50 // c  \r\n\r\n\r\n",
        "a;b ; // c\n ;c{d;}// e\n",
        "a { // open \n\n // own\n b } // close",
        "// c",
        "a {\n  // last\n\n}\n// end\n\n",
    ] {
        assert_eq!(valid(text).to_source(), text);
    }
}

#[test]
fn layout_has_one_node_per_line() {
    for (text, expected) in [
        ("", ""),
        (" \n;\n", ""),
        ("a", "a\n"),
        ("a;  b\r\n", "a\nb\n"),
        ("a  1\t k = 2 b{c;d}", "a 1 k=2 b {\n    c\n    d\n}\n"),
        ("a {\n}\nb {;}", "a\nb\n"),
        (
            "a 0x10 +1.50 \"x\" y \"t\tt\"",
            "a 0x10 +1.50 \"x\" y \"t\tt\"\n",
        ),
        ("a z=1 b=2", "a z=1 b=2\n"),
    ] {
        assert_eq!(layout(text), expected, "{text:?}");
    }
}

#[test]
fn layout_keeps_single_blank_lines_between_items() {
    assert_eq!(
        layout("\n\n// c\n\n\n\na\n \t\n\nb {\n\n    c\n\n\n    // d\n\n}\n\n// e\n\n\n"),
        "// c\n\na\n\nb {\n    c\n\n    // d\n}\n\n// e\n"
    );
}

#[test]
fn comments_stay_at_their_place() {
    for (text, expected) in [
        ("  // above  \t\na", "// above\na\n"),
        ("a//x", "a //x\n"),
        ("a; // x\nb", "a // x\nb\n"),
        ("a; b // x\n", "a\nb // x\n"),
        ("a { b } // x", "a {\n    b\n} // x\n"),
        ("a { b // x\n}", "a {\n    b // x\n}\n"),
        ("a { // x\n b\n}", "a { // x\n    b\n}\n"),
        ("a { // x\n}", "a { // x\n}\n"),
        ("a {\n // x\n}", "a {\n    // x\n}\n"),
        ("a {\n} // x", "a // x\n"),
        (
            "a {\n b\n // x\n // y\n}",
            "a {\n    b\n    // x\n    // y\n}\n",
        ),
        ("a\n// x", "a\n// x\n"),
        ("a // x\r\n// y\r\n", "a // x\n// y\n"),
        ("a // x\r\r\n", "a // x\n"),
        ("a { b {} } // x", "a {\n    b\n} // x\n"),
    ] {
        assert_eq!(layout(text), expected, "{text:?}");
    }
}

#[test]
fn built_document_prints() {
    let mut file = Node::new(word("file"));
    file.add_comment("Written by a test\n\nsecond");
    file.push_arg(Value::Text(Text::quoted("/a \"b\"\n")));
    file.set_prop(
        word("scale"),
        Value::Float(Float::from_f32(0.1).expect("finite")),
    );
    let mut child = Node::new(word("at"));
    child.push_arg(number(-3));
    child.push_arg(Value::Text(Text::bare("x y")));
    file.children_mut().push(child);
    let mut empty = Node::new(word("empty"));
    empty.children_mut();
    let mut document = Document::default();
    document.nodes_mut().extend([file, empty]);

    let expected = "// Written by a test\n//\n// second\nfile \"/a \\\"b\\\"\\n\" scale=0.1 {\n    at -3 \"x y\"\n}\nempty\n";
    assert_eq!(document.to_source(), expected);
    assert_eq!(document.to_layout(), expected);
    assert_eq!(document.nodes()[0].span(), None);
}

#[test]
fn changes_keep_the_rest_of_the_source() {
    let text = "a  1   k = 2 // x\n\n\nb  {\n  c;  d\n}\n// end\n";
    let mut document = valid(text);
    let nodes = document.nodes_mut();
    assert_eq!(
        nodes[0].set_arg(0, number(7)).map(|v| v.to_string()),
        Some("1".to_owned())
    );
    assert_eq!(nodes[0].set_arg(1, number(7)), None);
    nodes[0].set_prop(word("k"), number(3));
    nodes[0].set_prop(word("l"), number(4));
    nodes[1].children_mut().remove(0);
    let mut added = Node::new(word("e"));
    added.children_mut().push(Node::new(word("f")));
    nodes[1].children_mut().push(added);
    assert_eq!(
        document.to_source(),
        "a  7   k = 3 l=4 // x\n\n\nb  {\n  d\n    e {\n        f\n    }\n}\n// end\n"
    );
}

#[test]
fn changes_never_join_text() {
    // Quoted strings may touch their neighbours, other values may not.
    let mut document = valid("a\"b\"\"c\"k=\"v\"\"d\"");
    let node = &mut document.nodes_mut()[0];
    node.set_arg(0, Value::Text(Text::bare("x")));
    node.set_arg(1, Value::Text(Text::quoted("")));
    node.set_prop(word("k"), number(1));
    let printed = document.to_source();
    assert_eq!(printed, "a x \"\" k=1 \"d\"");
    assert_eq!(valid(&printed).to_source(), printed);
    let node = &mut document.nodes_mut()[0];
    assert_eq!(node.remove_prop("k"), Some(number(1)));
    assert_eq!(node.remove_prop("k"), None);

    // A node without newline at the end of the file, before others.
    let mut document = valid("a { b; c } // x");
    let children = document.nodes_mut()[0].children_mut();
    children.swap(0, 1);
    children[0].add_comment("above");
    let last = document.nodes()[0].clone();
    document.nodes_mut().extend([Node::new(word("n")), last]);
    let layout = "a {\n    // above\n    c\n    b\n} // x\n";
    let expected = format!("{layout}n\n{layout}");
    assert_eq!(document.to_layout(), expected);
    assert_eq!(valid(&document.to_source()).to_layout(), expected);
}

#[test]
fn comments_move_to_another_node() {
    let mut document = valid("//a\n\n  // b\n  x 1 { y; } // c\n  // d\n  z // e\n");
    let removed = document.nodes_mut().remove(0);
    document.nodes_mut()[0].take_comments(&removed);
    let printed = document.to_source();
    assert_eq!(printed, "  // d\n  //a\n  // b\n  // c\n  z // e\n");
    // Nodes on one line.
    let mut document = valid("x // c\ny; z\n");
    let removed = document.nodes_mut().remove(0);
    document.nodes_mut()[1].take_comments(&removed);
    let printed = document.to_source();
    assert_eq!(valid(&printed).to_layout(), "y\n// c\nz\n");
}

#[test]
fn an_empty_block_goes_without_its_comments_only() {
    let mut document = valid("a { b; }\nc { // x\n    d\n}\ne { f; } // y\n");
    for node in document.nodes_mut() {
        node.remove_empty_block();
        assert!(!node.children().is_empty());
        node.children_mut().clear();
        node.remove_empty_block();
    }
    assert_eq!(document.to_source(), "a\nc { // x\n}\ne // y\n");
}

#[test]
fn items_change_at_their_place() {
    let mut document = valid("a 1  b=2   c = 3 \"x\"k=4 // x\n");
    let node = &mut document.nodes_mut()[0];
    node.insert_prop(Some("c"), word("n"), number(5));
    node.insert_prop(Some("k"), word("m"), number(6));
    node.insert_prop(None, word("z"), number(7));
    node.insert_prop(Some("none"), word("y"), number(8));
    node.insert_prop(Some("b"), word("c"), number(9));
    assert!(node.rename_prop("b", word("d")));
    assert!(!node.rename_prop("b", word("e")));
    assert!(!node.rename_prop("d", word("c")));
    assert_eq!(node.remove_arg(2), None);
    assert_eq!(node.remove_arg(0), Some(number(1)));
    assert_eq!(
        document.to_source(),
        "a  d=2 n=5   c = 9 \"x\" m=6 k=4 z=7 y=8 // x\n"
    );
}

#[test]
fn moved_nodes_take_their_comments() {
    let mut document = valid("// one\na // tail\n\n// two\nb\n");
    document.nodes_mut().swap(0, 1);
    assert_eq!(document.to_layout(), "// two\nb\n// one\na // tail\n");
    document.nodes_mut().remove(0);
    assert_eq!(document.to_source(), "// one\na // tail\n");
}

#[test]
fn words_are_checked() {
    for text in [
        "", "a b", "1", "-1", ".5", "true", "a/b", "a\"", "#a", "a=b", "a\n",
    ] {
        assert_eq!(Word::new(text), None, "{text:?}");
        assert!(matches!(Text::bare(text), Text::Quoted(_)));
        assert_eq!(Text::bare(text).content(), text);
    }
    for text in ["a", "-", "a-1", "_", "µ", "trueish"] {
        assert_eq!(word(text).as_str(), text);
    }
}
