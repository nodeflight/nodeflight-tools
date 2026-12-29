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

//! Lists of inputs in the language server.

mod common;

use common::core::lists;
use common::{add, cursor, example, opened, snapshot, tree};
use nf_core::Span;
use nflsp::language::complete::complete;
use nflsp::language::hint::hints;
use nflsp::language::hover::hover;
use nflsp::language::storage::Memory;

const TOP: &str = "/w/top.nfgraph";

fn memory() -> Memory {
    let nodes = "block x module=total { at 0 0; arg s=fast; input b from=\"time.t\"; input k param=level; }\n";
    let mut memory = Memory::new();
    add(&mut memory, "/w", lists::files(nodes));
    memory
}

#[test]
fn a_hover_of_an_input_has_the_text_of_the_list() {
    let memory = memory();
    let state = snapshot(&memory);
    for input in ["input b| from", "input k| param"] {
        let hover = hover(&state, TOP, cursor(&memory, TOP, input));
        let text = hover.expect("input has a hover").text;
        assert!(text.contains("Terms."), "{text}");
    }
}

#[test]
fn the_free_name_is_suggested() {
    let memory = memory();
    let from = "input k param=level;";
    let (state, cursor) = opened(&memory, TOP, from, &format!("{from} input |"));
    let items = complete(&state, TOP, cursor);
    let labels: Vec<_> = items.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(labels, ["a"]);
}

#[test]
fn every_word_of_a_list_belongs_to_its_argument() {
    let mut memory = example("bench");
    add(&mut memory, "/w/build", tree("examples/bench/build"));
    let state = snapshot(&memory);
    let path = "/w/build/bench.nfnet";
    for word in ["add_f slow g|en_amp_m.out", "gen_amp_m.out @|gen_offset"] {
        let start = cursor(&memory, path, word);
        let range = Span {
            start: start - 1,
            end: start + 1,
        };
        let found = hints(&state, path, range);
        let labels: Vec<_> = found.iter().map(|hint| hint.label.as_str()).collect();
        assert_eq!(labels, ["in:"], "{word}");
    }
}
