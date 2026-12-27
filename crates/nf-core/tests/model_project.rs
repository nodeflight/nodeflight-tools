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

//! Loading of projects.

mod common;

use common::projects::{Files, edit, inputs, load, project, texts};
use nf_core::model::Digest;

const BENCH: &str = "bench.nfproj";
const SERVO: &str = "servo-wave.nfproj";

/// Change of the files of a project.
type Change<'a> = &'a dyn Fn(&mut Files);

/// Returns the diagnostics of a project of the examples that `change` alters:
/// those of loading, else those of the rules.
fn diagnostics(name: &str, change: impl FnOnce(&mut Files)) -> Vec<String> {
    let mut files = project(name);
    change(&mut files);
    match load(&files, &format!("{name}.nfproj")) {
        Ok(project) => texts(&project.check()),
        Err(errors) => errors,
    }
}

#[test]
fn a_complete_bench_loads() {
    let files = project("bench");
    let loaded = load(&files, BENCH).expect("project is valid");
    assert_eq!(texts(&loaded.check()), [""; 0]);
    assert_eq!(loaded.project().content().name.value, "bench");
    assert_eq!(loaded.top().path(), "system.nfgraph");
    assert_eq!(loaded.top().content().blocks.len(), 14);
    assert_eq!(loaded.variables().len(), 1);
    assert!(loaded.hardware().is_some());
    assert!(loaded.catalog().modules.get("int_wrap_f").is_some());

    // Every file of the directory but the symbols is an input, and no other.
    let found: Vec<_> = loaded.inputs().map(|file| file.name.as_str()).collect();
    let expected: Vec<_> = inputs(&files).map(|(path, _)| path.as_str()).collect();
    assert_eq!(found, expected);
    for (digest, (path, bytes)) in loaded.input_digests().iter().zip(inputs(&files)) {
        assert_eq!(digest.path, path.as_str());
        assert_eq!(digest.sha256, Digest::of(bytes));
    }
}

#[test]
fn libraries_and_graphs_load() {
    for name in ["bench-lib", "servo-wave", "loop-sim"] {
        let loaded = load(&project(name), &format!("{name}.nfproj")).expect("project is valid");
        assert_eq!(texts(&loaded.check()), [""; 0], "{name}");
        let wave = loaded.libraries().get("wave").expect("library is listed");
        assert_eq!(wave.file().path(), "lib/nf-wave/wave.nflib");
        let graph = wave.graph("sine_gen").expect("library has the graph");
        assert_eq!(graph.path(), "lib/nf-wave/sine_gen.nfgraph");
        assert_eq!(loaded.graph("pi").is_some(), name == "loop-sim");
        let is_scenario = |path: &str| path.ends_with(".nfscen");
        assert!(!loaded.inputs().any(|file| is_scenario(&file.name)));
    }
}

#[test]
fn a_library_may_be_outside_the_directory() {
    let mut files: Files = project("servo-wave")
        .into_iter()
        .map(|(path, bytes)| (path.replace("lib/nf-wave", "../shared"), bytes))
        .collect();
    edit(&mut files, SERVO, "lib/nf-wave", "../shared");
    let loaded = load(&files, SERVO).expect("project is valid");
    let mut inputs = loaded.inputs().map(|file| file.name.as_str());
    assert_eq!(inputs.next(), Some("../shared/lowpass1.nfgraph"));
}

#[test]
fn the_fixture_lacks_files_of_the_catalog_only() {
    let missing = diagnostics("bench", |files| {
        files.retain(|path, _| !path.starts_with("catalog/") || path.ends_with(".nfcat"));
    });
    let expected = [
        "hw/*.nfchip",
        "int/boot.nfnet",
        "modules/*.nfmod",
        "units.nfunits",
    ]
    .map(|path| format!("bench.nfproj:6:1: error: [catalog error]: Missing file {path}"));
    assert_eq!(missing, expected);
}

#[test]
fn files_that_cannot_be_found_are_errors() {
    let missing = diagnostics("servo-wave", |files| {
        files.retain(|path, _| {
            !path.starts_with("catalog/") && path != "servo-wave.nfhw" && path != "system.nfgraph"
        });
        files.remove("lib/nf-wave/lowpass1.nfgraph");
    });
    assert_eq!(
        missing,
        [
            "lib/nf-wave/wave.nflib:7:16: error: [io error]: Cannot read lib/nf-wave/lowpass1.nfgraph",
            "servo-wave.nfproj:6:9: error: [io error]: Cannot read catalog",
            "servo-wave.nfproj:7:5: error: [io error]: Cannot read system.nfgraph",
            "servo-wave.nfproj:8:10: error: [io error]: Cannot read servo-wave.nfhw",
        ]
    );
    let cases: [(Change<'_>, &str); 5] = [
        (
            &|files| files.retain(|path, _| !path.starts_with("lib/")),
            "11:14: error: [io error]: Cannot read lib/nf-wave",
        ),
        (
            &|files| drop(files.remove("lib/nf-wave/wave.nflib")),
            "11:14: error: [library error]: Expected one .nflib file in lib/nf-wave, found 0",
        ),
        (
            &|files| drop(files.insert("lib/nf-wave/b.nflib".to_owned(), Vec::new())),
            "11:14: error: [library error]: Expected one .nflib file in lib/nf-wave, found 2",
        ),
        (
            &|files| edit(files, SERVO, "system.nfgraph", "system.nfhw"),
            "7:5: error: [path error]: Expected suffix .nfgraph, found system.nfhw",
        ),
        (
            &|files| drop(files.insert("catalog/modules/a b.nfmod".to_owned(), Vec::new())),
            "6:9: error: [path error]: Invalid file name catalog/modules/a b.nfmod",
        ),
    ];
    for (change, expected) in cases {
        let found = diagnostics("servo-wave", change);
        assert!(found.contains(&format!("{SERVO}:{expected}")), "{found:#?}");
    }
}

#[test]
fn phases_hide_the_ones_after_them() {
    let break_nodes = |files: &mut Files| {
        edit(files, "variables.nfvars", "gen/amp", "gen//amp");
        edit(
            files,
            "catalog/units.nfunits",
            "nodeflight-units version=1",
            "nodeflight-units version=2",
        );
        // A rule of the third phase.
        edit(files, SERVO, "\"0.1\"", "\"0.2\"");
    };
    let nodes = diagnostics("servo-wave", break_nodes);
    assert_eq!(
        nodes,
        [
            "catalog/units.nfunits:2:18: error: [format error]: Unknown version 2, expected 1",
            "variables.nfvars:4:7: error: [schema error]: Invalid hierarchical name gen//amp",
        ]
    );
    let text = diagnostics("servo-wave", |files| {
        break_nodes(files);
        edit(files, "system.nfgraph", "doc \"", "doc ");
        edit(files, "catalog/int/boot.nfnet", "begin", "?");
        edit(
            files,
            "catalog/catalog.nfcat",
            "deployment",
            "\u{0}deployment {",
        );
    });
    assert_eq!(text.len(), 2, "{text:#?}");
    assert!(text[0].starts_with("catalog/catalog.nfcat:"), "{text:#?}");
    assert!(text[1].starts_with("system.nfgraph:3:"), "{text:#?}");
}

#[test]
fn libraries_have_rules() {
    const WAVE: &str = "lib/nf-wave/wave.nflib";
    let insert = |files: &mut Files, line: &str| {
        let text = "version \"0.1.0\"\n";
        edit(files, WAVE, text, &format!("{text}{line}\n"));
    };
    let cases: [(Change<'_>, &[&str]); 5] = [
        (
            &|files| edit(files, SERVO, "library wave path", "library waves path"),
            &["servo-wave.nfproj:11:9: error: [library error]: Expected library waves, found wave"],
        ),
        (
            &|files| edit(files, SERVO, "\"0.1\"", "\"0.1.1\""),
            &[
                "servo-wave.nfproj:11:33: error: [library error]: Expected version 0.1.1, found 0.1.0",
            ],
        ),
        (
            &|files| insert(files, "library math version=\"1.0\""),
            &["servo-wave.nfproj:2:1: error: [library error]: Missing library math, used by wave"],
        ),
        (
            &|files| insert(files, "library wave version=\"1.0\""),
            &[
                "lib/nf-wave/wave.nflib:5:9: error: [library error]: Invalid library wave, names itself",
            ],
        ),
        (
            &|files| {
                insert(files, "library math version=\"1.0\"");
                let library = "nodeflight-library version=1\nname math\nversion \"2.0.0\"\n";
                files.insert("math/m.nflib".to_owned(), library.into());
                edit(
                    files,
                    SERVO,
                    "library wave path",
                    "library math path=\"math\" version=\"2.0\"\nlibrary wave path",
                );
            },
            &[
                "lib/nf-wave/wave.nflib:5:14: error: [library error]: Expected version 1.0, found 2.0.0",
            ],
        ),
    ];
    for (change, expected) in cases {
        assert_eq!(diagnostics("servo-wave", change), expected);
    }
}

#[test]
fn rules_cover_every_graph() {
    let found = diagnostics("loop-sim", |files| {
        edit(files, "system.nfgraph", "ctrl.u", "control.u");
        edit(files, "pi.nfgraph", "param=ki", "param=kd");
        edit(
            files,
            "lib/nf-wave/lowpass1.nfgraph",
            "default=10.0",
            "default=1000.0",
        );
    });
    assert_eq!(
        found,
        [
            "lib/nf-wave/lowpass1.nfgraph:8:41: error: [range error]: Invalid value 1000.0 of gain, range 0 to 500",
            "pi.nfgraph:30:13: error: [reference error]: Unknown parameter kd",
            "system.nfgraph:28:14: error: [reference error]: Unknown source control.u",
        ]
    );
}

#[test]
fn a_file_with_two_uses_is_one_input() {
    let mut files = project("servo-wave");
    let graph = "graph sine \"lib/nf-wave/sine_gen.nfgraph\"\n\noutput";
    edit(&mut files, SERVO, "output", graph);
    let loaded = load(&files, SERVO).expect("project is valid");
    let path = "lib/nf-wave/sine_gen.nfgraph";
    assert_eq!(loaded.graph("sine").map(|file| file.path()), Some(path));
    assert_eq!(loaded.inputs().filter(|file| file.name == path).count(), 1);
}
