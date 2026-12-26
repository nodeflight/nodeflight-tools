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

//! Values, spans, errors and recovery of the parser.

use nf_kdl::{Document, LineIndex, MAX_DEPTH, Parsed, Text, TokenKind, Value, decode, lex, parse};

fn valid(text: &str) -> Document {
    parse(text).into_result().expect("text is valid")
}

/// Returns the errors as `<line>:<column>: <message>`.
fn errors(text: &str) -> Vec<String> {
    let index = LineIndex::new(text.as_bytes());
    let show = |error: &nf_kdl::Error| {
        let position = index.position(error.span.start);
        format!("{}:{}: {error}", position.line, position.column)
    };
    parse(text).errors.iter().map(show).collect()
}

/// Returns the names of the nodes and, in braces, of their children.
fn names(nodes: &[nf_kdl::Node]) -> String {
    let show = |node: &nf_kdl::Node| {
        let children = names(node.children());
        let name = node.name().value.as_str();
        if children.is_empty() {
            name.to_owned()
        } else {
            format!("{name}{{{children}}}")
        }
    };
    nodes.iter().map(show).collect::<Vec<_>>().join(" ")
}

fn integer(value: &Value) -> Option<i64> {
    match value {
        Value::Integer(integer) => integer.to_i64(),
        _ => panic!("no integer: {value}"),
    }
}

#[test]
fn values_have_kind_and_content() {
    let text = "n a \"b\\\"c\" 1 -2.5 1e3 #true k=v; m {\n  c\n}\n";
    let document = valid(text);
    let [n, m] = document.nodes() else {
        panic!("two nodes")
    };
    let args: Vec<&Value> = n.args().map(|arg| &arg.value).collect();
    assert_eq!(args[0].as_text().as_deref(), Some("a"));
    assert_eq!(args[1].as_text().as_deref(), Some("b\"c"));
    assert_eq!(integer(args[2]), Some(1));
    assert_eq!(args[3].to_f32(), Some(-2.5));
    assert_eq!(args[4].to_f32(), Some(1000.0));
    assert!(matches!(args[4], Value::Float(_)));
    assert_eq!(args[5], &Value::Bool(true));
    assert_eq!(args.len(), 6);
    let value = &n.prop("k").expect("property is there").value;
    assert_eq!(value.as_text().as_deref(), Some("v"));
    assert!(n.prop("a").is_none());
    assert_eq!(names(m.children()), "c");
}

#[test]
fn integers_keep_their_range() {
    let document = valid("n 0x08060000 -0x10 0xfF 0xffffffffffffffffff 9223372036854775808 +5\n");
    let args: Vec<_> = document.nodes()[0].args().map(|a| &a.value).collect();
    let values: Vec<_> = args.iter().map(|arg| integer(arg)).collect();
    assert_eq!(
        values,
        [Some(0x0806_0000), Some(-16), Some(255), None, None, Some(5)]
    );
    assert_eq!(args[3].to_string(), "0xffffffffffffffffff");
}

#[test]
fn strings_resolve_escapes_and_keep_their_spelling() {
    let document = valid("n \"a\\\\n\\n\\t\\\"\" \"tab\there\" \"\" \"a/b\" a-b.c µ,!\n");
    let node = &document.nodes()[0];
    let content: Vec<_> = node
        .args()
        .map(|a| a.value.as_text().expect("string"))
        .collect();
    assert_eq!(
        content,
        ["a\\n\n\t\"", "tab\there", "", "a/b", "a-b.c", "µ,!"]
    );
    let quoted = |value: &Value| matches!(value, Value::Text(Text::Quoted(_)));
    let quoted: Vec<bool> = node.args().map(|a| quoted(&a.value)).collect();
    assert_eq!(quoted, [true, true, true, true, false, false]);
}

#[test]
fn separators_of_nodes() {
    for (text, expected) in [
        ("", ""),
        ("\n\n", ""),
        ("// only a comment", ""),
        ("a", "a"),
        ("a;b;;c", "a b c"),
        ("a{b}", "a{b}"),
        ("a { b; c { d } }; e", "a{b c{d}} e"),
        ("a {\n}\nb", "a b"),
        ("a {;}\r\nb\r\n", "a b"),
        ("a { // c }\n}", "a"),
        // The reference parser needs no space around strings and keywords.
        ("a\"b\"\"c\"k=\"v\"#true#false{b}", "a{b}"),
        ("a k = v\tb", "a"),
    ] {
        let document = valid(text);
        assert_eq!(names(document.nodes()), expected, "{text}");
        assert_eq!(document.to_source(), text);
    }
}

#[test]
fn rejected_constructs() {
    for (text, expected) in [
        (
            "/* c */ n",
            "1:1: [kdl error]: Unsupported KDL: block comment",
        ),
        (
            "/-n",
            "1:1: [kdl error]: Unsupported KDL: slashdash comment",
        ),
        (
            "n (u8)1",
            "1:3: [kdl error]: Unsupported KDL: type annotation",
        ),
        (
            "n #\"raw\"#",
            "1:3: [kdl error]: Unsupported KDL: raw string",
        ),
        (
            "n ##\"a\"# \"##",
            "1:3: [kdl error]: Unsupported KDL: raw string",
        ),
        (
            "n #\"\"\"\na\n\"\"\"#",
            "1:3: [kdl error]: Unsupported KDL: raw string",
        ),
        (
            "n \"\"\"\nx\n\"\"\"",
            "1:3: [kdl error]: Unsupported KDL: multi-line string",
        ),
        (
            "n \\\n 1",
            "1:3: [kdl error]: Unsupported KDL: line continuation",
        ),
        (
            "n \"a\\u{41}\"",
            "1:5: [kdl error]: Unsupported KDL: escape \\u",
        ),
        ("n \"a\\", "1:5: [kdl error]: Unsupported KDL: escape \\"),
        (
            "n \"a\\\nb",
            "1:5: [kdl error]: Unsupported KDL: escape \\\\n",
        ),
        (
            "n #null",
            "1:3: [kdl error]: Unsupported KDL: keyword #null",
        ),
        ("n #inf", "1:3: [kdl error]: Unsupported KDL: keyword #inf"),
        (
            "n #-inf",
            "1:3: [kdl error]: Unsupported KDL: keyword #-inf",
        ),
        ("n #nan", "1:3: [kdl error]: Unsupported KDL: keyword #nan"),
        ("n 0o10", "1:3: [kdl error]: Unsupported KDL: number 0o10"),
        ("n 0b1", "1:3: [kdl error]: Unsupported KDL: number 0b1"),
        ("n 0x1_0", "1:3: [kdl error]: Unsupported KDL: number 0x1_0"),
        ("n 1_000", "1:3: [kdl error]: Unsupported KDL: number 1_000"),
        ("n .5", "1:3: [kdl error]: Unsupported KDL: number .5"),
        (
            "n \"k\"=1",
            "1:3: [kdl error]: Unsupported KDL: property key",
        ),
        ("n 1=1", "1:3: [kdl error]: Unsupported KDL: property key"),
        ("n true", "1:3: [kdl error]: Invalid identifier true"),
        ("nan", "1:1: [kdl error]: Invalid identifier nan"),
        ("n -inf", "1:3: [kdl error]: Invalid identifier -inf"),
        ("n )", "1:3: [kdl error]: Invalid character )"),
        ("n a/b", "1:4: [kdl error]: Invalid character /"),
        ("n\r1", "1:2: [kdl error]: Invalid character \\r"),
        ("n µ \"a", "1:5: [kdl error]: Unterminated string"),
        ("n \"a\r\nm", "1:3: [kdl error]: Unterminated string"),
        ("\"n\" 1", "1:1: [kdl error]: Expected node name"),
        ("\n\t= 1", "2:2: [kdl error]: Expected node name"),
        ("n\n}", "2:1: [kdl error]: Expected node name"),
        ("{ a }", "1:1: [kdl error]: Expected node name"),
        ("n k=", "1:5: [kdl error]: Expected value of property k"),
        (
            "n k= // c\nm",
            "1:10: [kdl error]: Expected value of property k",
        ),
        (
            "n k={ a }",
            "1:5: [kdl error]: Expected value of property k",
        ),
        ("n =1", "1:3: [kdl error]: Expected end of node n"),
        ("n k=v=w", "1:6: [kdl error]: Expected end of node n"),
        ("n { a } b", "1:9: [kdl error]: Expected end of node n"),
        ("n { a } { b }", "1:9: [kdl error]: Expected end of node n"),
        ("n k=1 k=2", "1:7: [kdl error]: Duplicate property k"),
        ("n {\n a {\n  b\n", "4:1: [kdl error]: Missing }"),
        ("n { a", "1:6: [kdl error]: Missing }"),
        (
            "n \u{feff}a",
            "1:3: [kdl error]: Invalid character \\u{feff}",
        ),
        (
            "\u{feff}n 1",
            "1:1: [encoding error]: Invalid byte order mark",
        ),
    ] {
        assert_eq!(errors(text), [expected], "{text:?}");
    }
}

#[test]
fn recovery_reports_later_errors_and_keeps_later_nodes() {
    let text = "a 1 {\n    b k= 2 true\n    c \"x\n    d 0o7 5 {\n        e #null\n    }\n}\n\"f\" {\n    g )\n}\nh\n}\ni /* c\n */ 3\n";
    assert_eq!(
        errors(text),
        [
            "2:12: [kdl error]: Invalid identifier true",
            "3:7: [kdl error]: Unterminated string",
            "4:7: [kdl error]: Unsupported KDL: number 0o7",
            "5:11: [kdl error]: Unsupported KDL: keyword #null",
            "8:1: [kdl error]: Expected node name",
            "9:7: [kdl error]: Invalid character )",
            "12:1: [kdl error]: Expected node name",
            "13:3: [kdl error]: Unsupported KDL: block comment",
        ]
    );
    let document = parse(text).document;
    assert_eq!(names(document.nodes()), "a{b c d{e}} h i");
    let i = document.nodes().last().expect("node is there");
    assert_eq!(
        i.args().map(|a| integer(&a.value)).collect::<Vec<_>>(),
        [Some(3)]
    );
}

#[test]
fn errors_are_in_the_order_of_the_text() {
    let expected = [
        "1:3: [kdl error]: Expected end of node a",
        "2:3: [kdl error]: Unsupported KDL: keyword #null",
        "3:7: [kdl error]: Duplicate property k",
    ];
    assert_eq!(errors("a =1\nb #null\nc k=1 k=2\n"), expected);
}

#[test]
fn nesting_is_bounded() {
    let nested = |depth: usize| "a{".repeat(depth) + "b" + &"}".repeat(depth);
    let text = nested(MAX_DEPTH);
    assert_eq!(valid(&text).to_source(), text);

    let column = 2 * MAX_DEPTH + 2;
    let expected = format!("1:{column}: [kdl error]: Unsupported KDL: nesting above 128 levels");
    assert_eq!(errors(&nested(MAX_DEPTH + 1)), [expected.as_str()]);
    assert_eq!(errors(&nested(200_000)), [expected.as_str()]);

    let open = "a {".repeat(200_000);
    let missing = format!("1:{}: [kdl error]: Missing }}", open.len() + 1);
    assert_eq!(errors(&open).last(), Some(&missing));
    // One missing name per level and at the limit, the limit, the missing `}`.
    assert_eq!(errors(&"{".repeat(200_000)).len(), MAX_DEPTH + 3);
}

#[test]
fn hostile_text_takes_linear_time() {
    // Quadratic behaviour in any of these takes minutes.
    for piece in [
        "#\"a\"#", "#\"a ", "\"\"\"", "/*", "(a ", "\\ ", "#\"\"\"", "a=1 ", "}", "\"\\u", "/-",
    ] {
        let text = piece.repeat(200_000);
        assert!(!parse(&text).errors.is_empty(), "{piece}");
    }
    let keys: String = (0..100_000).map(|i| format!(" k{i}=1")).collect();
    assert!(parse(&format!("n{keys}")).errors.is_empty());
}

#[test]
fn byte_order_mark_is_an_error_and_shifts_no_span() {
    let text = "\u{feff}n true\n";
    let Parsed { document, errors } = parse(text);
    assert_eq!(errors.len(), 2);
    let name = document.nodes()[0].name().span.expect("node is parsed");
    assert_eq!(&text[name.start..name.end], "n");
    assert_eq!(&text[errors[1].span.start..errors[1].span.end], "true");
}

#[test]
fn invalid_utf8_has_a_position() {
    for (bytes, line, column) in [(&b"n \"\xc2\xb5\xff\""[..], 1, 5), (b"a\nb \xe2\x82", 2, 3)] {
        let error = decode(bytes).expect_err("bytes are invalid");
        assert_eq!(error.to_string(), "[encoding error]: Invalid UTF-8");
        let position = LineIndex::new(bytes).position(error.span.start);
        assert_eq!((position.line, position.column), (line, column));
    }
    assert_eq!(decode("µ".as_bytes()), Ok("µ"));
}

#[test]
fn spans_cover_every_item() {
    let text = "// c\nnode \"a b\" key = 0x10 {\n    µ 1.5\n} // d\nlast\n";
    let document = valid(text);
    let show = |span: Option<nf_kdl::Span>| {
        let span = span.expect("item is parsed");
        &text[span.start..span.end]
    };
    let [node, last] = document.nodes() else {
        panic!("two nodes")
    };
    assert_eq!(show(node.name().span), "node");
    assert_eq!(show(node.args().next().expect("argument").span), "\"a b\"");
    let (key, value) = node.props().next().expect("property");
    assert_eq!((show(key.span), show(value.span)), ("key", "0x10"));
    assert_eq!(show(node.block_span()), "{\n    µ 1.5\n}");
    assert_eq!(
        show(node.span()),
        &text[5..text.find(" // d").expect("comment")]
    );
    assert_eq!(show(node.children()[0].span()), "µ 1.5");
    assert_eq!(show(last.span()), "last");
    assert_eq!(last.block_span(), None);
}

#[test]
fn tokens_cover_the_text() {
    let text = "a \"b\" k=1 {\r\n\t; 1.5 #true // c \n} true ) x";
    let (tokens, errors) = lex(text);
    let joined: String = tokens
        .iter()
        .map(|t| &text[t.span.start..t.span.end])
        .collect();
    assert_eq!(joined, text);
    assert_eq!(errors.len(), 2);
    let kinds: Vec<_> = tokens
        .iter()
        .map(|t| t.kind)
        .filter(|k| *k != TokenKind::Space)
        .collect();
    assert_eq!(
        kinds,
        [
            TokenKind::Identifier,
            TokenKind::String,
            TokenKind::Identifier,
            TokenKind::Equals,
            TokenKind::Integer,
            TokenKind::OpenBrace,
            TokenKind::Newline,
            TokenKind::Semicolon,
            TokenKind::Float,
            TokenKind::Bool,
            TokenKind::Comment,
            TokenKind::Newline,
            TokenKind::CloseBrace,
            TokenKind::InvalidValue,
            TokenKind::Skipped,
            TokenKind::Identifier
        ]
    );
}

#[test]
fn columns_count_characters() {
    let index = LineIndex::new("µ\tx\r\n\nend".as_bytes());
    let at = |offset| {
        let position = index.position(offset);
        (position.line, position.column)
    };
    assert_eq!(
        [at(0), at(2), at(3), at(6)],
        [(1, 1), (1, 2), (1, 3), (2, 1)]
    );
    assert_eq!([at(7), at(10), at(99)], [(3, 1), (3, 4), (3, 4)]);
}
