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

//! `nfutil new`.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{export_to, run, scratch, text, tree};

type Output = (Option<i32>, String, String);

/// Returns the directory of a test, with the catalog of the NUCLEO-F746ZG in `catalog`.
fn setup(name: &str) -> PathBuf {
    let root = scratch(name);
    export_to(&root.join("catalog"));
    root
}

/// Creates the project `name` in `out` below `root`.
fn new(root: &Path, name: &str) -> Output {
    let (catalog, out) = (root.join("catalog"), root.join("out"));
    let (catalog, out) = (text(&catalog), text(&out));
    let arguments = ["new", "--name", name, "--catalog", catalog, "--out", out];
    run(&arguments, "")
}

fn silent() -> Output {
    (Some(0), String::new(), String::new())
}

/// Asserts the exit code and the messages of a project that is not created, and that
/// every file stays.
fn assert_fails(root: &Path, name: &str, code: i32, expected: &str) {
    let before = tree(root);
    let result = new(root, name);
    assert_eq!(result, (Some(code), String::new(), expected.to_owned()));
    assert_eq!(tree(root), before);
}

#[test]
fn a_new_project_is_valid_and_canonical() {
    let root = setup("new-project");
    let out = root.join("out");
    assert_eq!(new(&root, "bench"), silent());
    let mut files = tree(&out);
    for (path, bytes) in tree(&root.join("catalog")) {
        assert_eq!(files.remove(&format!("catalog/{path}")), Some(bytes));
    }
    let paths: Vec<&str> = files.keys().map(String::as_str).collect();
    let expected = [
        "bench.nfhw",
        "bench.nfproj",
        "system.nfgraph",
        "variables.nfvars",
    ];
    assert_eq!(paths, expected);

    let project = out.join("bench.nfproj");
    assert_eq!(run(&["check", text(&project)], ""), silent());
    let paths = expected.map(|path| out.join(path));
    let mut arguments = vec!["fmt", "--check"];
    arguments.extend(paths.iter().map(|path| text(path)));
    assert_eq!(run(&arguments, ""), silent());
}

#[test]
fn the_files_are_those_of_an_imported_empty_netlist() {
    let root = setup("new-import");
    assert_eq!(new(&root, "bench"), silent());
    let catalog = root.join("catalog");
    for (directory, netlist) in [("empty", ""), ("stage", "begin a 0.1\nend a\n")] {
        let file = root.join(format!("{directory}.nfnet"));
        fs::write(&file, netlist).expect("file is written");
        let out = root.join(directory);
        let (file, catalog, target) = (text(&file), text(&catalog), text(&out));
        let arguments = ["import", file, "--catalog", catalog, "--out", target];
        let (code, _, err) = run(&[&arguments[..], &["--name", "bench"]].concat(), "");
        assert_eq!(code, Some(0), "{err}");
        assert_eq!(tree(&out), tree(&root.join("out")));
    }
}

#[test]
fn the_output_directory_is_missing_or_empty() {
    let root = setup("new-out");
    let out = root.join("out");
    fs::create_dir(&out).expect("directory is writable");
    let other = out.join("notes.txt");
    fs::write(&other, "a").expect("file is written");
    let expected = format!(
        "[output error]: Expected empty directory, found files in {}\n",
        text(&out)
    );
    assert_fails(&root, "bench", 2, &expected);
    fs::remove_file(other).expect("file is removed");
    assert_eq!(new(&root, "bench"), silent());
    let written = tree(&out);
    fs::remove_dir_all(&out).expect("directory is removed");
    assert_eq!(new(&root, "bench"), silent());
    assert_eq!(tree(&out), written);
}

#[test]
fn an_invalid_name_writes_nothing() {
    let root = setup("new-name");
    let long = "a".repeat(32);
    for name in ["1a", "a-b", "main", "VARS", &long] {
        let expected = format!(
            "[usage error]: Invalid value {name} of --name, expected identifier of at most \
             31 bytes other than main and vars\n"
        );
        assert_fails(&root, name, 2, &expected);
    }
    assert_eq!(new(&root, &long[1..]), silent());
}

#[test]
fn a_faulty_catalog_writes_nothing() {
    let root = setup("new-catalog");
    let catalog = root.join("catalog");
    let units = catalog.join("units.nfunits");
    let content = fs::read(&units).expect("file is readable");
    fs::remove_file(&units).expect("file is removed");
    let (code, out, err) = new(&root, "bench");
    assert_eq!((code, out.as_str()), (Some(1), ""));
    let expected = "error: [catalog error]: Missing file units.nfunits\n";
    assert!(err.ends_with(expected), "{err}");
    assert!(!root.join("out").exists());
    fs::write(&units, content).expect("file is written");

    fs::remove_dir_all(&catalog).expect("directory is removed");
    let expected = format!("[io error]: Cannot read {}\n", text(&catalog));
    assert_fails(&root, "bench", 2, &expected);
}

/// The catalog has no error by itself.
#[test]
fn a_catalog_that_does_not_fit_the_project_writes_nothing() {
    let root = setup("new-conflict");
    let boot = root.join("catalog/int/boot.nfnet");
    let content = fs::read_to_string(&boot).expect("file is readable");
    let stage = |name: &str| format!("{content}begin {name} 0.1\nend {name}\n");
    fs::write(&boot, stage("bench")).expect("file is written");
    let project = root.join("out/bench.nfproj");
    let expected = format!(
        "{}:2:6: error: [stage error]: Duplicate stage bench\n",
        text(&project)
    );
    assert_fails(&root, "bench", 1, &expected);
    assert_eq!(new(&root, "other"), silent());
    fs::remove_dir_all(root.join("out")).expect("directory is removed");

    fs::write(&boot, format!("{content}inc /ext/other.nfnet\n")).expect("file is written");
    let (code, _, err) = new(&root, "bench");
    assert_eq!(code, Some(1));
    let expected = "Missing file /ext/other.nfnet, included by /int/boot.nfnet\n";
    assert!(err.ends_with(expected), "{err}");
    assert!(!root.join("out").exists());
}

#[test]
fn every_option_is_required() {
    let root = setup("new-options");
    let (catalog, out) = (root.join("catalog"), root.join("out"));
    let options = [
        ["--name", "bench"],
        ["--catalog", text(&catalog)],
        ["--out", text(&out)],
    ];
    let missing = ["--name <PROJECT>", "--catalog <CATALOG_DIR>", "--out <DIR>"];
    for (index, missing) in missing.iter().enumerate() {
        let mut given = options.to_vec();
        given.remove(index);
        let (code, _, err) = run(&[&["new"][..], &given.concat()].concat(), "");
        assert_eq!(code, Some(2));
        let expected = format!("[usage error]: Missing argument `{missing}`\n");
        assert!(err.starts_with(&expected), "{err}");
    }
    assert!(!out.exists());
}
