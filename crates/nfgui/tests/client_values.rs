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

//! Live values of the connected device for AI clients, in the editor without a display.

#[path = "support/ai.rs"]
mod ai;
#[path = "support/device.rs"]
mod device;
mod support;

use std::cell::Cell;
use std::thread;
use std::time::Duration;

use eframe::egui::{Shape, ViewportId};
use nf_device::connect::Connector;
use nfcp::Clock;
use nfcp::simulator::{Port, SignalOutput};
use nfcp::state::Timing;
use serde_json::{Value, json};

use ai::client::Client;
use device::{Bench, Device, PORT, usb};
use support::{Editor, Place};

const LIVE: &str = "Live values";
/// Text of the window after the comparison with the project.
const SAME: &str = "Device has the values of the project";
/// Text of the window during a read.
const READS: &str = "AI client reads";
/// Class of the requests to a monitor, and its operations that start and stop a stream.
const MONITOR: u8 = 3;
const START: u8 = 3;
const STOP: u8 = 4;

const SIGNALS: [(&str, SignalOutput); 6] = [
    ("gen/add.out", SignalOutput::Float(|_| 12.34)),
    ("lp/int.out", SignalOutput::Float(|_| -0.5)),
    ("lp/err.out", SignalOutput::Float(|_| f32::INFINITY)),
    ("lp/rate.out", SignalOutput::Float(|_| f32::NAN)),
    ("gen/ph.out", SignalOutput::Int(|_| 3)),
    ("gen/sin.out", SignalOutput::NoValue),
];

fn answer(result: Result<String, String>) -> Value {
    serde_json::from_str(&result.expect("read has an answer")).expect("answer is JSON")
}

/// Opens the editor with a device that runs its project and has these monitors, and with a
/// client that can read it.
fn connected(name: &str, place: &Place, monitors: &[u8]) -> (Bench, Editor, Client) {
    let bench = Bench::running(name, place);
    let (editor, client) = admitted(&bench, place, monitors);
    (bench, editor, client)
}

fn admitted(bench: &Bench, place: &Place, monitors: &[u8]) -> (Editor, Client) {
    bench.set_ports(vec![usb(PORT, "Probe", "77")]);
    bench.monitor(monitors, &SIGNALS);
    let mut editor = bench.open(place);
    let client = ai::admit(&mut editor, "Read");
    ai::switch_device(&mut editor);
    editor.wait(10.0);
    bench.connect(&mut editor);
    bench.pass_comparison(&mut editor);
    (editor, client)
}

/// Returns the operations on monitors since a number of requests.
fn monitor_operations(bench: &Bench, start: usize) -> Vec<u8> {
    let operations = bench.device().operations(start).into_iter();
    let own = operations.filter(|(class, _)| *class == MONITOR);
    own.map(|(_, operation)| operation).collect()
}

fn count(bench: &Bench) -> usize {
    bench.device().operations(0).len()
}

/// Reads while the time of the device passes. Does `act` once the stream runs.
#[track_caller]
fn read_with(
    bench: &Bench,
    editor: &mut Editor,
    client: &Client,
    arguments: &Value,
    act: impl FnOnce(&mut Editor),
) -> Result<String, String> {
    let start = count(bench);
    let mut act = Some(act);
    let call = || client.call("get_device_values", arguments);
    let answer = ai::during_with(editor, call, |editor| {
        bench.pass(Duration::from_millis(20));
        if editor.has_part(READS)
            && monitor_operations(bench, start).contains(&START)
            && let Some(act) = act.take()
        {
            act(editor);
        }
    });
    answer.expect("server answers")
}

#[track_caller]
fn read(bench: &Bench, editor: &mut Editor, client: &Client, arguments: &Value) -> Value {
    answer(read_with(bench, editor, client, arguments, |_| {}))
}

/// Lets some time of the device and the window pass.
fn pass(bench: &Bench, editor: &mut Editor) {
    for _ in 0..40 {
        bench.pass(Duration::from_millis(50));
        thread::sleep(Duration::from_millis(2));
        editor.steps(1);
    }
}

/// Checks that the last stream of the device has ended, and that the window tells of no read.
#[track_caller]
fn assert_over(bench: &Bench, editor: &mut Editor, start: usize) {
    pass(bench, editor);
    assert!(!editor.has_part(READS));
    assert_eq!(monitor_operations(bench, start).last(), Some(&STOP));
    let end = count(bench);
    pass(bench, editor);
    assert!(monitor_operations(bench, end).is_empty());
}

/// Reads for 10 s, ends that with an action, and returns the error.
#[track_caller]
fn interrupted(
    bench: &Bench,
    editor: &mut Editor,
    client: &Client,
    act: impl FnOnce(&mut Editor),
) -> String {
    let clock = bench.clock();
    let begin = Cell::new(Duration::ZERO);
    let arguments = json!({"sources": ["gen/add.out"], "seconds": 10});
    let result = read_with(bench, editor, client, &arguments, |editor| {
        act(editor);
        begin.set(clock.now());
    });
    let passed = clock.now().saturating_sub(begin.get());
    assert!(passed < Duration::from_secs(8), "{passed:?}");
    editor.steps(2);
    assert!(!editor.has_part(READS));
    result.expect_err("read has no values")
}

fn has_value(editor: &Editor, text: &str) -> bool {
    let mut shapes = editor.harness.output().shapes.iter();
    shapes.any(|own| matches!(&own.shape, Shape::Text(own) if own.galley.text() == text))
}

#[test]
fn a_read_has_the_samples_of_its_time() {
    let place = ai::place();
    let (bench, mut editor, client) = connected("client_values", &place, &[16]);
    let start = count(&bench);
    let names = [
        "gen/add.out",
        "lp/err.out",
        "gen/sin.out",
        "lp/rate.out",
        "gen/ph.out",
        "@lp/gain",
    ];
    let arguments = json!({"sources": names, "seconds": 0.5, "rate": 20});
    let values = read(&bench, &mut editor, &client, &arguments);
    assert_eq!(values["decimation"], 25, "{values}");
    assert!(values["schedule"].is_string() && values["run"].is_u64());
    let sources = values["source"].as_array().expect("answer has sources");
    let sources: Vec<_> = sources
        .iter()
        .map(|own| (&own["name"], &own["type"]))
        .collect();
    assert_eq!(
        sources,
        [
            (&json!("gen/add.out"), &json!("float")),
            (&json!("lp/err.out"), &json!("float")),
            (&json!("lp/rate.out"), &json!("float")),
            (&json!("gen/ph.out"), &json!("int")),
            (&json!("@lp/gain"), &json!("float")),
        ]
    );
    assert_eq!(values["refused"][0]["name"], "gen/sin.out");
    assert!(values.get("gap").is_none() && values.get("missing").is_none());
    let samples = values["sample"].as_array().expect("answer has samples");
    assert_eq!(samples.len(), 10, "{values}");
    for (index, sample) in samples.iter().enumerate() {
        let time = sample[0].as_f64().expect("row begins with its time");
        assert!((time - 0.05 * index as f64).abs() < 1e-6, "{sample}");
        assert_eq!(sample.as_array().map(Vec::len), Some(6));
        assert_eq!(
            (&sample[1], &sample[2], &sample[3], &sample[4]),
            (&json!(12.34), &json!("inf"), &json!("NaN"), &json!(3))
        );
    }
    assert_over(&bench, &mut editor, start);
}

#[test]
fn a_read_that_cannot_begin_has_its_reason() {
    let place = ai::place();
    let (bench, mut editor, client) = connected("client_values_none", &place, &[4]);
    let error = |editor: &mut Editor, sources: &[&str]| {
        let arguments = json!({"sources": sources});
        read_with(&bench, editor, &client, &arguments, |_| {}).expect_err("read has no values")
    };
    let long = "a".repeat(200);
    let invalid = format!("[argument error]: Invalid source {long}");
    assert_eq!(error(&mut editor, &[&long]), invalid);
    assert_eq!(
        error(&mut editor, &["a.a", "a.b", "a.c", "a.d", "a.e"]),
        "[monitor error]: Missing free monitor with 5 channels"
    );
    let refused = error(&mut editor, &["gen/sin.out"]);
    let text = "[device error]: Missing source with a value: gen/sin.out (";
    assert!(refused.starts_with(text), "{refused}");

    bench.device().simulator().configure(|setup| {
        for schedule in &mut setup.schedules {
            schedule.timing = Timing::NotRun;
        }
    });
    let idle = error(&mut editor, &["gen/add.out"]);
    assert!(idle.starts_with("[schedule error]: "), "{idle}");

    editor.press("Disconnect");
    assert_eq!(
        error(&mut editor, &["gen/add.out"]),
        "[device error]: No connected device"
    );
}

/// Another configuration can have other signals with the same names.
#[test]
fn another_configuration_has_no_values() {
    let place = ai::place();
    let bench = Bench::running("client_values_other", &place);
    bench.monitor(&[16], &SIGNALS);
    let graph = place.read("system.nfgraph");
    let changed = graph.replacen("frequency=1000", "frequency=500", 1);
    assert_ne!(graph, changed);
    std::fs::write(place.path("system.nfgraph"), changed).expect("file is writable");
    let mut editor = bench.open(&place);
    let client = ai::admit(&mut editor, "Read");
    ai::switch_device(&mut editor);
    editor.wait(10.0);
    bench.connect(&mut editor);
    bench.pass_until(&mut editor, |editor| {
        editor.has_part("Device runs another configuration")
    });
    let start = count(&bench);
    let arguments = json!({"sources": ["gen/add.out"]});
    let result = read_with(&bench, &mut editor, &client, &arguments, |_| {});
    let error = "[device error]: Cannot read values: The device has another configuration than \
                 the project";
    assert_eq!(result, Err(error.to_owned()));
    assert!(monitor_operations(&bench, start).is_empty());
}

#[test]
fn each_end_of_the_permission_ends_a_read() {
    let place = ai::place();
    let (bench, mut editor, client) = connected("client_values_switch", &place, &[16]);
    let denied = "[access error]: Cannot read device, not allowed in editor";
    let start = count(&bench);
    let error = interrupted(&bench, &mut editor, &client, ai::switch_device);
    assert_eq!(error, denied);
    assert_over(&bench, &mut editor, start);
    let arguments = json!({"sources": ["gen/add.out"]});
    let again = read_with(&bench, &mut editor, &client, &arguments, |_| {});
    assert_eq!(again, Err(denied.to_owned()));

    ai::switch_device(&mut editor);
    let start = count(&bench);
    let arguments = json!({"sources": ["gen/add.out"], "seconds": 10});
    let begun = Cell::new(false);
    let call = || client.call("get_device_values", &arguments);
    // The server can close the connection before the answer.
    let answer = ai::during_with(&mut editor, call, |editor| {
        bench.pass(Duration::from_millis(20));
        let is_streaming = monitor_operations(&bench, start).contains(&START);
        if is_streaming && editor.has_part(READS) && !begun.replace(true) {
            ai::show(editor);
            ai::choose(editor, "Off");
            ai::close(editor);
        }
    });
    assert!(begun.get() && !matches!(answer, Ok(Ok(_))), "{answer:?}");
    assert_over(&bench, &mut editor, start);
}

#[test]
fn each_end_of_the_run_ends_a_read() {
    let place = ai::place();
    let (bench, mut editor, client) = connected("client_values_run", &place, &[16]);
    // The port of a USB device goes with its restart.
    let error = interrupted(&bench, &mut editor, &client, |_| {
        bench.monitor(&[16], &SIGNALS);
    });
    assert_eq!(error, "[device error]: Read ended, link to device lost");
    bench.pass_until(&mut editor, |editor| {
        editor.has_part("1 restart") && editor.has(SAME)
    });

    let error = interrupted(&bench, &mut editor, &client, |_| {
        bench.device().unplug(Some(0));
    });
    assert_eq!(error, "[device error]: Read ended, link to device lost");
    bench.device().unplug(None);
    bench.pass_until(&mut editor, |editor| {
        editor.has(SAME) && !editor.has_part("Link to device lost")
    });

    let start = count(&bench);
    let error = interrupted(&bench, &mut editor, &client, |editor| {
        editor.press("Disconnect");
    });
    assert_eq!(error, "[device error]: Read ended with connection");
    assert!(!monitor_operations(&bench, start).is_empty());
    // The next connection has every monitor.
    bench.connect(&mut editor);
    bench.pass_comparison(&mut editor);
    let values = read(
        &bench,
        &mut editor,
        &client,
        &json!({"sources": ["gen/add.out"]}),
    );
    assert_eq!(values["sample"].as_array().map(Vec::len), Some(10));
}

#[test]
fn a_restart_on_a_uart_ends_a_read() {
    let place = ai::place();
    let project = device::project("client_values_uart", &place);
    let device = Device::with_port(&project.root.join("catalog"), Port::Uart, true);
    device.hold(&project.built());
    let bench = Bench::new(device);
    let (mut editor, client) = admitted(&bench, &place, &[16]);
    let error = interrupted(&bench, &mut editor, &client, |_| bench.device().restart());
    assert_eq!(error, "[device error]: Read ended by restart of device");
}

#[test]
fn a_plot_of_the_user_comes_first() {
    let place = ai::place();
    let (bench, mut editor, client) = connected("client_values_plot", &place, &[16]);
    let plot = |editor: &mut Editor| editor.choose(editor.center("gen: out"), "Plot signal");
    let error = interrupted(&bench, &mut editor, &client, plot);
    assert_eq!(error, "[device error]: Read ended by plot of user");
    let is_plotted = |editor: &Editor| editor.has_part("gen/add.out: 12.3");
    bench.pass_until(&mut editor, is_plotted);

    // The only monitor stays with the plot.
    let start = count(&bench);
    let arguments = json!({"sources": ["lp/int.out"]});
    let result = read_with(&bench, &mut editor, &client, &arguments, |_| {});
    let error = "[monitor error]: Missing free monitor with 1 channels";
    assert_eq!(result, Err(error.to_owned()));
    assert!(!monitor_operations(&bench, start).contains(&STOP));
    assert!(is_plotted(&editor));
}

#[test]
fn a_plot_and_a_read_use_different_monitors() {
    let place = ai::place();
    let (bench, mut editor, client) = connected("client_values_both", &place, &[16, 16]);
    editor.choose(editor.center("gen: out"), "Plot signal");
    bench.pass_until(&mut editor, |editor| editor.has_part("gen/add.out: 12.3"));
    let values = read(
        &bench,
        &mut editor,
        &client,
        &json!({"sources": ["lp/int.out"]}),
    );
    assert_eq!(values["sample"][0], json!([0.0, -0.5]));
    assert!(editor.has_part("gen/add.out: 12.3") && !editor.has_part("No samples"));
}

/// With one monitor, the live values pause. With another one, they go on there.
#[test]
fn the_live_values_make_room_and_come_back() {
    for (name, monitors) in [
        ("client_values_pause", &[16][..]),
        ("client_values_move", &[16, 4][..]),
    ] {
        let place = ai::place();
        let (bench, mut editor, client) = connected(name, &place, monitors);
        editor.click(LIVE);
        bench.pass_until(&mut editor, |editor| has_value(editor, "12.34"));
        let arguments = json!({
            "sources": ["gen/add.out", "lp/int.out", "lp/err.out", "lp/rate.out", "gen/ph.out"],
            "seconds": 10,
        });
        let texts = Cell::new((false, false));
        let values = read_with(&bench, &mut editor, &client, &arguments, |editor| {
            // Beside the switch and in the corner of the graph.
            let text = "AI client reads 5 values, ";
            let shapes = editor.harness.output().shapes.iter();
            let drawn = shapes.filter(
                |own| matches!(&own.shape, Shape::Text(own) if own.galley.text().contains(text)),
            );
            assert_eq!(drawn.count(), 2, "{}", editor.texts());
            // A value goes when it is 2 s old.
            thread::sleep(Duration::from_millis(2100));
            editor.steps(1);
            let is_gone = !has_value(editor, "12.34");
            let mut is_back = false;
            for _ in 0..50 {
                bench.pass(Duration::from_millis(20));
                thread::sleep(Duration::from_millis(2));
                editor.steps(1);
                is_back |= has_value(editor, "12.34");
            }
            texts.set((is_gone, is_back));
        });
        let values = answer(values);
        assert_eq!(values["sample"].as_array().map(Vec::len), Some(100));
        assert_eq!(texts.get(), (true, monitors.len() > 1), "{name}");
        bench.pass_until(&mut editor, |editor| {
            has_value(editor, "12.34") && !editor.has_part("Live values: ")
        });
        assert!(!editor.has_part(READS));
    }
}

/// The window is hidden, and its thread waits for nothing.
#[test]
fn other_calls_go_on_during_a_read() {
    let place = ai::place();
    let (bench, mut editor, client) = connected("client_values_calls", &place, &[16]);
    let mut other = client.clone();
    ai::during(&mut editor, || other.open()).expect("server answers");
    let input = editor.harness.input_mut();
    let viewport = input.viewports.get_mut(&ViewportId::ROOT);
    viewport.expect("window has a state").minimized = Some(true);

    let start = count(&bench);
    let arguments = json!({"sources": ["gen/add.out"], "seconds": 10});
    let calls = || {
        thread::scope(|scope| {
            let read = scope.spawn(|| client.call("get_device_values", &arguments));
            while !monitor_operations(&bench, start).contains(&START) {
                assert!(!read.is_finished(), "read has no stream");
                thread::sleep(Duration::from_millis(1));
            }
            let second = other.call("get_device_values", &arguments);
            let busy = "[device error]: Cannot read values, other read in progress";
            assert_eq!(second.expect("server answers"), Err(busy.to_owned()));
            for client in [&client, &other] {
                for tool in ["get_project", "get_device", "get_steps"] {
                    let answer = client.call(tool, &json!({}));
                    assert!(answer.expect("server answers").is_ok(), "{tool}");
                }
            }
            let is_running = !read.is_finished();
            (is_running, read.join().expect("call has a result"))
        })
    };
    let (is_running, values) = ai::during_with(&mut editor, calls, |_| {
        bench.pass(Duration::from_millis(20));
    });
    assert!(is_running);
    let values = answer(values.expect("server answers"));
    assert_eq!(values["sample"].as_array().map(Vec::len), Some(100));
}
