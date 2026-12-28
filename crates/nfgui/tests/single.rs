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

//! One editor per project. The first editor runs here, and the second one is the
//! program, which ends before it needs a display.
#![cfg(unix)]

mod support;

use std::fs;
use std::io::{BufRead as _, BufReader, Read as _};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use eframe::egui::{Key, Modifiers, ViewportCommand, vec2};
use support::{Editor, PROJECT, Place};

const RESTORE: &str = "Restore unsaved changes?";

/// Returns the state directory of the program for `XDG_STATE_HOME`.
fn state(home: &Path) -> PathBuf {
    home.join("nfgui")
}

/// Opens an editor that shares the state directory with the program.
fn first(place: &Place) -> Editor {
    Place::start_in(&state(place.state.path()), Some(&place.path(PROJECT)))
}

/// Starts the program without a display, so that a window of it cannot appear.
fn second(home: &Path, project: &Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_nfgui"))
        .arg(project)
        .env_clear()
        .env("HOME", home)
        .env("XDG_STATE_HOME", home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("program starts")
}

/// Commands that the window got.
type Commands = Vec<ViewportCommand>;

/// Runs an editor until the program ends. Returns the first line of the program.
fn run(editor: &mut Editor, mut child: Child) -> (ExitStatus, String, Commands) {
    let mut commands = Vec::new();
    let status = loop {
        editor.harness.step();
        let output = editor.harness.output().viewport_output.values();
        commands.extend(output.flat_map(|viewport| viewport.commands.clone()));
        if let Some(status) = child.try_wait().expect("program has a state") {
            break status;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    (status, line(&mut child), commands)
}

fn line(child: &mut Child) -> String {
    let mut text = String::new();
    let mut stderr = child.stderr.take().expect("error output is a pipe");
    stderr.read_to_string(&mut text).expect("output is text");
    text.lines().next().unwrap_or_default().to_owned()
}

/// Asserts that the program refuses the project, and that the editor comes up.
fn assert_raises(editor: &mut Editor, home: &Path, project: &Path) {
    let (status, line, commands) = run(editor, second(home, project));
    assert_eq!((status.code(), line.as_str()), (Some(0), ""));
    assert!(commands.contains(&ViewportCommand::Minimized(false)));
    // A message is visible from its second frame on.
    editor.steps(2);
    assert!(editor.has("Project is already open here"));
}

#[test]
fn a_second_start_brings_the_editor_to_the_front() {
    let place = Place::new();
    let mut editor = first(&place);
    assert_raises(&mut editor, place.state.path(), &place.path(PROJECT));
    editor.wait(5.0);
    assert!(!editor.has("Project is already open here"));
}

#[test]
fn a_window_without_the_focus_asks_for_attention() {
    let place = Place::new();
    let mut editor = first(&place);
    editor.harness.input_mut().focused = false;
    let child = second(place.state.path(), &place.path(PROJECT));
    let (status, line, commands) = run(&mut editor, child);
    let process = std::process::id();
    let expected = format!("[project info]: Already open in other editor, process {process}");
    assert_eq!((status.code(), line), (Some(0), expected));
    assert!(commands.contains(&ViewportCommand::Focus));
    let is_attention = |c: &ViewportCommand| matches!(c, ViewportCommand::RequestUserAttention(_));
    assert!(commands.iter().any(is_attention));
    // The user finds the reason when they come to the window.
    assert!(!editor.has("Project is already open here"));
    editor.wait(5.0);
    editor.harness.input_mut().focused = true;
    editor.steps(2);
    assert!(editor.has("Project is already open here"));
}

#[test]
fn an_editor_that_hangs_refuses_the_second_start() {
    let place = Place::new();
    let _editor = first(&place);
    let begin = Instant::now();
    let mut child = second(place.state.path(), &place.path(PROJECT));
    let status = child.wait().expect("program ends");
    let process = std::process::id();
    let expected =
        format!("[project error]: Already open in other editor without answer, process {process}");
    assert_eq!((status.code(), line(&mut child)), (Some(1), expected));
    assert!(begin.elapsed() >= Duration::from_millis(1900));
}

#[test]
fn a_link_leads_to_the_same_project_and_a_copy_does_not() {
    let place = Place::new();
    let mut editor = first(&place);
    let links = tempfile::tempdir().expect("directory is new");
    let (file, directory) = (links.path().join("own.nfproj"), links.path().join("own"));
    symlink(place.path(PROJECT), &file).expect("directory is writable");
    symlink(place.project.path(), &directory).expect("directory is writable");
    for path in [file, directory.join(PROJECT)] {
        assert_raises(&mut editor, place.state.path(), &path);
    }
    let copy = Place::new();
    let state = state(place.state.path());
    assert!(Place::start_in(&state, Some(&copy.path(PROJECT))).has("gen"));
}

#[test]
fn a_long_state_directory_has_a_channel() {
    let place = Place::new();
    let home = place.state.path().join("long".repeat(40));
    let project = place.path(PROJECT);
    let mut editor = Place::start_in(&state(&home), Some(&project));
    assert_raises(&mut editor, &home, &project);
}

#[test]
fn a_project_opens_without_a_state_directory() {
    let place = Place::new();
    // Nobody can create a directory below a file, not even an administrator.
    let state = place.path(PROJECT).join("state");
    let project = place.path(PROJECT);
    let [first, second] = [(); 2].map(|()| Place::start_in(&state, Some(&project)));
    for editor in [first, second] {
        assert!(editor.has("gen") && editor.has_part("[state error]: Cannot write"));
    }
}

/// Chooses a project in the dialog of the system.
fn choose(editor: &mut Editor, project: PathBuf) {
    *editor.choice.borrow_mut() = Some(project);
    editor.key(Modifiers::COMMAND, Key::O);
}

/// Runs two editors until the first one shows a text.
fn run_until(editor: &mut Editor, other: &mut Editor, text: &str) {
    let end = Instant::now() + Duration::from_secs(10);
    while !editor.has_part(text) {
        assert!(Instant::now() < end, "no {text}");
        editor.steps(1);
        other.steps(1);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn an_editor_keeps_its_project_when_another_one_has_the_chosen() {
    let (place, other) = (Place::new(), Place::new());
    let mut holder = place.open();
    let mut editor = place.start(Some(&other.path(PROJECT)));
    editor.drag("gen", vec2(-60.0, 40.0));
    choose(&mut editor, place.path(PROJECT));
    run_until(&mut holder, &mut editor, "Project is already open here");
    editor.settle();
    // No question comes before the answer.
    assert!(!editor.has("Save changes of bench-lib?") && editor.has_part("Unsaved changes"));

    holder.harness.input_mut().focused = false;
    choose(&mut editor, place.path(PROJECT));
    run_until(
        &mut editor,
        &mut holder,
        "Already open in other editor, process",
    );
    assert!(editor.has_part("Unsaved changes"));

    // The own project is still locked.
    let mut third = place.start(None);
    choose(&mut third, other.path(PROJECT));
    run_until(&mut editor, &mut third, "Project is already open here");
    assert!(third.has("No open project"));
}

#[test]
fn another_project_releases_the_first_one() {
    let (place, other) = (Place::new(), Place::new());
    let mut editor = place.open();
    // A project that does not open changes nothing.
    let broken = other.path("not\\portable.nfproj");
    fs::write(&broken, "").expect("directory is writable");
    choose(&mut editor, broken.clone());
    editor.settle();
    assert!(editor.has("gen") && editor.has_part("error]:"));
    let mut second = place.start(None);
    choose(&mut second, place.path(PROJECT));
    run_until(&mut editor, &mut second, "Project is already open here");

    choose(&mut editor, other.path(PROJECT));
    editor.settle();
    choose(&mut second, place.path(PROJECT));
    second.settle();
    assert!(second.has("gen"));
}

#[test]
fn a_question_before_a_project_holds_it() {
    let (place, other) = (Place::new(), Place::new());
    let mut editor = place.open();
    editor.drag("gen", vec2(-60.0, 40.0));
    choose(&mut editor, other.path(PROJECT));
    assert!(editor.has("Save changes of bench-lib?"));
    let mut second = place.start(None);
    choose(&mut second, other.path(PROJECT));
    run_until(&mut editor, &mut second, "Project is already open here");
    assert!(second.has("No open project"));
    editor.press("Cancel");
    choose(&mut second, other.path(PROJECT));
    second.settle();
    assert!(second.has("gen"));
}

/// Directories for the process that the next test kills.
const VICTIM: &str = "NFGUI_TEST_VICTIM";

/// Runs as the process that holds the lock. Without the variable, it does nothing.
#[test]
fn victim() {
    let Some(paths) = std::env::var_os(VICTIM) else {
        return;
    };
    let mut paths = std::env::split_paths(&paths);
    let mut next = || paths.next().expect("variable has two paths");
    let (state, project) = (next(), next());
    let mut editor = Place::start_in(&state, Some(&project));
    editor.drag("sine", vec2(0.0, 60.0));
    editor.wait(3.5);
    println!("\nready");
    std::thread::sleep(Duration::from_secs(60));
}

#[test]
fn a_killed_editor_leaves_its_texts_and_no_lock() {
    let place = Place::new();
    let (state, project) = (place.state.path(), place.path(PROJECT));
    let paths = std::env::join_paths([state, &project]).expect("paths have no colon");
    let mut victim = Command::new(std::env::current_exe().expect("test has a path"))
        .args(["--exact", "victim", "--nocapture"])
        .env(VICTIM, paths)
        .stdout(Stdio::piped())
        .spawn()
        .expect("test starts");
    let output = BufReader::new(victim.stdout.take().expect("output is a pipe"));
    let mut lines = output.lines().map(|line| line.expect("output is text"));
    assert!(lines.any(|line| line == "ready"));
    let files = |suffix: &str| {
        let entries = fs::read_dir(state.join("recovery")).expect("directory is there");
        let paths = entries.map(|entry| entry.expect("entry is readable").path());
        paths
            .filter(|path| path.extension().is_some_and(|own| own == suffix))
            .count()
    };
    let mut early = place.start(None);
    choose(&mut early, project.clone());
    early.settle();
    assert!(early.has("No open project"));
    drop(early);

    // The signal is SIGKILL.
    victim.kill().expect("process is there");
    victim.wait().expect("process ends");
    assert_eq!((files("lock"), files("socket"), files("json")), (1, 1, 1));
    let mut editor = place.open();
    assert!(editor.has(RESTORE));
    editor.press("Restore");
    editor.settle();
    assert!(editor.has_part("Unsaved changes"));
    // The socket is a new one.
    let mut second = place.start(None);
    choose(&mut second, project);
    run_until(&mut editor, &mut second, "Project is already open here");
}
