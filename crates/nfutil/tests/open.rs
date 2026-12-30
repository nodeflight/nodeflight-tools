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

//! Graphs with readers without a source in the commands that read and write graphs.

mod common;

use std::fs;

use common::{project, run, text};

#[test]
fn a_reader_without_a_source_is_kept_shown_and_an_error() {
    let (old, new) = (project("open-old", "bench"), project("open-new", "bench"));
    let batch = r#"[{"op": "remove_block", "in": "system.nfgraph", "name": "lp"}]"#;
    let path = new.join("bench.nfproj");
    run(&["edit", text(&path), "-"], batch);
    let graph = new.join("system.nfgraph");
    let content = fs::read_to_string(&graph).expect("graph is readable");
    assert!(content.contains("\n    input neg\n"), "{content}");
    let formatted = run(&["fmt", "--check", text(&graph)], "");
    assert_eq!(formatted, (Some(0), String::new(), String::new()));

    // One error for each reader, and no netlist.
    let opened = content.lines().filter(|line| {
        let words: Vec<&str> = line.split_whitespace().collect();
        matches!(words[..], ["input", _])
    });
    let opened = opened.count();
    assert!(opened >= 2, "{content}");
    let (code, _, err) = run(&["check", text(&path)], "");
    assert_eq!(code, Some(1), "{err}");
    let errors: Vec<&str> = err
        .lines()
        .filter(|line| line.contains(": error: "))
        .collect();
    assert_eq!(errors.len(), opened, "{err}");
    let missing = |line: &&str| line.contains("[graph error]: Missing source of input ");
    assert!(errors.iter().all(missing), "{err}");

    let (_, found, err) = run(&["diff", text(&old.join("bench.nfproj")), text(&path)], "");
    assert!(
        found.contains("lp_err.neg: lp.out -> no source\n"),
        "{found}{err}"
    );

    // The drawing has the ports, which are plain.
    let (code, svg, err) = run(&["render", text(&path)], "");
    // The errors decide the exit code, and the drawing is written.
    assert_eq!(code, Some(1), "{err}");
    assert!(svg.contains("<svg") && !svg.contains("d32f2f"));
}
