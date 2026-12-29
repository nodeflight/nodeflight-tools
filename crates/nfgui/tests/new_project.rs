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

//! Dialog for a new project, in the editor without a display.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use eframe::egui::accesskit::Role;
use eframe::egui::{Key, Modifiers, ViewportCommand, vec2};
use egui_kittest::kittest::Queryable;
use nfgui::DirectoryUse;
use support::{Editor, Place};

const NAME: &str = "Name of the project";
const DIRECTORY: &str = "Directory of the project";
const CATALOG: &str = "Directory of the catalog";
const CHOOSE_DIRECTORY: &str = "Choose directory of the project";
const CHOOSE_CATALOG: &str = "Choose directory of the catalog";
const UNSAVED: &str = "Save changes of bench-lib?";

/// Returns every file and directory below `root`, without the bytes of a directory.
fn tree(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut directories = vec![root.to_owned()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory).expect("directory is readable") {
            let path = entry.expect("entry is readable").path();
            let bytes = if path.is_dir() {
                directories.push(path.clone());
                None
            } else {
                Some(fs::read(&path).expect("file is readable"))
            };
            found.insert(path, bytes);
        }
    }
    found
}

fn text(path: &Path) -> &str {
    path.to_str().expect("path is text")
}

fn fill(editor: &mut Editor, name: &str, directory: &str, catalog: &str) {
    for (field, text) in [(NAME, name), (DIRECTORY, directory), (CATALOG, catalog)] {
        editor.type_into(field, text);
    }
}

fn values(editor: &Editor) -> [String; 3] {
    [NAME, DIRECTORY, CATALOG].map(|field| editor.value(field))
}

/// Asserts that the window has the new project `name` and no dialog.
#[track_caller]
fn assert_open(editor: &Editor, name: &str) {
    assert!(editor.has(name) && editor.has("Graph system"));
    assert!(!editor.has(NAME) && !editor.has_part("error]:"));
}

/// Opens the dialog from the menu.
fn open_dialog(editor: &mut Editor) {
    editor.press("Menu");
    editor.press("New project");
    assert!(editor.has(NAME));
}

#[test]
fn an_empty_window_creates_a_project_and_opens_it() {
    let place = Place::new();
    let (directory, catalog) = (place.path("new"), place.path("catalog"));
    let mut editor = place.start(None);
    editor.press("New project...");
    // The first field has the focus.
    editor.write("alpha");
    for (button, path, purpose) in [
        (CHOOSE_DIRECTORY, &directory, DirectoryUse::Project),
        (CHOOSE_CATALOG, &catalog, DirectoryUse::Catalog),
    ] {
        *editor.choice.borrow_mut() = Some(path.clone());
        editor.press(button);
        assert_eq!(editor.directory_use.get(), Some(purpose));
    }
    assert_eq!(
        values(&editor),
        ["alpha", text(&directory), text(&catalog)].map(str::to_owned)
    );
    assert!(!directory.exists());
    editor.press_later("Create");
    let mut titles = Vec::new();
    for _ in 0..5 {
        editor.steps(1);
        for viewport in editor.harness.output().viewport_output.values() {
            titles.extend(
                viewport
                    .commands
                    .iter()
                    .filter_map(|command| match command {
                        ViewportCommand::Title(title) => Some(title.clone()),
                        _ => None,
                    }),
            );
        }
    }
    editor.settle();
    assert_eq!(titles, ["alpha - NodeFlight"]);
    assert_open(&editor, "alpha");
    assert!(!editor.has_part("Created project"));
    for file in [
        "alpha.nfproj",
        "system.nfgraph",
        "alpha.nfhw",
        "variables.nfvars",
    ] {
        assert!(directory.join(file).is_file(), "{file}");
    }
    let copy = |root: &Path| -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        let files = tree(root).into_iter();
        files
            .map(|(path, bytes)| {
                let path = path.strip_prefix(root).expect("path is below the root");
                (path.to_owned(), bytes)
            })
            .collect()
    };
    let (created, source) = (copy(&directory.join("catalog")), copy(&catalog));
    assert!(created == source && !source.is_empty());

    // Another editor finds the project in use, and a later one among the recent projects.
    let mut second = place.start(None);
    assert!(second.has("alpha.nfproj"));
    second.press("alpha.nfproj");
    assert!(second.has("No open project"));
    drop(second);
    drop(editor);
    let mut later = place.start(None);
    later.press("alpha.nfproj");
    later.settle();
    assert_open(&later, "alpha");
}

#[test]
fn unsaved_changes_of_the_open_project_come_first() {
    for answer in ["Cancel", "Discard"] {
        let place = Place::new();
        let directory = place.path("new");
        let mut editor = place.open();
        editor.drag("gen", vec2(-60.0, 40.0));
        open_dialog(&mut editor);
        fill(
            &mut editor,
            "alpha",
            text(&directory),
            text(&place.path("catalog")),
        );
        editor.press("Create");
        assert!(editor.has(UNSAVED) && directory.join("alpha.nfproj").is_file());
        // The user takes the time to decide.
        editor.wait(6.0);
        editor.press(answer);
        editor.settle();
        assert!(!editor.has(UNSAVED));
        if answer == "Cancel" {
            assert!(editor.has("gen") && editor.has_part("Unsaved changes"));
            let path = directory.join("alpha.nfproj");
            assert!(editor.has(&format!("Created project {}", path.display())));
            assert!(path.is_file());
        } else {
            assert_open(&editor, "alpha");
            assert!(!editor.has("gen") && !editor.has_part("Unsaved changes"));
        }
    }
}

#[test]
fn a_refusal_keeps_the_entries_and_writes_nothing() {
    let place = Place::new();
    let (free, catalog) = (place.path("new"), place.path("catalog"));
    let (free, catalog) = (text(&free), text(&catalog));
    let occupied = place.path("occupied");
    fs::create_dir(&occupied).expect("directory is new");
    fs::write(occupied.join("notes.txt"), "mine").expect("directory is writable");
    let occupied = text(&occupied);
    let broken = place.path("broken");
    fs::create_dir(&broken).expect("directory is new");
    let broken = text(&broken);
    let before = tree(place.project.path());

    let mut editor = place.start(None);
    editor.press("New project...");
    for (entries, field, reason) in [
        (
            ["alpha", occupied, catalog],
            DIRECTORY,
            "[output error]: Expected empty directory, found files in ",
        ),
        (
            ["a b", free, catalog],
            NAME,
            "[name error]: Invalid project name a b, expected identifier",
        ),
        (
            ["alpha", free, broken],
            CATALOG,
            "[catalog error]: Invalid catalog",
        ),
        (
            ["alpha", "new", catalog],
            DIRECTORY,
            "[path error]: Invalid project directory new, expected absolute path",
        ),
        (
            ["alpha", free, "catalog"],
            CATALOG,
            "[path error]: Invalid catalog directory catalog, expected absolute path",
        ),
    ] {
        fill(&mut editor, entries[0], entries[1], entries[2]);
        // The reason of the last try is gone.
        assert!(!editor.has_part("error]:"));
        editor.press("Create");
        assert!(editor.has_part(reason), "{reason}");
        let colour = editor.harness.ctx.global_style().visuals.error_fg_color;
        assert_eq!(editor.painted(reason).color, colour);
        assert_eq!(values(&editor), entries.map(str::to_owned));
        assert!(editor.harness.get_by_label(field).is_focused(), "{reason}");
        assert!(tree(place.project.path()) == before, "{reason}");
    }
    // The last refused field has the focus.
    editor.write(catalog);
    assert!(!editor.has_part("error]:"));
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    assert_open(&editor, "alpha");
    assert!(Path::new(free).join("alpha.nfproj").is_file());
}

#[test]
fn a_cancelled_dialog_of_the_system_changes_nothing() {
    let place = Place::new();
    let (free, catalog) = (place.path("new"), place.path("catalog"));
    let entries = ["a b", text(&free), text(&catalog)];
    let mut editor = place.start(None);
    editor.press("New project...");
    fill(&mut editor, entries[0], entries[1], entries[2]);
    editor.press("Create");
    assert!(editor.has_part("[name error]:"));
    for button in [CHOOSE_DIRECTORY, CHOOSE_CATALOG] {
        editor.press(button);
        assert_eq!(values(&editor), entries.map(str::to_owned));
        assert!(editor.has_part("[name error]:"));
    }
    // Another directory makes the reason obsolete.
    let other = place.path("other");
    *editor.choice.borrow_mut() = Some(other.clone());
    editor.press(CHOOSE_DIRECTORY);
    assert_eq!(editor.value(DIRECTORY), text(&other));
    assert!(!editor.has_part("[name error]:"));
}

#[test]
fn escape_and_cancel_create_nothing() {
    let place = Place::new();
    let (free, catalog) = (place.path("new"), place.path("catalog"));
    let before = tree(place.project.path());
    let mut editor = place.open();
    for is_key in [true, false] {
        open_dialog(&mut editor);
        fill(&mut editor, "alpha", text(&free), text(&catalog));
        if is_key {
            editor.key(Modifiers::NONE, Key::Escape);
        } else {
            editor.press("Cancel");
        }
        assert!(!editor.has(NAME) && editor.has("gen"));
        assert!(tree(place.project.path()) == before);
    }
}

#[test]
fn create_needs_every_entry() {
    let place = Place::new();
    let (free, catalog) = (place.path("new"), place.path("catalog"));
    let mut editor = place.start(None);
    editor.press("New project...");
    for (field, text, reason) in [
        (NAME, "alpha", "No name"),
        (DIRECTORY, text(&free), "No directory of the project"),
        (CATALOG, text(&catalog), "No directory of the catalog"),
    ] {
        assert!(!editor.is_enabled("Create"));
        let button = editor.harness.get_by_role_and_label(Role::Button, "Create");
        let position = button.rect().center();
        editor.pointer(position);
        editor.wait(1.0);
        assert!(editor.has(reason), "{reason}");
        // Enter leads to the entry that is missing.
        editor.key(Modifiers::NONE, Key::Enter);
        assert!(editor.harness.get_by_label(field).is_focused(), "{field}");
        editor.write(text);
    }
    assert!(editor.is_enabled("Create") && !free.exists());
}

/// A pasted line has its end, and a long path has several lines.
#[test]
fn a_long_path_is_visible_as_a_whole() {
    let place = Place::new();
    let path = format!("/{}", "directory/".repeat(20));
    let mut editor = place.start(None);
    editor.press("New project...");
    let height = |editor: &Editor| editor.harness.get_by_label(DIRECTORY).rect().height();
    let before = height(&editor);
    editor.click(DIRECTORY);
    editor.paste(&format!("{path}\n"));
    assert_eq!(editor.value(DIRECTORY), path);
    assert!(height(&editor) > 2.0 * before);
    // Neither the field nor the button is wider than the dialog.
    let name = editor.harness.get_by_label(NAME).rect();
    for button in [CHOOSE_DIRECTORY, CHOOSE_CATALOG] {
        let button = editor.harness.get_by_label(button).rect();
        assert!(button.right() <= name.right(), "{button:?} {name:?}");
    }
}
