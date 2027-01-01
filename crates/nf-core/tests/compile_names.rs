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

//! Blocks that an argument of another block names, as the recorder of a value.

mod common;

use common::flat::{output, report_without_heartbeats as report};
use common::projects::edit;
use common::recorders::{BLOCKS, lines, project};

const TOP: &str = "top.nfgraph";

/// Returns the findings of the project with a change of the blocks.
fn findings(from: &str, to: &str) -> Vec<String> {
    let mut files = project(BLOCKS, "", &[]);
    edit(&mut files, TOP, from, to);
    let (compiles, found) = report(&files);
    assert!(!compiles, "{to}");
    found
}

#[test]
fn a_block_comes_after_the_one_that_it_names() {
    let files = project(BLOCKS, "", &[]);
    assert_eq!(
        lines(&files, "flat.nfnet"),
        [
            "clock clock fast 1000",
            "time elapsed fast",
            "quick recorder fast 8 49152 4 -",
            "divide divide fast slow 100",
            "slow_rec recorder slow 8 49152 1 -",
            "a_t rec_f quick time.t",
            "b_t rec_f slow_rec time.t",
        ]
    );
    let text = output(&files, "flat.nfnet");
    let comment = "\n\n# Blocks without schedule, after those that they name\n\n#@ origin";
    assert!(text.contains(comment), "{text}");
}

#[test]
fn a_name_is_one_of_the_same_graph() {
    let part = "schedule run
block rec module=recorder { at 0 0; arg schedule=run; }
block time module=elapsed { at 0 0; arg s=run; }
block t module=rec_f { at 0 0; arg recorder=rec; input value from=\"time.t\"; }
";
    let top = "block p graph=part { at 0 0; arg run=fast; }
block q graph=part { at 0 0; arg run=slow; }
";
    let files = project(top, "", &[("part", part)]);
    let found = lines(&files, "flat.nfnet");
    assert_eq!(
        found[found.len() - 2..],
        ["p/t rec_f p/rec p/time.t", "q/t rec_f q/rec q/time.t"]
    );

    // The top graph has a recorder of the name.
    let outside = part.replace("recorder=rec;", "recorder=quick;");
    let files = project(&format!("{BLOCKS}{top}"), "", &[("part", &outside)]);
    assert_eq!(
        report(&files),
        (
            false,
            vec![
                "part.nfgraph:3:7: error: [graph error]: Missing block for recorder rec, expected rec_b, rec_f".to_owned(),
                "part.nfgraph:5:36: error: [reference error]: Unknown block quick".to_owned(),
            ]
        )
    );
}

#[test]
fn a_name_is_a_block_of_the_module() {
    let unnamed = "top.nfgraph:7:7: error: [graph error]: Missing block for recorder quick, expected rec_b, rec_f";
    assert_eq!(
        findings("recorder=quick", "recorder=none"),
        [
            unnamed,
            "top.nfgraph:9:38: error: [reference error]: Unknown block none"
        ]
    );
    assert_eq!(
        findings("recorder=quick", "recorder=time"),
        [
            unnamed,
            "top.nfgraph:9:38: error: [type error]: Expected recorder for recorder, found elapsed of time"
        ]
    );
    assert_eq!(
        findings("recorder=quick", "recorder=3"),
        [
            unnamed,
            "top.nfgraph:9:38: error: [type error]: Expected name for recorder, found 3"
        ]
    );
    // The unknown module may be one that names the recorder.
    assert_eq!(
        findings("a_t module=rec_f", "a_t module=rec_x"),
        ["top.nfgraph:9:11: error: [reference error]: Unknown module rec_x"]
    );
}

#[test]
fn both_blocks_are_in_one_stage() {
    let found = |include: &str| {
        let stages = format!("stage first\nstage second {{ include {include}; }}");
        let (_, found) = report(&project(BLOCKS, &stages, &[]));
        found
    };
    let together = found("slow_rec b_t");
    assert!(
        together.iter().all(|line| line.contains(" info: ")),
        "{together:?}"
    );
    assert_eq!(
        found("slow_rec"),
        [
            "top.nfgraph:10:38: error: [stage error]: Invalid use of block slow_rec in stage first, defined in later stage second"
        ]
    );
    assert_eq!(
        found("b_t"),
        [
            "top.nfgraph:10:38: error: [stage error]: Invalid use of block slow_rec in stage second, defined in earlier stage first"
        ]
    );
}
