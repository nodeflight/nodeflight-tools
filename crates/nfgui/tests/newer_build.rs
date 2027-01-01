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

//! Finding about a catalog that is older than a firmware build on the computer.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use egui_kittest::kittest::Queryable;
use nfgui::DirectoryUse;
use serde_json::{Value, json};
use support::{Editor, PROJECT, Place};

const INDEX: &str = "catalog/catalog.nfcat";
const HEADLINE: &str = "Newer descriptions in firmware build of";
const CHOOSE: &str = "Choose firmware builds...";

/// Returns the deployment that an index names.
fn deployment(index: &str) -> &str {
    let (_, rest) = index
        .split_once("\ndeployment ")
        .expect("index has a deployment");
    rest.lines().next().expect("line has an end")
}

/// Returns an index with another commit at a time.
fn dated(index: &str, commit: char, date: &str) -> String {
    let (start, rest) = index
        .split_once("firmware commit=\"")
        .expect("index has a commit");
    let (_, end) = rest.split_once(" build-id=").expect("index has a build ID");
    let commit = String::from(commit).repeat(40);
    format!("{start}firmware commit=\"{commit}\" date=\"{date}\" build-id={end}")
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("directory is writable");
    for entry in fs::read_dir(from).expect("directory is readable") {
        let path = entry.expect("entry is readable").path();
        let target = to.join(path.file_name().expect("entry has a name"));
        if path.is_dir() {
            copy(&path, &target);
        } else {
            fs::copy(&path, target).expect("file is writable");
        }
    }
}

/// Writes a build beside the editor whose catalog is two days newer than the one of the
/// project, with another description of `recorder`. Returns the directory with the builds.
fn build(place: &Place) -> PathBuf {
    let index = place.read(INDEX);
    let builds = place.state.path().join("firmware out");
    let catalog = builds.join(deployment(&index)).join("catalog");
    copy(&place.path("catalog"), &catalog);
    let module = catalog.join("modules/recorder.nfmod");
    let text = fs::read_to_string(&module).expect("module is readable");
    fs::write(&module, text + "// other\n").expect("module is writable");
    let newer = dated(&index, '2', "2026-12-31T22:32:28Z");
    fs::write(catalog.join("catalog.nfcat"), newer).expect("index is writable");
    let older = dated(&index, '1', "2026-12-29T10:00:00Z");
    fs::write(place.path(INDEX), older).expect("index is writable");
    builds
}

fn settings(place: &Place) -> PathBuf {
    place.state.path().join("settings.json")
}

fn open(place: &Place, builds: &Path) -> Editor {
    let text = json!({ "firmware_builds": builds }).to_string();
    fs::write(settings(place), text).expect("settings are writable");
    place.open()
}

/// Lets the window lose the focus and get it again.
fn come_back(editor: &mut Editor) {
    editor.harness.input_mut().focused = false;
    editor.steps(2);
    editor.harness.input_mut().focused = true;
    editor.settle();
}

#[test]
fn the_panel_tells_of_a_newer_build() {
    let place = Place::new();
    let builds = build(&place);
    let mut editor = open(&place, &builds);
    let headline = format!("{HEADLINE} 2026-12-31, catalog of 2026-12-29");
    let text = fs::read_to_string(place.path(PROJECT)).expect("project is readable");
    let line = text
        .lines()
        .position(|line| line.trim_start().starts_with("catalog "));
    let line = line.expect("project has a catalog") + 1;
    assert!(editor.has_part(&format!(
        "{PROJECT}:{line}:1: info: [catalog info]: {headline}"
    )));
    assert!(editor.has("Other modules: recorder"));
    let source = builds.join(deployment(&place.read(INDEX))).join("catalog");
    let catalog = place.path("catalog");
    let command = format!(
        "nfutil catalog import '{}' {}",
        source.display(),
        catalog.display()
    );
    assert!(editor.has(&command), "{command}");
    // The usual infos of a project do not push it out of view.
    let top = |part: &str| {
        let mut nodes = editor.harness.query_all_by_label_contains(part);
        nodes.next().expect("text is there").rect().top()
    };
    assert!(top(&command) < top("[rate info]"));
    // The project builds as before.
    assert!(!editor.has_part("Does not build"));

    // The import replaces the catalog on the disk.
    fs::remove_dir_all(&catalog).expect("catalog is removed");
    copy(&source, &catalog);
    come_back(&mut editor);
    assert!(!editor.has_part(HEADLINE));
}

#[test]
fn a_build_is_found_when_the_window_gets_the_focus() {
    let place = Place::new();
    let builds = build(&place);
    let hidden = builds.with_extension("later");
    fs::rename(&builds, &hidden).expect("directory is renamed");
    let mut editor = open(&place, &builds);
    assert!(!editor.has_part(HEADLINE));
    fs::rename(&hidden, &builds).expect("directory is renamed");
    come_back(&mut editor);
    assert!(editor.has_part(HEADLINE));
}

#[test]
fn the_setting_names_the_builds() {
    let place = Place::new();
    let builds = build(&place);
    let mut editor = place.open();
    assert!(!editor.has_part(HEADLINE));
    editor.click("Menu");
    editor.press("Settings");
    editor.press(CHOOSE);
    editor.settle();
    assert_eq!(
        editor.directory_use.get(),
        Some(DirectoryUse::FirmwareBuilds)
    );
    assert!(!settings(&place).exists(), "the dialog was cancelled");

    editor.choice.replace(Some(builds.clone()));
    editor.press(CHOOSE);
    editor.settle();
    assert!(editor.has(&builds.display().to_string()));
    assert!(editor.has_part(HEADLINE));
    let text = fs::read_to_string(settings(&place)).expect("settings are written");
    let stored: Value = serde_json::from_str(&text).expect("settings are JSON");
    assert_eq!(stored["firmware_builds"], json!(builds));
    drop(editor);
    assert!(place.open().has_part(HEADLINE));
}
