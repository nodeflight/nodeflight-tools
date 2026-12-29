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

//! Vectors in the language server.

mod common;

use common::core::filters::{COEF, TIME, notch, project};
use common::{add, cursor, opened, snapshot};
use nflsp::language::complete::complete;
use nflsp::language::diagnostics::check;
use nflsp::language::hover::hover;
use nflsp::language::storage::Memory;

const TOP: &str = "/w/top.nfgraph";
const NOTCH: &str = "/w/catalog/modules/notch.nfmod";

fn memory() -> Memory {
    let top = format!("{COEF}{TIME}{}", notch("n", "slow", "nc.coef"));
    let mut memory = Memory::new();
    add(&mut memory, "/w", project(&top, &[]));
    memory
}

#[test]
fn a_hover_has_the_size() {
    let memory = memory();
    let state = snapshot(&memory);
    let hover = hover(
        &state,
        TOP,
        cursor(&memory, TOP, "block n module=notch|_apply"),
    );
    let text = hover.expect("module has a hover").text;
    assert!(text.contains("float size 4 notch_coef [1]"), "{text}");
}

#[test]
fn a_vector_between_schedules_is_a_finding() {
    let memory = memory();
    let found = check(&opened(&memory, TOP, "", "").0).into_iter();
    let found = found.filter(|(path, _)| path == TOP);
    let found = found.flat_map(|(_, found)| found);
    let found: Vec<_> = found.map(|finding| finding.headline).collect();
    assert_eq!(
        found,
        ["Invalid vector between schedules, n.coef on slow reads nc.coef on fast"]
    );
}

#[test]
fn a_size_is_suggested_where_it_is_valid() {
    let memory = memory();
    let first = "module notch_apply_f {";
    for (node, expected) in [
        (
            "arg a kind=link type=float |",
            &[
                "quantity",
                "unit",
                "min",
                "max",
                "downsample",
                "size",
                "list",
                "optional",
            ][..],
        ),
        (
            "arg a kind=link type=float size=4 |",
            &["quantity", "unit", "list", "optional"],
        ),
        (
            "arg a kind=link type=float min=0 |",
            &["quantity", "unit", "max", "downsample", "list", "optional"],
        ),
        (
            "arg a kind=link type=int |",
            &["quantity", "min", "max", "downsample", "list", "optional"],
        ),
        (
            "arg a kind=const type=float |",
            &["quantity", "unit", "min", "max", "default", "optional"],
        ),
        (
            "output o type=float |",
            &["quantity", "unit", "min", "max", "size"],
        ),
        ("output o type=float size=4 |", &["quantity", "unit"]),
        ("output o type=bool |", &[]),
        ("arg a kind=link type=float size=|", &[]),
    ] {
        let text = format!("module x {{ {node}\n}}\n{first}");
        let (state, cursor) = opened(&memory, NOTCH, first, &text);
        let items = complete(&state, NOTCH, cursor);
        let labels: Vec<_> = items.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, expected, "{node}");
    }
}
