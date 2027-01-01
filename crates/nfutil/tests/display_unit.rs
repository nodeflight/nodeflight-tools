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

//! Units of angular velocities in the commands.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{edit, export_to, fixtures, project, run, scratch, text};
use serde_json::{Value, json};

const NOTCH: &str = "modules/notch.nfmod";

const BLOCK: &str = "param speed type=float quantity=\"angle/time\" unit=\"Hz\" default=628.31854 min=0 max=10000
block nc module=notch_coef_f { at 0 900; arg schedule=fast width=126 min=314.15927; input frequency param=speed; show width min frequency; }
";

/// Adds the filters of the firmware, with another `unit` of one constant.
fn add_filters(catalog: &Path, unit: &str) {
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
    let argument = "arg min kind=const type=float quantity=\"angle/time\"";
    edit(
        &catalog.join(NOTCH),
        &format!("{argument} unit=\"Hz\""),
        &format!("{argument}{unit}"),
    );
}

/// Returns the project file of a bench with a filter.
fn bench(name: &str) -> PathBuf {
    let root = project(name, "bench");
    add_filters(&root.join("catalog"), " unit=\"rpm\"");
    let graph = root.join("system.nfgraph");
    let content = fs::read_to_string(&graph).expect("graph is readable");
    fs::write(&graph, format!("{content}{BLOCK}")).expect("graph is written");
    root.join("bench.nfproj")
}

fn succeed(arguments: &[&str], input: &str) -> String {
    let (code, out, err) = run(arguments, input);
    assert_eq!(code, Some(0), "{arguments:?}\n{err}");
    assert!(!err.contains("error"), "{err}");
    out
}

#[test]
fn a_drawing_has_the_chosen_units() {
    let project = bench("unit-render");
    let svg = succeed(&["render", text(&project)], "");
    for line in [
        "width = 20.053523 Hz",
        "min = 3000 rpm",
        "frequency = speed = 100 Hz",
    ] {
        assert!(svg.contains(&format!(">{line}<")), "{line}\n{svg}");
    }
    // The graph alone has the units of its params only.
    let graph = project.with_file_name("system.nfgraph");
    let svg = succeed(&["render", text(&graph)], "");
    for line in [
        "width = 126",
        "min = 314.15927",
        "frequency = speed = 100 Hz",
    ] {
        assert!(svg.contains(&format!(">{line}<")), "{line}\n{svg}");
    }
}

#[test]
fn an_edit_changes_the_unit_and_a_query_shows_it() {
    let project = bench("unit-edit");
    let query = |arguments: &[&str]| -> Value {
        let arguments = [&["query", text(&project)], arguments].concat();
        serde_json::from_str(&succeed(&arguments, "")).expect("answer is JSON")
    };
    let speed = || {
        let params = query(&["params"])["param"].take();
        let params = params.as_array().expect("params are a list").clone();
        let speed = params.into_iter().find(|param| param["name"] == "speed");
        speed.expect("param exists")
    };
    let before = speed();
    assert_eq!(before["unit"], json!("Hz"));
    let argument = &query(&["module", "notch_coef_f"])["arg"];
    let units = argument.as_array().expect("arguments are a list").iter();
    let units = units.filter_map(|own| Some((own["name"].as_str()?, own["unit"].as_str()?)));
    assert_eq!(
        units.collect::<Vec<_>>(),
        [("frequency", "Hz"), ("width", "Hz"), ("min", "rpm")]
    );

    let batch =
        r#"[{"op": "change_param", "in": "system.nfgraph", "name": "speed", "unit": "rpm"}]"#;
    let out = succeed(&["edit", text(&project), "-"], batch);
    assert_eq!(out, "system.nfgraph\n");
    let after = speed();
    assert_eq!(after["unit"], json!("rpm"));
    assert_eq!(
        (&after["default"], &after["max"]),
        (&before["default"], &before["max"])
    );
}

#[test]
fn a_formatted_param_has_the_unit_after_the_quantity() {
    let graph = |param: &str| format!("nodeflight-graph version=1\n\nparam p {param}\n");
    let input = graph("unit=rpm default=1 quantity=\"angle/time\" type=float");
    let expected = graph("type=float quantity=\"angle/time\" unit=\"rpm\" default=1");
    let root = scratch("unit-fmt");
    let path = root.join("a.nfgraph");
    fs::write(&path, input).expect("file is written");
    succeed(&["fmt", text(&path)], "");
    assert_eq!(
        fs::read_to_string(&path).expect("file is readable"),
        expected
    );

    let other = root.join("b.nfgraph");
    fs::write(&other, expected.replace("rpm", "Hz")).expect("file is written");
    let found = run(&["diff", text(&path), text(&other)], "");
    let line = "interface param p unit: rpm -> Hz\n".to_owned();
    assert_eq!(found, (Some(1), line, String::new()));
}

/// A unit is no difference of a module.
#[test]
fn a_catalog_keeps_the_units() {
    let root = scratch("unit-catalog");
    let (source, target) = (root.join("source"), root.join("catalog"));
    export_to(&source);
    export_to(&target);
    add_filters(&source, " unit=\"rpm\"");
    add_filters(&target, "");
    let import = ["catalog", "import", text(&source), text(&target)];
    assert_eq!(run(&import, ""), (Some(0), String::new(), String::new()));
    let read = |root: &Path| fs::read_to_string(root.join(NOTCH)).expect("file is readable");
    assert_eq!(read(&target), read(&source));
}
