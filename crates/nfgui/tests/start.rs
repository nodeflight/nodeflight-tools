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

//! Starts of the program at a graph and a block. The running editor is the one here, and
//! the second start is the program, which ends before it needs a display.
#![cfg(unix)]

mod support;

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use eframe::egui::accesskit::Role;
use eframe::egui::{Event, Key, Modifiers, vec2};
use egui_kittest::kittest::Queryable;
use nfgui::{Destination, Start};
use support::{Editor, PROJECT, Place, TOP};

const LOWPASS: &str = "nf-wave/lowpass1.nfgraph";
const RESTORE: &str = "Restore unsaved changes?";

/// Opens the editor as the program does with the arguments. The state directory is the one
/// that the program uses for `XDG_STATE_HOME`.
fn start(
    place: &Place,
    project: &str,
    graph: &str,
    instance: Option<&str>,
    block: Option<&str>,
) -> Editor {
    let destination = Destination::new(graph, instance, block).expect("names are valid");
    let start = Start {
        project: place.path(project),
        destination: Some(destination),
    };
    Place::start_at(&place.state.path().join("nfgui"), Some(start))
}

fn open(place: &Place) -> Editor {
    let state = place.state.path().join("nfgui");
    Place::start_in(&state, Some(&place.path(PROJECT)))
}

/// Starts the program with the project and more arguments while the editor runs, and asserts
/// that it ends without a message.
#[track_caller]
fn second(editor: &mut Editor, place: &Place, arguments: &[&str]) {
    run_second(editor, place.state.path(), &place.path(PROJECT), arguments);
}

#[track_caller]
fn run_second(editor: &mut Editor, home: &Path, project: &Path, arguments: &[&str]) {
    let output = output_of(editor, home, project, arguments);
    assert_eq!(output, (Some(0), String::new()));
    editor.settle();
}

/// Returns the exit code and the error output of the program. Without a display, a window
/// of it is an error there.
fn output_of(
    editor: &mut Editor,
    home: &Path,
    project: &Path,
    arguments: &[&str],
) -> (Option<i32>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nfgui"))
        .arg(project)
        .args(arguments)
        .env_clear()
        .env("HOME", home)
        .env("XDG_STATE_HOME", home)
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("program starts");
    while child.try_wait().expect("program has a state").is_none() {
        editor.harness.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    let output = child.wait_with_output().expect("program has ended");
    let text = String::from_utf8_lossy(&output.stderr);
    (output.status.code(), text.into_owned())
}

/// Returns whether the inspector shows a block.
fn is_selected(editor: &Editor, block: &str) -> bool {
    let mut fields = editor.harness.query_all_by_label("Name");
    fields.any(|field| field.value().as_deref() == Some(block))
}

/// Returns whether the canvas has the middle of a block.
fn is_in_view(editor: &Editor, block: &str) -> bool {
    let canvas = editor.harness.get_by_role(Role::Canvas).rect();
    canvas.contains(editor.center(block))
}

#[test]
fn a_start_shows_a_block() {
    let place = Place::new();
    let editor = start(&place, PROJECT, TOP, None, Some("lp"));
    assert!(is_selected(&editor, "lp") && is_in_view(&editor, "lp"));
    assert!(!editor.has_part("error]:"));
    assert!(!editor.is_enabled("Undo") && !editor.has_part("Unsaved changes"));

    // The graph of a library has the path of an annotation, or the one in the project.
    for graph in [LOWPASS, "lib/nf-wave/lowpass1.nfgraph"] {
        let place = Place::new();
        let editor = start(&place, PROJECT, graph, None, Some("rate"));
        assert!(editor.has("rate") && is_in_view(&editor, "rate"));
        assert!(editor.has("Close wave/lowpass1"));
        assert!(!editor.has_part("error]:"));
    }
}

#[test]
fn a_jump_behind_other_windows_opens_no_window() {
    let place = Place::new();
    let mut editor = open(&place);
    editor.harness.input_mut().focused = false;
    let home = place.state.path();
    let project = place.path(PROJECT);
    let process = std::process::id();
    let line = format!("[project info]: Already open in other editor, process {process}\n");
    let jump = output_of(
        &mut editor,
        home,
        &project,
        &["--graph", TOP, "--block", "lp"],
    );
    assert_eq!(jump, (Some(0), line.clone()));
    editor.settle();
    assert!(is_selected(&editor, "lp"));

    let (code, text) = output_of(&mut editor, home, &project, &[]);
    let rest = text.strip_prefix(&line).expect("message comes first");
    assert_eq!(code, Some(0));
    assert!(
        rest.starts_with("[gui error]: Cannot open window"),
        "{rest}"
    );
}

#[test]
fn a_start_shows_the_instance_of_an_annotation() {
    let place = Place::new();
    let mut editor = start(&place, PROJECT, LOWPASS, Some("lp"), Some("err"));
    assert!(editor.has("err") && !editor.has_part("error]:"));
    // The way leads back to the top graph.
    assert!(editor.is_enabled("Graph above"));
    // The tab comes back, and the one of the top graph stays where it is.
    editor.click("Graph system");
    assert!(editor.has("gen"));
    let arguments = ["--graph", LOWPASS, "--instance", "lp", "--block", "int"];
    second(&mut editor, &place, &arguments);
    assert!(editor.has("int") && editor.is_enabled("Graph above"));
    editor.click("Graph system");
    assert!(editor.has("gen") && !editor.is_enabled("Graph above"));
}

#[test]
fn what_is_missing_is_named() {
    let unknown = |graph, instance, block, message: &str, shown: &str| {
        let place = Place::new();
        let editor = start(&place, PROJECT, graph, instance, block);
        assert!(editor.has(message), "{message}");
        assert!(editor.has(shown), "{message}: {shown}");
    };
    unknown(
        "none.nfgraph",
        None,
        Some("lp"),
        "[view error]: Unknown graph none.nfgraph",
        "gen",
    );
    unknown(
        LOWPASS,
        None,
        Some("none"),
        "[view error]: Unknown block none in nf-wave/lowpass1.nfgraph",
        "err",
    );
    // `gen` is an instance of another graph.
    for instance in ["none", "gen", "filt"] {
        unknown(
            LOWPASS,
            Some(instance),
            Some("err"),
            &format!("[view error]: Unknown instance {instance} of nf-wave/lowpass1.nfgraph"),
            "err",
        );
    }
}

#[test]
fn a_project_with_errors_says_so() {
    let place = Place::new();
    place.edit(TOP, "block gen graph", "block gen {graph");
    let editor = start(&place, PROJECT, TOP, None, Some("lp"));
    assert!(editor.has("The project has errors"));
    let message = "[view error]: Cannot show system.nfgraph, project has errors";
    assert!(editor.has(message));
}

#[test]
fn a_question_about_recovery_comes_first() {
    for answer in ["Restore", "Discard"] {
        let place = Place::new();
        let mut editor = open(&place);
        editor.drag("sine", vec2(0.0, 60.0));
        editor.wait(3.5);
        // The harness does not end the document, as in a crash.
        drop(editor);
        let mut editor = start(&place, PROJECT, LOWPASS, None, Some("rate"));
        assert!(editor.has(RESTORE) && editor.has("gen") && !editor.has("rate"));
        editor.press(answer);
        editor.settle();
        assert!(editor.has("rate") && !editor.has(RESTORE), "{answer}");
        assert_eq!(editor.has_part("Unsaved changes"), answer == "Restore");
    }
}

#[test]
fn a_second_start_shows_its_block_in_the_running_editor() {
    let place = Place::new();
    let mut editor = open(&place);
    editor.drag("gen", vec2(-60.0, 40.0));
    let before = place.read(TOP);
    second(&mut editor, &place, &["--graph", TOP, "--block", "lp"]);
    assert!(is_selected(&editor, "lp") && is_in_view(&editor, "lp"));
    // A graph that is open and one that is not.
    second(&mut editor, &place, &["--graph", LOWPASS]);
    assert!(editor.has("rate") && !editor.has("gen"));
    second(&mut editor, &place, &["--graph", TOP, "--block", "filt"]);
    assert!(is_selected(&editor, "filt") && !is_selected(&editor, "lp"));
    second(&mut editor, &place, &["--graph", TOP, "--block", "none"]);
    assert!(editor.has("[view error]: Unknown block none in system.nfgraph"));
    // The change is there, as the only step, and no file is written.
    assert!(editor.has_part("Unsaved changes"));
    assert_eq!(place.read(TOP), before);
    editor.press("Undo");
    editor.settle();
    assert!(!editor.is_enabled("Undo") && !editor.has_part("Unsaved changes"));
}

#[test]
fn a_block_outside_of_the_view_comes_into_it() {
    let place = Place::new();
    let mut editor = open(&place);
    let far = editor.center("slow_src");
    editor.pointer(editor.center("filt"));
    editor.harness.event(Event::Zoom(6.0));
    editor.steps(5);
    assert!(editor.center("slow_src").distance(far) > 50.0);
    assert!(!is_in_view(&editor, "slow_src"));
    second(
        &mut editor,
        &place,
        &["--graph", TOP, "--block", "slow_src"],
    );
    assert!(is_selected(&editor, "slow_src") && is_in_view(&editor, "slow_src"));
}

#[test]
fn a_text_in_a_field_is_kept() {
    let place = Place::new();
    let mut editor = open(&place);
    editor.select("sine");
    editor.type_into("Name", "wave");
    second(&mut editor, &place, &["--graph", TOP, "--block", "lp"]);
    assert!(is_selected(&editor, "lp") && editor.has("wave") && !editor.has("sine"));
}

#[test]
fn a_question_of_the_running_editor_comes_first() {
    let place = Place::new();
    let mut editor = open(&place);
    editor.press("New graph");
    assert!(editor.has("Create"));
    second(
        &mut editor,
        &place,
        &["--graph", LOWPASS, "--block", "rate"],
    );
    assert!(editor.has("Create") && editor.has("gen") && !editor.has("rate"));
    editor.press("Cancel");
    editor.settle();
    assert!(editor.has("rate"));
}

/// The project behind the question about unsaved changes gets the request, not the open one.
#[test]
fn a_project_that_waits_for_an_answer_keeps_the_request() {
    let (place, other) = (Place::new(), Place::new());
    let mut editor = open(&place);
    editor.drag("gen", vec2(-60.0, 40.0));
    *editor.choice.borrow_mut() = Some(other.path(PROJECT));
    editor.key(Modifiers::COMMAND, Key::O);
    assert!(editor.has("Save changes of bench-lib?"));
    let arguments = ["--graph", LOWPASS, "--block", "rate"];
    let project = other.path(PROJECT);
    run_second(&mut editor, place.state.path(), &project, &arguments);
    assert!(editor.has("Save changes of bench-lib?") && !editor.has("rate"));
    editor.press("Discard");
    editor.settle();
    assert!(editor.has("rate") && !editor.has_part("Unsaved changes"));
}

#[test]
fn a_block_without_a_graph_opens_no_window() {
    let run = |arguments: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_nfgui"))
            .args(arguments)
            .env_clear()
            .output();
        let output = output.expect("nfgui runs");
        assert!(output.stdout.is_empty());
        let text = String::from_utf8(output.stderr).expect("output is text");
        (output.status.code(), text)
    };
    for (arguments, expected) in [
        (
            &["a.nfproj", "--block", "lp"][..],
            "Missing argument `--graph <FILE>`",
        ),
        (
            &["a.nfproj", "--graph", "/a.nfgraph"],
            "Invalid value `/a.nfgraph` of `--graph <FILE>`, expected project path",
        ),
    ] {
        let expected = format!("[usage error]: {expected}\n");
        assert_eq!(run(arguments), (Some(2), expected));
    }
}
