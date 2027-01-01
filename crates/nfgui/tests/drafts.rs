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

//! Drafts of scenarios in the panel Simulation, with a stand-in for the native firmware.

#![cfg(target_os = "linux")]

#[path = "../../nfsim/tests/common/mod.rs"]
mod programs;
mod support;

use std::fs::{self, File};
use std::path::Path;

use eframe::egui::{Key, Modifiers};
use nf_record::{Channel, Channels, Header, Name, Sample, Value, Writer};
use programs::Bench;
use serde_json::json;
use support::{Editor, Place};
use tempfile::TempDir;

/// What the draft of `run_of_whole_graph` writes, so that the stand-in has its records.
const SCENARIO: &str = "duration 0.02
stimulus u { constant 1; }
stimulus v { constant 0; }
stimulus w { constant 0; }
record \"scaled.out\" \"u.out\" \"v.out\" \"w.out\"
";
const DRAFT: &str = "Draft of top graph (not saved)";
const COMPLETED: &str = "Draft of top graph: completed";
const NEW: &str = "New scenario";
const QUESTION: &str = "Discard draft of scenario?";

/// Editor with a state directory of its own.
struct Window {
    _state: TempDir,
    editor: Editor,
}

fn open(project: &Path, firmware: Option<&Path>) -> Window {
    let state = tempfile::tempdir().expect("directory is new");
    if let Some(firmware) = firmware {
        let settings = json!({ "firmware": firmware });
        let path = state.path().join("settings.json");
        fs::write(path, settings.to_string()).expect("file is written");
    }
    let mut editor = Place::start_in(state.path(), Some(project));
    editor.click("Simulation");
    Window {
        _state: state,
        editor,
    }
}

fn open_bench(bench: &Bench) -> Window {
    open(
        &bench.path("project/sim.nfproj"),
        Some(&bench.path("firmware")),
    )
}

/// Opens the bench and begins a draft of its top graph.
fn begin(bench: &Bench) -> Window {
    let mut window = open_bench(bench);
    let editor = &mut window.editor;
    editor.wait_for("scenarios/s.nfscen");
    editor.press(NEW);
    editor.wait_for("Curve of u");
    editor.settle();
    window
}

fn is_ready(editor: &mut Editor) -> bool {
    // The look at the project ends in a thread.
    editor.settle();
    editor.is_enabled("Run")
}

/// Gives each input the curve 0.
fn fill(editor: &mut Editor) {
    editor.push("Set others to 0");
    assert!(is_ready(editor));
}

#[test]
fn a_draft_of_the_whole_graph_runs() {
    let bench = Bench::new(SCENARIO);
    let mut window = begin(&bench);
    let editor = &mut window.editor;
    assert!(editor.has(DRAFT));
    assert_eq!(editor.value("Catalog of scenario"), "catalog");
    assert!(!is_ready(editor), "inputs have no curve");
    editor.enter("Duration of scenario", "0.02");
    editor.pick("Curve of u", "constant");
    editor.enter("u value", "1");
    assert!(!is_ready(editor), "two inputs have no curve");
    editor.push("Set others to 0");
    assert_eq!(editor.value("u value"), "1");
    assert_eq!(editor.value("v value"), "0");
    assert!(is_ready(editor));

    bench.prepare(|_, _| 1.0, |_| {});
    let before = bench.names("project/scenarios");
    editor.press("Run");
    editor.wait_for(COMPLETED);
    assert!(editor.has("No checks, 0.02 s simulated"));
    assert!(!editor.has_part("Outdated"));
    assert_eq!(bench.names("project/scenarios"), before);

    editor.enter("u value", "2");
    assert!(editor.has_part("Outdated"));
    editor.enter("u value", "1");
    assert!(!editor.has_part("Outdated"));
}

#[test]
fn a_text_that_is_no_value_stays_and_keeps_the_draft_from_running() {
    let bench = Bench::new(SCENARIO);
    let mut window = begin(&bench);
    let editor = &mut window.editor;
    fill(editor);
    editor.enter("u value", "fast");
    assert_eq!(editor.value("u value"), "fast");
    assert!(!is_ready(editor));
    // Another look at the files keeps it.
    editor.push("Search again");
    assert_eq!(editor.value("u value"), "fast");
    editor.enter("u value", "3");
    assert_eq!(editor.value("u value"), "3");
    assert!(is_ready(editor));
    // Escape leaves the value as it was.
    editor.type_into("u value", "4");
    editor.key(Modifiers::NONE, Key::Escape);
    editor.settle();
    assert_eq!(editor.value("u value"), "3");
}

#[test]
fn a_time_after_the_end_is_an_error() {
    let bench = Bench::new(SCENARIO);
    let mut window = begin(&bench);
    let editor = &mut window.editor;
    fill(editor);
    editor.pick("Curve of u", "step");
    assert!(is_ready(editor));
    editor.enter("u at", "1000");
    assert!(!is_ready(editor));
    assert!(editor.has_part("error]: "));
    editor.enter("u at", "0.1");
    assert!(is_ready(editor));
}

#[test]
fn the_catalog_is_chosen_when_the_scenarios_have_none() {
    let bench = Bench::new(SCENARIO);
    fs::remove_file(bench.path("project/scenarios/s.nfscen")).expect("file is there");
    let mut window = open_bench(&bench);
    let editor = &mut window.editor;
    editor.wait_for("No scenarios in the directory of the project");
    editor.press(NEW);
    editor.settle();
    assert!(editor.has(DRAFT) && !editor.has("Curve of u"));
    assert!(!editor.is_enabled("Run"));
    *editor.choice.borrow_mut() = Some(bench.path("project/catalog"));
    editor.push("Choose catalog...");
    editor.wait_for("Curve of u");
    assert_eq!(editor.value("Catalog of scenario"), "catalog");
}

#[test]
fn the_catalog_is_chosen_among_several() {
    let bench = Bench::new(SCENARIO);
    let text = bench.read("project/scenarios/s.nfscen");
    let other = text.replace("../catalog", "../other");
    bench.write("project/scenarios/t.nfscen", &other);
    programs::copy_directory(&bench.path("project/catalog"), &bench.path("project/other"));
    let mut window = open_bench(&bench);
    let editor = &mut window.editor;
    editor.wait_for("scenarios/t.nfscen");
    editor.press(NEW);
    editor.settle();
    assert!(!editor.has("Curve of u"));
    editor.pick("Catalog of scenario", "other");
    editor.wait_for("Curve of u");
    assert_eq!(editor.value("Catalog of scenario"), "other");
}

#[test]
fn a_draft_with_work_ends_after_a_question() {
    let bench = Bench::new(SCENARIO);
    let mut window = begin(&bench);
    let editor = &mut window.editor;
    // One without work ends at once.
    editor.push("Discard");
    assert!(!editor.has(DRAFT) && !editor.has(QUESTION));
    editor.press(NEW);
    editor.wait_for("Curve of u");
    fill(editor);
    editor.push("Discard");
    assert!(editor.has(QUESTION));
    editor.press("Keep draft");
    assert!(editor.has(DRAFT));
    assert_eq!(editor.value("u value"), "0");
    // Another draft takes its place.
    editor.press(NEW);
    assert!(editor.has(QUESTION));
    editor.press("Discard draft");
    editor.wait_for("Curve of u");
    editor.settle();
    assert!(!editor.has("u value"));
    fill(editor);
    editor.close();
    editor.steps(2);
    assert!(editor.has(QUESTION));
    editor.press("Keep draft");
    assert_eq!(editor.value("u value"), "0");
}

#[test]
fn a_block_that_goes_takes_its_input_along() {
    let bench = Bench::new(SCENARIO);
    let mut window = begin(&bench);
    let editor = &mut window.editor;
    fill(editor);
    // The block for the input of `w` gives the signal its name.
    let graph = bench.read("project/top.nfgraph");
    let graph = graph.replacen("schedule=slow name=w\n}", "schedule=slow name=x\n}", 1);
    bench.write("project/top.nfgraph", &graph);
    editor.signal();
    editor.press("Reload");
    editor.wait_for("Curve of x");
    assert!(!is_ready(editor));
    assert!(editor.has("w: curve without input"));
    editor.push("Remove curve of w");
    assert!(!editor.has("w: curve without input"));
    fill(editor);
}

/// A graph with a schedule port gets its rate from the project.
#[test]
fn a_graph_below_the_top_has_the_rate_of_the_project() {
    let catalog = programs::fixtures().join("sim/catalog");
    let examples = programs::examples(&catalog);
    let project = examples.path().join("examples/loop-sim/loop-sim.nfproj");
    let mut window = open(&project, Some(Path::new("/bin/true")));
    let editor = &mut window.editor;
    editor.wait_for("step.nfscen");
    editor.double_click("ctrl");
    editor.settle();
    editor.press(NEW);
    editor.wait_for("Rate of loop");
    editor.settle();
    assert!(editor.has("Draft of pi (not saved)"));
    assert_eq!(editor.value("Rate of loop"), "1000");
    editor.push("Set others to 0");
    editor.enter("Priority of loop", "4");
    assert!(is_ready(editor));
    editor.enter("Rate of loop", "500");
    assert_eq!(editor.value("Rate of loop"), "500");
    editor.enter("Rate of loop", "");
    assert_eq!(editor.value("Rate of loop"), "1000");
}

/// Writes a record with one sample per millisecond, and these channels in it.
fn write_record(path: &Path, channels: &[(&str, Value)]) {
    let own = channels.iter().map(|(name, value)| Channel {
        name: Name::new(*name).expect("channel has a name"),
        value_type: value.value_type(),
    });
    let header = Header::new(Channels::new(own.collect()).expect("channels are valid"));
    let file = File::create(path).expect("record is created");
    let mut writer = Writer::new(file, &header).expect("record is written");
    for number in 0..20 {
        let sample = Sample {
            number,
            time_us: if number == 0 { 0 } else { 1000 },
            values: channels.iter().map(|(_, value)| *value).collect(),
        };
        writer.write(&sample).expect("sample is written");
    }
    writer.finish().expect("record is written");
}

#[test]
fn an_input_takes_the_values_of_a_record() {
    let playback = "playback \"../flight.nfrec\" channel=\"v\" start=0.005";
    let bench = Bench::new(&SCENARIO.replacen("constant 1", playback, 1));
    let record = bench.path("project/flight.nfrec");
    let float = Value::Float(0.5);
    write_record(
        &record,
        &[("is_on", Value::Bool(true)), ("u", float), ("v", float)],
    );
    write_record(&bench.path("bools.nfrec"), &[("is_on", Value::Bool(true))]);
    let mut window = begin(&bench);
    let editor = &mut window.editor;
    editor.enter("Duration of scenario", "0.02");
    fill(editor);

    // A record without a fitting channel changes nothing, nor does no record.
    *editor.choice.borrow_mut() = Some(bench.path("bools.nfrec"));
    editor.pick("Curve of u", "record");
    editor.wait_for("[type error]: Missing channel for u in record");
    assert_eq!(editor.value("u value"), "0");
    editor.pick("Curve of u", "record");
    assert_eq!(editor.value("u value"), "0");

    *editor.choice.borrow_mut() = Some(record);
    editor.pick("Curve of u", "record");
    editor.wait_for("Record of u");
    // The channel has the name of the input.
    assert_eq!(editor.value("Channel of u"), "u");
    assert!(is_ready(editor));
    editor.click("Channel of u");
    editor.steps(2);
    assert!(!editor.has("is_on"));
    editor.press("v");
    editor.enter("u start", "0.005");
    assert!(is_ready(editor));

    bench.prepare(|_, _| 1.0, |_| {});
    editor.press("Run");
    editor.wait_for(COMPLETED);
}

/// Opens the example with a subsystem.
fn open_loop() -> (TempDir, Window) {
    let examples = programs::examples(&programs::fixtures().join("sim/catalog"));
    let project = examples.path().join("examples/loop-sim/loop-sim.nfproj");
    let mut window = open(&project, Some(Path::new("/bin/true")));
    window.editor.wait_for("step.nfscen");
    (examples, window)
}

#[test]
fn selected_blocks_run_without_the_others() {
    let (_examples, mut window) = open_loop();
    let editor = &mut window.editor;
    editor.select("ctrl");
    editor.select_more(&["plant"]);
    editor.choose(editor.center("plant"), "Simulate");
    editor.wait_for("Curve of err.out");
    editor.settle();
    assert!(editor.has("Runs 2 blocks: ctrl, plant"));
    assert!(!editor.has("Curve of setpoint"));
    editor.push("Set others to 0");
    assert_eq!(editor.value("Rate of loop"), "1000");
    assert!(is_ready(editor));
}

#[test]
fn the_menu_of_a_wire_records_its_signal() {
    const RECORD: &str = "Record in simulation";
    let (_examples, mut window) = open_loop();
    let editor = &mut window.editor;
    editor.choose(editor.center("err: out"), RECORD);
    assert!(editor.has_part("No draft in panel Simulation"));
    editor.press(NEW);
    editor.wait_for("Curve of setpoint");
    editor.settle();
    assert!(editor.has("Recorded signals: 1"));
    editor.choose(editor.center("err: out"), RECORD);
    assert!(editor.has("Recorded signals: 2"));
    // A second time changes nothing.
    editor.choose(editor.center("err: out"), RECORD);
    assert!(editor.has("Recorded signals: 2"));

    // In the subsystem, the signal has the name of its block there.
    editor.double_click("ctrl");
    editor.settle();
    editor.choose(editor.center("p: out"), RECORD);
    assert!(editor.has("Recorded signals: 3") && editor.has("ctrl/p.out"));
    editor.push("Set others to 0");
    assert!(is_ready(editor));
}

#[test]
fn a_saved_draft_is_a_scenario_of_the_project() {
    const SAVE: &str = "Save scenario";
    const SAVE_AS: &str = "Save as scenario...";
    const SAVED: &str = "scenarios/new.nfscen";
    let bench = Bench::new(SCENARIO);
    let mut window = begin(&bench);
    let editor = &mut window.editor;
    assert!(!editor.is_enabled(SAVE_AS) && !editor.has(SAVE));
    editor.enter("Duration of scenario", "0.02");
    fill(editor);

    // The list finds no scenario beside the project.
    *editor.choice.borrow_mut() = Some(bench.path("new.nfscen"));
    editor.push(SAVE_AS);
    editor.wait_for("[path error]: Expected place below directory of project");
    assert!(!bench.path("new.nfscen").exists() && editor.has(DRAFT));

    let path = format!("project/{SAVED}");
    *editor.choice.borrow_mut() = Some(bench.path(&path));
    editor.push(SAVE_AS);
    editor.wait_for(SAVED);
    assert!(editor.has(&format!("Draft of top graph ({SAVED})")));
    let text = bench.read(&path);
    assert!(text.contains("project \"../sim.nfproj\"") && text.contains("catalog \"../catalog\""));

    // A change goes to the same file, unless another program has changed it.
    editor.enter("u value", "3");
    assert!(editor.has(&format!("Draft of top graph ({SAVED}, changed)")));
    editor.push(SAVE);
    assert!(bench.read(&path).contains("constant 3"));
    assert!(editor.has(&format!("Draft of top graph ({SAVED})")));
    let other = format!("// Other\n{}", bench.read(&path));
    bench.write(&path, &other);
    editor.enter("u value", "4");
    editor.push(SAVE);
    assert!(editor.has_part("[conflict error]: Cannot save"));
    assert_eq!(bench.read(&path), other);

    // The saved scenario runs as a file.
    editor.push("Discard");
    editor.press("Discard draft");
    bench.write("project/scenarios/s.nfscen", &other);
    bench.prepare(|_, _| 1.0, |_| {});
    editor.click(SAVED);
    editor.press("Run");
    editor.wait_for(&format!("{SAVED}: completed"));
}
