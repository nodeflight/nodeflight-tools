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

//! Build into a directory, in the editor without a display.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use eframe::egui::vec2;
use egui_kittest::kittest::Queryable;
use nf_core::model::{Manifest, SourceFile};
use support::common::projects::{complete, project, servo_wave};
use support::{Editor, PROJECT, Place, TOP};

const MANIFEST: &str = "main.nfman";

/// Bytes of the files of a directory, by name.
type Output = BTreeMap<String, Vec<u8>>;

fn read(directory: &Path) -> Output {
    let entries = fs::read_dir(directory).expect("directory is readable");
    let paths = entries.map(|entry| entry.expect("entry is readable").path());
    let name = |path: &Path| {
        let name = path.file_name().expect("file has a name");
        name.to_string_lossy().into_owned()
    };
    paths
        .map(|path| (name(&path), fs::read(&path).expect("file is readable")))
        .collect()
}

/// Returns the program `nfbuild` of the present sources, beside the editor.
fn nfbuild() -> PathBuf {
    let editor = Path::new(env!("CARGO_BIN_EXE_nfgui"));
    let target = editor.ancestors().nth(2).expect("program is in a profile");
    // Cargo builds the programs of the tested package only.
    let status = Command::new(env!("CARGO"))
        .args(["build", "--quiet", "--offline", "--locked", "-p", "nfbuild"])
        .arg("--target-dir")
        .arg(target)
        .status();
    assert!(status.expect("cargo runs").success());
    target.join("debug/nfbuild")
}

/// Returns what `nfbuild` writes for the files on the disk.
fn expected(program: &Path, project: &Path) -> Output {
    let directory = tempfile::tempdir().expect("directory is new");
    let result = Command::new(program)
        .arg(project)
        .arg("--out")
        .arg(directory.path())
        .output()
        .expect("nfbuild runs");
    assert!(result.status.success(), "{result:?}");
    read(directory.path())
}

/// Runs frames until the window shows a text with `part`.
#[track_caller]
fn wait_for(editor: &mut Editor, part: &str) {
    let end = Instant::now() + Duration::from_secs(20);
    while !editor.has_part(part) {
        assert!(Instant::now() < end, "the window does not show {part}");
        std::thread::sleep(Duration::from_millis(2));
        editor.steps(1);
    }
}

/// Builds into the directory that is offered.
#[track_caller]
fn build(editor: &mut Editor) {
    editor.press("Build");
    editor.press("Build here");
    wait_for(editor, "Built ");
}

fn digest(output: &Output) -> String {
    let file = SourceFile {
        name: MANIFEST.to_owned(),
        bytes: output[MANIFEST].clone(),
    };
    let manifest = Manifest::parse(&file).expect("manifest is valid");
    manifest.config_digest.to_string()
}

#[test]
fn the_output_is_that_of_nfbuild() {
    let program = nfbuild();
    for files in [
        project("bench"),
        project("bench-lib"),
        servo_wave(),
        complete("sim"),
        complete("free"),
    ] {
        let place = Place::with(&files);
        let mut names = files.keys().filter(|name| name.ends_with(".nfproj"));
        let path = place.path(names.next().expect("example has a project"));
        let expected = expected(&program, &path);
        let mut editor = place.start(Some(&path));
        build(&mut editor);
        let directory = place.path("build");
        assert!(read(&directory) == expected, "{}", path.display());
        let count = format!(": {} files in {}", expected.len(), directory.display());
        assert!(editor.has_part(&count), "{count}");
        let digest = digest(&expected);
        assert!(editor.has_part(&format!("Config digest {digest}")));
        let copied = editor.clipboard(|harness| harness.get_by_label("Copy digest").click());
        assert_eq!(copied, Some(digest));
    }
}

#[test]
fn unsaved_changes_are_saved_before_a_build() {
    let place = Place::new();
    let before = place.read(TOP);
    let mut editor = place.open();
    editor.apply(
        r#"[{"op": "rename_block", "in": "system.nfgraph", "name": "gen", "to": "source"}]"#,
    );
    editor.settle();
    editor.press("Build");
    assert!(editor.has_part("to build?"));
    editor.press("Cancel");
    assert!(!editor.has_part("to build?"));
    assert_eq!(place.read(TOP), before);

    editor.press("Build");
    editor.press("Save and build");
    assert_ne!(place.read(TOP), before);
    assert!(!place.path("build").exists());
    // The state is the one of the saved files as soon as the compiler has a result.
    editor.settle();
    editor.press("Build here");
    wait_for(&mut editor, "Built ");
    let expected = expected(&nfbuild(), &place.path(PROJECT));
    assert!(read(&place.path("build")) == expected);
}

#[test]
fn a_change_during_a_build_is_not_in_its_output() {
    let place = Place::new();
    let expected = expected(&nfbuild(), &place.path(PROJECT));
    let mut editor = place.open();
    editor.press("Build");
    editor.press_later("Build here");
    editor.steps(1);
    editor.apply(
        r#"[{"op": "rename_block", "in": "system.nfgraph", "name": "gen", "to": "source"}]"#,
    );
    wait_for(&mut editor, "Built ");
    assert!(editor.has_part("The project has changed since the build began"));
    assert!(read(&place.path("build")) == expected);
    assert!(editor.has_part("Unsaved changes"));
}

#[test]
fn a_window_that_closes_ends_its_build() {
    let place = Place::new();
    let expected = expected(&nfbuild(), &place.path(PROJECT));
    let mut editor = place.open();
    editor.press("Build");
    editor.press_later("Build here");
    editor.steps(1);
    editor.close();
    assert!(read(&place.path("build")) == expected);
}

#[test]
fn a_directory_with_another_file_stays_as_it_is() {
    let place = Place::new();
    let foreign = place.path("build");
    let mut editor = place.open();
    build(&mut editor);
    editor.click("Dismiss");
    fs::write(foreign.join("notes.txt"), "mine").expect("directory is writable");
    let before = read(&foreign);
    editor.press("Build");
    assert!(editor.has_part("[output error]: "));
    assert!(!editor.is_enabled("Build here"));

    // Another directory is as good; the same one comes back after a cancel.
    editor.press("Other directory...");
    assert!(editor.has_part("[output error]: "));
    let other = place.path("other");
    *editor.choice.borrow_mut() = Some(other.clone());
    editor.press("Other directory...");
    assert!(editor.has("The directory is new or empty."));
    editor.press("Build here");
    wait_for(&mut editor, "Built ");
    assert_eq!(read(&foreign), before);
    assert_eq!(read(&other).len(), before.len() - 1);
}

#[test]
fn a_file_that_comes_during_the_question_is_not_lost() {
    let place = Place::new();
    let directory = place.path("build");
    let mut editor = place.open();
    editor.press("Build");
    fs::create_dir(&directory).expect("directory is new");
    fs::write(directory.join("notes.txt"), "mine").expect("directory is writable");
    editor.press("Build here");
    assert!(editor.has_part("[output error]: "));
    assert!(!editor.is_enabled("Build here"));
    assert_eq!(read(&directory).len(), 1);
}

#[test]
fn a_second_build_replaces_the_first_one() {
    let place = Place::new();
    let mut editor = place.open();
    let target = place.path("target");
    editor.press("Build");
    *editor.choice.borrow_mut() = Some(target.clone());
    editor.press("Other directory...");
    editor.press("Build here");
    wait_for(&mut editor, "Built ");
    editor.apply(
        r#"[{"op": "rename_block", "in": "system.nfgraph", "name": "gen", "to": "source"}]"#,
    );
    editor.save();
    drop(editor);

    // The next window knows the directory.
    let before = read(&target);
    let mut editor = place.open();
    editor.press("Build");
    assert!(editor.has(&target.display().to_string()));
    assert!(editor.has_part("The new output replaces these files: "));
    editor.press("Cancel");
    assert_eq!(read(&target), before);
    editor.press("Build");
    editor.press("Replace");
    wait_for(&mut editor, "Built ");
    let after = read(&target);
    assert!(after == expected(&nfbuild(), &place.path(PROJECT)));
    assert_ne!(after, before);
    assert!(!place.path("build").exists());

    // The message of the last build takes the place of the one before.
    editor.undo();
    editor.apply(
        r#"[{"op": "rename_block", "in": "system.nfgraph", "name": "source", "to": "wave"}]"#,
    );
    editor.save();
    editor.settle();
    editor.press("Build");
    editor.press("Replace");
    wait_for(
        &mut editor,
        &digest(&expected(&nfbuild(), &place.path(PROJECT))),
    );
    assert!(!editor.has_part(&digest(&after)));
}

#[test]
fn a_failed_build_names_the_file_and_keeps_the_earlier_output() {
    let place = Place::new();
    let directory = place.path("build");
    let mut editor = place.open();
    build(&mut editor);
    editor.click("Dismiss");
    let before = read(&directory);
    let access = |mode| {
        let access = fs::Permissions::from_mode(mode);
        fs::set_permissions(&directory, access).expect("directory is mine");
    };
    access(0o555);
    editor.press("Build");
    editor.press("Replace");
    wait_for(&mut editor, "[io error]: Cannot write ");
    assert!(editor.has_part(&format!("{}/main.nfman.new", directory.display())));
    assert!(!editor.has_part("Built "));
    access(0o755);
    assert_eq!(read(&directory), before);
    assert!(editor.is_enabled("Build"));
}

#[test]
fn files_that_others_have_changed_come_first() {
    let place = Place::new();
    let mut editor = place.open();
    editor.drag("gen", vec2(-60.0, 40.0));
    // No signal has come from the watcher yet.
    place.edit(TOP, "at ", "at 1");
    let changed = place.read(TOP);
    editor.press("Build");
    assert!(editor.has("[build error]: Cannot build, files changed on disk"));
    assert!(!editor.has_part("to build?"));
    assert!(editor.has_part("Keep mine"));
    assert_eq!(place.read(TOP), changed);
    assert!(!place.path("build").exists());
}

#[test]
fn a_project_with_errors_is_not_built() {
    // The catalog of the example lacks modules.
    let place = Place::with(&project("loop-sim"));
    let editor = place.start(Some(&place.path("loop-sim.nfproj")));
    assert!(!editor.is_enabled("Build"));
    drop(editor);
    let place = Place::new();
    let mut editor = place.start(None);
    assert!(!editor.is_enabled("Build"));
    drop(editor);
    editor = place.open();
    assert!(editor.is_enabled("Build"));
    editor.apply(r#"[{"op": "remove_block", "in": "system.nfgraph", "name": "gen"}]"#);
    editor.settle();
    assert!(!editor.is_enabled("Build"));
    editor.undo();
    editor.settle();
    assert!(editor.is_enabled("Build"));
}
