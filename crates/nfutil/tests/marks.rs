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
//! Marks of module descriptions in the commands: `downsample` and `rate`.

mod common;

use std::fs;
use std::path::Path;

use common::{edit, project, run, scratch, text};
use serde_json::{Value, json};

const MONITOR: &str = "catalog/modules/monitor.nfmod";
const TIMER: &str = "catalog/modules/sch_timer.nfmod";

/// Marks the input of `print_f`.
fn mark(root: &Path) {
    let from = "arg in kind=link type=float quantity=\"x\"";
    edit(
        &root.join(MONITOR),
        from,
        &format!("{from} downsample=#true"),
    );
}

/// A project whose only transition to a lower rate is at a reader of samples has
/// no warning, so `check` ends with 0.
#[test]
fn a_reader_of_samples_gives_no_finding() {
    let root = project("marks-check", "bench");
    let path = root.join("bench.nfproj");
    let check = || run(&["check", text(&path)], "");
    let reads = "filt.in reads lp.out at 100 Hz from 1000 Hz";
    let (code, out, err) = check();
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert!(
        err.contains(&format!(
            "warning: [rate warning]: {reads} without low-pass\n"
        )),
        "{err}"
    );
    mark(&root);
    let (code, out, err) = check();
    assert_eq!((code, out.as_str()), (Some(0), ""));
    assert!(
        err.contains(&format!("info: [rate info]: {reads}\n")),
        "{err}"
    );
    assert!(!err.contains("warning"), "{err}");
}

#[test]
fn an_answer_has_the_marks() {
    let root = project("marks-query", "bench");
    let path = root.join("bench.nfproj");
    let argument = |module: &str, index: usize| -> Value {
        let (code, out, err) = run(&["query", text(&path), "module", module], "");
        assert_eq!((code, err.as_str()), (Some(0), ""));
        let answer: Value = serde_json::from_str(&out).expect("answer is JSON");
        answer["arg"][index].clone()
    };
    let (input, output) = (argument("print_f", 1), argument("sch_timer", 1));
    assert_eq!(
        (&input["name"], &output["dir"]),
        (&json!("in"), &json!("out"))
    );
    assert_eq!((input.get("downsample"), output.get("rate")), (None, None));
    mark(&root);
    assert_eq!(argument("print_f", 1)["downsample"], json!(true));
    for rate in ["8000", "111.1"] {
        let source = root.join(TIMER);
        let old = fs::read_to_string(&source).expect("file is readable");
        edit(&source, "dir=out", &format!("dir=out rate={rate}"));
        let expected: Value = serde_json::from_str(rate).expect("rate is JSON");
        assert_eq!(argument("sch_timer", 1)["rate"], expected);
        fs::write(&source, old).expect("file is written");
    }
}

/// The layout-only form keeps the order and the spelling of the properties.
#[test]
fn the_canonical_form_keeps_the_marks() {
    let file = scratch("marks-fmt").join("m.nfmod");
    let canonical = "nodeflight-modules version=2

module m {
    doc \"M.\"
    arg s kind=scheduler dir=out optional=#true rate=111.1 {
        doc \"S.\"
    }
    arg in kind=link type=float quantity=\"x\" downsample=#true {
        doc \"I.\"
    }
}
";
    fs::write(&file, canonical).expect("file is written");
    let silent = (Some(0), String::new(), String::new());
    assert_eq!(run(&["fmt", "--check", text(&file)], ""), silent);
    fs::write(&file, canonical.replace(" rate=", "   rate=")).expect("file is written");
    let (code, _, err) = run(&["fmt", text(&file)], "");
    assert_eq!((code, err.as_str()), (Some(0), ""));
    let found = fs::read_to_string(&file).expect("file is readable");
    assert_eq!(found, canonical);
}

/// The marks change no interface, so a catalog with them replaces one without.
#[test]
fn a_catalog_with_the_marks_replaces_another_one() {
    let source = project("marks-new", "bench");
    let target = project("marks-old", "bench");
    mark(&source);
    let (from, to) = (source.join("catalog"), target.join("catalog"));
    let found = run(&["catalog", "import", text(&from), text(&to)], "");
    assert_eq!(found, (Some(0), String::new(), String::new()));
    let new = fs::read_to_string(target.join(MONITOR)).expect("file is readable");
    assert!(new.contains("downsample=#true"));
}
