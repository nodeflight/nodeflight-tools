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

//! Panel Simulation, with a stand-in for the native firmware.

#![cfg(target_os = "linux")]

#[path = "../../nfsim/tests/common/mod.rs"]
mod programs;
mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use nf_record::BuildId;
use programs::Bench;
use serde_json::{Value, json};
use support::{Editor, Place};
use tempfile::TempDir;

const SCENARIO: &str = "duration 0.02
stimulus u { constant 1; }
stimulus v { constant 1; }
stimulus w { constant 1; }
check \"scaled.out\" { range min=0.0 max=2.5; }
";
const PATH: &str = "scenarios/s.nfscen";
const PASSED: &str = "scenarios/s.nfscen: passed";
const FAILED: &str = "scenarios/s.nfscen: failed";
const ERROR: &str = "scenarios/s.nfscen: error";
const OUTDATED: &str = "Outdated";
const RUNNING: &str = "Running scenarios/s.nfscen";

/// Creates the project, whose stand-in passes the scenario.
fn bench() -> Bench {
    let bench = Bench::new(SCENARIO);
    bench.prepare(|_, _| 1.0, |_| {});
    bench
}

/// Editor whose state directory names the stand-in.
struct Window {
    state: TempDir,
    editor: Editor,
}

/// Opens the project with the panel in front.
fn open(bench: &Bench, firmware: Option<&Path>) -> Window {
    let state = tempfile::tempdir().expect("directory is new");
    if let Some(firmware) = firmware {
        let settings = json!({ "firmware": firmware });
        let path = state.path().join("settings.json");
        fs::write(path, settings.to_string()).expect("file is written");
    }
    let mut editor = Place::start_in(state.path(), Some(&bench.path("project/sim.nfproj")));
    editor.click("Simulation");
    Window { state, editor }
}

fn with_stand_in(bench: &Bench) -> Window {
    open(bench, Some(&bench.path("firmware")))
}

/// Selects the scenario and runs it.
fn run(editor: &mut Editor) {
    editor.wait_for(PATH);
    editor.click(PATH);
    editor.press("Run");
}

/// Waits for a text with `part`.
#[track_caller]
fn wait_part(editor: &mut Editor, part: &str) {
    let end = Instant::now() + Duration::from_secs(20);
    while !editor.has_part(part) {
        assert!(Instant::now() < end, "the window does not show {part}");
        std::thread::sleep(Duration::from_millis(2));
        editor.steps(1);
    }
}

/// Keeps the stand-in running for 10 minutes.
fn hang(bench: &Bench) {
    fs::write(bench.path("records/hang"), "").expect("file is written");
}

/// Returns whether a process of the stand-in of the bench runs.
fn is_firmware_running(bench: &Bench) -> bool {
    let program = bench.path("firmware");
    let processes = fs::read_dir("/proc").expect("processes are listed");
    let mut processes = processes.flatten();
    processes.any(|entry| {
        let running = fs::read_link(entry.path().join("exe"));
        running.is_ok_and(|running| running == program)
    })
}

#[track_caller]
fn wait_for_firmware(bench: &Bench, is_running: bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while is_firmware_running(bench) != is_running {
        assert!(Instant::now() < end, "firmware runs: {}", !is_running);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Returns the files of the project with their contents.
fn files(directory: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(directory).expect("directory is readable") {
        let path = entry.expect("entry is readable").path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            let bytes = fs::read(&path).expect("file is readable");
            found.push((path, bytes));
        }
    }
    found.sort();
    found
}

#[test]
fn a_scenario_passes() {
    let bench = bench();
    let before = files(&bench.path("project"));
    let Window { mut editor, .. } = with_stand_in(&bench);
    assert!(!editor.is_enabled("Run") && !editor.is_enabled("Stop"));
    run(&mut editor);
    editor.wait_for(PASSED);
    assert!(editor.has("1 of 1 check passed, 0.02 s simulated"));
    assert!(editor.has_part("scaled.out: passed, range min=0.0 max=2.5"));
    assert!(editor.has("worst 1.0 at 0 s, bounds 0.0 to 2.5"));
    assert!(!editor.has_part(OUTDATED));
    assert_eq!(files(&bench.path("project")), before);
}

#[test]
fn a_failed_check_has_its_time_and_value() {
    let bench = bench();
    let value = |_: &str, time| if time == 5000 { 2.6 } else { 1.0 };
    bench.prepare(value, |_| {});
    let Window { mut editor, .. } = with_stand_in(&bench);
    run(&mut editor);
    editor.wait_for(FAILED);
    assert!(editor.has("0 of 1 check passed, 0.02 s simulated"));
    assert!(editor.has("first 2.6 at 0.005 s, worst 2.6 at 0.005 s, bounds 0.0 to 2.5"));
}

#[test]
fn an_error_of_the_scenario_has_its_place() {
    let bench = bench();
    let text = bench.read("project/scenarios/s.nfscen");
    let text = text.replace("scaled.out", "missing.out");
    bench.write("project/scenarios/s.nfscen", &text);
    let Window { mut editor, .. } = with_stand_in(&bench);
    run(&mut editor);
    editor.wait_for(ERROR);
    let error = "s.nfscen:8:7: error: [reference error]: Unknown signal missing.out";
    assert!(editor.has(error));
}

#[test]
fn another_build_is_told() {
    let bench = bench();
    bench.prepare(
        |_, _| 1.0,
        |header| header.build_id = BuildId::new(&[1; 20]),
    );
    let Window { mut editor, .. } = with_stand_in(&bench);
    run(&mut editor);
    editor.wait_for(ERROR);
    assert!(editor.has_part("[identity error]: Expected build ID"));
    assert!(editor.has_part("is of another build than the catalog"));
}

#[test]
fn a_stop_ends_the_firmware() {
    let bench = bench();
    hang(&bench);
    let Window { mut editor, .. } = with_stand_in(&bench);
    run(&mut editor);
    editor.wait_for(RUNNING);
    assert!(!editor.is_enabled("Run"));
    wait_for_firmware(&bench, true);
    editor.press("Stop");
    editor.wait_for("scenarios/s.nfscen: stopped");
    assert!(!is_firmware_running(&bench));
    assert!(editor.is_enabled("Run"));
}

#[test]
fn a_firmware_that_does_not_end_reaches_the_limit() {
    let bench = bench();
    hang(&bench);
    let Window { mut editor, .. } = with_stand_in(&bench);
    run(&mut editor);
    editor.wait_for(ERROR);
    assert!(editor.has("[run error]: Firmware not finished within 5 s"));
    assert!(!is_firmware_running(&bench));
}

#[test]
fn the_firmware_ends_with_the_window() {
    let bench = bench();
    hang(&bench);
    let Window { mut editor, .. } = with_stand_in(&bench);
    run(&mut editor);
    wait_for_firmware(&bench, true);
    editor.close();
    editor.steps(3);
    assert!(!is_firmware_running(&bench));
}

/// Changes the project and its scenario, on the screen alone and on the disk.
#[test]
fn the_unsaved_project_runs_and_a_change_outdates_the_result() {
    let bench = bench();
    let Window { mut editor, .. } = with_stand_in(&bench);
    run(&mut editor);
    editor.wait_for(PASSED);
    editor
        .apply(r#"[{"op": "rename_block", "in": "top.nfgraph", "name": "scaled", "to": "times"}]"#);
    editor.settle();
    assert!(editor.has(PASSED) && editor.has_part(OUTDATED));
    // The file on the disk still has the name.
    editor.press("Run");
    editor.wait_for(ERROR);
    assert!(editor.has_part("Unknown signal scaled.out"));
    assert!(!editor.has_part(OUTDATED));

    let text = bench.read("project/scenarios/s.nfscen");
    bench.write(
        "project/scenarios/s.nfscen",
        &text.replace("scaled", "times"),
    );
    editor.press("Search again");
    wait_part(&mut editor, OUTDATED);
}

#[test]
fn a_change_during_the_run_outdates_its_result() {
    let bench = bench();
    hang(&bench);
    let Window { mut editor, .. } = with_stand_in(&bench);
    run(&mut editor);
    wait_for_firmware(&bench, true);
    editor
        .apply(r#"[{"op": "rename_block", "in": "top.nfgraph", "name": "scaled", "to": "times"}]"#);
    editor.press("Stop");
    editor.wait_for("scenarios/s.nfscen: stopped");
    assert!(editor.has_part(OUTDATED));
}

#[test]
fn the_firmware_is_chosen_in_the_settings() {
    let bench = bench();
    let Window { state, mut editor } = open(&bench, None);
    editor.wait_for(PATH);
    editor.click(PATH);
    assert!(!editor.is_enabled("Run"));
    editor.press("Open settings");
    let program = bench.path("firmware");
    editor.choice.replace(Some(program.clone()));
    editor.press("Choose native firmware...");
    editor.wait_for(&program.display().to_string());
    let text = fs::read_to_string(state.path().join("settings.json")).expect("file is there");
    let settings: Value = serde_json::from_str(&text).expect("file has the form");
    assert_eq!(settings["firmware"], json!(program));
    assert!(editor.is_enabled("Run"));
}

#[test]
fn a_program_that_does_not_start_is_an_error() {
    let bench = bench();
    let Window { mut editor, .. } = open(&bench, Some(&bench.path("gone")));
    run(&mut editor);
    editor.wait_for(ERROR);
    assert!(editor.has_part("[io error]: Cannot start"));
}

#[test]
fn ignored_scenarios_have_a_group() {
    const GROUP: &str = "Not in Git";
    const IGNORED: &str = "sim/out/s.nfscen";
    let bench = bench();
    let text = bench.read("project/scenarios/s.nfscen");
    let text = text.replace("\"../", "\"../../");
    fs::create_dir_all(bench.path("project/sim/out")).expect("directory is created");
    bench.write("project/sim/out/s.nfscen", &text);
    let Window { mut editor, .. } = with_stand_in(&bench);
    // An output that no file names is left out.
    editor.wait_for(PATH);
    assert!(!editor.has(GROUP) && !editor.has(IGNORED));

    bench.write("project/.gitignore", "sim/out/\n");
    editor.press("Search again");
    editor.wait_for(GROUP);
    assert!(editor.has(PATH) && !editor.has(IGNORED));
    editor.click(GROUP);
    editor.wait(1.0);
    editor.click(IGNORED);
    editor.press("Run");
    editor.wait_for("sim/out/s.nfscen: passed");
    assert!(!editor.has_part(OUTDATED));

    // The only group is open.
    fs::remove_dir_all(bench.path("project/scenarios")).expect("directory is removed");
    editor.press("Search again");
    editor.steps(3);
    let end = Instant::now() + Duration::from_secs(20);
    while editor.has(PATH) {
        assert!(Instant::now() < end, "the list has the removed scenario");
        std::thread::sleep(Duration::from_millis(2));
        editor.steps(1);
    }
    assert!(editor.has(GROUP) && editor.has(IGNORED));
}

/// Makes the output `scaled.out` an angle, and records `v.out` of another schedule and `u.out`.
fn bench_with_units() -> Bench {
    let bench = Bench::new(&format!("{SCENARIO}record \"v.out\" \"u.out\"\n"));
    let graph = bench.read("project/top.nfgraph");
    let graph = graph.replace(
        "param gain ",
        "param turn type=float quantity=\"angle\" default=1.0\nparam gain ",
    );
    let graph = graph.replace("input a from=\"u.out\"", "input a param=turn");
    bench.write("project/top.nfgraph", &graph);
    bench.prepare(value, |_| {});
    bench
}

fn value(name: &str, _: u64) -> f32 {
    match name {
        "scaled.out" => 1.5,
        "v.out" => 2.25,
        _ => 0.5,
    }
}

const SCALED: &str = "scaled.out: 1.500 rad";
const SOURCE: &str = "Simulation scenarios/s.nfscen";
const CLOSE: &str = "Close simulation";
const NOT_OF_PROJECT: &str = "[plot error]: Missing signal";

const SHOW: &str = "Show in plot";

/// Runs the scenario, and shows its signals.
fn run_in_plot(editor: &mut Editor) {
    run(editor);
    editor.wait_for(PASSED);
    editor.press(SHOW);
}

fn plot(editor: &mut Editor, port: &str) {
    editor.choose(editor.center(port), "Plot signal");
}

/// Clicks on the entry of a signal in the list, and closes the list.
fn tick(editor: &mut Editor, name: &str) {
    editor.press("Signals");
    editor.steps(2);
    let entry = editor.harness.get_by_role_and_label(Role::CheckBox, name);
    let place = entry.rect().center();
    editor.click_at(place);
    editor.key(Modifiers::NONE, Key::Escape);
    editor.steps(2);
}

#[test]
fn the_plot_shows_a_run_with_units() {
    let bench = bench_with_units();
    let Window { mut editor, .. } = with_stand_in(&bench);
    run_in_plot(&mut editor);
    editor.wait_for(SCALED);
    editor.settle();
    assert!(editor.has(PASSED) && editor.has(SOURCE));
    // `v.out` is in the record of another schedule.
    assert!(editor.has_part("u.out: 0.5") && editor.has_part("v.out: 2.25"));
    tick(&mut editor, "scaled.out");
    assert!(!editor.has(SCALED) && editor.has_part("v.out: 2.25"));
    plot(&mut editor, "scaled: out");
    assert!(editor.has(SCALED) && editor.has_part("v.out: 2.25"));
    plot(&mut editor, "w: out");
    assert!(editor.has_part("[plot error]: Missing signal w.out in records of simulation"));

    editor.press(CLOSE);
    editor.steps(2);
    assert!(editor.has_part("No signals to plot") && !editor.has(SOURCE));
    assert!(editor.has(PASSED));
    editor.press(SHOW);
    editor.steps(2);
    assert!(editor.has(SCALED));
}

/// A wire of the project has the signal of a copy of the top graph with probes, and none of a
/// block that has the name only.
#[test]
fn a_scenario_with_probes_has_the_signals_of_the_project() {
    let bench = Bench::new(&format!(
        "graph probed \"probed.nfgraph\"\ntest \"probed\"\n{SCENARIO}record \"other.out\" \"probe.out\"\n"
    ));
    let graph = bench.read("project/top.nfgraph");
    let block = |name: &str, source: &str| {
        format!(
            "block {name} module=mul_f {{\n    at 600 0\n    arg schedule=fast\n    \
             input a from=\"{source}\"\n    input b param=gain\n}}\n"
        )
    };
    let top = graph.clone() + &block("other", "u.out");
    bench.write("project/top.nfgraph", &top);
    let probed = graph + &block("other", "scaled.out") + &block("probe", "u.out");
    bench.write("project/scenarios/probed.nfgraph", &probed);
    bench.prepare(value, |_| {});
    let Window { mut editor, .. } = with_stand_in(&bench);
    run_in_plot(&mut editor);
    editor.wait_for("scaled.out: 1.500");
    editor.settle();
    tick(&mut editor, "scaled.out");
    assert!(!editor.has("scaled.out: 1.500"));
    plot(&mut editor, "scaled: out");
    assert!(editor.has("scaled.out: 1.500"));
    plot(&mut editor, "other: out");
    assert!(editor.has_part("[plot error]: Missing signal other.out in records of simulation"));
}

/// The schedule `slow` takes every fourth run of 1000 Hz, so its first one is due at 3 ms.
#[test]
fn a_divided_schedule_begins_at_its_first_run() {
    let bench = Bench::new(&format!("{SCENARIO}record \"w.out\"\n"));
    bench.prepare(|_, _| 1.0, |_| {});
    let Window { mut editor, .. } = with_stand_in(&bench);
    run_in_plot(&mut editor);
    editor.steps(2);
    tick(&mut editor, "scaled.out");
    assert!(editor.has_part("w.out: 1.0"));
    assert!(editor.has_part("Values at 0.01900 s, last in view"));
}

#[test]
fn a_run_leaves_a_closed_panel_closed() {
    let bench = bench_with_units();
    let Window { mut editor, .. } = with_stand_in(&bench);
    run_in_plot(&mut editor);
    editor.wait_for(SCALED);
    editor.open_panel_menu();
    editor.press("Panel Plot");
    editor.steps(3);
    assert!(!editor.has(CLOSE));
    editor.press("Run");
    editor.wait_for(PASSED);
    editor.settle();
    assert!(!editor.has(CLOSE) && !editor.has("Plot"));
    editor.press(SHOW);
    editor.steps(3);
    assert!(editor.has(SCALED));
}

#[test]
fn a_run_leaves_another_tab_in_front() {
    let bench = bench_with_units();
    let Window { mut editor, .. } = with_stand_in(&bench);
    run_in_plot(&mut editor);
    editor.wait_for(SCALED);
    editor.click("Log");
    assert!(!editor.has(CLOSE));
    editor.press("Run");
    editor.wait_for(PASSED);
    editor.settle();
    assert!(!editor.has(CLOSE));
}

#[test]
fn a_run_leaves_an_open_record() {
    let bench = bench_with_units();
    let Window { mut editor, .. } = with_stand_in(&bench);
    editor.click("Plot");
    let record = bench.path("records/odd.nfrec");
    editor.choice.replace(Some(record));
    editor.press("Open record...");
    wait_part(&mut editor, "Record odd.nfrec");
    run(&mut editor);
    editor.wait_for(PASSED);
    editor.settle();
    assert!(editor.has_part("Record odd.nfrec") && !editor.has(CLOSE));
    editor.press(SHOW);
    editor.steps(2);
    assert!(editor.has(SCALED) && !editor.has_part("Record odd.nfrec"));
}

#[test]
fn the_next_run_keeps_the_choice_of_signals() {
    let bench = bench_with_units();
    let Window { mut editor, .. } = with_stand_in(&bench);
    run_in_plot(&mut editor);
    editor.wait_for(SCALED);
    tick(&mut editor, "u.out");
    assert!(!editor.has_part("u.out: 0.5"));
    let value = |name: &str, time| 2.0 * value(name, time);
    bench.prepare(value, |_| {});
    editor.press("Run");
    editor.wait_for("scaled.out: 3.000 rad");
    assert!(!editor.has_part("u.out: 1.0"));
    assert!(editor.has_part("v.out: 4.5"));
}

/// Values of the run before.
const BEFORE: &str = "scaled.out before: 1.500 rad";

#[test]
fn the_run_before_is_beside_the_present_one() {
    let bench = bench_with_units();
    let Window { mut editor, .. } = with_stand_in(&bench);
    run_in_plot(&mut editor);
    editor.wait_for(SCALED);
    assert!(!editor.has_part(" before: "));
    let twice = |name: &str, time| 2.0 * value(name, time);
    bench.prepare(twice, |_| {});
    editor.press("Run");
    editor.wait_for("scaled.out: 3.000 rad");
    assert!(editor.has(BEFORE) && editor.has_part("v.out before: 2.25"));

    editor.press("Show run before");
    editor.steps(2);
    assert!(!editor.has_part(" before: "));
    editor.press("Show run before");
    editor.steps(2);
    assert!(editor.has(BEFORE));
}

/// An error between two good runs is the ordinary case of somebody who tunes.
#[test]
fn a_run_without_results_keeps_the_run_before() {
    let bench = bench_with_units();
    let Window { mut editor, .. } = with_stand_in(&bench);
    run_in_plot(&mut editor);
    editor.wait_for(SCALED);
    let path = "project/scenarios/s.nfscen";
    let good = bench.read(path);
    bench.write(path, &good.replace("duration", "duratio"));
    editor.press("Run");
    editor.wait_for(ERROR);
    editor.steps(2);
    assert!(!editor.has(SCALED) && !editor.has(CLOSE) && !editor.has(SHOW));

    bench.write(path, &good);
    let twice = |name: &str, time| 2.0 * value(name, time);
    bench.prepare(twice, |_| {});
    editor.press("Run");
    editor.wait_for(FAILED);
    editor.settle();
    editor.press(SHOW);
    editor.steps(2);
    assert!(editor.has("scaled.out: 3.000 rad") && editor.has(BEFORE));
}

#[test]
fn a_run_shows_the_signals_of_the_plot() {
    let bench = bench_with_units();
    let Window { mut editor, .. } = with_stand_in(&bench);
    plot(&mut editor, "v: out");
    editor.click("Simulation");
    run(&mut editor);
    editor.wait_for(PASSED);
    editor.settle();
    // The plot keeps what it has until the user asks for the run.
    editor.click("Plot");
    assert!(editor.has_part("v.out: –") && !editor.has(CLOSE));
    editor.press(SHOW);
    editor.steps(2);
    assert!(editor.has_part("v.out: 2.25"));
    editor.press(CLOSE);
    editor.steps(2);
    assert!(editor.has_part("v.out: –"));

    // The next run leaves the device in the plot as well.
    editor.press("Run");
    editor.wait_for(PASSED);
    editor.settle();
    assert!(editor.has_part("v.out: –") && !editor.has(CLOSE));
    editor.press(SHOW);
    editor.steps(2);
    assert!(editor.has_part("v.out: 2.25"));
}

#[test]
fn a_change_marks_the_curves_and_a_run_without_results_removes_them() {
    let bench = bench_with_units();
    let Window { mut editor, .. } = with_stand_in(&bench);
    run_in_plot(&mut editor);
    editor.wait_for(SCALED);
    editor.settle();
    assert!(!editor.has(OUTDATED));
    editor.apply(r#"[{"op": "rename_block", "in": "top.nfgraph", "name": "w", "to": "other"}]"#);
    editor.settle();
    assert!(editor.has(OUTDATED) && editor.has(SCALED));
    editor.undo();
    editor.settle();

    hang(&bench);
    editor.press("Run");
    editor.wait_for(RUNNING);
    assert!(editor.has(OUTDATED) && editor.has(SCALED));
    editor.press("Stop");
    editor.wait_for("scenarios/s.nfscen: stopped");
    editor.steps(2);
    assert!(!editor.has(SCALED) && !editor.has(CLOSE));
}

#[test]
fn a_scenario_that_is_gone_removes_the_curves() {
    let bench = bench_with_units();
    let Window { mut editor, .. } = with_stand_in(&bench);
    run_in_plot(&mut editor);
    editor.wait_for(SCALED);
    fs::remove_file(bench.path("project/scenarios/s.nfscen")).expect("file is removed");
    editor.press("Run");
    editor.wait_for(ERROR);
    editor.steps(2);
    assert!(!editor.has(SCALED) && !editor.has(CLOSE));
}

/// The environment variables `NF_SIM_FIRMWARE` and `NF_SIM_CATALOG` name a native build and
/// its catalog. The test is skipped without them.
#[test]
fn the_native_firmware_runs_a_scenario() {
    // Button of the signal in the plot. The result of a check has the name of its signal too.
    const CONTROL: &str = "Remove ctrl.u";
    let test = "the_native_firmware_runs_a_scenario";
    let Some(firmware) = programs::named(programs::FIRMWARE, test) else {
        return;
    };
    let Some(catalog) = programs::named("NF_SIM_CATALOG", test) else {
        return;
    };
    let examples = programs::examples(&catalog);
    let project = examples.path().join("examples/loop-sim/loop-sim.nfproj");
    let state = tempfile::tempdir().expect("directory is new");
    let settings = json!({ "firmware": firmware }).to_string();
    fs::write(state.path().join("settings.json"), settings).expect("file is written");
    let mut editor = Place::start_in(state.path(), Some(&project));
    editor.click("Simulation");
    editor.wait_for("scenarios/loop.nfscen");
    editor.click("scenarios/loop.nfscen");
    editor.press("Run");
    editor.wait_for("scenarios/loop.nfscen: passed");
    assert!(editor.has_part("3 of 3 checks passed"));
    editor.settle();
    editor.press(SHOW);
    editor.steps(2);
    assert!(editor.has(CONTROL) && editor.has("Remove y"));
    // The controller is the one of the project, and the block before it has other inputs.
    plot(&mut editor, "err: out");
    assert!(editor.has_part(NOT_OF_PROJECT));
    tick(&mut editor, "ctrl.u");
    assert!(!editor.has(CONTROL));
    plot(&mut editor, "ctrl: u");
    assert!(editor.has(CONTROL));

    // The signal of an output of a subsystem has the name of the block inside.
    editor.click("step.nfscen");
    editor.press("Run");
    editor.wait_for("step.nfscen: passed");
    editor.settle();
    // The block for a record in the graph has the signal of the scenario again.
    assert!(editor.has("Remove plant.out") && !editor.has("Remove plant"));
    tick(&mut editor, "ctrl.u");
    assert!(!editor.has(CONTROL));
    plot(&mut editor, "ctrl: u");
    assert!(editor.has(CONTROL));
}
