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

//! Vectors in the commands.

mod common;

use std::fs;
use std::path::Path;

use common::{edit, fixtures, project, run, scratch, text};
use serde_json::{Value, json};

const NOTCH: &str = "modules/notch.nfmod";

const BLOCKS: &str = "param speed type=float quantity=\"angle/time\" default=1257
block nc module=notch_coef_f { at 0 900; arg schedule=fast width=126 min=300; input frequency param=speed; }
block n module=notch_apply_f { at 200 900; arg schedule=fast; input in from=\"gen.out\"; input coef from=\"nc.coef\"; }
";

/// Replaces the units and adds the filters of the firmware.
fn add_filters(catalog: &Path) {
    let firmware = fixtures().join("firmware/src");
    fs::copy(
        firmware.join("core/units.nfunits"),
        catalog.join("units.nfunits"),
    )
    .expect("units");
    fs::copy(
        firmware.join("fundamentals/filter/notch.nfmod"),
        catalog.join(NOTCH),
    )
    .expect("fixture is copied");
}

#[test]
fn an_answer_has_the_size() {
    let root = project("vectors-query", "bench");
    add_filters(&root.join("catalog"));
    let query = |arguments: &[&str]| -> Value {
        let path = root.join("bench.nfproj");
        let arguments = [&["query", text(&path)], arguments].concat();
        let (code, out, err) = run(&arguments, "");
        assert_eq!((code, err.as_str()), (Some(0), ""));
        serde_json::from_str(&out).expect("answer is JSON")
    };
    let output = &query(&["module", "notch_coef_f"])["output"][0];
    assert_eq!(output["type"], json!("float"));
    assert_eq!(output["size"], json!(4));
    let input = &query(&["module", "notch_apply_f"])["arg"][2];
    assert_eq!(
        (&input["type"], &input["size"]),
        (&json!("float"), &json!(4))
    );
}

#[test]
fn a_check_names_both_schedules() {
    let root = project("vectors-check", "bench");
    add_filters(&root.join("catalog"));
    let graph = root.join("system.nfgraph");
    let old = fs::read_to_string(&graph).expect("file is readable");
    fs::write(&graph, format!("{old}{BLOCKS}")).expect("file is written");
    let path = root.join("bench.nfproj");
    let check = || run(&["check", text(&path)], "").2;
    assert!(!check().contains(" error: "), "{}", check());
    edit(
        &graph,
        "module=notch_apply_f { at 200 900; arg schedule=fast",
        "module=notch_apply_f { at 200 900; arg schedule=slow",
    );
    let found = check();
    let expected = "error: [schedule error]: Invalid vector between schedules, n.coef on slow reads nc.coef on fast\n";
    assert!(found.contains(expected), "{found}");
}

#[test]
fn the_canonical_form_keeps_the_size() {
    let file = scratch("vectors-fmt").join("notch.nfmod");
    let filter = fixtures().join("firmware/src/fundamentals/filter/notch.nfmod");
    fs::copy(filter, &file).expect("fixture is copied");
    let (code, _, err) = run(&["fmt", text(&file)], "");
    assert_eq!((code, err.as_str()), (Some(0), ""));
    let found = fs::read_to_string(&file).expect("file is readable");
    let node = "output coef type=float size=4 quantity=\"notch_coef\" {";
    assert!(found.contains(node), "{found}");
}

#[test]
fn an_import_reports_another_size() {
    let source = project("vectors-new", "bench").join("catalog");
    let target = project("vectors-old", "bench").join("catalog");
    add_filters(&source);
    add_filters(&target);
    edit(
        &source.join(NOTCH),
        "arg coef kind=link type=float size=4",
        "arg coef kind=link type=float size=5",
    );
    let (code, _, err) = run(&["catalog", "import", text(&source), text(&target)], "");
    assert_eq!(code, Some(0));
    let expected = "[compatibility info]: Expected coef link float size 4 as argument 3 of notch_apply_f, found coef link float size 5\n";
    assert!(err.ends_with(expected), "{err}");
}

/// A netlist has the vectors as names of outputs; the catalog gives the size.
#[test]
fn a_netlist_with_vectors_becomes_a_project() {
    let root = project("vectors-import", "bench");
    let catalog = root.join("catalog");
    add_filters(&catalog);
    let netlist = root.join("a.nfnet");
    let lines = |schedule: &str| {
        format!(
            "begin a 0.1\nsch fast 4\nsch slow 2\nper t tim4_ch1 pin_none dma_none\nmod src sch_timer t fast 1000\nmod div sch_decim fast slow 10\nvar speed float 1257\nmod w time_diff_f fast\nmod nc notch_coef_f fast @speed 126 300\nmod n notch_apply_f {schedule} w.out nc.coef\nend a\n"
        )
    };
    let import = |out: &str| {
        let out = root.join(out);
        let arguments = [
            "import",
            text(&netlist),
            "--catalog",
            text(&catalog),
            "--out",
            text(&out),
        ];
        let (code, _, err) = run(&arguments, "");
        (code, err)
    };
    fs::write(&netlist, lines("fast")).expect("file is written");
    assert_eq!(import("same"), (Some(0), String::new()));
    fs::write(&netlist, lines("slow")).expect("file is written");
    let (_, err) = import("other");
    assert!(err.contains("[schedule error]"), "{err}");
}
