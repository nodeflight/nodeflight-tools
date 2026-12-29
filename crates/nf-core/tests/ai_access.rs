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

//! Levels and locks of the `ai` node.

mod common;

use common::flat::{build, edited, files, report};
use common::projects::{Files, edit, load, servo_wave, texts};
use nf_core::compile::compile;
use nf_core::model::{Access, Digest, Project, ProjectPath, SourceFile};

const PROJECT: &str = "flat.nfproj";
const OUTPUT: &str = "output dir=\"/ext/nf\"\n";

/// Returns the new text of a file.
type Change = fn(&str) -> String;

/// Adds an `ai` node to the project file, whose children start in line 10.
fn with_ai(files: &mut Files, default: &str, nodes: &str) {
    let node = format!("{OUTPUT}ai default={default} {{\n{nodes}\n}}\n");
    edit(files, PROJECT, OUTPUT, &node);
}

fn lock(files: &Files, path: &str) -> String {
    format!("lock \"{path}\" sha256=\"{}\"", Digest::of(&files[path]))
}

/// Checks the errors of the project with an `ai` node. An empty list means
/// that it compiles without a diagnostic.
fn expect(files: &Files, default: &str, nodes: &str, expected: &[&str]) {
    let mut files = files.clone();
    with_ai(&mut files, default, nodes);
    let expected = expected
        .iter()
        .map(|text| format!("flat.nfproj:{text}"))
        .collect::<Vec<_>>();
    assert_eq!(report(&files), (expected.is_empty(), expected), "{nodes}");
}

#[test]
fn every_input_file_except_the_project_file_can_have_a_lock() {
    let files = files();
    let others = files.keys().filter(|path| *path != PROJECT);
    let locks: Vec<_> = others.map(|path| lock(&files, path)).collect();
    assert!(locks.len() > 6, "{locks:?}");
    let mut locked = files.clone();
    with_ai(&mut locked, "read", &locks.join("\n"));
    let output = build(&locked).expect("project compiles");
    assert!(output.diagnostics.is_empty());
    // The netlists do not depend on the locks; the manifest has the digest of
    // the project file.
    let plain = build(&files).expect("project compiles");
    let count = plain.files.len() - 1;
    assert_eq!(output.files[..count], plain.files[..count]);

    expect(
        &files,
        "read",
        &lock(&files, PROJECT),
        &["10:6: error: [ai error]: Invalid lock of flat.nfproj, project file"],
    );
}

#[test]
fn a_change_of_any_byte_breaks_the_lock() {
    let original = files();
    let changes: [(&str, Change); 5] = [
        ("a.nfvars", |text| format!("{text}// Comment\n")),
        ("a.nfvars", |text| text.replace('\n', "\r\n")),
        ("a.nfvars", |text| text.trim_end().to_owned()),
        ("top.nfgraph", |text| text.replace("default=2", "default=3")),
        ("catalog/modules/m.nfmod", |text| format!("{text}\n")),
    ];
    for (path, change) in changes {
        let mut files = original.clone();
        let text = String::from_utf8(files[path].clone()).expect("file is UTF-8");
        files.insert(path.to_owned(), change(&text).into_bytes());
        assert_ne!(files[path], original[path]);
        assert_eq!(report(&files), (true, Vec::new()), "{path}");
        let error = format!("10:6: error: [ai error]: Changed file {path}, differs from lock");
        expect(&files, "read", &lock(&original, path), &[&error]);
        // The lock of the new content accepts it.
        expect(&files, "read", &lock(&files, path), &[]);
    }
}

#[test]
fn each_lock_has_its_own_error() {
    let old = files();
    let files = edited(&[
        ("top.nfgraph", "default=2", "default=3"),
        ("b.nfvars", "version=1", "version=1 "),
    ]);
    let locks = ["top.nfgraph", "a.nfvars", "b.nfvars"].map(|path| lock(&old, path));
    expect(
        &files,
        "read",
        &locks.join("\n  "),
        &[
            "10:6: error: [ai error]: Changed file top.nfgraph, differs from lock",
            "12:8: error: [ai error]: Changed file b.nfvars, differs from lock",
        ],
    );
}

#[test]
fn paths_name_input_files() {
    let mut files = files();
    files.insert("README.md".to_owned(), b"Text".to_vec());
    files.insert("docs/a.nfvars".to_owned(), b"Text".to_vec());
    for path in [
        "top.nfgraph",
        "flat.nfproj",
        "flat.nfhw",
        "catalog",
        "catalog/modules",
        "catalog/modules/m.nfmod",
        // The directory above the one of the project file contains it.
        "..",
        "../..",
    ] {
        expect(&files, "read", &format!("level \"{path}\" read"), &[]);
    }
    for path in [
        "c.nfvars",
        // Files that the project does not name.
        "README.md",
        "docs",
        "docs/a.nfvars",
        // Prefixes that end within a component.
        "cat",
        "top.nfgrap",
        // Other spellings: names compare bytewise, and the name of the
        // directory of the project file is not known.
        "Top.nfgraph",
        "../w/top.nfgraph",
        "../w",
    ] {
        let error = format!("[ai error]: Unknown path {path}");
        let level = format!("level \"{path}\" read");
        expect(&files, "read", &level, &[&format!("10:7: error: {error}")]);
        let lock = format!("lock \"{path}\" sha256=\"{}\"", Digest::of(""));
        expect(&files, "read", &lock, &[&format!("10:6: error: {error}")]);
    }
    // A directory has no digest.
    for path in ["catalog", ".."] {
        let lock = format!("lock \"{path}\" sha256=\"{}\"", Digest::of(""));
        let error = format!("10:6: error: [ai error]: Unknown path {path}");
        expect(&files, "read", &lock, &[&error]);
    }
}

#[test]
fn a_locked_file_has_no_level_edit() {
    let files = files();
    let module = "catalog/modules/m.nfmod";
    for (default, level, path, line) in [
        ("edit", "", "a.nfvars", 10),
        ("read", "level \"a.nfvars\" edit\n", "a.nfvars", 11),
        ("read", "level \"catalog\" edit\n", module, 11),
        ("read", "level \"..\" edit\n", "a.nfvars", 11),
        ("read", "level \"../..\" edit\n", module, 11),
    ] {
        let nodes = format!("{level}{}", lock(&files, path));
        let error = format!("{line}:6: error: [ai error]: Invalid lock of {path}, level edit");
        expect(&files, default, &nodes, &[&error]);
    }
    for (default, levels) in [
        ("edit", "level \"catalog\" read\n"),
        (
            "read",
            "level \"catalog\" edit\nlevel \"catalog/modules\" read\n",
        ),
        ("read", "level \"..\" edit\nlevel \"catalog\" read\n"),
    ] {
        let nodes = format!("{levels}{}", lock(&files, module));
        expect(&files, default, &nodes, &[]);
    }
}

#[test]
fn locks_cover_libraries_outside_the_directory() {
    const SERVO: &str = "servo-wave.nfproj";
    let mut files: Files = servo_wave()
        .into_iter()
        .map(|(path, bytes)| (path.replace("lib/nf-wave", "../shared"), bytes))
        .collect();
    edit(&mut files, SERVO, "lib/nf-wave", "../shared");
    let graph = "../shared/sine_gen.nfgraph";
    let nodes = format!(
        "\nai default=edit {{\nlevel \"../shared\" read\n{}\n{}\n}}\n",
        lock(&files, graph),
        lock(&files, "../shared/wave.nflib"),
    );
    let project = files.get_mut(SERVO).expect("file exists");
    project.extend(nodes.into_bytes());
    let line = String::from_utf8_lossy(project).lines().count() - 2;
    let loaded = load(&files, SERVO).expect("project loads");
    assert!(compile(&loaded).is_ok());

    // A comment is no difference to the compiler.
    let graph = files.get_mut(graph).expect("file exists");
    graph.extend(b"// Comment\n");
    let loaded = load(&files, SERVO).expect("project loads");
    let errors = compile(&loaded).expect_err("lock differs");
    let errors = errors.into_iter().filter(|error| error.code == "ai error");
    assert_eq!(
        texts(&errors.collect::<Vec<_>>()),
        [format!(
            "servo-wave.nfproj:{line}:6: error: [ai error]: \
             Changed file ../shared/sine_gen.nfgraph, differs from lock"
        )]
    );
}

#[test]
fn the_innermost_level_gives_the_access() {
    let project = |ai: &str| {
        let text = "nodeflight-project version=1;name p;catalog c;top \"t.nfgraph\"";
        let source = SourceFile {
            name: "p.nfproj".to_owned(),
            bytes: format!("{text};output dir=\"/ext\"\n{ai}").into_bytes(),
        };
        Project::parse(&source).expect("project is valid")
    };
    let path = |path: &str| ProjectPath::new(path).expect("path is valid");
    let levels = "ai default=read {
        level \"../..\" edit; level \"..\" read; level \"../shared\" edit
        level \"../shared/a\" read; level lib edit; level \"lib/a\" read
    }";
    let levels = project(levels);
    for (file, expected) in [
        // `../..` is longer than `..` and `lib`, and contains both.
        ("t.nfgraph", Access::Read),
        ("lib/b", Access::Edit),
        ("lib/a", Access::Read),
        ("lib/a/b", Access::Read),
        ("lib/ab", Access::Edit),
        ("library", Access::Read),
        ("../x", Access::Read),
        ("../sharedx", Access::Read),
        ("../shared/x", Access::Edit),
        ("../shared/a/x", Access::Read),
        ("../lib/a", Access::Read),
        ("shared/a/x", Access::Read),
        ("../../x", Access::Edit),
        ("../../shared/x", Access::Edit),
        ("../../../x", Access::Read),
    ] {
        assert_eq!(levels.access(&path(file)), expected, "{file}");
    }
    assert_eq!(project("").access(&path("t.nfgraph")), Access::Read);
    let default = project("ai default=edit");
    assert_eq!(default.access(&path("p.nfproj")), Access::Edit);
}
