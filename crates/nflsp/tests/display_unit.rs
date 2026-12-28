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

//! Units of angular velocities in the language server. The files stay in rad/s, so each
//! converted number has the stored one beside it.

mod common;

use common::{add, core, cursor, opened, snapshot};
use nflsp::language::complete::complete;
use nflsp::language::hover::hover;
use nflsp::language::storage::Memory;

const TOP: &str = "/w/top.nfgraph";
const VALUES: &str = "/w/a.nfvars";
const MODULE: &str = "/w/catalog/modules/turn.nfmod";
const NETLIST: &str = "/w/plain.nfnet";

const TURN: &str = r#"nodeflight-modules version=2
module turn {
    doc "Rotation."
    arg s kind=scheduler dir=in { doc "S."; }
    arg rate kind=link type=float quantity="angle/time" unit="Hz" max=628.31854 { doc "Rate."; }
    arg top kind=const type=float quantity="angle/time" unit="rpm" min=0 default=10.471975 { doc "Top."; }
    arg low kind=const type=float quantity="angle/time" default=1 { doc "Low."; }
    output out type=float quantity="angle/time" unit="Hz" { doc "Out."; }
}
"#;

const INNER: &str = "schedule run
param k type=float quantity=\"angle/time\" unit=\"rpm\" default=628.31854
";

const GRAPH: &str = "param hertz type=float quantity=\"angle/time\" unit=\"Hz\" default=628.31854 min=0 max=6283.1855
param plain type=float quantity=\"angle/time\" default=5
block t module=turn { at 0 0; arg s=fast top=628.31854 low=2; input rate param=hertz; }
block i graph=inner { at 0 0; arg run=fast; }
block j graph=inner { at 0 0; arg run=fast; }
";

fn memory() -> Memory {
    let mut files = core::nested::project(GRAPH, &[("inner", INNER)]);
    files.insert("catalog/modules/turn.nfmod".to_owned(), TURN.into());
    let values = "nodeflight-vars version=1\nvalue hertz 314.15927\nvalue \"i/k\" 10.471975\n";
    files.insert("a.nfvars".to_owned(), values.into());
    let netlist = "nodeflight-netlist version=1\nmod t turn fast x.y 628.31854 2\n";
    files.insert("plain.nfnet".to_owned(), netlist.into());
    let mut memory = Memory::new();
    add(&mut memory, "/w", files);
    memory
}

fn hovered(path: &str, pattern: &str) -> Option<String> {
    let memory = memory();
    let state = snapshot(&memory);
    let hover = hover(&state, path, cursor(&memory, path, pattern));
    hover.map(|hover| hover.text)
}

#[test]
fn a_hover_has_the_chosen_unit_and_the_stored_value() {
    let argument = "const float angle/time [rpm], range 0 to inf rpm (0 to inf rad/s), \
                    default 100 rpm (10.471975 rad/s)";
    let value = "**value** `t.top`\n\n6000 rpm (628.31854 rad/s)";
    let param = "float, angle/time [Hz], default 100 Hz (628.31854 rad/s), min 0 Hz (0 rad/s), \
                 max 1000 Hz (6283.1855 rad/s)";
    for (path, pattern, parts) in [
        (TOP, "to|p=628", &[argument, value][..]),
        (TOP, "top=628|.31854", &[argument, value]),
        (NETLIST, "628|.31854 2", &[argument, value]),
        (
            TOP,
            "input ra|te",
            &["link float angle/time [Hz], range -inf to 100 Hz (-inf to 628.31854 rad/s)"],
        ),
        (
            TOP,
            "module=tu|rn",
            &[argument, "output `out`: float angle/time [Hz]"],
        ),
        (MODULE, "arg to|p", &[argument]),
        (
            TOP,
            "param he|rtz",
            &[param, "value 50 Hz (314.15927 rad/s)"],
        ),
        (
            VALUES,
            "value he|rtz",
            &[param, "value 50 Hz (314.15927 rad/s)"],
        ),
        (
            VALUES,
            "\"i/|k\"",
            &[
                "angle/time [rpm], default 6000 rpm (628.31854 rad/s)",
                "value 100 rpm (10.471975 rad/s)",
                "value 6000 rpm (628.31854 rad/s)",
            ],
        ),
    ] {
        let text = hovered(path, pattern).expect("name has a hover");
        for part in parts {
            assert!(text.contains(part), "{pattern}: {text}");
        }
    }
}

#[test]
fn a_hover_without_a_chosen_unit_has_the_stored_value() {
    let text = hovered(TOP, "lo|w=2").expect("name has a hover");
    let kind = "const float angle/time [rad/s], default 1\n";
    assert!(text.contains(kind) && !text.contains("**value**"), "{text}");
    assert_eq!(hovered(TOP, "low=|2"), None);
    let text = hovered(TOP, "param pla|in").expect("name has a hover");
    assert!(
        text.contains("float, angle/time [rad/s], default 5"),
        "{text}"
    );
}

#[test]
fn a_completion_has_the_chosen_unit() {
    let memory = memory();
    let details = |path: &str, from: &str, to: &str| {
        let (state, cursor) = opened(&memory, path, from, to);
        let items = complete(&state, path, cursor).into_iter();
        let items = items.map(|item| format!("{}: {}", item.label, item.detail));
        items.collect::<Vec<_>>()
    };
    let top = "top: const float angle/time [rpm], range 0 to inf rpm (0 to inf rad/s), \
               default 100 rpm (10.471975 rad/s)";
    for (path, from, to, expected) in [
        (TOP, "top=628.31854", "|", top),
        (TOP, "top=628.31854", "top=|", "10.471975: default, 100 rpm"),
        (TOP, "low=2", "low=|", "1: default"),
        (NETLIST, "628.31854 2", "|", "10.471975: default, 100 rpm"),
        (
            VALUES,
            "value hertz 314.15927",
            "value |",
            "hertz: default 100 Hz (628.31854 rad/s)",
        ),
        (
            VALUES,
            "value hertz 314.15927",
            "value |",
            "plain: default 5",
        ),
        (
            VALUES,
            "value hertz 314.15927",
            "value |",
            "j/k: default 6000 rpm (628.31854 rad/s)",
        ),
        (
            VALUES,
            "hertz 314.15927",
            "hertz |",
            "628.31854: default, 100 Hz",
        ),
    ] {
        let found = details(path, from, to);
        assert!(found.iter().any(|item| item == expected), "{found:?}");
    }
}

#[test]
fn a_unit_is_suggested_where_it_is_valid() {
    let memory = memory();
    let first = "module turn {";
    for (node, expected) in [
        (
            "arg a kind=const type=float quantity=\"angle/time\" |",
            true,
        ),
        ("arg a kind=const type=float |", true),
        ("arg a kind=link quantity=\"1/time*angle\" |", true),
        ("output a type=float size=4 quantity=\"angle/time\" |", true),
        ("arg a kind=const type=float quantity=\"time\" |", false),
        ("arg a kind=const type=float quantity=\"angle/\" |", false),
        ("arg a kind=const type=int |", false),
        ("output a type=bool |", false),
        ("arg a kind=scheduler |", false),
        ("arg a kind=const type=float unit=\"Hz\" |", false),
    ] {
        let text = format!("module x {{ {node}\n}}\n{first}");
        let (state, cursor) = opened(&memory, MODULE, first, &text);
        let mut items = complete(&state, MODULE, cursor).into_iter();
        assert_eq!(items.any(|item| item.label == "unit"), expected, "{node}");
    }
    let text = format!("module x {{ arg a kind=const type=float unit=|\n}}\n{first}");
    let (state, cursor) = opened(&memory, MODULE, first, &text);
    let items = complete(&state, MODULE, cursor).into_iter();
    let words: Vec<_> = items.map(|item| (item.label, item.edit.text)).collect();
    let word = |word: &str| (word.to_owned(), format!("\"{word}\""));
    assert_eq!(words, [word("Hz"), word("rpm")]);
}
