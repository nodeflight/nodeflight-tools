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

//! Compiles the example project `bench` and compares it with its golden output
//! and with the netlist of the card that it replaces.

mod common;

use std::collections::BTreeSet;
use std::fs;

use common::function::{Function, stream};
use common::projects::{Files, inputs, load, project, texts};
use nf_core::compile::{Compiled, compile};
use nf_core::model::{Digest, Manifest, SourceFile};

fn compiled(files: &Files) -> Compiled {
    let project = load(files, "bench.nfproj").expect("project loads");
    compile(&project).unwrap_or_else(|errors| panic!("{:#?}", texts(&errors)))
}

fn fixture(path: &str) -> String {
    fs::read_to_string(common::root().join(path)).expect("fixture is readable")
}

fn text<'a>(output: &'a Compiled, name: &str) -> &'a str {
    let file = output.files.iter().find(|file| file.name == name);
    let file = file.expect("output has the file");
    std::str::from_utf8(&file.bytes).expect("output is UTF-8")
}

const NETLISTS: [&str; 3] = ["main.nfnet", "vars.nfnet", "bench.nfnet"];

#[test]
fn bench_gives_its_golden_output() {
    let output = compiled(&project("bench"));
    let names: Vec<_> = output.files.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(names, [&NETLISTS[..], &["main.nfman"]].concat());
    for name in names {
        let golden = fixture(&format!("examples/bench/build/{name}"));
        assert_eq!(text(&output, name), golden, "{name}");
    }
}

#[test]
fn manifest_has_the_digests_of_the_files() {
    let files = project("bench");
    let output = compiled(&files);
    let manifest = SourceFile {
        name: "main.nfman".to_owned(),
        bytes: text(&output, "main.nfman").into(),
    };
    let manifest = Manifest::parse(&manifest).expect("manifest is valid");

    let expected = NETLISTS.map(|name| {
        let digest = Digest::of(text(&output, name));
        (format!("/ext/nf/{name}"), digest)
    });
    let found = manifest.files.iter();
    let found: Vec<_> = found.map(|f| (f.path.to_string(), f.sha256)).collect();
    assert_eq!(found, expected);

    // The project has every file of the directory but the symbols as an input.
    let expected = inputs(&files).map(|(path, bytes)| (path.clone(), Digest::of(bytes)));
    let found = manifest.sources.iter();
    let found: Vec<_> = found.map(|f| (f.path.to_string(), f.sha256)).collect();
    assert_eq!(found, expected.collect::<Vec<_>>());

    let internal = |name: &str| {
        let bytes = &files[&format!("catalog/int/{name}")];
        std::str::from_utf8(bytes).expect("netlist is ASCII")
    };
    let loaded = [
        internal("boot.nfnet"),
        text(&output, "main.nfnet"),
        internal("defaults.nfnet"),
        text(&output, "vars.nfnet"),
        text(&output, "bench.nfnet"),
    ];
    let loaded: String = loaded.into_iter().map(stream).collect();
    assert_eq!(manifest.config_digest, Digest::of(&loaded));

    // Name, a zero byte, the type and the value in big-endian order, sorted
    // by name.
    let float = |value: f32| (1, value.to_be_bytes());
    let params = [
        ("gen_amp", float(1.0)),
        ("gen_offset", float(0.0)),
        ("gen_omega", float(6.283_185_5)),
        ("lp_gain", float(10.0)),
        ("nfcp_lock", (2, [0; 4])),
        ("test_kp", float(0.5)),
        ("tf_scale", float(1_000_000.0)),
    ];
    let mut bytes = Vec::new();
    for (name, (kind, value)) in params {
        bytes.extend(name.as_bytes());
        bytes.extend([0, kind]);
        bytes.extend(value);
    }
    assert_eq!(manifest.param_digest, Digest::of(bytes));
}

#[test]
fn bench_gives_its_diagnostics() {
    let readme = fixture("examples/README.md");
    let (_, expected) = readme
        .split_once("`nfutil check bench/bench.nfproj`:\n\n```\n")
        .expect("the diagnostics of bench are listed");
    let (expected, _) = expected.split_once("```").expect("the list ends");
    let output = compiled(&project("bench"));
    assert_eq!(
        texts(&output.diagnostics),
        expected.lines().collect::<Vec<_>>()
    );
}

#[test]
fn bench_has_the_function_of_its_card() {
    let output = compiled(&project("bench"));
    let compiled = Function::new(&NETLISTS.map(|name| text(&output, name)));
    let card = fixture("cards/nucleo-f746zg/ext/nf/bench.nfnet");
    let card = Function::new(&[&card]);
    assert_eq!(compiled, card);
    assert_eq!(compiled.blocks.len(), 14);
    let delay = ("lp_err".to_owned(), "lp.out".to_owned());
    assert_eq!(compiled.delays, BTreeSet::from([delay]));
}
