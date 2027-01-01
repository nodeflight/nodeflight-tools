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

//! Reads of the connected device by AI clients, in the editor without a display.

#[path = "support/ai.rs"]
mod ai;
#[path = "support/device.rs"]
mod device;
mod support;

use std::time::Duration;

use eframe::egui::{Key, Modifiers, ViewportId};
use nfcp::param::Value as DeviceValue;
use serde_json::{Value, json};

use ai::client::Client;
use device::{Bench, PORT, usb};
use support::{Editor, PROJECT, Place};

const TOOLS: [&str; 3] = ["get_device", "get_device_params", "get_device_log"];
const DENIED: &str = "[access error]: Cannot read device, not allowed in editor";
const MISSING: &str = "[device error]: No connected device";
/// What identifies the board and its port: the chip ID of the bench and the texts of [`usb`].
const SECRETS: [&str; 5] = ["a1b2", "b2a1", "maker", "probe-x", "serial-77"];

/// Calls a tool without arguments.
fn ask(editor: &mut Editor, client: &Client, tool: &str) -> Result<String, String> {
    ask_with(editor, client, tool, &json!({}))
}

fn ask_with(
    editor: &mut Editor,
    client: &Client,
    tool: &str,
    arguments: &Value,
) -> Result<String, String> {
    let answer = ai::during(editor, || client.call(tool, arguments));
    let answer = answer.expect("server answers");
    let text = answer.as_ref().unwrap_or_else(|error| error).to_lowercase();
    for secret in SECRETS {
        assert!(!text.contains(secret), "{tool} names {secret}: {text}");
    }
    answer
}

#[track_caller]
fn read(editor: &mut Editor, client: &Client, tool: &str, arguments: &Value) -> Value {
    let text = ask_with(editor, client, tool, arguments).expect("call has an answer");
    serde_json::from_str(&text).expect("answer is JSON")
}

#[track_caller]
fn assert_all(editor: &mut Editor, client: &Client, error: &str) {
    for tool in TOOLS {
        assert_eq!(ask(editor, client, tool), Err(error.to_owned()), "{tool}");
    }
}

/// Opens the editor with a client whose switch for the device is on. No device is connected.
fn shared(name: &str, place: &Place) -> (Bench, Editor, Client) {
    let bench = Bench::running(name, place);
    bench.set_ports(vec![usb(PORT, "Probe-X", "serial-77")]);
    let mut editor = bench.open(place);
    let client = ai::admit(&mut editor, "Read");
    ai::switch_device(&mut editor);
    // The message about the copied configuration can lie over the panels.
    editor.wait(10.0);
    (bench, editor, client)
}

#[test]
fn the_switch_is_off_at_first_and_ends_with_the_access() {
    let (place, other) = (ai::place(), ai::place());
    let bench = Bench::running("client_switch", &place);
    let mut editor = bench.open(&place);
    ai::show(&mut editor);
    assert!(!ai::reads_device(&editor));
    // Without the access, there is nothing to switch.
    editor.click(ai::DEVICE);
    assert!(!ai::reads_device(&editor));
    ai::close(&mut editor);

    // The error does not tell whether there is a device.
    let client = ai::admit(&mut editor, "Edit");
    assert_all(&mut editor, &client, DENIED);
    editor.wait(10.0);
    bench.connect(&mut editor);
    assert_all(&mut editor, &client, DENIED);

    ai::switch_device(&mut editor);
    assert!(editor.has_part("AI client: Edit, device, call just now"));
    assert!(ask(&mut editor, &client, "get_device").is_ok());
    ai::show(&mut editor);
    ai::choose(&mut editor, "Read");
    assert!(ai::reads_device(&editor));
    ai::close(&mut editor);
    assert!(ask(&mut editor, &client, "get_device").is_ok());
    ai::switch_device(&mut editor);
    assert!(!editor.has_part("device, call"));
    assert_all(&mut editor, &client, DENIED);

    // A new token, the end of the access and another project take it back.
    ai::switch_device(&mut editor);
    ai::show(&mut editor);
    editor.press("New token");
    ai::wait_until(&mut editor, |editor| editor.has_part("no call yet"));
    assert!(!ai::reads_device(&editor));
    editor.click(ai::DEVICE);
    assert!(ai::reads_device(&editor));
    ai::choose(&mut editor, "Off");
    assert!(!ai::reads_device(&editor));
    ai::close(&mut editor);
    // The panel of a device has a label with the name of the field for the port.
    editor.press("Disconnect");
    ai::show(&mut editor);
    ai::switch_on(&mut editor, "Read");
    assert!(!ai::reads_device(&editor));
    editor.click(ai::DEVICE);
    ai::close(&mut editor);
    editor.choice.replace(Some(other.path(PROJECT)));
    editor.key(Modifiers::COMMAND, Key::O);
    editor.settle();
    ai::show(&mut editor);
    assert!(!ai::reads_device(&editor));
}

#[test]
fn the_state_follows_the_connection() {
    let place = ai::place();
    let (bench, mut editor, client) = shared("client_state", &place);
    bench.run_schedules();
    let none = ask(&mut editor, &client, "get_device");
    assert_eq!(none, Ok(r#"{"link":"none"}"#.to_owned()));
    for tool in &TOOLS[1..] {
        assert_eq!(ask(&mut editor, &client, tool), Err(MISSING.to_owned()));
    }

    bench.connect(&mut editor);
    bench.pass_until(&mut editor, |editor| editor.has("Device runs this project"));
    let state = read(&mut editor, &client, "get_device", &json!({}));
    assert_eq!(state["link"], "connected", "{state}");
    assert_eq!(state["load"], "complete");
    assert_eq!(state["restarts"], 0);
    assert_eq!(state["project"], "Device runs this project");
    let schedule = &state["schedule"][0];
    assert_eq!(schedule["runs"], 2, "{state}");
    assert_eq!(schedule["period_us"], json!({"last": 2000, "max": 2000}));
    assert_eq!(schedule["execution_us"], json!({"last": 20, "max": 20}));
    let run = state["run"].as_u64().expect("state has a run");

    bench.silence(true);
    bench.pass_until(&mut editor, |editor| editor.has_part("Link to device lost"));
    let lost = read(&mut editor, &client, "get_device", &json!({}));
    assert_eq!(
        (&lost["link"], &lost["run"]),
        (&json!("lost"), &json!(run)),
        "{lost}"
    );
    assert!(lost.get("project").is_none(), "{lost}");
    for tool in &TOOLS[1..] {
        assert_eq!(ask(&mut editor, &client, tool), Err(MISSING.to_owned()));
    }

    bench.silence(false);
    bench.device().restart();
    bench.pass_until(&mut editor, |editor| {
        !editor.has_part("Link to device lost")
    });
    let again = read(&mut editor, &client, "get_device", &json!({}));
    assert_eq!(again["link"], "connected", "{again}");
    assert!(again["run"].as_u64() > Some(run), "{again}");

    // The same board at another connection is not known to be the same.
    let run = again["run"].as_u64();
    editor.press("Disconnect");
    bench.connect(&mut editor);
    let next = read(&mut editor, &client, "get_device", &json!({}));
    assert!(next["run"].as_u64() > run, "{next}");
}

#[test]
fn the_params_have_the_value_of_the_project_where_it_differs() {
    let place = ai::place();
    let (bench, mut editor, client) = shared("client_params", &place);
    bench.connect(&mut editor);
    bench.pass_comparison(&mut editor);
    let all = read(&mut editor, &client, "get_device_params", &json!({}));
    assert_eq!(all["compared"], true, "{all}");
    let params = all["param"].as_array().expect("answer has params");
    assert!(params.iter().all(|param| param.get("project").is_none()));
    assert!(params.len() > 1);

    let simulator = bench.device().simulator();
    simulator.set_parameter("lp/gain", DeviceValue::Float(12.5));
    bench.pass_until(&mut editor, |editor| {
        editor.has("1 value differs from the project")
    });
    let below = read(
        &mut editor,
        &client,
        "get_device_params",
        &json!({"below": "lp"}),
    );
    let params = below["param"].as_array().expect("answer has params");
    let is_below = |param: &Value| {
        param["name"]
            .as_str()
            .is_some_and(|own| own.starts_with("lp/"))
    };
    assert!(params.iter().all(is_below), "{below}");
    let gain = params.iter().find(|param| param["name"] == "lp/gain");
    let gain = gain.expect("device has the param");
    assert_eq!(
        (&gain["type"], &gain["value"]),
        (&json!("float"), &json!(12.5))
    );
    assert!(gain["project"].is_number(), "{gain}");
}

/// Also in a hidden window, whose panels have no frames.
#[test]
fn the_log_is_the_one_of_the_connection() {
    let place = ai::place();
    let (bench, mut editor, client) = shared("client_log", &place);
    bench.connect(&mut editor);
    let log = |text: &str| bench.device().simulator().log("main", text);
    log("old");
    editor.click("Log");
    bench.pass_until(&mut editor, |editor| editor.has_part("main: old"));
    editor.click("Device");
    editor.press("Disconnect");
    bench.connect(&mut editor);
    // The firmware can log anything.
    log("first");
    log("second");
    editor.click("Log");
    bench.pass_until(&mut editor, |editor| editor.has_part("main: second"));

    let input = editor.harness.input_mut();
    let viewport = input.viewports.get_mut(&ViewportId::ROOT);
    viewport.expect("window has a state").minimized = Some(true);
    let answer = read(&mut editor, &client, "get_device_log", &json!({}));
    let lines = answer["line"].as_array().expect("answer has lines");
    assert_eq!(lines.len(), 3, "{answer}");
    assert_eq!(lines[0]["mark"], "Connected");
    assert_eq!(lines[1]["text"], "main: first");
    assert_eq!(lines[2]["text"], "main: second");
    assert_eq!(answer["last"], lines[2]["number"]);

    let after = json!({"after": lines[0]["number"], "count": 1});
    let next = read(&mut editor, &client, "get_device_log", &after);
    assert_eq!(next["line"], json!([lines[1]]));
    assert_eq!(next["last"], lines[2]["number"]);
    let from_old = read(&mut editor, &client, "get_device_log", &json!({"after": 0}));
    assert_eq!(from_old["line"], answer["line"]);
    assert!(from_old["missed"].as_u64() > Some(0), "{from_old}");
}

/// The reads are those of the window, so a client puts no load on the device.
#[test]
fn a_read_sends_nothing_to_the_device() {
    let place = ai::place();
    let (bench, mut editor, client) = shared("client_quiet", &place);
    bench.connect(&mut editor);
    bench.pass_comparison(&mut editor);
    bench.pass(Duration::ZERO);
    editor.wait(0.5);
    std::thread::sleep(Duration::from_millis(50));
    let before = bench.device().operations(0).len();
    for _ in 0..5 {
        for tool in TOOLS {
            assert!(ask(&mut editor, &client, tool).is_ok());
        }
    }
    assert_eq!(bench.device().operations(0).len(), before);
}
