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

//! Records in the panel Plot.

#[path = "support/device.rs"]
mod device;
mod support;

use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use nf_record::{Channel, Channels, Digest, Header, Name, Sample, Type, Value, Writer};
use nfcp::simulator::SignalOutput;

use device::Bench;
use support::{Editor, Place};

const SINE: &str = "gen/add.out";
const PHASE: &str = "gen/ph.out";
const OPEN: &str = "Open record...";
const CLOSE: &str = "Close record";
const NO_UNITS: &str = "No units, other configuration";
/// Class of the requests to a monitor, and its operation that stops a stream.
const MONITOR: u8 = 3;
const STOP: u8 = 4;

/// Returns a record of 100 samples with the value 7.5, or true, in each channel.
fn record(digest: Option<[u8; 32]>, channels: &[(&str, Type)]) -> Vec<u8> {
    let own = channels.iter().map(|(name, value_type)| Channel {
        name: Name::new(*name).expect("name is valid"),
        value_type: *value_type,
    });
    let own = Channels::new(own.collect()).expect("channels are valid");
    let mut header = Header::new(own);
    header.config_digest = digest.and_then(Digest::new);
    let mut writer = Writer::new(Vec::new(), &header).expect("header is written");
    for number in 0..100 {
        let values = channels.iter().map(|(_, value_type)| match value_type {
            Type::Float => Value::Float(7.5),
            Type::Int => Value::Int(7),
            Type::Bool => Value::Bool(true),
        });
        let sample = Sample {
            number,
            time_us: if number == 0 { 0 } else { 1000 },
            values: values.collect(),
        };
        writer.write(&sample).expect("sample is written");
    }
    writer.finish().expect("record is flushed")
}

/// Returns the digest of the configuration of the project.
fn digest(name: &str, place: &Place) -> [u8; 32] {
    let manifest = device::project(name, place).read("build/main.nfman");
    let line = manifest
        .lines()
        .find_map(|line| line.trim().strip_prefix("config-digest "));
    let text = line.expect("manifest has a digest").trim_matches('"');
    let text = text.strip_prefix("sha256:");
    let text = text.expect("digest names its kind");
    let digest = nf_core::digest::Digest::parse(text).expect("digest is valid");
    *digest.as_bytes()
}

fn write(place: &Place, bytes: &[u8]) -> PathBuf {
    let path = place.state.path().join("flight.nfrec");
    fs::write(&path, bytes).expect("file is written");
    path
}

/// Opens a file in the panel, and waits for a text about it.
#[track_caller]
fn show(editor: &mut Editor, path: PathBuf, text: &str) {
    editor.choice.replace(Some(path));
    editor.press(OPEN);
    editor.until(|editor| editor.has_part(text));
}

/// Opens an editor with the panel in front.
fn open(place: &Place) -> Editor {
    let mut editor = place.open();
    editor.settle();
    editor.click("Plot");
    editor
}

fn plot(editor: &mut Editor, port: &str) {
    editor.choose(editor.center(port), "Plot signal");
}

/// Clicks on the entry of a channel in the open list.
fn tick(editor: &mut Editor, name: &str) {
    let entry = editor.harness.get_by_role_and_label(Role::CheckBox, name);
    let place = entry.rect().center();
    editor.click_at(place);
}

#[test]
fn a_record_of_the_project_has_its_units() {
    let place = Place::new();
    let own = digest("gui_record_units", &place);
    let channels = [(SINE, Type::Float), (PHASE, Type::Float), ("x", Type::Bool)];
    let mut editor = open(&place);
    show(
        &mut editor,
        write(&place, &record(Some(own), &channels)),
        "Record flight.nfrec",
    );
    editor.settle();
    assert!(editor.has("gen/ph.out: 7.500 rad") && editor.has("Row 3, bool"));
    assert!(editor.has("x: true") && !editor.has_part(NO_UNITS));

    // A signal that comes back has its unit too.
    editor.press("Signals");
    editor.steps(2);
    tick(&mut editor, PHASE);
    editor.steps(2);
    assert!(!editor.has_part(", rad"));
    tick(&mut editor, PHASE);
    editor.steps(2);
    editor.key(eframe::egui::Modifiers::NONE, eframe::egui::Key::Escape);
    assert!(editor.has("gen/ph.out: 7.500 rad"));

    // Another configuration has other units, and an undo brings the old ones back.
    let rename =
        r#"[{"op": "rename_block", "in": "system.nfgraph", "name": "gen", "to": "sine_1"}]"#;
    editor.apply(rename);
    editor.settle();
    editor.steps(2);
    assert!(editor.has_part("gen/ph.out: 7.5") && !editor.has_part(", rad"));
    assert!(editor.has_part(NO_UNITS));
    editor.undo();
    editor.settle();
    editor.steps(2);
    assert!(editor.has("gen/ph.out: 7.500 rad") && !editor.has_part(NO_UNITS));
}

#[test]
fn a_record_of_another_configuration_has_no_units() {
    let place = Place::new();
    for digest in [None, Some([1; 32])] {
        let mut editor = open(&place);
        show(
            &mut editor,
            write(&place, &record(digest, &[(PHASE, Type::Float)])),
            NO_UNITS,
        );
        assert!(editor.has_part("gen/ph.out: 7.5") && editor.has("Row 1"));
    }
}

/// A channel with the name of a signal but another type gets no unit of it.
#[test]
fn a_channel_of_another_type_stays_as_it_is() {
    let place = Place::new();
    let own = digest("gui_record_type", &place);
    let mut editor = open(&place);
    show(
        &mut editor,
        write(&place, &record(Some(own), &[(PHASE, Type::Bool)])),
        "Record flight",
    );
    editor.settle();
    assert!(editor.has("gen/ph.out: true") && editor.has("Row 1, bool"));
}

#[test]
fn the_signals_of_a_record_are_not_those_of_the_project() {
    let place = Place::new();
    let mut editor = open(&place);
    plot(&mut editor, "gen: out");
    let names: Vec<_> = (0..20).map(|index| format!("c{index}")).collect();
    let mut channels: Vec<_> = names
        .iter()
        .map(|name| (name.as_str(), Type::Float))
        .collect();
    // The list shows its first entries without scrolling.
    channels.insert(0, (SINE, Type::Float));
    show(
        &mut editor,
        write(&place, &record(None, &channels)),
        "Record flight",
    );
    // The signal of the plot is in the record.
    assert!(editor.has_part("gen/add.out: 7.5") && !editor.has_part("c0: 7.5"));
    editor.click("Signals");
    editor.steps(2);
    tick(&mut editor, "c3");
    editor.steps(2);
    tick(&mut editor, SINE);
    editor.steps(2);
    assert!(editor.has_part("c3: 7.5") && !editor.has_part("gen/add.out: 7.5"));
    editor.key(eframe::egui::Modifiers::NONE, eframe::egui::Key::Escape);
    editor.press("Remove c3");

    editor.press(CLOSE);
    editor.steps(2);
    assert!(editor.has("gen/add.out: –") && !editor.has(CLOSE));
    drop(editor);
    let editor = open(&place);
    assert!(editor.has("gen/add.out: –"));
}

#[test]
fn a_wire_adds_a_signal_that_the_record_has() {
    let place = Place::new();
    let mut editor = open(&place);
    let channels: Vec<_> = (0..16).map(|index| format!("c{index}")).collect();
    let mut channels: Vec<_> = channels
        .iter()
        .map(|name| (name.as_str(), Type::Float))
        .collect();
    channels.push((SINE, Type::Float));
    show(
        &mut editor,
        write(&place, &record(None, &channels)),
        "Record flight",
    );
    plot(&mut editor, "gen: out");
    assert!(editor.has_part("[limit error]: Too many signals, limit 16"));
    editor.press("Remove c0");
    plot(&mut editor, "gen: out");
    assert!(editor.has_part("gen/add.out: 7.5"));

    show(
        &mut editor,
        write(&place, &record(None, &channels[1..2])),
        "Record flight",
    );
    editor.until(|editor| !editor.has_part("gen/add.out: 7.5"));
    plot(&mut editor, "gen: out");
    assert!(editor.has_part("[plot error]: Missing signal gen/add.out in open record"));
}

#[test]
fn a_file_with_a_fault_has_a_reason() {
    let place = Place::new();
    let bytes = record(None, &[(SINE, Type::Float)]);
    let mut editor = open(&place);
    let cut = write(&place, &bytes[..bytes.len() - 3]);
    show(&mut editor, cut, "[format error]: Truncated last sample");
    assert!(editor.has_part("gen/add.out: 7.5"));

    // The number of the last sample does not follow.
    let mut damaged = bytes.clone();
    let last = damaged.len() - 12;
    damaged[last + 3] = 0;
    show(
        &mut editor,
        write(&place, &damaged),
        "Invalid sample number 0 after 98",
    );
    assert!(editor.has_part("gen/add.out: 7.5"));

    // The open record stays when another one cannot be read.
    show(
        &mut editor,
        write(&place, b"text"),
        "[format error]: Invalid magic, byte 0",
    );
    assert!(editor.has_part("gen/add.out: 7.5"));
    show(
        &mut editor,
        place.path("missing.nfrec"),
        "[io error]: Cannot read record",
    );
    show(
        &mut editor,
        write(&place, &bytes[..20]),
        "[format error]: Truncated header",
    );
    editor.press(CLOSE);
    editor.steps(2);
    assert!(!editor.has_part("error]") && editor.has_part("No signals to plot"));
}

#[test]
fn an_open_record_ends_the_samples_of_the_device() {
    let place = Place::new();
    let bench = Bench::running("gui_record_device", &place);
    bench.monitor(&[16, 16], &[(SINE, SignalOutput::Float(|_| 12.34))]);
    let mut editor = bench.connected(&place);
    plot(&mut editor, "gen: out");
    bench.pass_until(&mut editor, |editor| editor.has_part("gen/add.out: 12.3"));

    // The record that the editor writes is one of the project.
    let path = place.state.path().join("own.nfrec");
    editor.choice.replace(Some(path.clone()));
    editor.press("Save visible samples");
    bench.pass_until(&mut editor, |editor| editor.has("Saved record"));

    let operations = |start| -> Vec<u8> {
        let all = bench.device().operations(start).into_iter();
        let own = all.filter(|(class, _)| *class == MONITOR);
        own.map(|(_, operation)| operation).collect()
    };
    let start = bench.device().operations(0).len();
    editor.choice.replace(Some(path));
    editor.press(OPEN);
    bench.pass_until(&mut editor, |editor| {
        editor.has_part("Record own.nfrec in place of device") && operations(start).contains(&STOP)
    });
    let end = bench.device().operations(0).len();
    for _ in 0..40 {
        bench.pass(Duration::from_millis(50));
        thread::sleep(Duration::from_millis(2));
        editor.steps(1);
    }
    assert!(operations(end).is_empty());
    assert!(editor.has_part("gen/add.out: 12.3") && !editor.has_part(NO_UNITS));

    bench.monitor(&[16, 16], &[(SINE, SignalOutput::Float(|_| 56.78))]);
    editor.press(CLOSE);
    bench.pass_until(&mut editor, |editor| editor.has_part("gen/add.out: 56.7"));
}
