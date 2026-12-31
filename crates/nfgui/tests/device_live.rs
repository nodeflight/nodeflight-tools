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

//! Present values of a device at the wires of a graph.

#[path = "support/device.rs"]
mod device;
mod support;

use std::thread;
use std::time::Duration;

use eframe::egui::{Event, Rect, Shape, vec2};
use egui_kittest::kittest::Queryable;
use nfcp::simulator::SignalOutput;
use nfgui::{PanelKind, ViewCommand};

use device::Bench;
use support::{Editor, Place};

const LIVE: &str = "Live values";
/// Class of the requests to a monitor, and its operation that stops a stream.
const MONITOR: u8 = 3;
const STOP: u8 = 4;

const SIGNALS: [(&str, SignalOutput); 6] = [
    ("gen/add.out", SignalOutput::Float(|_| 12.34)),
    ("lp/int.out", SignalOutput::Float(|_| -0.5)),
    ("lp/err.out", SignalOutput::Float(|_| 640.0)),
    ("lp/rate.out", SignalOutput::Float(|_| f32::NAN)),
    ("gen/ph.out", SignalOutput::Float(|_| 3.0)),
    (
        "gen/sin.out",
        SignalOutput::Float(|run| run.at.as_secs_f32().sin()),
    ),
];

/// Returns the places of the texts of the last frame that are `text`.
fn places(editor: &Editor, text: &str) -> Vec<Rect> {
    let shapes = editor.harness.output().shapes.iter();
    let places = shapes.filter_map(|clipped| match &clipped.shape {
        Shape::Text(own) if own.galley.text() == text => Some(own.visual_bounding_rect()),
        _ => None,
    });
    places.collect()
}

fn has(editor: &Editor, text: &str) -> bool {
    !places(editor, text).is_empty()
}

fn show_device(editor: &mut Editor) {
    let app = editor.harness.state_mut();
    app.view(ViewCommand::OpenPanel(PanelKind::Device))
        .expect("panel opens");
    editor.settle();
}

/// Opens the editor with a device that runs its project and has these monitors.
fn connected(name: &str, place: &Place, monitors: &[u8]) -> (Bench, Editor) {
    let bench = Bench::running(name, place);
    bench.monitor(monitors, &SIGNALS);
    let mut editor = bench.connected(place);
    show_device(&mut editor);
    (bench, editor)
}

/// Opens the same with the values of the top graph on the window.
fn live(name: &str, place: &Place) -> (Bench, Editor) {
    let (bench, mut editor) = connected(name, place, &[16]);
    editor.click(LIVE);
    bench.pass_until(&mut editor, |editor| has(editor, "12.34"));
    (bench, editor)
}

/// Returns the operations on monitors since a number of requests.
fn monitor_operations(bench: &Bench, start: usize) -> Vec<u8> {
    let operations = bench.device().operations(start).into_iter();
    let own = operations.filter(|(class, _)| *class == MONITOR);
    own.map(|(_, operation)| operation).collect()
}

/// Lets some time of the device pass, and returns whether the window shows a text in one of
/// the frames.
fn appears(bench: &Bench, editor: &mut Editor, text: &str) -> bool {
    (0..60).any(|_| {
        bench.pass(Duration::from_millis(50));
        thread::sleep(Duration::from_millis(2));
        editor.steps(1);
        has(editor, text)
    })
}

/// Returns the places of the switch, of the first line below its section and of the last button
/// of the panel.
fn rows(editor: &Editor) -> [f32; 3] {
    [LIVE, "Target", "Open files"].map(|name| editor.harness.get_by_label(name).rect().top())
}

/// Returns whether the pointer over the text beside the switch shows a text.
fn tells(editor: &mut Editor, beside: &str, text: &str) -> bool {
    let center = editor.center(beside);
    editor.pointer(center);
    editor.wait(1.0);
    editor.has_part(text)
}

#[test]
fn the_switch_shows_one_value_per_output() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_wires_switch", &place, &[16]);
    assert!(!appears(&bench, &mut editor, "12.34"));
    assert!(monitor_operations(&bench, 0).is_empty());

    editor.click(LIVE);
    bench.pass_until(&mut editor, |editor| {
        has(editor, "12.34") && has(editor, "-0.500")
    });
    // Two wires begin at the first one.
    assert_eq!(places(&editor, "12.34").len(), 1);
    assert!(!editor.has_part("Live values: "));

    let start = bench.device().operations(0).len();
    editor.click(LIVE);
    editor.steps(1);
    assert!(!has(&editor, "12.34") && !has(&editor, "-0.500"));
    assert!(!appears(&bench, &mut editor, "12.34"));
    let operations = monitor_operations(&bench, start);
    assert_eq!(operations.last(), Some(&STOP));
    let end = bench.device().operations(0).len();
    assert!(!appears(&bench, &mut editor, "12.34"));
    assert!(monitor_operations(&bench, end).is_empty());
}

#[test]
fn the_menu_has_the_switch() {
    let place = Place::new();
    let mut editor = place.open();
    editor.open_device_menu();
    editor.press(LIVE);
    editor.settle();
    assert!(editor.has_part("Live values: No connected device"));
    // A project keeps nothing of it.
    assert!(!editor.has_part("Unsaved"));
    editor.open_device_menu();
    editor.press(LIVE);
    editor.settle();
    assert!(!editor.has_part("Live values: "));
}

#[test]
fn an_instance_has_its_own_values() {
    let place = Place::new();
    let (bench, mut editor) = live("gui_wires_instance", &place);
    editor.double_click("lp");
    editor.steps(1);
    // The inport carries the same value as the wire above.
    bench.pass_until(&mut editor, |editor| {
        ["12.34", "640.0", "NaN", "-0.500"]
            .iter()
            .all(|text| has(editor, text))
    });
    editor.press("Graph above");
    editor.settle();
    bench.pass_until(&mut editor, |editor| {
        has(editor, "12.34") && !has(editor, "640.0")
    });

    // The value of an angle has the unit of the catalog.
    editor.double_click("gen");
    bench.pass_until(&mut editor, |editor| {
        has(editor, "3.000") && has(editor, "rad")
    });
}

#[test]
fn a_changing_value_moves_nothing() {
    let place = Place::new();
    let (bench, mut editor) = live("gui_wires_width", &place);
    editor.double_click("gen");
    bench.pass_until(&mut editor, |editor| has(editor, "rad"));
    // Filled boxes with a text of the values in them.
    let boxes = |editor: &Editor| {
        let shapes = editor.harness.output().shapes.iter();
        let radius = |own: &eframe::egui::epaint::RectShape| own.corner_radius.nw;
        let shapes = shapes.filter_map(|clipped| match &clipped.shape {
            Shape::Rect(own) if radius(own) == 2 => Some(own.rect),
            _ => None,
        });
        shapes.collect::<Vec<_>>()
    };
    let texts = |editor: &Editor| {
        let shapes = editor.harness.output().shapes.iter();
        let texts = shapes.filter_map(|clipped| match &clipped.shape {
            Shape::Text(own) if own.galley.text().parse::<f32>().is_ok() => {
                Some(own.galley.text().to_owned())
            }
            _ => None,
        });
        texts.collect::<Vec<_>>()
    };
    let (first, before) = (boxes(&editor), texts(&editor));
    assert!(first.len() >= 3, "{first:?}");
    bench.pass_until(&mut editor, |editor| {
        let last = texts(editor);
        last.len() == before.len() && last != before
    });
    assert_eq!(boxes(&editor), first);
}

#[test]
fn an_old_value_goes() {
    let place = Place::new();
    let (bench, mut editor) = live("gui_wires_old", &place);
    bench.pass_comparison(&mut editor);
    let before = rows(&editor);
    // The device sends nothing while its time stands still.
    thread::sleep(Duration::from_millis(2100));
    editor.steps(1);
    assert!(!has(&editor, "12.34"));
    let silent = "Live values: No fresh values from the device";
    assert!(editor.has_part(silent));
    assert!(editor.has("No fresh values from the device"));
    assert_eq!(rows(&editor), before);
    bench.pass_until(&mut editor, |editor| has(editor, "12.34"));
    editor.steps(1);
    assert!(!editor.has_part(silent));
    assert_eq!(rows(&editor), before);
}

#[test]
fn a_restart_leaves_no_value_of_the_run_before() {
    let place = Place::new();
    let (bench, mut editor) = live("gui_wires_restart", &place);
    let mut signals = SIGNALS;
    signals[0].1 = SignalOutput::Float(|_| 56.78);
    bench.monitor(&[16], &signals);
    bench.pass_until(&mut editor, |editor| {
        let has_restarted = editor.has_part("1 restart");
        assert!(!has_restarted || !has(editor, "12.34"));
        has(editor, "56.78") && has_restarted
    });
    assert!(!appears(&bench, &mut editor, "12.34"));
}

#[test]
fn a_lost_link_and_the_end_of_the_connection_end_the_values() {
    let place = Place::new();
    let (bench, mut editor) = live("gui_wires_lost", &place);
    bench.device().unplug(Some(0));
    bench.pass_until(&mut editor, |editor| {
        editor.has_part("Live values: Link to the device lost")
    });
    assert!(!has(&editor, "12.34"));
    bench.device().unplug(None);
    bench.pass_until(&mut editor, |editor| has(editor, "12.34"));

    editor.press("Disconnect");
    editor.steps(1);
    assert!(!has(&editor, "12.34"));
    assert!(editor.has_part("Live values: No connected device"));
}

#[test]
fn another_chip_ends_the_values() {
    let place = Place::new();
    let (bench, mut editor) = live("gui_wires_chip", &place);
    let simulator = bench.device().simulator();
    simulator.configure(|setup| setup.chip_id = vec![9, 9]);
    bench.device().restart();
    bench.pass_until(&mut editor, |editor| {
        editor.has_part("Live values: No connected device")
    });
    assert!(!has(&editor, "12.34"));
}

#[test]
fn a_device_without_a_monitor_gives_the_reason() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_wires_none", &place, &[]);
    bench.pass_comparison(&mut editor);
    let before = rows(&editor);
    editor.click(LIVE);
    editor.steps(1);
    // The reason before the first answer of the device.
    assert!(editor.has_part("Live values: "));
    assert_eq!(rows(&editor), before);
    let missing = "Live values: [monitor error]: Missing monitor in configuration";
    bench.pass_until(&mut editor, |editor| editor.has_part(missing));
    assert_eq!(rows(&editor), before);
}

#[test]
fn a_refused_source_has_its_reason_beside_the_switch() {
    let place = Place::new();
    let bench = Bench::running("gui_wires_refused", &place);
    bench.monitor(&[16], &SIGNALS[..1]);
    let mut editor = bench.connected(&place);
    show_device(&mut editor);
    bench.pass_comparison(&mut editor);
    let before = rows(&editor);
    editor.click(LIVE);
    let count = "1 source without a value";
    bench.pass_until(&mut editor, |editor| {
        has(editor, "12.34") && editor.has(count)
    });
    assert_eq!(rows(&editor), before);
    assert!(tells(&mut editor, count, "No value of lp/int.out: "));
}

/// A change that the configuration does not have keeps the values. Another one ends them.
#[test]
fn a_change_of_the_project_has_values_only_with_the_same_configuration() {
    let place = Place::new();
    let (bench, mut editor) = live("gui_wires_change", &place);
    editor
        .apply(r#"[{"op": "move_block", "in": "system.nfgraph", "name": "gen", "at": [40, 300]}]"#);
    editor.settle();
    bench.pass_until(&mut editor, |editor| has(editor, "12.34"));

    editor.apply(
        r#"[{"op": "rename_block", "in": "system.nfgraph", "name": "gen", "to": "sine_1"}]"#,
    );
    editor.settle();
    let other = "Live values: The device has another configuration than the project";
    bench.pass_until(&mut editor, |editor| editor.has_part(other));
    assert!(!has(&editor, "12.34"));
    editor.undo();
    editor.settle();
    bench.pass_until(&mut editor, |editor| has(editor, "12.34"));
}

#[test]
fn a_small_graph_has_no_values() {
    let place = Place::new();
    let (bench, mut editor) = live("gui_wires_zoom", &place);
    let center = editor.center("gen") + vec2(40.0, 0.0);
    editor.pointer(center);
    editor.harness.event(Event::Zoom(0.2));
    editor.steps(3);
    assert!(!appears(&bench, &mut editor, "12.34"));
    editor.harness.event(Event::Zoom(5.0));
    editor.steps(3);
    bench.pass_until(&mut editor, |editor| has(editor, "12.34"));
}
