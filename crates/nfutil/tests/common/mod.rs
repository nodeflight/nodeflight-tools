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

//! Runs `nfutil` and prepares its files.

// Every test binary compiles the module and uses a part of it.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Returns the directory of the fixtures.
pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

/// Runs `nfutil` in the directory of the fixtures. Returns the exit code,
/// stdout and stderr.
pub fn run(arguments: &[&str], input: &str) -> (Option<i32>, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nfutil"))
        .args(arguments)
        .current_dir(fixtures())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("nfutil starts");
    let mut stdin = child.stdin.take().expect("stdin is a pipe");
    // A command that does not read stdin closes the pipe.
    let _ = stdin.write_all(input.as_bytes());
    drop(stdin);
    let output = child.wait_with_output().expect("nfutil ends");
    let text = |bytes| String::from_utf8(bytes).expect("output is UTF-8");
    (
        output.status.code(),
        text(output.stdout),
        text(output.stderr),
    )
}

/// Returns an empty directory for the test `name`.
pub fn scratch(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("scratch directory is writable");
    path
}

/// Copies files of the fixtures into a catalog directory for the test `name`.
pub fn export(name: &str) -> String {
    let root = scratch(name);
    export_to(&root);
    root.to_str().expect("path is UTF-8").to_owned()
}

/// Copies files of the fixtures into the catalog directory `root`, with every
/// module of the firmware.
pub fn export_to(root: &Path) {
    export_board(root, "nucleo-f746zg", "stm32f746xg");
}

/// Copies files of the fixtures into the catalog directory `root`, for a
/// deployment and its target.
pub fn export_board(root: &Path, deployment: &str, target: &str) {
    let stm32 = "firmware/src/platform/stm32/peripheral";
    let board = format!("firmware/deployments/{deployment}");
    for (from, to) in [
        ("examples/bench/catalog/catalog.nfcat", ""),
        (&format!("{board}/board.nfboard"), ""),
        (&format!("{board}/boot.nfnet"), "int"),
        (&format!("{board}/defaults.nfnet"), "int"),
        ("firmware/src/module/units.nfunits", ""),
        (&format!("{stm32}/gpio.nfperiph"), "hw"),
        (&format!("{stm32}/spi.nfperiph"), "hw"),
        (&format!("{stm32}/timer.nfperiph"), "hw"),
        (&format!("{stm32}/uart.nfperiph"), "hw"),
        ("firmware/src/usb/usb_vcp.nfperiph", "hw"),
        ("firmware/src/platform/stm32f7xx/stm32f7xx.nfchip", "hw"),
    ] {
        copy(&fixtures().join(from), &root.join(to));
    }
    copy_modules(&fixtures().join("firmware/src"), &root.join("modules"));
    let index = root.join("catalog.nfcat");
    let text = fs::read_to_string(&index).expect("index is readable");
    let text = text.replace("nucleo-f746zg", deployment);
    fs::write(index, text.replace("stm32f746xg", target)).expect("index is written");
}

/// Replaces the arithmetic modules of a catalog directory with those of the
/// catalog of `bench`, whose input names the examples use.
pub fn arithmetic_of_bench(catalog: &Path) {
    for name in ["arithmetic.nfmod", "arithmetic.nfsym"] {
        let from = format!("examples/bench/catalog/modules/{name}");
        copy(&fixtures().join(from), &catalog.join("modules"));
    }
}

/// Replaces a catalog directory with the catalog of `bench`, whose modules have
/// their symbols.
pub fn catalog_of_bench(catalog: &Path) {
    fs::remove_dir_all(catalog).expect("directory is removed");
    for (path, bytes) in tree(&fixtures().join("examples/bench/catalog")) {
        let path = catalog.join(path);
        let directory = path.parent().expect("file has a directory");
        fs::create_dir_all(directory).expect("directory is writable");
        fs::write(path, bytes).expect("file is written");
    }
}

/// Files of a directory by their path below it.
pub type Tree = BTreeMap<String, Vec<u8>>;

/// Reads every file below a directory. An empty directory has the entry
/// `<path>/`.
pub fn tree(root: &Path) -> Tree {
    fn add(root: &Path, prefix: &str, files: &mut Tree) {
        for entry in fs::read_dir(root.join(prefix)).expect("directory is readable") {
            let entry = entry.expect("entry is readable");
            let name = entry.file_name().into_string().expect("name is UTF-8");
            let path = format!("{prefix}{name}");
            if entry.path().is_dir() {
                let count = files.len();
                add(root, &format!("{path}/"), files);
                if files.len() == count {
                    files.insert(format!("{path}/"), Vec::new());
                }
            } else {
                files.insert(path, fs::read(entry.path()).expect("file is readable"));
            }
        }
    }
    let mut files = Tree::new();
    add(root, "", &mut files);
    files
}

/// Returns a path as an argument.
pub fn text(path: &Path) -> &str {
    path.to_str().expect("path is UTF-8")
}

fn copy_modules(from: &Path, to: &Path) {
    for entry in fs::read_dir(from).expect("directory is readable") {
        let path = entry.expect("entry is readable").path();
        if path.is_dir() {
            copy_modules(&path, to);
        } else if path.extension().is_some_and(|suffix| suffix == "nfmod") {
            copy(&path, to);
        }
    }
}

/// Copies a file into a directory.
fn copy(from: &Path, directory: &Path) {
    fs::create_dir_all(directory).expect("directory is writable");
    let to = directory.join(from.file_name().expect("path names a file"));
    fs::copy(from, to).expect("fixture is copied");
}

/// Copies an example project with its library and a catalog.
pub fn project(test: &str, example: &str) -> PathBuf {
    let root = scratch(test);
    let copy = |from: &str, to: &str| {
        let to = root.join(to);
        fs::create_dir_all(&to).expect("directory is writable");
        for entry in fs::read_dir(fixtures().join(from)).expect("directory is readable") {
            let entry = entry.expect("entry is readable");
            if entry.path().is_file() {
                fs::copy(entry.path(), to.join(entry.file_name())).expect("fixture is copied");
            }
        }
    };
    copy(&format!("examples/{example}"), "");
    copy("examples/nf-wave", "lib/nf-wave");
    let (deployment, target) = match example {
        "servo-wave" => ("nucleo-f722ze", "stm32f722xe"),
        _ => ("nucleo-f746zg", "stm32f746xg"),
    };
    export_board(&root.join("catalog"), deployment, target);
    arithmetic_of_bench(&root.join("catalog"));
    root
}

/// Replaces text in a file of a project.
pub fn edit(path: &Path, from: &str, to: &str) {
    let old = fs::read_to_string(path).expect("file is readable");
    assert!(old.contains(from), "{from}");
    fs::write(path, old.replacen(from, to, 1)).expect("file is written");
}
