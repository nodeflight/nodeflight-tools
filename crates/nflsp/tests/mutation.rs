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

//! Random edits and positions: no feature panics, and the results after a chain
//! of changes are those of a new workspace with the same texts.

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use common::core::{Random, mutate};
use common::{add, example, firmware, flat, nested, scenarios, text, tree};
use nf_core::Span;
use nflsp::language::snapshot::{Settings, Snapshot};
use nflsp::language::storage::Memory;
use nflsp::language::{
    complete, diagnostics, edit, hint, hover, navigate, outline, rename, tokens,
};

/// Runs every feature at some positions and returns the results as text.
fn results(state: &Snapshot, path: &str, offsets: &[usize], new: &str) -> Vec<String> {
    let document = state.document(path).expect("file is open");
    let all = Span {
        start: 0,
        end: usize::MAX,
    };
    let mut results = vec![
        format!("{:?}", diagnostics::check(state)),
        format!("{:?}", hint::hints(state, path, all)),
        format!("{:?}", tokens::tokens(state, &document)),
        format!("{:?}", outline::outline(&document)),
        format!("{:?}", edit::format(&document)),
    ];
    for offset in offsets {
        let offset = *offset;
        results.push(format!("{:?}", hover::hover(state, path, offset)));
        results.push(format!("{:?}", navigate::definition(state, path, offset)));
        results.push(format!(
            "{:?}",
            navigate::references(state, path, offset, true)
        ));
        results.push(format!("{:?}", navigate::highlights(state, path, offset)));
        results.push(format!("{:?}", complete::complete(state, path, offset)));
        results.push(format!("{:?}", rename::prepare(state, path, offset)));
        results.push(format!("{:?}", rename::rename(state, path, offset, new)));
    }
    results
}

fn open(memory: &Memory, folder: &str) -> Snapshot {
    let settings = Settings {
        folders: vec![folder.to_owned()],
        ..Settings::default()
    };
    Snapshot::new(Arc::new(memory.clone()), settings)
}

/// Changes files at random, `rounds` times in a row, `runs` times from the
/// start.
fn run(memory: &Memory, folder: &str, paths: &[&str], pieces: &[&str], runs: u64, rounds: usize) {
    let pieces: Vec<&[u8]> = pieces.iter().map(|piece| piece.as_bytes()).collect();
    for seed in 1..=runs {
        let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut state = open(memory, folder);
        let mut texts: BTreeMap<&str, String> = BTreeMap::new();
        for round in 0..rounds {
            let path = paths[random.next(paths.len())];
            let current = texts.get(path).cloned();
            let mut bytes = current.unwrap_or_else(|| text(memory, path)).into_bytes();
            mutate(&mut bytes, &pieces, &mut random);
            // An editor holds text, never invalid UTF-8.
            let changed = String::from_utf8_lossy(&bytes).into_owned();
            texts.insert(path, changed.clone());
            state = state.with_texts([(path, changed.clone())]);
            let offsets = [0; 3].map(|_| {
                let mut offset = random.next(changed.len() + 1);
                while !changed.is_char_boundary(offset) {
                    offset -= 1;
                }
                offset
            });
            let new = ["other", "time", "", "lp"][random.next(4)];
            let found = results(&state, path, &offsets, new);
            let fresh = open(memory, folder);
            let fresh = fresh.with_texts(texts.iter().map(|(path, text)| (*path, text.clone())));
            let expected = results(&fresh, path, &offsets, new);
            for (found, expected) in found.iter().zip(&expected) {
                assert_eq!(found, expected, "seed {seed}, round {round}, {path}");
            }
        }
    }
}

const KDL: [&str; 30] = [
    "{",
    "}",
    ";",
    "\n",
    "\"",
    "=",
    " ",
    "//",
    "/*",
    "\\",
    "𝄞",
    "block x module=gain {\n",
    "arg s=fast",
    "input in from=\"time.t\"",
    "label now from=\"time.t\" { at 0 0; tag a { at 0 0; }; }\n",
    "label time",
    "from=\"now.a\"",
    "param=level",
    "output out side=top\n",
    " side=bottom",
    " orient=up",
    "quantity=\"x/time\"",
    "value level 3\n",
    "schedule fast",
    "peripheral ser",
    "instance=uart2",
    "graph=\"wave/lowpass1\"",
    "doc \"é\"",
    "nodeflight-graph version=1\n",
    "0.5",
];

#[test]
fn project_files_survive_changes() {
    let paths = [
        "/w/top.nfgraph",
        "/w/top.nfgraph",
        "/w/flat.nfproj",
        "/w/flat.nfhw",
        "/w/a.nfvars",
        "/w/catalog/modules/m.nfmod",
        "/w/catalog/hw/fam.nfchip",
    ];
    run(&flat(), "/w", &paths, &KDL, 40, 6);
}

#[test]
fn symbols_survive_changes() {
    let mut memory = Memory::new();
    add(&mut memory, "/w", common::core::symbols::files());
    let paths = ["/w/catalog/modules/m.nfsym", "/w/catalog/modules/m.nfmod"];
    let parts = [
        "circle 0 0 radius=20\n",
        "port a text=\"+\"\n",
        "side=top",
        "symbol sum",
        " when=param",
        "1e400",
        "}\n",
    ];
    run(&memory, "/w", &paths, &parts, 20, 6);
}

#[test]
fn libraries_survive_changes() {
    let paths = [
        "/w/system.nfgraph",
        "/w/bench-lib.nfproj",
        "/w/variables.nfvars",
        "/w/lib/nf-wave/wave.nflib",
        "/w/lib/nf-wave/lowpass1.nfgraph",
    ];
    run(&example("bench-lib"), "/w", &paths, &KDL, 5, 5);
}

#[test]
fn nested_graphs_survive_changes() {
    let paths = [
        "/w/top.nfgraph",
        "/w/middle.nfgraph",
        "/w/offset.nfgraph",
        "/w/flat.nfproj",
        "/w/a.nfvars",
        "/w/b.nfvars",
    ];
    let pieces = [
        "{",
        "}",
        "\"",
        "\n",
        "graph=middle",
        "graph=offset",
        "graph=\"other/offset\"",
        "block second graph=middle {",
        "param shift from=bias;",
        "param base",
        "input feed from=\"left.done\";",
        "arg run=slow;",
        "value \"left/second/shift\" 1\n",
        "/first",
        "stage late",
        "include left",
        "library other path=\".\" version=\"0.1\"\n",
        "ai default=read { lock \"a.nfvars\" sha256=\"0\"; }\n",
    ];
    run(&nested(), "/w", &paths, &pieces, 40, 6);
}

#[test]
fn scenarios_survive_changes() {
    let paths = [
        "/w/scenarios/loop.nfscen",
        "/w/scenarios/loop.nfscen",
        "/w/scenarios/loop.nfgraph",
        "/w/step.nfscen",
        "/w/pi.nfgraph",
    ];
    let pieces = [
        "{",
        "}",
        "\"",
        "\n",
        ".",
        "/",
        "cut ctrl\n",
        "test pi\n",
        "test \"wave/lowpass1\"\n",
        "stimulus \"ctrl.u\" {\n",
        "record \"ctrl/sum.out\"\n",
        "param \"ctrl/kp\" 1\n",
        "sine frequency=1",
        "graph=loop_test",
        "project \"loop.nfscen\"\n",
    ];
    run(&scenarios(), "/w", &paths, &pieces, 8, 5);
}

#[test]
fn netlists_survive_changes() {
    let pieces = [
        "\n",
        " ",
        "#",
        "-",
        "@",
        ".",
        "\"",
        "𝄞",
        "begin a 0.1\n",
        "end a\n",
        "mod x int_f fast y.out\n",
        "sch fast 3\n",
        "var kp float 1 0 2\n",
        "per ser uart3 pin_d08",
        "inc /ext/nf/main.nfnet\n",
        "inc /int/boot.nfnet\n",
        "@nfcp_lock",
        "stdout",
    ];
    let mut memory = firmware();
    add(&mut memory, "/fw/cards", tree("cards"));
    let paths = [
        "/fw/deployments/nucleo-f722ze/boot.nfnet",
        "/fw/cards/nucleo-f722ze/ext/nf/main.nfnet",
        "/fw/cards/nucleo-f722ze/ext/nf/sensors.nfnet",
    ];
    run(&memory, "/fw", &paths, &pieces, 5, 5);
}
