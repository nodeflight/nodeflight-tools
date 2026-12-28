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

//! Runs `nfbuild` on a copy of the example project `bench`.

#[path = "../../nf-core/tests/common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::projects::{edit, project};
use nf_core::compile::VERSION;
use nf_core::digest::Digest;

const FILES: [&str; 4] = ["bench.nfnet", "main.nfman", "main.nfnet", "vars.nfnet"];

/// Returns an empty directory for the test `name`.
fn scratch(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("scratch directory is writable");
    path
}

/// Writes the project into `root`, with a replacement in the graph.
fn write_project(root: &Path, from: &str, to: &str) {
    let mut files = project("bench");
    edit(&mut files, "system.nfgraph", from, to);
    for (path, bytes) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("file has a directory")).expect("directory");
        fs::write(path, bytes).expect("file is written");
    }
}

/// Removes the mark of the input of `print_f`, so that `bench` has a rate
/// warning.
fn unmark(root: &Path) {
    let path = root.join("catalog/modules/monitor.nfmod");
    let text = fs::read_to_string(&path).expect("file is readable");
    assert!(text.contains(" downsample=#true"));
    fs::write(path, text.replace(" downsample=#true", "")).expect("file is written");
}

/// Runs `nfbuild` in a directory. Returns the exit code, stdout and stderr.
fn run(directory: &Path, arguments: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_nfbuild"))
        .args(arguments)
        .current_dir(directory)
        .output()
        .expect("nfbuild runs");
    let text = |bytes| String::from_utf8(bytes).expect("output is UTF-8");
    (
        output.status.code(),
        text(output.stdout),
        text(output.stderr),
    )
}

fn read_all(directory: &Path) -> BTreeMap<String, Vec<u8>> {
    let entries = fs::read_dir(directory).expect("directory is readable");
    let files = entries.map(|entry| {
        let entry = entry.expect("entry is readable");
        let name = entry.file_name().into_string().expect("name is UTF-8");
        (name, fs::read(entry.path()).expect("file is readable"))
    });
    files.collect()
}

fn text(path: &Path) -> &str {
    path.to_str().expect("path is UTF-8")
}

#[test]
fn two_directories_give_the_same_bytes() {
    let first = scratch("build-first");
    let second = scratch("build-second/with a longer name");
    write_project(&first, "", "");
    write_project(&second, "", "");
    unmark(&first);
    unmark(&second);
    let (code, out, err) = run(&first, &["bench.nfproj", "--out", "build"]);
    // Warnings and infos do not fail.
    assert_eq!((code, out.as_str()), (Some(0), ""), "{err}");
    assert_eq!(err.lines().count(), 3, "{err}");
    assert!(err.starts_with("system.nfgraph:36:5: warning: [rate warning]: "));

    // Absolute paths, another working directory, and an empty directory.
    let project = second.join("bench.nfproj");
    let out = scratch("build-out");
    let arguments = [text(&project), &format!("--out={}", text(&out))];
    let result = run(Path::new("/"), &arguments);
    assert_eq!(result, (Some(0), String::new(), err));

    let files = read_all(&first.join("build"));
    assert_eq!(files.keys().collect::<Vec<_>>(), FILES);
    assert_eq!(read_all(&out), files);
    // The path with `..` components names the same files.
    let nested = first.join("catalog/int");
    let result = run(&nested, &["../../bench.nfproj", "--out", "../../again"]);
    assert_eq!(result.0, Some(0));
    assert_eq!(read_all(&first.join("again")), files);

    for (name, bytes) in &files {
        let content = String::from_utf8_lossy(bytes);
        for path in [&first, &second, &out] {
            assert!(!content.contains(text(path)), "{name}");
        }
        assert!(!content.contains(env!("CARGO_MANIFEST_DIR")), "{name}");
    }
    let golden = common::root().join("examples/bench/build");
    for name in ["main.nfnet", "vars.nfnet", "bench.nfnet"] {
        let golden = fs::read(golden.join(name)).expect("golden file is readable");
        assert!(files[name] == golden, "{name}");
    }
}

#[test]
fn an_error_writes_nothing() {
    let root = scratch("build-error");
    write_project(&root, "param=lp_gain", "param=gain");
    let error = "system.nfgraph:81:13: error: [reference error]: Unknown parameter gain\n";
    let expected = (Some(1), String::new(), error.to_owned());
    let missing = ["bench.nfproj", "--out", "build"];
    assert_eq!(run(&root, &missing), expected);
    assert!(!root.join("build").exists());

    fs::create_dir(root.join("empty")).expect("directory is made");
    assert_eq!(run(&root, &["bench.nfproj", "--out", "empty"]), expected);
    assert!(read_all(&root.join("empty")).is_empty());
}

#[test]
fn a_file_that_differs_from_its_lock_fails_the_build() {
    let root = scratch("build-lock");
    write_project(&root, "", "");
    let graph = root.join("system.nfgraph");
    let mut bytes = fs::read(&graph).expect("file is readable");
    let project = root.join("bench.nfproj");
    let mut source = fs::read_to_string(&project).expect("file is readable");
    let line = source.lines().count() + 2;
    let digest = Digest::of(&bytes);
    source += &format!("ai default=read {{\n    lock \"system.nfgraph\" sha256=\"{digest}\"\n}}\n");
    fs::write(&project, source).expect("file is written");
    let arguments = ["bench.nfproj", "--out", "build"];
    assert_eq!(run(&root, &arguments).0, Some(0));
    fs::remove_dir_all(root.join("build")).expect("directory is removed");

    bytes.extend(b"// Comment\n");
    fs::write(&graph, bytes).expect("file is written");
    let error = format!(
        "bench.nfproj:{line}:10: error: [ai error]: Changed file system.nfgraph, differs from lock\n"
    );
    assert_eq!(run(&root, &arguments), (Some(1), String::new(), error));
    assert!(!root.join("build").exists());
}

#[test]
fn projects_that_cannot_be_read_are_errors_of_the_input() {
    let root = scratch("build-input");
    write_project(&root, "", "");
    for (project, expected) in [
        (
            "none.nfproj",
            "none.nfproj:1:1: error: [io error]: Cannot read none.nfproj\n",
        ),
        ("none", "none:1:1: error: [io error]: Cannot read none\n"),
        (
            "system.nfgraph",
            "system.nfgraph:1:1: error: [format error]: Unsupported suffix .nfgraph\n",
        ),
        (
            "catalog/int/boot.nfnet",
            "catalog/int/boot.nfnet:1:1: error: [format error]: Unsupported suffix .nfnet\n",
        ),
    ] {
        let result = run(&root, &[project, "--out", "build"]);
        assert_eq!(result, (Some(1), String::new(), expected.to_owned()));
    }
    assert!(!root.join("build").exists());
}

#[test]
fn the_output_directory_is_missing_or_empty() {
    let root = scratch("build-directory");
    write_project(&root, "", "");
    let before = read_all(&root.join("catalog/int"));
    for (out, expected) in [
        (
            "catalog/int",
            "[output error]: Expected empty directory, found files in catalog/int\n",
        ),
        (
            "bench.nfhw",
            "[io error]: Cannot read directory bench.nfhw: ",
        ),
        ("no/parent", "[io error]: Cannot write no/parent: "),
    ] {
        let (code, stdout, err) = run(&root, &["bench.nfproj", "--out", out]);
        assert_eq!((code, stdout.as_str()), (Some(2), ""));
        assert!(err.contains(expected), "{err}");
    }
    assert_eq!(read_all(&root.join("catalog/int")), before);
    assert!(!root.join("no").exists());
}

#[test]
fn usage_errors_print_the_usage() {
    let root = scratch("build-usage");
    let (code, out, err) = run(&root, &["bench.nfproj"]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert_eq!(
        err,
        "[usage error]: Missing argument `--out <directory>`\n\
         Usage: nfbuild <project.nfproj> --out <directory>\n"
    );
}

#[test]
fn help_and_version_go_to_stdout() {
    let root = scratch("build-help");
    // The output names the version of the library.
    assert_eq!(env!("CARGO_PKG_VERSION"), VERSION);
    let version = format!("nfbuild {VERSION}\n");
    assert_eq!(
        run(&root, &["--version"]),
        (Some(0), version, String::new())
    );
    let (code, out, err) = run(&root, &["--help"]);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    assert!(out.starts_with("Usage: nfbuild <project.nfproj> --out <directory>\n"));
}

#[test]
fn a_warning_of_a_module_does_not_fail() {
    let root = scratch("build-warning");
    let nodes = "block always module=arming_always { at 0 0; arg schedule=fast; }\n";
    for (path, bytes) in common::arming::project(nodes, &[]) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("file has a directory")).expect("directory");
        fs::write(path, bytes).expect("file is written");
    }
    let (code, _, err) = run(&root, &["flat.nfproj", "--out", "build"]);
    assert_eq!(
        (code, err.as_str()),
        (
            Some(0),
            "top.nfgraph:6:7: warning: [module warning]: always uses arming_always: Permit without an arming sequence: motors and other outputs can start as soon as the netlist is loaded.\n"
        )
    );
    let stage = fs::read_to_string(root.join("build/flat.nfnet")).expect("file is readable");
    assert!(stage.contains("mod always arming_always fast\n"), "{stage}");
}

#[test]
fn symbols_change_no_byte() {
    let root = scratch("build-symbols");
    let build = |files: &common::projects::Files, name: &str| {
        let directory = root.join(name);
        for (path, bytes) in files {
            let path = directory.join(path);
            fs::create_dir_all(path.parent().expect("file has a directory")).expect("directory");
            fs::write(path, bytes).expect("file is written");
        }
        let (code, _, err) = run(&directory, &["flat.nfproj", "--out", "build"]);
        assert_eq!(code, Some(0), "{err}");
        (read_all(&directory.join("build")), err)
    };
    let mut files = common::symbols::files();
    let (expected, err) = build(&files, "valid");
    assert_eq!(err, "");
    files.insert(common::symbols::PATH.to_owned(), b"symbol".to_vec());
    let (found, err) = build(&files, "broken");
    assert_eq!(found, expected);
    assert!(err.contains(": warning: [symbol warning]: "), "{err}");
    files.remove(common::symbols::PATH);
    let (found, err) = build(&files, "missing");
    assert_eq!(found, expected);
    assert_eq!(err.lines().count(), 3, "{err}");
}
