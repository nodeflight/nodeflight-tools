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

//! Samples of a device in the panel Plot.

#[path = "support/device.rs"]
mod device;
mod support;

use std::thread;
use std::time::Duration;

use eframe::egui::Shape;
use nfcp::simulator::SignalOutput;
use nfgui::{PanelKind, ViewCommand};

use device::Bench;
use support::{Editor, Place};

const LIVE: &str = "Live values";
/// Class of the requests to a monitor, and its operations that start and stop a stream.
const MONITOR: u8 = 3;
const START: u8 = 3;
const STOP: u8 = 4;

const SINE: &str = "gen/add.out";
/// Name of a signal and its value in the list of the plot.
const VALUE: &str = "gen/add.out: 12.3";
const NO_VALUE: &str = "gen/add.out: –";
const NO_SAMPLES: &str = "No samples yet";

const SIGNALS: [(&str, SignalOutput); 2] = [
    (SINE, SignalOutput::Float(|_| 12.34)),
    ("gen/ph.out", SignalOutput::Float(|_| 3.0)),
];

fn view(editor: &mut Editor, command: ViewCommand) {
    let app = editor.harness.state_mut();
    app.view(command).expect("panel changes");
    editor.settle();
}

fn plot(editor: &mut Editor, port: &str) {
    editor.choose(editor.center(port), "Plot signal");
}

/// List with the largest rate of the samples.
const RATE: &str = "Largest rate of samples";

/// Turns the live values on, and waits for one at its wire.
fn show_live(bench: &Bench, editor: &mut Editor) {
    view(editor, ViewCommand::OpenPanel(PanelKind::Device));
    editor.click(LIVE);
    bench.pass_until(editor, |editor| {
        let mut shapes = editor.harness.output().shapes.iter();
        shapes.any(|own| matches!(&own.shape, Shape::Text(text) if text.galley.text() == "12.34"))
    });
}

/// Opens the editor with a device that runs its project and has these monitors.
fn connected(name: &str, place: &Place, monitors: &[u8]) -> (Bench, Editor) {
    let bench = Bench::running(name, place);
    bench.monitor(monitors, &SIGNALS);
    let editor = bench.connected(place);
    (bench, editor)
}

/// Opens the same with a signal in the plot that has samples.
fn plotted(name: &str, place: &Place, monitors: &[u8]) -> (Bench, Editor) {
    let (bench, mut editor) = connected(name, place, monitors);
    plot(&mut editor, "gen: out");
    bench.pass_until(&mut editor, |editor| editor.has_part(VALUE));
    (bench, editor)
}

/// Lets some time of the device and of the window pass.
fn pass(bench: &Bench, editor: &mut Editor) {
    for _ in 0..60 {
        bench.pass(Duration::from_millis(50));
        thread::sleep(Duration::from_millis(2));
        editor.steps(1);
    }
}

/// Returns the operations on monitors since a number of requests.
fn monitor_operations(bench: &Bench, start: usize) -> Vec<u8> {
    let operations = bench.device().operations(start).into_iter();
    let own = operations.filter(|(class, _)| *class == MONITOR);
    own.map(|(_, operation)| operation).collect()
}

/// Lets the device pass on until it has stopped its stream, and checks that none follows.
#[track_caller]
fn assert_stops(bench: &Bench, editor: &mut Editor, start: usize) {
    bench.pass_until(editor, |_| monitor_operations(bench, start).contains(&STOP));
    pass(bench, editor);
    assert_eq!(monitor_operations(bench, start).last(), Some(&STOP));
    let end = bench.device().operations(0).len();
    pass(bench, editor);
    assert!(monitor_operations(bench, end).is_empty());
}

#[test]
fn a_chosen_signal_has_the_samples_of_the_device() {
    let place = Place::new();
    let (bench, mut editor) = plotted("gui_plot_samples", &place, &[16, 16]);
    assert!(!editor.has(NO_SAMPLES));
    // Another signal starts another run, and the first one goes on in it.
    editor.double_click("gen");
    editor.settle();
    plot(&mut editor, "ph: out");
    bench.pass_until(&mut editor, |editor| {
        editor.has_part("gen/ph.out: 3.0") && editor.has_part(VALUE)
    });
}

#[test]
fn a_plot_from_the_last_run_asks_for_nothing_until_it_is_shown() {
    let place = Place::new();
    let (bench, mut editor) = plotted("gui_plot_shown", &place, &[16, 16]);
    // The next run has the same tab in front.
    view(&mut editor, ViewCommand::OpenPanel(PanelKind::Log));
    drop(editor);
    let mut editor = bench.connected(&place);
    let start = bench.device().operations(0).len();
    pass(&bench, &mut editor);
    assert!(monitor_operations(&bench, start).is_empty());
    editor.click("Plot");
    bench.pass_until(&mut editor, |editor| editor.has_part(VALUE));
}

#[test]
fn a_covered_panel_receives_and_a_closed_one_does_not() {
    let place = Place::new();
    let (bench, mut editor) = plotted("gui_plot_closed", &place, &[16, 16]);
    let start = bench.device().operations(0).len();
    view(&mut editor, ViewCommand::OpenPanel(PanelKind::Log));
    pass(&bench, &mut editor);
    assert!(!monitor_operations(&bench, start).contains(&STOP));
    view(&mut editor, ViewCommand::ClosePanel(PanelKind::Plot));
    assert_stops(&bench, &mut editor, start);

    let start = bench.device().operations(0).len();
    view(&mut editor, ViewCommand::OpenPanel(PanelKind::Plot));
    bench.pass_until(&mut editor, |editor| {
        !monitor_operations(&bench, start).is_empty() && editor.has_part(VALUE)
    });
}

#[test]
fn the_last_signal_ends_the_stream() {
    let place = Place::new();
    let (bench, mut editor) = plotted("gui_plot_removed", &place, &[16, 16]);
    let start = bench.device().operations(0).len();
    editor.press(&format!("Remove {SINE}"));
    assert_stops(&bench, &mut editor, start);
}

#[test]
fn the_live_values_go_on_beside_a_plot() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_plot_beside", &place, &[16, 16]);
    show_live(&bench, &mut editor);
    plot(&mut editor, "gen: out");
    bench.pass_until(&mut editor, |editor| editor.has_part(VALUE));
    pass(&bench, &mut editor);
    assert!(!editor.has_part("Live values: "));
}

/// The plot takes the monitor of the live values when the device has one only.
#[test]
fn a_single_monitor_goes_to_the_plot() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_plot_single", &place, &[16]);
    show_live(&bench, &mut editor);
    plot(&mut editor, "gen: out");
    bench.pass_until(&mut editor, |editor| {
        editor.has_part(VALUE) && editor.has_part("Live values: No values: every monitor")
    });
    editor.press(&format!("Remove {SINE}"));
    bench.pass_until(&mut editor, |editor| !editor.has_part("Live values: "));
}

#[test]
fn a_device_without_a_monitor_gives_the_reason() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_plot_none", &place, &[]);
    plot(&mut editor, "gen: out");
    let missing = "[monitor error]: Missing monitor in configuration";
    bench.pass_until(&mut editor, |editor| editor.has_part(missing));
    assert!(editor.has_part(NO_VALUE));
}

#[test]
fn a_refused_signal_leaves_the_others() {
    let place = Place::new();
    let bench = Bench::running("gui_plot_refused", &place);
    bench.monitor(&[16, 16], &SIGNALS[..1]);
    let mut editor = bench.connected(&place);
    editor.double_click("gen");
    editor.settle();
    plot(&mut editor, "ph: out");
    plot(&mut editor, "add: out");
    bench.pass_until(&mut editor, |editor| editor.has_part(VALUE));
    assert!(editor.has_part("gen/ph.out: –"));
}

#[test]
fn samples_come_back_after_a_lost_link_and_after_a_restart() {
    let place = Place::new();
    let (bench, mut editor) = plotted("gui_plot_lost", &place, &[16, 16]);
    bench.device().unplug(Some(0));
    pass(&bench, &mut editor);
    // The samples from before stay.
    assert!(editor.has_part(VALUE));
    bench.device().unplug(None);
    let start = bench.device().operations(0).len();
    bench.pass_until(&mut editor, |_| {
        !monitor_operations(&bench, start).is_empty()
    });

    let mut signals = SIGNALS;
    signals[0].1 = SignalOutput::Float(|_| 56.78);
    bench.monitor(&[16, 16], &signals);
    bench.pass_until(&mut editor, |editor| editor.has_part("gen/add.out: 56.7"));
}

#[test]
fn a_change_of_the_configuration_ends_the_samples() {
    let place = Place::new();
    let (bench, mut editor) = plotted("gui_plot_change", &place, &[16, 16]);
    let start = bench.device().operations(0).len();
    editor.apply(
        r#"[{"op": "rename_block", "in": "system.nfgraph", "name": "gen", "to": "sine_1"}]"#,
    );
    editor.settle();
    assert_stops(&bench, &mut editor, start);
    assert!(editor.has_part("The device has another configuration than the project"));
    editor.undo();
    editor.settle();
    let start = bench.device().operations(0).len();
    bench.pass_until(&mut editor, |_| {
        !monitor_operations(&bench, start).is_empty()
    });
}

#[test]
fn the_visible_samples_become_a_record() {
    let place = Place::new();
    let (_bench, mut editor) = plotted("gui_plot_record", &place, &[16, 16]);
    let path = place.state.path().join("own.nfrec");
    editor.choice.replace(Some(path.clone()));
    editor.press("Save visible samples");
    editor.until(|editor| editor.has("Saved record"));
    assert_eq!(editor.copy_name.borrow().as_deref(), Some("plot.nfrec"));
    assert!(std::fs::metadata(&path).expect("record is there").len() > 0);
}

#[test]
fn a_higher_rate_starts_another_stream() {
    let place = Place::new();
    let bench = Bench::running("gui_plot_rate", &place);
    let simulator = bench.device().simulator();
    simulator.configure(|setup| setup.nominal_period = Some(Duration::from_micros(125)));
    bench.monitor(&[16, 16], &SIGNALS);
    let mut editor = bench.connected(&place);
    plot(&mut editor, "gen: out");
    bench.pass_until(&mut editor, |editor| editor.has("500 of 8000 Hz"));
    editor.pick(RATE, "2000 samples/s");
    bench.pass_until(&mut editor, |editor| editor.has("2000 of 8000 Hz"));
    assert!(editor.has_part(VALUE));
}

/// The chosen rate stays while more signals permit a lower one only.
#[test]
fn more_signals_limit_the_rate() {
    let place = Place::new();
    let bench = Bench::running("gui_plot_limit", &place);
    let simulator = bench.device().simulator();
    simulator.configure(|setup| setup.nominal_period = Some(Duration::from_micros(125)));
    bench.monitor(&[16, 16], &SIGNALS);
    let mut editor = bench.connected(&place);
    plot(&mut editor, "gen: out");
    editor.pick(RATE, "8000 samples/s");
    bench.pass_until(&mut editor, |editor| editor.has("8000 Hz"));
    assert!(!editor.has_part("limited from"));

    editor.double_click("gen");
    editor.settle();
    plot(&mut editor, "ph: out");
    bench.pass_until(&mut editor, |editor| editor.has("4000 of 8000 Hz"));
    assert!(editor.has("limited from 8000"));
    assert_eq!(editor.value(RATE), "4000 samples/s");
    editor.click(RATE);
    assert!(editor.is_enabled("4000 samples/s"));
    assert!(!editor.is_enabled("8000 samples/s"));
    // A click beside an open list only closes it.
    editor.click(RATE);
    editor.settle();

    editor.push("Remove gen/ph.out");
    bench.pass_until(&mut editor, |editor| editor.has("8000 Hz"));
    assert!(!editor.has_part("limited from"));
}

/// The thread gets the end of the stream and the next request for the same signals at once. The
/// samples from between are lost to the window, so the next ones need a run of their own.
#[test]
fn a_panel_that_opens_again_at_once_begins_another_run() {
    let place = Place::new();
    let (bench, mut editor) = plotted("gui_plot_again", &place, &[16, 16]);
    let start = bench.device().operations(0).len();
    // The time of the device stands still, so the thread waits for samples.
    view(&mut editor, ViewCommand::ClosePanel(PanelKind::Plot));
    view(&mut editor, ViewCommand::OpenPanel(PanelKind::Plot));
    assert!(monitor_operations(&bench, start).is_empty());
    bench.pass_until(&mut editor, |_| {
        monitor_operations(&bench, start).contains(&START)
    });
    bench.pass_until(&mut editor, |editor| editor.has("2 runs in 2 files"));
    let operations = monitor_operations(&bench, start);
    assert_eq!(operations.iter().filter(|own| **own == STOP).count(), 1);
}
