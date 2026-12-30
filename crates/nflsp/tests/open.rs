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

//! Outports and inputs without a source in every feature.

mod common;

use common::{cursor, edit, nested, opened, shown, snapshot, text};
use nflsp::language::complete::complete;
use nflsp::language::diagnostics::check;
use nflsp::language::edit::apply;
use nflsp::language::hover::hover;
use nflsp::language::navigate::references;
use nflsp::language::rename::rename;
use nflsp::language::storage::Memory;

const TOP: &str = "/w/top.nfgraph";
const MIDDLE: &str = "/w/middle.nfgraph";
const OFFSET: &str = "/w/offset.nfgraph";

/// Returns the nested design with an outport and an input of an instance that have no source.
fn memory() -> Memory {
    let mut memory = nested();
    let outport = "outport done from=\"second.moved\"";
    edit(&mut memory, MIDDLE, outport, "outport done");
    let input = "input raw from=\"first.moved\"";
    edit(&mut memory, MIDDLE, input, "input raw");
    memory
}

fn findings(memory: &Memory) -> Vec<String> {
    // A check begins at the open documents.
    let state = snapshot(memory).with_texts([(MIDDLE, text(memory, MIDDLE))]);
    let found = check(&state).into_iter().flat_map(|(path, findings)| {
        let document = state.document(&path).expect("file exists");
        let findings = findings.into_iter();
        let findings =
            findings.map(|own| format!("{path}: {}: {}", document.slice(own.span), own.headline));
        findings.collect::<Vec<_>>()
    });
    found.collect()
}

#[test]
fn each_reader_is_one_finding_at_its_name() {
    let expected = [
        "/w/middle.nfgraph: done: Missing source of outport done",
        "/w/middle.nfgraph: raw: Missing source of input raw of second",
    ];
    assert_eq!(findings(&memory()), expected);
}

#[test]
fn a_source_is_offered() {
    let memory = memory();
    let labels = |from: &str, to: &str| -> Vec<String> {
        let (state, at) = opened(&memory, MIDDLE, from, to);
        let items = complete(&state, MIDDLE, at).into_iter();
        items.map(|item| item.label).collect()
    };
    let has = |found: Vec<String>, wanted: &[&str]| {
        for wanted in wanted {
            assert!(found.iter().any(|own| own == wanted), "{wanted}: {found:?}");
        }
    };
    has(labels("input raw; }", "input raw |; }"), &["from", "param"]);
    has(labels("outport done {", "outport done | {"), &["from"]);
    let sources = ["feed", "first.moved", "second.moved"];
    has(labels("input raw; }", "input raw from=\"|\"; }"), &sources);
    has(
        labels("outport done {", "outport done from=\"|\" {"),
        &sources,
    );
}

#[test]
fn names_have_a_hover_and_their_uses() {
    let memory = memory();
    let state = snapshot(&memory);
    for (path, pattern, title) in [
        (MIDDLE, "outport do|ne", "**outport** `done`"),
        (TOP, "from=\"left.do|ne", "**outport** `done`"),
        (MIDDLE, "input ra|w; }", "**inport** `raw`"),
    ] {
        let found = hover(&state, path, cursor(&memory, path, pattern));
        let found = found.unwrap_or_else(|| panic!("no hover at {pattern}"));
        assert!(found.text.contains(title), "{}", found.text);
    }
    let uses = |path, pattern| {
        let places = references(&state, path, cursor(&memory, path, pattern), false);
        shown(&state, &places).len()
    };
    assert_eq!(uses(MIDDLE, "outport do|ne"), 1);
    // The inputs of both instances, and the wire in the graph.
    assert_eq!(uses(OFFSET, "inport ra|w"), 3);
}

#[test]
fn a_rename_reaches_the_input_without_a_source() {
    let mut memory = memory();
    for (path, pattern, new) in [
        (OFFSET, "inport ra|w", "value"),
        (MIDDLE, "outport do|ne", "ready"),
    ] {
        let state = snapshot(&memory);
        let edits = rename(&state, path, cursor(&memory, path, pattern), new);
        let edits = edits.unwrap_or_else(|refusal| panic!("{refusal}")).edits;
        for (path, edits) in edits {
            let text = apply(&text(&memory, &path), &edits);
            memory.insert(path, text.into_bytes());
        }
    }
    let middle = text(&memory, MIDDLE);
    assert!(middle.contains("input value; }") && middle.contains("outport ready {"));
    assert!(text(&memory, TOP).contains("from=\"left.ready\""));
    let expected = [
        "/w/middle.nfgraph: ready: Missing source of outport ready",
        "/w/middle.nfgraph: value: Missing source of input value of second",
    ];
    assert_eq!(findings(&memory), expected);
}
