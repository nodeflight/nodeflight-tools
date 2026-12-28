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

//! `nfutil lock`.

mod common;

use std::fs;
use std::path::Path;

use common::{Tree, edit, project, run, text, tree};
use nf_core::digest::Digest;

const NAME: &str = "bench-lib.nfproj";
const ZEROS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn lock(root: &Path, arguments: &[&str]) -> (Option<i32>, String, String) {
    let project = root.join(NAME);
    run(&[&["lock", text(&project)], arguments].concat(), "")
}

fn digest(files: &Tree, path: &str) -> String {
    Digest::of(&files[path]).to_string()
}

/// Returns a project whose locks of two files have another content.
fn outdated(test: &str) -> std::path::PathBuf {
    let root = project(test, "bench-lib");
    let level = "    level \"system.nfgraph\" edit\n";
    let locks = format!(
        "{level}    lock \"bench.nfhw\" sha256=\"{ZEROS}\" // wiring\n    lock \"variables.nfvars\" sha256=\"{ZEROS}\"\n"
    );
    edit(&root.join(NAME), level, &locks);
    root
}

#[test]
fn only_the_named_files_are_accepted() {
    let root = outdated("lock-named");
    let old = tree(&root);
    let hardware = digest(&old, "bench.nfhw");
    let (code, out, err) = lock(&root, &["bench.nfhw"]);
    assert_eq!(
        out,
        format!("bench.nfhw: 000000000000 -> {}\n", &hardware[..12])
    );
    // The other lock is still an error of the project.
    assert_eq!(code, Some(1));
    assert!(
        err.contains("[ai error]: Changed file variables.nfvars, differs from lock"),
        "{err}"
    );
    assert!(!err.contains("Changed file bench.nfhw"), "{err}");
    let mut expected = old.clone();
    let source = String::from_utf8_lossy(&old[NAME]).replacen(ZEROS, &hardware, 1);
    expected.insert(NAME.to_owned(), source.into_bytes());
    assert_eq!(tree(&root), expected);

    let variables = digest(&old, "variables.nfvars");
    let (code, out, err) = lock(&root, &["--all"]);
    assert_eq!(code, Some(0), "{err}");
    let expected = format!(
        "bench.nfhw: unchanged {}\nvariables.nfvars: 000000000000 -> {}\n",
        &hardware[..12],
        &variables[..12]
    );
    assert_eq!(out, expected);
}

#[test]
fn a_dry_run_writes_nothing() {
    let root = outdated("lock-dry");
    let old = tree(&root);
    let (code, dry, err) = lock(&root, &["--all", "--dry-run"]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(tree(&root), old);
    let (code, out, _) = lock(&root, &["--all"]);
    assert_eq!((code, out), (Some(0), dry));
    assert_ne!(tree(&root), old);
}

#[test]
fn an_added_lock_covers_files_of_libraries_and_the_catalog() {
    let root = project("lock-add", "bench-lib");
    let files = tree(&root);
    let paths = ["catalog/units.nfunits", "lib/nf-wave/wave.nflib"];
    let options = ["--add", paths[1], "--add", paths[0]];
    let (code, out, err) = lock(&root, &options);
    assert_eq!(code, Some(0), "{err}");
    let line = |path| format!("{path}: added {}\n", &digest(&files, path)[..12]);
    assert_eq!(out, paths.map(line).concat());
    let source = fs::read_to_string(root.join(NAME)).expect("file is readable");
    for path in paths {
        let node = format!("    lock \"{path}\" sha256=\"{}\"\n", digest(&files, path));
        assert!(source.contains(&node), "{source}");
    }
    let (code, _, err) = run(&["check", text(&root.join(NAME))], "");
    assert!(code != Some(2) && !err.contains("error"), "{err}");
}

#[test]
fn a_refused_lock_writes_nothing() {
    let root = outdated("lock-refused");
    let old = tree(&root);
    for (arguments, expected) in [
        (
            &["bench.nfhw", "lib/nf-wave/wave.nflib"][..],
            "[ai error]: Missing lock of lib/nf-wave/wave.nflib, add with `--add`\n",
        ),
        (
            &["bench.nfhw", "--add", "variables.nfvars"],
            "[ai error]: Duplicate lock of variables.nfvars\n",
        ),
        (
            &["bench.nfhw", "--add", NAME],
            "[ai error]: Invalid lock of bench-lib.nfproj, project file\n",
        ),
        (
            &["--all", "--add", "system.nfgraph"],
            "[ai error]: Invalid lock of system.nfgraph, level edit\n",
        ),
        (&["none.nfvars"], "[ai error]: Unknown path none.nfvars\n"),
    ] {
        let expected = (Some(1), String::new(), expected.to_owned());
        assert_eq!(lock(&root, arguments), expected);
    }
    for (arguments, expected) in [
        (
            &[][..],
            "[usage error]: Missing file to lock, expected <path>, `--all` or `--add <path>`\n",
        ),
        (
            &["--dry-run"],
            "[usage error]: Missing file to lock, expected <path>, `--all` or `--add <path>`\n",
        ),
        (&["--all", "bench.nfhw"], "[usage error]: Invalid argument "),
    ] {
        let (code, out, err) = lock(&root, arguments);
        assert_eq!((code, out.as_str()), (Some(2), ""));
        assert!(err.starts_with(expected), "{err}");
    }
    assert_eq!(tree(&root), old);
}
