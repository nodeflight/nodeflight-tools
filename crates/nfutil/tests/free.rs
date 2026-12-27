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

//! Project `free` of the fixtures, whose catalog has outputs that take the
//! quantity of what they feed.

mod common;

use std::fs;

use common::{edit, fixtures, run, scratch, text};
use serde_json::{Value, json};

const PROJECT: &str = "free/free.nfproj";

#[test]
fn an_open_quantity_has_no_entry_in_the_answers() {
    assert_eq!(
        run(&["check", PROJECT], ""),
        (Some(0), String::new(), String::new())
    );
    let ask = |subject: &[&str]| -> Value {
        let (code, out, err) = run(&[&["query", PROJECT], subject].concat(), "");
        assert_eq!((code, err.as_str()), (Some(0), ""));
        serde_json::from_str(&out).expect("answer is JSON")
    };
    assert_eq!(
        ask(&["graph"])["computed"][0]["quantity"],
        json!({"motor.angle": "angle", "pause.time": "time", "speed.in": "angle/time"})
    );
    let output = &ask(&["module", "feed_rate"])["output"];
    assert_eq!(
        (&output[0]["quantity"], &output[1]["quantity"]),
        (&json!("x/time"), &json!("x"))
    );
}

#[test]
fn a_catalog_with_a_free_quantity_replaces_another_one() {
    let root = scratch("free-catalog");
    let source = fixtures().join("free/catalog");
    let target = root.join("catalog");
    let import = || run(&["catalog", "import", text(&source), text(&target)], "");
    let silent = (Some(0), String::new(), String::new());
    assert_eq!(import(), silent);
    // Quantities do not count for the compatibility.
    let modules = target.join("modules/feed.nfmod");
    let new = fs::read_to_string(&modules).expect("file is readable");
    edit(&modules, "quantity=\"x\"", "quantity=\"1\"");
    assert_eq!(import(), silent);
    assert_eq!(fs::read_to_string(&modules).expect("file is readable"), new);
}

#[test]
fn an_imported_netlist_has_the_quantity_of_its_inputs() {
    let root = scratch("free-import");
    let catalog = fixtures().join("free/catalog");
    let file = root.join("a.nfnet");
    let import = |out: &str, last: &str| {
        let lines = "sch fast 1\nvar bias float 2\nmod - clock fast 1000\nmod f feed fast f\n";
        let sum = "mod s sum fast f.out @bias\n";
        let netlist = format!("begin a 0.1\n{lines}{sum}mod w wait fast f.out\n{last}end a\n");
        fs::write(&file, netlist).expect("file is written");
        let out = root.join(out);
        let arguments = ["import", text(&file), "--catalog", text(&catalog)];
        let (code, _, err) = run(&[&arguments[..], &["--out", text(&out)]].concat(), "");
        let graph = fs::read_to_string(out.join("system.nfgraph")).expect("graph is written");
        assert!(
            graph.contains("param bias type=float quantity=\"time\" default=2.0"),
            "{graph}"
        );
        (code, err)
    };
    assert_eq!(import("valid", ""), (Some(0), String::new()));
    let (code, err) = import("wrong", "mod z turn fast f.out\n");
    assert_eq!(code, Some(1));
    let error = "Expected angle for angle, found time of f.out, given by s.a\n";
    assert!(err.ends_with(error), "{err}");
}
