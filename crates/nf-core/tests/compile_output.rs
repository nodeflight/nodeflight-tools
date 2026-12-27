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

//! Lines of the output that the example projects do not have.

mod common;

use common::flat::{NAME, edited, files, output, report, stage, with_graph};
use common::projects::{Files, load};
use nf_core::compile::{OutputFile, compile};
use nf_core::model::{DevicePath, Digest, Manifest, SourceFile};
use nf_core::netlist::Netlist;

fn put(files: &mut Files, path: &str, text: &str) {
    files.insert(path.to_owned(), text.as_bytes().to_vec());
}

#[test]
fn arguments_are_in_the_order_of_the_module() {
    let files = edited(&[
        (
            "top.nfgraph",
            "arg count=3;",
            "arg flag=#false free=-7 count=3 real=-0.25;",
        ),
        (
            "top.nfgraph",
            "show { at 0 0; arg s=fast",
            "show { at 0 0; arg label=\"two words\" s=fast",
        ),
    ]);
    assert_eq!(
        stage(&files),
        [
            "begin flat 0.1",
            "sch fast 4",
            "per ser uart2 pin_a02 dma_none",
            "mod clock clock fast 1000",
            "mod const every -0.25 3 false -7 -",
            "mod port send ser -",
            "mod time elapsed fast",
            "mod scaled gain fast time.t @level",
            "mod view show fast scaled.out \"two words\"",
            "end flat",
        ]
    );
}

#[test]
fn params_have_their_last_value() {
    let graph = "param b type=bool default=#false
param f type=float quantity=\"1\" default=3
param i type=int quantity=\"1\" default=3 min=-5 max=5
param tiny type=float quantity=\"1\" default=1.0e-7
";
    let mut files = with_graph(graph);
    let header = "nodeflight-vars version=1\n";
    put(
        &mut files,
        "a.nfvars",
        &format!("{header}value b #true\nvalue i 4"),
    );
    put(&mut files, "b.nfvars", &format!("{header}value i -5"));
    assert_eq!(report(&files), (true, Vec::new()));
    assert_eq!(
        output(&files, "vars.nfnet"),
        "# Compiled by nfbuild 0.1.0 from flat.nfproj; do not edit
# Values from a.nfvars, b.nfvars, else the default of the declaration

begin vars 0.1
#@ origin top.nfgraph param=b
var b bool true
#@ origin top.nfgraph param=f
var f float 3
#@ origin top.nfgraph param=i
var i int -5 -5 5
#@ origin top.nfgraph param=tiny
var tiny float 0.0000001
end vars
"
    );
}

#[test]
fn a_project_may_be_empty() {
    let mut files = with_graph("");
    for path in [
        "flat.nfhw",
        "a.nfvars",
        "b.nfvars",
        "catalog/int/defaults.nfnet",
    ] {
        files.remove(path);
    }
    let project = "nodeflight-project version=1
name flat
catalog \"catalog\"
top \"top.nfgraph\"
output dir=\"/ext/nf\"
";
    put(&mut files, NAME, project);
    assert_eq!(report(&files), (true, Vec::new()));
    let header = "# Compiled by nfbuild 0.1.0 from flat.nfproj; do not edit\n";
    assert_eq!(
        output(&files, "main.nfnet"),
        format!("{header}inc /ext/nf/vars.nfnet\ninc /ext/nf/flat.nfnet\n")
    );
    assert_eq!(
        output(&files, "vars.nfnet"),
        format!("{header}\nbegin vars 0.1\nend vars\n")
    );
    assert_eq!(
        output(&files, "flat.nfnet"),
        format!("{header}\nbegin flat 0.1\n\nend flat\n")
    );
    let manifest = output(&files, "main.nfman");
    assert!(manifest.contains("\n// Over /int/boot.nfnet and the files below, as"));
}

#[test]
fn comments_above_a_limit_are_left_out() {
    let mut files = files();
    let long = format!("{}.nfvars", "a".repeat(495));
    let values = files.remove("a.nfvars").expect("file exists");
    files.insert(long.clone(), values);
    let project = String::from_utf8(files[NAME].clone()).expect("file is UTF-8");
    put(&mut files, NAME, &project.replace("a.nfvars", &long));
    assert_eq!(report(&files), (true, Vec::new()));
    let vars = output(&files, "vars.nfnet");
    assert!(!vars.contains("Values from"), "{vars}");
}

#[test]
fn the_output_does_not_depend_on_unrelated_files() {
    let mut files = files();
    let first = compile(&load(&files, NAME).expect("project loads"));
    put(&mut files, "other.nfgraph", "nodeflight-graph version=1\n");
    let second = compile(&load(&files, NAME).expect("project loads"));
    assert_eq!(first, second);
}

/// Returns the manifest of the project.
fn manifest(files: &Files) -> Manifest {
    let source = SourceFile {
        name: "main.nfman".to_owned(),
        bytes: output(files, "main.nfman").into_bytes(),
    };
    Manifest::parse(&source).expect("manifest is valid")
}

fn canonical_stream(text: &str) -> String {
    Netlist::parse(text).canonical_stream()
}

#[test]
fn further_netlists_of_int_follow_the_load() {
    let boot = "begin boot 0.1\nend boot\ninc /int//periph.nfnet\ninc /ext/nf/main.nfnet\n";
    let periph = "# Comment\nbegin periph 0.1\nend periph\ninc /int/last.nfnet\n";
    let last = "begin last 0.1\nvar spare float 2\nend last\n";
    let unused = "begin flat 0.1\nvar level float 1\nend flat\ninc /int/none.nfnet\n";
    let mut files = files();
    put(&mut files, "catalog/int/boot.nfnet", boot);
    put(&mut files, "catalog/int/periph.nfnet", periph);
    put(&mut files, "catalog/int/last.nfnet", last);
    // Its names are those of the project, and it includes a missing file.
    put(&mut files, "catalog/int/unused.nfnet", unused);
    assert_eq!(report(&files), (true, Vec::new()));
    let found = manifest(&files);

    let sources: Vec<_> = found.sources.iter().map(|s| s.path.to_string()).collect();
    for name in ["boot", "periph", "last", "unused"] {
        let path = format!("catalog/int/{name}.nfnet");
        assert!(sources.contains(&path), "{path}");
    }
    let unused = found
        .sources
        .iter()
        .find(|s| s.path == "catalog/int/unused.nfnet");
    assert_eq!(
        unused.map(|s| s.sha256),
        Some(Digest::of(&files["catalog/int/unused.nfnet"]))
    );

    let defaults = String::from_utf8(files["catalog/int/defaults.nfnet"].clone());
    let defaults = defaults.expect("netlist is ASCII");
    let loaded = [
        boot.to_owned(),
        periph.to_owned(),
        output(&files, "main.nfnet"),
        last.to_owned(),
        defaults,
        output(&files, "vars.nfnet"),
        output(&files, "flat.nfnet"),
    ];
    let loaded: String = loaded.iter().map(|text| canonical_stream(text)).collect();
    assert_eq!(found.config_digest, Digest::of(&loaded));
    assert!(output(&files, "main.nfman").contains(
        "\n// Over /int/boot.nfnet, /int/periph.nfnet, /int/last.nfnet, /int/defaults.nfnet and "
    ));

    // Without the line of the boot file, the other netlists are not loaded.
    put(
        &mut files,
        "catalog/int/boot.nfnet",
        "begin boot 0.1\nend boot\ninc /ext/nf/main.nfnet\n",
    );
    let without = manifest(&files);
    assert_ne!(without.config_digest, found.config_digest);
    assert_ne!(without.param_digest, found.param_digest);
    assert_eq!(without.sources.len(), found.sources.len());
}

#[test]
fn a_relocated_project_loads_from_its_new_place_alone() {
    let project = load(&common::projects::project("bench"), "bench.nfproj").expect("example loads");
    let [original, relocated] = [
        project.clone(),
        project.clone().relocated(directory("/int/nf")),
    ]
    .map(|project| compile(&project).expect("example compiles").files);
    let text = |files: &[OutputFile], name: &str| {
        let file = files.iter().find(|file| file.name == name);
        String::from_utf8(file.expect("file is in the output").bytes.clone()).expect("ASCII")
    };
    let manifest = |files: &[OutputFile]| {
        let bytes = text(files, "main.nfman").into_bytes();
        let name = "main.nfman".to_owned();
        Manifest::parse(&SourceFile { name, bytes }).expect("manifest is valid")
    };
    assert_eq!(
        text(&relocated, "main.nfnet"),
        text(&original, "main.nfnet").replace("/ext/nf/", "/int/nf/")
    );
    for name in ["vars.nfnet", "bench.nfnet"] {
        assert_eq!(text(&relocated, name), text(&original, name));
    }

    let (original, relocated) = (manifest(&original), manifest(&relocated));
    let lines = [
        "inc /int/nf/main.nfnet\n",
        "inc /int/defaults.nfnet\ninc /int/nf/vars.nfnet\ninc /int/nf/bench.nfnet\n",
    ];
    let defaults = project.catalog().defaults.as_ref().expect("board");
    let output = compile(&project).expect("example compiles").files;
    let netlists = [
        String::from_utf8(defaults.bytes.clone()).expect("ASCII"),
        text(&output, "vars.nfnet"),
        text(&output, "bench.nfnet"),
    ];
    let texts = lines.into_iter().chain(netlists.iter().map(String::as_str));
    let stream: String = texts
        .map(|text| Netlist::parse(text.as_bytes()).canonical_stream())
        .collect();
    assert_eq!(relocated.config_digest, Digest::of(stream));
    assert_ne!(relocated.config_digest, original.config_digest);
    // The boot file of the board has params of its own.
    assert_ne!(relocated.param_digest, original.param_digest);
    assert_eq!(relocated.sources, original.sources);
}

#[test]
fn a_directory_beyond_the_line_limit_is_an_error() {
    let project = load(&common::projects::project("bench"), "bench.nfproj").expect("example loads");
    let project = project.relocated(directory(&format!("/int/{}", "n".repeat(600))));
    let errors = compile(&project).expect_err("path does not fit in a line");
    let has_error = errors.iter().any(|error| {
        error
            .headline
            .ends_with("expected at most 509 bytes and 32 words")
    });
    assert!(has_error, "{errors:?}");
}

fn directory(path: &str) -> DevicePath {
    DevicePath::new(path).expect("path is valid")
}
