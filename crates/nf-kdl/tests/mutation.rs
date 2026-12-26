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

//! Parser and printers on damaged fixtures.

mod common;

use nf_kdl::{
    Document, Form, LineIndex, Node, NodeForm, Order, Parsed, PropertyForm, Slot, Span, TextForm,
    Value, lex, parse,
};

/// Xorshift generator, so that every run tests the same texts.
struct Random(u64);

impl Random {
    fn next(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % limit as u64).expect("remainder is below a usize")
    }
}

const PIECES: [&str; 40] = [
    "\"", "\"\"\"", "\\", "{", "}", "=", ";", "\n", "\r\n", "\r", " ", "\t", "//", "/*", "*/",
    "/-", "(", ")", "[", "#", "#\"", "\"#", "#true", "#null", "true", "nan", "0x1F", "1e5", "-0",
    "1_0", ".5", "+", "é", "\u{feff}", "\u{2028}", "\0", "a", "k=1", "\\n", "{}",
];

/// Form that sorts everything and spells every string bare where it can.
struct Sorted;

impl Form for Sorted {
    fn group(&self, node: &Node) -> usize {
        node.name().value.as_str().len()
    }

    fn node(&self, _: &[&Node], node: &Node) -> NodeForm {
        NodeForm {
            row: node.name().value.as_str().len(),
            order: Order::Sorted,
            arguments: Order::Sorted,
            is_omitted: node.name().value.as_str().len() % 2 == 1 && node.props().next().is_none(),
        }
    }

    fn property(&self, _: &[&Node], _: &Node, key: &str, _: &Value) -> PropertyForm {
        PropertyForm::Row(key.len())
    }

    fn text(&self, _: &[&Node], _: &Node, _: Slot<'_>, _: &str) -> TextForm {
        TextForm::Bare
    }
}

/// Offset of a random character boundary.
fn boundary(text: &str, random: &mut Random) -> usize {
    let mut at = random.next(text.len() + 1);
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn mutate(text: &mut String, random: &mut Random) {
    let at = boundary(text, random);
    let mut end = (at + random.next(12)).min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let end = end.max(at);
    match random.next(4) {
        0 => text.insert_str(at, PIECES[random.next(PIECES.len())]),
        1 => text.replace_range(at..end, ""),
        2 => text.replace_range(at..end, PIECES[random.next(PIECES.len())]),
        _ => {
            let copy = text[at..end].to_owned();
            let to = boundary(text, random);
            text.insert_str(to, &copy);
        }
    }
}

fn check_span(text: &str, span: Span) {
    assert!(span.start <= span.end, "{span:?}");
    assert!(text.get(span.start..span.end).is_some(), "{span:?}");
}

fn check_nodes(text: &str, nodes: &[Node]) {
    for node in nodes {
        check_span(text, node.span().expect("node is parsed"));
        for arg in node.args() {
            check_span(text, arg.span.expect("argument is parsed"));
        }
        for (key, value) in node.props() {
            check_span(text, key.span.expect("key is parsed"));
            check_span(text, value.span.expect("value is parsed"));
        }
        check_nodes(text, node.children());
    }
}

/// Returns names, values and children without the layout.
fn content(nodes: &[Node]) -> String {
    let mut out = String::new();
    for node in nodes {
        out.push_str(node.name().value.as_str());
        for arg in node.args() {
            out.push_str(&format!(" {}", arg.value));
        }
        for (key, value) in node.props() {
            out.push_str(&format!(" {}={}", key.value, value.value));
        }
        out.push_str(&format!("{{{}}}", content(node.children())));
    }
    out
}

fn check(text: &str) -> bool {
    let (tokens, _) = lex(text);
    let mut end = 0;
    for token in tokens {
        assert_eq!(token.span.start, end);
        check_span(text, token.span);
        end = token.span.end;
    }
    assert_eq!(end, text.len());

    let Parsed { document, errors } = parse(text);
    let index = LineIndex::new(text.as_bytes());
    for error in &errors {
        check_span(text, error.span);
        assert!(index.position(error.span.start).line >= 1);
        assert!(!error.to_string().contains('\n'));
    }
    check_nodes(text, document.nodes());
    if !errors.is_empty() {
        // Nothing is promised about the text, only that printing ends.
        document.to_source();
        document.to_layout();
        return false;
    }
    assert_eq!(document.to_source(), text);
    let layout = document.to_layout();
    let again = reparse(&layout);
    assert_eq!(again.to_layout(), layout);
    assert_eq!(content(again.nodes()), content(document.nodes()));
    let canonical = document.to_canonical(&Sorted);
    assert_eq!(reparse(&canonical).to_canonical(&Sorted), canonical);
    true
}

fn reparse(text: &str) -> Document {
    parse(text).into_result().expect("printed text is valid")
}

#[test]
fn damaged_files_neither_panic_nor_lose_text() {
    let suffixes = [&common::LAYOUT_ONLY[..], &common::PROJECT[..]].concat();
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let (mut valid, mut invalid) = (0, 0);
    for fixture in common::fixtures(&suffixes) {
        // Windows of long files keep the time of the test short.
        for _ in 0..150 {
            let start = boundary(&fixture.text, &mut random);
            let window = fixture.text[start..].split_inclusive('\n').take(60);
            let mut text: String = window.collect();
            for _ in 0..=random.next(4) {
                mutate(&mut text, &mut random);
            }
            if check(&text) {
                valid += 1;
            } else {
                invalid += 1;
            }
        }
    }
    assert!(
        valid > 500 && invalid > 500,
        "{valid} valid, {invalid} invalid"
    );
}

#[test]
fn random_pieces_neither_panic_nor_lose_text() {
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    let mut valid = 0;
    for _ in 0..20_000 {
        let count = random.next(14);
        let text: String = (0..count)
            .map(|_| PIECES[random.next(PIECES.len())])
            .collect();
        valid += usize::from(check(&text));
    }
    assert!(valid > 500, "{valid} valid");
}
