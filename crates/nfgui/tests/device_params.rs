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

//! Values of the params of a device beside those of the project.

#[path = "support/ai.rs"]
mod ai;
#[path = "support/device.rs"]
mod device;
mod support;

use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::{Key, Modifiers, Pos2, ViewportId, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use nfcp::param::Value;
use nfcp::simulator::{Fault, Trigger};
use nfgui::{PanelKind, ViewCommand};

use ai::Client;
use device::{Bench, PORT, usb};
use support::{Editor, Place, TOP};

const VARIABLES: &str = "variables.nfvars";
/// Field of the panel Variables for the value of a param on the device, and in the project.
const DEVICE_GAIN: &str = "Device variable lp/gain";
const GAIN: &str = "Variable lp/gain";
const KEEP_GAIN: &str = "Keep variable lp/gain in project";
const REVERT_GAIN: &str = "Revert variable lp/gain on device";
/// Request that sets a param, by its class and operation.
const SET: (u8, u8) = (5, 3);

/// Opens the editor with a device that runs its project, and the panel Variables.
fn connected(name: &str, place: &Place) -> (Bench, Editor) {
    let bench = Bench::running(name, place);
    let mut editor = bench.connected(place);
    // The panel has every column in view.
    editor.harness.set_size(vec2(1900.0, 900.0));
    show(&mut editor, PanelKind::Variables);
    bench.pass_until(&mut editor, |editor| editor.has(DEVICE_GAIN));
    (bench, editor)
}

fn show(editor: &mut Editor, panel: PanelKind) {
    let app = editor.harness.state_mut();
    app.view(ViewCommand::OpenPanel(panel))
        .expect("panel opens");
    editor.settle();
}

/// Runs another program on the device until it keeps its session. The device has one session
/// and one line, and the thread of the editor can begin its own session at any time.
fn run_elsewhere(bench: &Bench, arguments: &[&str]) -> String {
    let mut runs = 0;
    loop {
        let output = bench.device().run(arguments);
        runs += 1;
        let is_taken = ["[session error]", "[timeout error]"];
        let is_taken = is_taken.iter().any(|code| output.err.starts_with(code));
        if runs == 20 || !is_taken {
            return output.expect(0).out;
        }
    }
}

/// Returns the value that the device has. The session of the editor goes on.
fn on_device(bench: &Bench, name: &str) -> String {
    match bench.device().simulator().parameter(name) {
        Some(Value::Float(value)) => format!("{value:?}"),
        other => panic!("{name} is no number: {other:?}"),
    }
}

/// Sets a value as another program does, in a session of its own. The editor can lose its link
/// by it, and has no field of the device until it has a new session.
fn set_elsewhere(bench: &Bench, assignment: &str) {
    run_elsewhere(bench, &["vars", "set", assignment]);
}

/// Sets a value over a second link of the device. The session of the editor goes on, so that
/// its fields and buttons stay.
fn set_beside(bench: &Bench, name: &str, value: f32) {
    let simulator = bench.device().simulator();
    simulator.set_parameter(name, Value::Float(value));
}

/// Returns whether a field is on the window with a value.
fn shows(editor: &Editor, field: &str, value: &str) -> bool {
    editor.has(field) && editor.value(field) == value
}

/// Returns the number of requests of an operation that the device has executed.
fn executed(bench: &Bench, (class, op): (u8, u8)) -> usize {
    let requests = bench.device().simulator().requests();
    let is_own = |packet: &[u8]| packet[0] >> 2 == class && packet[1] == op;
    let own = requests
        .iter()
        .filter(|own| own.executed && is_own(&own.packet));
    own.count()
}

/// Ends the entry of a value of the device with Enter.
fn send(editor: &mut Editor, field: &str, text: &str) {
    editor.type_into(field, text);
    editor.key(Modifiers::NONE, Key::Enter);
    editor.steps(2);
}

/// Gives up a refused text of the gain.
fn give_up(editor: &mut Editor) {
    // The panel can still scroll to the reason.
    editor.settle();
    editor.reveal(DEVICE_GAIN);
    editor.click(DEVICE_GAIN);
    editor.key(Modifiers::NONE, Key::Escape);
    editor.settle();
}

/// Returns whether a change of the gain was refused: with the reason at its field, or with a
/// message while there is no field.
fn is_refused(editor: &Editor, reason: &str) -> bool {
    let has_field = editor.has(DEVICE_GAIN);
    has_field && editor.has_part("error]: ") && editor.has_part(reason)
        || editor.has_part("Not applied: Set value of lp/gain on device")
}

/// Returns whether a button is there and can be clicked. It cannot just after a change of the
/// values by another program.
fn can_click(editor: &Editor, button: &str) -> bool {
    editor.has(button) && editor.is_enabled(button)
}

fn has_status(editor: &Editor, text: &str) -> bool {
    let text = format!("nodeflight-stm32f746xg: {text}");
    let mut found = editor
        .harness
        .query_all_by_role_and_label(Role::Button, &text);
    found.next().is_some()
}

#[test]
fn a_value_goes_to_the_device_and_changes_no_file() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_set", &place);
    let file = place.read(VARIABLES);
    assert_eq!(editor.value(DEVICE_GAIN), "10.0");

    // Nothing goes while the user types, and Escape gives the text up.
    editor.type_into(DEVICE_GAIN, "12.5");
    editor.wait(1.0);
    editor.key(Modifiers::NONE, Key::Escape);
    editor.settle();
    assert_eq!(editor.value(DEVICE_GAIN), "10.0");
    assert_eq!(executed(&bench, SET), 0);

    send(&mut editor, DEVICE_GAIN, "12.5");
    bench.pass_until(&mut editor, |editor| shows(editor, DEVICE_GAIN, "12.5"));
    assert_eq!(executed(&bench, SET), 1);
    assert_eq!(editor.value(GAIN), "10.0");
    assert!(!editor.is_enabled("Undo") && !editor.has_part("Unsaved"));
    assert_eq!(place.read(VARIABLES), file);
    bench.pass_until(&mut editor, |editor| has_status(editor, "1 value differs"));

    // The same value in another spelling is no change.
    send(&mut editor, DEVICE_GAIN, "12.50");
    editor.settle();
    assert_eq!(executed(&bench, SET), 1);

    // The value of the project never goes to the device by itself.
    editor.enter(GAIN, "11.0");
    bench.pass_until(&mut editor, |editor| has_status(editor, "1 value differs"));
    editor.save();
    editor.undo();
    editor.settle();
    assert_eq!(executed(&bench, SET), 1);
    assert_eq!(on_device(&bench, "lp/gain"), "12.5");
}

#[test]
fn a_save_does_not_send_a_text_for_the_device() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_save", &place);
    editor.type_into(DEVICE_GAIN, "12.5");
    editor.save();
    editor.settle();
    assert_eq!(executed(&bench, SET), 0);
    assert_eq!(editor.value(DEVICE_GAIN), "12.5");
    // The panel goes with the text.
    show(&mut editor, PanelKind::Inspector);
    editor.settle();
    assert_eq!(executed(&bench, SET), 0);
    if !editor.has(DEVICE_GAIN) {
        assert!(editor.has_part("[device error]: Change of value not confirmed"));
    }
}

#[test]
fn an_invalid_value_is_refused_at_its_field() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_range", &place);
    send(&mut editor, DEVICE_GAIN, "600");
    editor.settle();
    assert!(editor.has_part("[range error]"), "{}", editor.texts());
    assert_eq!(editor.value(DEVICE_GAIN), "600");
    assert_eq!(executed(&bench, SET), 0);
}

#[test]
fn a_kept_value_is_one_step_that_undo_takes_back_from_the_project_alone() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_keep", &place);
    send(&mut editor, DEVICE_GAIN, "12.5");
    bench.pass_until(&mut editor, |editor| editor.has(KEEP_GAIN));
    set_elsewhere(&bench, "gen/amp=0.5");
    show(&mut editor, PanelKind::Device);
    bench.pass_until(&mut editor, |editor| {
        editor.has("2 values differ from the project")
            && can_click(editor, "Keep all values in project")
    });

    let writes = executed(&bench, SET);
    editor.push("Keep all values in project");
    bench.pass_until(&mut editor, |editor| {
        editor.has("Device has the values of the project")
    });
    show(&mut editor, PanelKind::Variables);
    assert_eq!(editor.value(GAIN), "12.5");
    assert_eq!(editor.value("Variable gen/amp"), "0.5");

    editor.undo();
    bench.pass_until(&mut editor, |editor| has_status(editor, "2 values differ"));
    assert_eq!(editor.value(GAIN), "10.0");
    assert_eq!(editor.value("Variable gen/amp"), "1.0");
    assert!(!editor.is_enabled("Undo"), "both were one step");
    editor.redo();
    bench.pass_until(&mut editor, |editor| has_status(editor, "same values"));
    assert_eq!(executed(&bench, SET), writes);
    assert_eq!(on_device(&bench, "lp/gain"), "12.5");
}

#[test]
fn a_reverted_value_changes_the_device_alone() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_revert", &place);
    send(&mut editor, DEVICE_GAIN, "12.5");
    bench.pass_until(&mut editor, |editor| editor.has(REVERT_GAIN));
    editor.push(REVERT_GAIN);
    bench.pass_until(&mut editor, |editor| shows(editor, DEVICE_GAIN, "10.0"));
    bench.pass_until(&mut editor, |editor| has_status(editor, "runs the project"));
    assert!(!editor.is_enabled("Undo"));
    assert_eq!(on_device(&bench, "lp/gain"), "10.0");
}

#[test]
fn a_change_since_the_display_refuses_every_action() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_changed", &place);
    let changed = "[device error]: Value on device changed since display";

    // The text belongs to the value from before its first character.
    editor.type_into(DEVICE_GAIN, "20");
    set_beside(&bench, "lp/gain", 12.0);
    bench.pass_until(&mut editor, |editor| has_status(editor, "1 value differs"));
    editor.key(Modifiers::NONE, Key::Enter);
    bench.pass_until(&mut editor, |editor| editor.has(changed));
    assert_eq!(on_device(&bench, "lp/gain"), "12.0");
    give_up(&mut editor);
    bench.pass_until(&mut editor, |editor| shows(editor, DEVICE_GAIN, "12.0"));

    // The window does not know of the other change yet.
    let start = executed(&bench, SET);
    for button in [KEEP_GAIN, REVERT_GAIN] {
        let new = if button == KEEP_GAIN { 13.0 } else { 14.0 };
        let value = format!("{new:?}");
        let value = value.as_str();
        // The buttons stay dimmed while the pointer is at the last click.
        editor.pointer(Pos2::ZERO);
        bench.pass_until(&mut editor, |editor| can_click(editor, button));
        editor.reveal(button);
        set_beside(&bench, "lp/gain", new);
        editor.click(button);
        let refused = "[device error]: Not confirmed";
        bench.pass_until(&mut editor, |editor| {
            editor.has_part(refused) || editor.value(DEVICE_GAIN) == value
        });
        bench.pass_until(&mut editor, |editor| shows(editor, DEVICE_GAIN, value));
        assert_eq!(editor.value(GAIN), "10.0");
        assert_eq!(on_device(&bench, "lp/gain"), value);
    }
    assert_eq!(executed(&bench, SET), start);
    assert!(!editor.is_enabled("Undo"));
}

/// The user can have meant the value that was there before a change by another program.
#[test]
fn a_foreign_change_holds_the_actions_for_a_moment() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_hold", &place);
    set_elsewhere(&bench, "lp/gain=12");
    bench.pass_until(&mut editor, |editor| can_click(editor, KEEP_GAIN));
    // The panel Device has the buttons of the row and those for all values.
    const OTHERS: [&str; 2] = ["Keep lp/gain in project", "Revert lp/gain on device"];
    for name in OTHERS {
        assert!(can_click(&editor, name), "{name}");
    }

    let mut last = "12.0".to_owned();
    for (button, new) in [(KEEP_GAIN, 13.0), (REVERT_GAIN, 14.0)] {
        editor.reveal(button);
        let place = editor.harness.get_by_label(button).rect().center();
        set_beside(&bench, "lp/gain", new);
        let new = format!("{new:?}");
        let writes = executed(&bench, SET);
        bench.pass_until(&mut editor, |editor| editor.value(DEVICE_GAIN) != last);
        assert_eq!(editor.value(DEVICE_GAIN), new);
        for name in [KEEP_GAIN, REVERT_GAIN].iter().chain(&OTHERS) {
            assert!(!editor.is_enabled(name), "{name}");
        }
        // An entry has the value from its begin, so the field goes on.
        assert!(editor.is_enabled_field(DEVICE_GAIN));
        editor.pointer(place);
        editor.button(place, true, Modifiers::NONE);
        editor.button(place, false, Modifiers::NONE);
        editor.steps(3);
        assert!(!editor.is_enabled(button), "the hold goes on");
        // The window wakes by itself for its end.
        let output = editor.harness.output();
        let delay = output.viewport_output[&ViewportId::ROOT].repaint_delay;
        assert!(delay <= Duration::from_millis(500), "{delay:?}");
        bench.pass(Duration::from_secs(1));
        editor.wait(0.6);
        assert_eq!(executed(&bench, SET), writes);
        assert_eq!(editor.value(GAIN), "10.0");
        assert_eq!(editor.value(DEVICE_GAIN), new);
        assert!(can_click(&editor, button), "the hold has ended");
        last = new;
        if button == REVERT_GAIN {
            editor.click(button);
            bench.pass_until(&mut editor, |editor| shows(editor, DEVICE_GAIN, "10.0"));
            assert_eq!(on_device(&bench, "lp/gain"), "10.0");
        }
    }

    // The click after the hold takes the new value.
    editor.pointer(Pos2::ZERO);
    set_elsewhere(&bench, "lp/gain=15");
    bench.pass_until(&mut editor, |editor| can_click(editor, KEEP_GAIN));
    editor.push(KEEP_GAIN);
    bench.pass_until(&mut editor, |editor| shows(editor, GAIN, "15.0"));
}

/// The actions have another effect after a write of the window too.
#[test]
fn an_own_change_holds_the_actions_for_a_moment() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_own_hold", &place);
    send(&mut editor, DEVICE_GAIN, "12.5");
    bench.pass_until(&mut editor, |editor| editor.has(KEEP_GAIN));
    assert!(!editor.is_enabled(KEEP_GAIN) && !editor.is_enabled(REVERT_GAIN));
    bench.pass_until(&mut editor, |editor| can_click(editor, KEEP_GAIN));
    assert!(editor.is_enabled(REVERT_GAIN));
}

/// Lets the device have other values of two params, and changes one of them again before the
/// window knows of it.
fn with_late_change(name: &str, place: &Place, button: &str) -> (Bench, Editor) {
    let (bench, mut editor) = connected(name, place);
    set_elsewhere(&bench, "lp/gain=12");
    set_elsewhere(&bench, "gen/amp=0.5");
    show(&mut editor, PanelKind::Device);
    bench.pass_until(&mut editor, |editor| {
        editor.has("2 values differ from the project") && can_click(editor, button)
    });
    editor.reveal(button);
    // The thread of the editor could tell the window of the change before the click.
    bench.silence(true);
    set_beside(&bench, "lp/gain", 13.0);
    editor.steps(2);
    assert!(editor.has("12.0 1/s"), "{}", editor.texts());
    editor.click(button);
    bench.silence(false);
    bench.pass_until(&mut editor, |editor| {
        editor.has_part("[device error]: Value on device changed since display")
    });
    (bench, editor)
}

#[test]
fn one_changed_value_keeps_none_in_the_project() {
    let place = Place::new();
    let button = "Keep all values in project";
    let (bench, mut editor) = with_late_change("gui_params_keep_none", &place, button);
    bench.pass_until(&mut editor, |editor| {
        !editor.has_part("12.0 1/s") && editor.has("13.0 1/s")
    });
    show(&mut editor, PanelKind::Variables);
    assert_eq!(editor.value(GAIN), "10.0");
    assert_eq!(editor.value("Variable gen/amp"), "1.0");
    assert!(!editor.is_enabled("Undo"));
}

#[test]
fn one_changed_value_leaves_the_others_to_be_reverted() {
    let place = Place::new();
    let button = "Revert all values on device";
    let (bench, mut editor) = with_late_change("gui_params_revert_rest", &place, button);
    bench.pass_until(&mut editor, |editor| {
        editor.has("1 value differs from the project")
    });
    assert!(editor.has_part("Not reverted: lp/gain"));
    assert!(!editor.has_part("Not reverted: gen/amp"));
    assert_eq!(on_device(&bench, "lp/gain"), "13.0");
    assert_eq!(on_device(&bench, "gen/amp"), "1.0");
    assert!(!editor.is_enabled("Undo"));
}

/// Opens the editor with a client that edits, and a device that has other values of `lp/gain`
/// and `rate`. Both have a row in the panel Device, and one of `gen/amp` comes above them.
fn with_two_rows(name: &str) -> (Place, Bench, Editor, Client) {
    let place = with_rate();
    let bench = Bench::running(name, &place);
    let mut editor = bench.open(&place);
    let client = ai::admit(&mut editor, "Edit");
    // The message about the copied configuration can lie over the panels.
    editor.wait(10.0);
    bench.connect(&mut editor);
    editor.harness.set_size(vec2(1900.0, 900.0));
    show(&mut editor, PanelKind::Variables);
    show(&mut editor, PanelKind::Device);
    set_elsewhere(&bench, "lp/gain=12");
    set_elsewhere(&bench, "rate=100");
    bench.pass_until(&mut editor, |editor| {
        editor.has("2 values differ from the project") && can_click(editor, "Keep rate in project")
    });
    (place, bench, editor, client)
}

/// Runs single frames until the panel Device has a number of rows. Returns whether the actions
/// can be used in the first of these frames.
#[track_caller]
fn first_frame(editor: &mut Editor, count: usize) -> bool {
    let end = Instant::now() + Duration::from_secs(20);
    let title = format!("{count} value");
    while !editor.has_part(&title) {
        assert!(Instant::now() < end, "{}", editor.texts());
        thread::sleep(Duration::from_millis(1));
        editor.steps(1);
    }
    let names = ["Keep lp/gain in project", "Revert lp/gain on device"];
    let [keep, revert] = names.map(|name| editor.is_enabled(name));
    assert_eq!(keep, revert);
    keep
}

/// Clicks where a button was before the rows have moved. Another one is there now, and the
/// click has no effect.
#[track_caller]
fn click_before_notice(bench: &Bench, editor: &mut Editor, aim: Pos2, present: &str) {
    let rect = editor.harness.get_by_label(present).rect();
    assert!(rect.contains(aim), "{present} is at {rect:?}, not {aim:?}");
    let writes = executed(bench, SET);
    let before = kept(editor);
    editor.pointer(aim);
    editor.button(aim, true, Modifiers::NONE);
    editor.button(aim, false, Modifiers::NONE);
    bench.pass(Duration::from_secs(1));
    editor.wait(0.6);
    assert!(editor.is_enabled(present), "the hold has ended");
    editor.settle();
    assert_eq!(executed(bench, SET), writes);
    assert_eq!(kept(editor), before);
}

/// Returns the values of the project.
fn kept(editor: &Editor) -> [String; 3] {
    ["gen/amp", "lp/gain", "rate"].map(|name| editor.value(&format!("Variable {name}")))
}

/// The rows move at the end of the check, which is some time after the edit.
#[test]
fn an_edit_that_moves_the_rows_holds_the_actions() {
    let (_place, bench, mut editor, _client) = with_two_rows("gui_params_rows");
    let revert = editor.center("Revert lp/gain on device");
    editor.type_into("Variable gen/amp", "2");
    editor.harness.key_press(Key::Enter);
    assert!(!first_frame(&mut editor, 3));
    click_before_notice(&bench, &mut editor, revert, "Revert gen/amp on device");

    for (aimed, present, count) in [
        ("Keep lp/gain in project", "Keep rate in project", 2),
        ("Keep rate in project", "Keep lp/gain in project", 3),
    ] {
        let aim = editor.center(aimed);
        let shift = if count == 3 {
            Modifiers::SHIFT
        } else {
            Modifiers::NONE
        };
        let keys = Modifiers::COMMAND | shift;
        editor.harness.key_press_modifiers(keys, Key::Z);
        assert!(!first_frame(&mut editor, count));
        click_before_notice(&bench, &mut editor, aim, present);
    }
    assert_eq!(on_device(&bench, "gen/amp"), "1.0");
    assert_eq!(on_device(&bench, "lp/gain"), "12.0");
}

/// The rows move at the end of the check, when the hold after the edit of a client can be over.
#[test]
fn an_edit_of_a_client_holds_the_actions_from_the_end_of_its_check() {
    let (_place, bench, mut editor, client) = with_two_rows("gui_params_rows_client");
    let aim = editor.center("Revert lp/gain on device");
    let files = [VARIABLES, TOP, "lib/nf-wave/sine_gen.nfgraph"];
    let batch = r#"[{"op": "set_value", "name": "gen/amp", "value": 2.0}]"#;
    ai::during(&mut editor, || {
        let edit = ai::batch(&client, &files, batch);
        client.json("apply_commands", &edit)
    });
    // The hold after the edit is over in the second one of these frames.
    let end = Instant::now() + Duration::from_secs(20);
    while !editor.has("3 values differ from the project") {
        assert!(Instant::now() < end, "{}", editor.texts());
        let time = editor.harness.ctx.input(|input| input.time);
        editor.harness.input_mut().time = Some(time + 0.6);
        editor.steps(1);
    }
    editor.harness.input_mut().time = None;
    assert!(!first_frame(&mut editor, 3));
    click_before_notice(&bench, &mut editor, aim, "Revert gen/amp on device");
}

/// The next row can come under the pointer, which a double click would reach.
#[test]
fn an_own_action_that_moves_the_rows_holds_the_others() {
    for (action, name) in [
        ("Keep rate in project", "keep"),
        ("Revert rate on device", "revert"),
    ] {
        let (_place, bench, mut editor, _client) = with_two_rows(&format!("gui_params_own_{name}"));
        editor.click(action);
        bench.pass(Duration::from_secs(2));
        assert!(!first_frame(&mut editor, 1), "{action}");
        editor.wait(0.6);
        assert!(first_frame(&mut editor, 1), "{action}");
    }
}

#[test]
fn a_release_on_a_row_that_has_moved_does_nothing() {
    let (_place, bench, mut editor, _client) = with_two_rows("gui_params_release");
    editor.type_into("Variable gen/amp", "2");
    // The focus leaves the field, which has an undo of its own.
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    editor.undo();
    editor.settle();
    assert!(editor.has("2 values differ from the project"));
    for (aimed, present, count) in [
        ("Revert lp/gain on device", "Revert gen/amp on device", 3),
        ("Keep lp/gain in project", "Keep rate in project", 2),
    ] {
        editor.wait(0.6);
        let aim = editor.center(aimed);
        editor.pointer(aim);
        editor.button(aim, true, Modifiers::NONE);
        let writes = executed(&bench, SET);
        let shift = if count == 3 {
            Modifiers::SHIFT
        } else {
            Modifiers::NONE
        };
        let keys = Modifiers::COMMAND | shift;
        editor.harness.key_press_modifiers(keys, Key::Z);
        assert!(
            !first_frame(&mut editor, count),
            "{aimed}\n{}",
            editor.texts()
        );
        let before = kept(&editor);
        // The hold lasts as long as the button is down.
        editor.wait(1.0);
        assert!(!editor.is_enabled(present));
        assert!(editor.harness.get_by_label(present).rect().contains(aim));
        editor.button(aim, false, Modifiers::NONE);
        bench.pass(Duration::from_secs(1));
        editor.wait(0.6);
        editor.settle();
        assert_eq!(executed(&bench, SET), writes);
        assert_eq!(kept(&editor), before);
    }
}

/// The rule does not ask what has moved the buttons. Another size of the window does as well.
#[test]
fn another_size_of_the_window_holds_the_actions() {
    let (_place, _bench, mut editor, _client) = with_two_rows("gui_params_size");
    const NAMES: [&str; 2] = ["Keep lp/gain in project", "Revert lp/gain on device"];
    let before = editor.center(NAMES[0]);
    editor.harness.set_size(vec2(1700.0, 900.0));
    editor.steps(1);
    assert_ne!(editor.center(NAMES[0]), before);
    for name in NAMES {
        assert!(!editor.is_enabled(name), "{name}");
    }
    editor.wait(0.6);
    for name in NAMES {
        assert!(editor.is_enabled(name), "{name}");
    }
}

/// Opens the panel Variables with a value of `gen/offset` and `lp/gain` in the project and
/// others on the device. Their rows follow each other below the one of `gen/amp`.
fn with_neighbours(name: &str) -> (Place, Bench, Editor) {
    let place = Place::new();
    let (bench, mut editor) = connected(name, &place);
    // The panel has every row in view, so it does not scroll to a field or a reason.
    editor.harness.set_size(vec2(1900.0, 1600.0));
    editor.enter("Variable gen/offset", "3");
    set_elsewhere(&bench, "gen/offset=1");
    set_elsewhere(&bench, "lp/gain=12");
    bench.pass_until(&mut editor, |editor| {
        can_click(editor, REVERT_GAIN) && can_click(editor, "Revert variable gen/offset on device")
    });
    (place, bench, editor)
}

/// Clicks where a button of `lp/gain` was before the line of a reason has moved the rows. The
/// same button of `gen/offset` is there now, and has no effect.
#[track_caller]
fn click_after_line(bench: &Bench, editor: &mut Editor, aim: Pos2, present: &str) {
    let names = ["gen/offset", "lp/gain"].map(|name| format!("Variable {name}"));
    let before = names.each_ref().map(|name| editor.value(name));
    let writes = executed(bench, SET);
    let rect = editor.harness.get_by_label(present).rect();
    assert!(rect.contains(aim), "{present} is at {rect:?}, not {aim:?}");
    for name in [present, REVERT_GAIN, KEEP_GAIN, "Use default of lp/gain"] {
        assert!(!editor.is_enabled(name), "{name}");
    }
    editor.pointer(aim);
    editor.button(aim, true, Modifiers::NONE);
    editor.button(aim, false, Modifiers::NONE);
    bench.pass(Duration::from_secs(1));
    editor.wait(0.6);
    assert!(editor.is_enabled(present), "the hold has ended");
    editor.settle();
    assert_eq!(executed(bench, SET), writes);
    assert_eq!(names.each_ref().map(|name| editor.value(name)), before);
}

/// The line is as high as a row.
#[test]
fn the_line_of_a_reason_holds_the_buttons_of_the_rows() {
    let (_place, bench, mut editor) = with_neighbours("gui_params_line");
    for (aimed, present) in [
        (REVERT_GAIN, "Revert variable gen/offset on device"),
        (KEEP_GAIN, "Keep variable gen/offset in project"),
        ("Use default of lp/gain", "Use default of gen/offset"),
    ] {
        let aim = editor.center(aimed);
        editor.type_into("Device variable gen/amp", "abc");
        editor.harness.key_press(Key::Enter);
        editor.steps(1);
        click_after_line(&bench, &mut editor, aim, present);

        // The rows move back when the line goes.
        editor.click("Device variable gen/amp");
        editor.harness.key_press(Key::Escape);
        editor.steps(1);
        assert_eq!(editor.center(aimed), aim);
        assert!(!editor.is_enabled(aimed));
        editor.wait(0.6);
        assert!(editor.is_enabled(aimed));
    }
}

/// The answer of the device comes after the user has gone on.
#[test]
fn a_late_refusal_by_the_device_holds_the_buttons_of_the_rows() {
    let (_place, bench, mut editor) = with_neighbours("gui_params_line_late");
    let aim = editor.center(REVERT_GAIN);
    let simulator = bench.device().simulator();
    simulator.inject(Fault::Fail(1), Trigger::on(SET.0, SET.1));
    editor.type_into("Device variable gen/amp", "2");
    editor.key(Modifiers::NONE, Key::Enter);
    editor.wait(1.0);
    assert_eq!(editor.center(REVERT_GAIN), aim);
    assert!(editor.is_enabled(REVERT_GAIN));
    bench.pass_until(&mut editor, |editor| editor.center(REVERT_GAIN) != aim);
    click_after_line(
        &bench,
        &mut editor,
        aim,
        "Revert variable gen/offset on device",
    );
    assert_eq!(on_device(&bench, "gen/offset"), "1.0");
}

/// Value of the gain in the Inspector, on the device and in the project.
const INSPECTED: [&str; 2] = ["Device value of lp/gain", "Value of lp/gain"];

/// Types a value for the device in each panel, lets the device change before the entry ends,
/// and then uses the field without a change of its text. Nothing may reach the device, which
/// has the value `present` afterwards.
fn outlives_no_change(name: &str, present: &str, change: impl Fn(&Bench, &mut Editor, &str)) {
    for (index, [field, other]) in [[DEVICE_GAIN, GAIN], INSPECTED].into_iter().enumerate() {
        let place = Place::new();
        let (bench, mut editor) = connected(&format!("{name}_{index}"), &place);
        if field != DEVICE_GAIN {
            show(&mut editor, PanelKind::Inspector);
            editor.select("lp");
            editor.settle();
        }
        editor.type_into(field, "20");
        change(&bench, &mut editor, field);
        bench.pass_until(&mut editor, |editor| {
            editor.has(field) && editor.is_enabled_field(field) && editor.value(field) == present
        });
        let writes = executed(&bench, SET);
        editor.settle();
        for _ in 0..2 {
            editor.reveal(field);
            editor.click(field);
            editor.click(other);
            editor.click(field);
            editor.key(Modifiers::NONE, Key::Enter);
            editor.click(other);
            bench.pass(Duration::from_secs(1));
            editor.wait(1.0);
            assert_eq!(editor.value(field), present, "{field}");
        }
        assert_eq!(executed(&bench, SET), writes, "{field}");
        assert_eq!(on_device(&bench, "lp/gain"), present);

        // The field takes an entry for the present value.
        bench.pass_until(&mut editor, |editor| editor.has(field));
        send(&mut editor, field, "30");
        bench.pass_until(&mut editor, |editor| shows(editor, field, "30.0"));
        bench.pass_until(&mut editor, |_| executed(&bench, SET) == writes + 1);
        assert_eq!(on_device(&bench, "lp/gain"), "30.0");
    }
}

#[test]
fn a_restart_gives_up_a_text() {
    outlives_no_change("gui_params_restart", "10.0", |bench, editor, _| {
        bench.device().restart();
        bench.device().simulator().advance(Duration::from_secs(1));
        // The window compares the device anew, and has no field meanwhile.
        bench.pass_until(editor, |editor| {
            editor.has_part("Field left window, value not sent")
                || editor.has_part("Not applied: Set value of lp/gain on device")
        });
    });
}

#[test]
fn a_lost_link_gives_up_a_text() {
    outlives_no_change("gui_params_unplugged", "10.0", |bench, editor, field| {
        bench.device().unplug(Some(0));
        bench.pass_until(editor, |editor| !editor.has(field));
        bench.device().unplug(None);
    });
}

/// The text stays until the user ends its entry, and goes with the refusal.
#[test]
fn a_change_by_another_program_gives_up_a_text() {
    for (index, key) in [Key::Enter, Key::Tab].into_iter().enumerate() {
        let name = format!("gui_params_overtaken_{index}");
        outlives_no_change(&name, "12.0", |bench, editor, field| {
            set_beside(bench, "lp/gain", 12.0);
            bench.pass_until(editor, |editor| has_status(editor, "1 value differs"));
            assert_eq!(editor.value(field), "20");
            editor.key(Modifiers::NONE, key);
            bench.pass_until(editor, |editor| {
                editor.has("[device error]: Value on device changed since display")
            });
        });
    }
}

/// Another board at the port ends the connection before anything is written.
#[test]
fn another_chip_gets_no_value() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_chip", &place);
    editor.type_into(DEVICE_GAIN, "20");
    let simulator = bench.device().simulator();
    simulator.configure(|setup| setup.chip_id = vec![0xc3]);
    editor.key(Modifiers::NONE, Key::Enter);
    bench.pass_until(&mut editor, |editor| {
        editor.has_part("[device error]: Expected chip ID B2A1, found C3")
    });
    assert_eq!(executed(&bench, SET), 0);
}

/// The device can have executed a write whose answer is lost.
#[test]
fn a_lost_link_ends_a_write_without_a_result() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_lost", &place);
    editor.type_into(DEVICE_GAIN, "20");
    let simulator = bench.device().simulator();
    simulator.inject(Fault::LoseReply, Trigger::on(SET.0, SET.1).times(100));
    editor.key(Modifiers::NONE, Key::Enter);
    bench.pass_until(&mut editor, |editor| {
        is_refused(editor, "Device can have the new value")
    });
    // The window shows what the device has when it is back.
    bench.pass_until(&mut editor, |editor| shows(editor, DEVICE_GAIN, "20.0"));
    assert_eq!(on_device(&bench, "lp/gain"), "20.0");
}

/// The search for a device whose link is lost can fail with one error after another.
#[test]
fn a_device_that_is_back_after_several_errors_takes_values() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_back", &place);
    bench.device().unplug(Some(0));
    bench.pass_until(&mut editor, |editor| editor.has_part("Port removed"));
    bench.set_ports(Vec::new());
    let missing = "[port error]: Missing port with USB serial number 77";
    show(&mut editor, PanelKind::Device);
    bench.pass_until(&mut editor, |editor| editor.has(missing));
    bench.set_ports(vec![usb(PORT, "Probe", "77")]);
    bench.device().unplug(None);
    show(&mut editor, PanelKind::Variables);
    bench.pass_until(&mut editor, |editor| editor.has(DEVICE_GAIN));

    send(&mut editor, DEVICE_GAIN, "12.5");
    bench.pass_until(&mut editor, |editor| {
        assert!(!is_refused(editor, "since display"), "{}", editor.texts());
        editor.value(DEVICE_GAIN) == "12.5" && can_click(editor, KEEP_GAIN)
    });
    assert_eq!(executed(&bench, SET), 1);
    editor.push(KEEP_GAIN);
    bench.pass_until(&mut editor, |editor| shows(editor, GAIN, "12.5"));
    assert_eq!(on_device(&bench, "lp/gain"), "12.5");
}

/// The end of a session answers the write that waits in it.
#[test]
fn a_write_that_meets_a_new_session_has_an_end() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_session", &place);
    for fault in [Fault::RestartBefore, Fault::RestartAfter] {
        editor.type_into(DEVICE_GAIN, "20");
        let simulator = bench.device().simulator();
        simulator.inject(fault, Trigger::on(SET.0, SET.1));
        editor.key(Modifiers::NONE, Key::Enter);
        bench.pass_until(&mut editor, |editor| is_refused(editor, "["));
        bench.pass_until(&mut editor, |editor| shows(editor, DEVICE_GAIN, "10.0"));
        // The message of this round says nothing about the next one.
        editor.wait(10.0);
    }
}

#[test]
fn another_configuration_shows_the_params_of_the_device_alone() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_other", &place);
    editor.apply(
        r#"[{"op": "set_arg", "in": "system.nfgraph", "block": "filt", "arg": "every", "value": 11}]"#,
    );
    bench.pass_until(&mut editor, |editor| {
        has_status(editor, "other configuration")
    });
    assert!(!editor.has(DEVICE_GAIN));
    show(&mut editor, PanelKind::Device);
    assert!(editor.has("Values are not compared with the project:"));
    let list = editor.harness.get_by_label_contains("params of the device");
    let list = list.accesskit_node().label().expect("list has a title");
    editor.push(&list);
    assert!(
        editor.has_part("lp/gain: 10, range 0 to 500"),
        "{}",
        editor.texts()
    );
    assert!(!editor.has("Revert device"));
}

/// The value of a param in several places of the window, in the unit of the project.
#[test]
fn the_inspector_has_the_value_of_the_device_with_its_unit() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_inspector", &place);
    show(&mut editor, PanelKind::Inspector);
    editor.select("lp");
    editor.settle();
    const FIELD: &str = "Device value of lp/gain";
    const KEEP: &str = "Keep value of lp/gain in project";
    editor.enter(FIELD, "12.5");
    bench.pass_until(&mut editor, |editor| editor.has(KEEP));
    assert!(editor.has("Differs from project"));
    assert_eq!(editor.value("Value of lp/gain"), "10.0");
    editor.push(KEEP);
    bench.pass_until(&mut editor, |editor| !editor.has(KEEP));
    assert_eq!(editor.value("Value of lp/gain"), "12.5");
    assert_eq!(editor.value(FIELD), "12.5");
    assert_eq!(executed(&bench, SET), 1);
}

/// The buttons keep their texts on one line, in rows of their own where the panel is narrow.
#[test]
fn the_smallest_window_has_the_actions_in_readable_rows() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_small", &place);
    set_elsewhere(&bench, "lp/gain=12");
    set_elsewhere(&bench, "gen/amp=2");
    editor.harness.set_size(vec2(720.0, 440.0));
    show(&mut editor, PanelKind::Device);
    const NAMES: [&str; 2] = ["Keep all values in project", "Revert all values on device"];
    bench.pass_until(&mut editor, |editor| editor.has(NAMES[1]));
    let [keep, revert] = NAMES.map(|name| editor.harness.get_by_label(name).rect());
    assert!(keep.height() < 30.0 && revert.height() < 30.0, "{revert:?}");
    assert!(revert.top() >= keep.bottom(), "{keep:?} {revert:?}");
}

/// A read of a file goes in parts, and a write comes before the next one.
#[test]
fn a_write_does_not_wait_for_a_file() {
    let place = Place::new();
    let bench = Bench::running("gui_params_file", &place);
    let simulator = bench.device().simulator();
    simulator.put("/ext/long.bin", &vec![7; 2_000_000]);
    let mut editor = bench.connected(&place);
    editor.harness.set_size(vec2(1900.0, 900.0));
    bench.pass_comparison(&mut editor);
    bench.act(&mut editor, "Open files", "Open /ext");
    bench.act(&mut editor, "Open /ext", "Show /ext/long.bin");
    show(&mut editor, PanelKind::Variables);
    bench.pass_until(&mut editor, |editor| editor.has(DEVICE_GAIN));
    show(&mut editor, PanelKind::Device);
    // Each request needs a time from here on.
    simulator.configure(|setup| setup.latency = Duration::from_millis(10));
    bench.act(&mut editor, "Show /ext/long.bin", "of 2000000 bytes");
    show(&mut editor, PanelKind::Variables);
    // The window with the file can lie over the field.
    editor.harness.get_by_label(DEVICE_GAIN).focus();
    editor.steps(3);
    editor.write("12.5");
    let start = simulator.requests().len();
    editor.key(Modifiers::NONE, Key::Enter);
    bench.pass_until(&mut editor, |editor| shows(editor, DEVICE_GAIN, "12.5"));
    let operations = bench.device().operations(start);
    let set = operations.iter().position(|own| *own == SET);
    let set = set.expect("device has the request");
    let is_read = |own: &&(u8, u8)| own.0 == 2;
    assert!(operations[..set].iter().filter(is_read).count() < 20);
    bench.pass(Duration::from_secs(1));
    bench.pass_until(&mut editor, |_| {
        let later = bench.device().operations(start + set);
        later.iter().filter(is_read).count() > 5
    });
}

/// Adds a param of the top graph in Hz, which the block `gen` reads. `values` are its default
/// and its range in rad/s.
fn with_rate_of(values: &str) -> Place {
    let place = ai::place();
    let param = format!("param rate type=float quantity=\"angle/time\" unit=\"Hz\" {values}");
    place.edit(
        TOP,
        "\nblock fast_src",
        &format!("\n{param}\nblock fast_src"),
    );
    place.edit(
        TOP,
        "arg loop=slow",
        "arg loop=slow\n    param omega from=rate",
    );
    place
}

fn with_rate() -> Place {
    with_rate_of("default=62.831853 min=6.283185 max=1000")
}

const RATE: &str = "Device variable rate";

#[test]
fn a_value_of_the_device_has_the_unit_of_the_project() {
    let place = with_rate();
    let (bench, mut editor) = connected("gui_params_unit", &place);
    assert_eq!(editor.value(RATE), "10");
    // Another spelling of the same value.
    send(&mut editor, RATE, "600 rpm");
    editor.settle();
    assert_eq!(executed(&bench, SET), 0);
    send(&mut editor, RATE, "1200 rpm");
    bench.pass_until(&mut editor, |editor| shows(editor, RATE, "20"));
    assert_eq!(on_device(&bench, "rate"), "125.663704");
    show(&mut editor, PanelKind::Device);
    bench.pass_until(&mut editor, |editor| {
        editor.has("Project") && editor.has("20 Hz") && editor.has("10 Hz")
    });
    editor.push("Keep rate in project");
    show(&mut editor, PanelKind::Variables);
    bench.pass_until(&mut editor, |editor| editor.value("Variable rate") == "20");
    editor.save();
    assert!(place.read(VARIABLES).contains("value rate 125.6637"));
    bench.pass_until(&mut editor, |editor| has_status(editor, "same values"));
}

/// The device has binary32 values in rad/s. The window shows the shortest number of the unit
/// that gives the same one, which is the number that was entered.
#[test]
fn a_value_of_the_device_has_no_digits_of_its_conversion() {
    // The default is 20 Hz.
    let place = with_rate_of("default=125.663704 min=-1000 max=1000");
    let (bench, mut editor) = connected("gui_params_digits", &place);
    let entries = [
        ("rate", "0.1", "0.1", "0.62831855"),
        ("rate", "20", "20", "125.663704"),
        ("rate", "-0.3", "-0.3", "-1.8849556"),
        // The limits of the range.
        ("rate", "1000 rad/s", "159.15494", "1000.0"),
        ("rate", "-1000 rad/s", "-159.15494", "-1000.0"),
        // Units without a factor.
        ("lp/gain", "0.1", "0.1", "0.1"),
        ("lp/gain", "500", "500.0", "500.0"),
        ("gen/amp", "-0.3", "-0.3", "-0.3"),
        ("gen/amp", "-100", "-100.0", "-100.0"),
    ];
    for (name, entry, shown, stored) in entries {
        let field = format!("Device variable {name}");
        let keep = format!("Keep variable {name} in project");
        send(&mut editor, &field, entry);
        bench.pass_until(&mut editor, |editor| editor.has(&keep));
        assert_eq!(editor.value(&field), shown);
        assert_eq!(on_device(&bench, name), stored);
        if entry == "0.1" && name == "rate" {
            show(&mut editor, PanelKind::Device);
            let list = ["0.1 Hz", "20 Hz"].map(|text| editor.harness.query_all_by_label(text));
            assert_eq!(list.map(Iterator::count), [1, 2], "project and start");
            show(&mut editor, PanelKind::Variables);
        }
        editor.push(&keep);
        // The button goes when both have the same bits.
        bench.pass_until(&mut editor, |editor| {
            !editor.has(&keep) && editor.has("Device has the values of the project")
        });
        assert_eq!(editor.value(&format!("Variable {name}")), shown);
        assert_eq!(editor.value(&field), shown);
    }
}

/// A number belongs to the unit behind the field at the first change of the text.
#[test]
fn another_unit_refuses_a_text() {
    let place = with_rate();
    let (bench, mut editor) = connected("gui_params_rpm", &place);
    editor.type_into(RATE, "20");
    editor.apply(
        r#"[{"op": "change_param", "in": "system.nfgraph", "name": "rate", "unit": "rpm"}]"#,
    );
    editor.settle();
    assert_eq!(editor.value(RATE), "20");
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    let reason = "[conflict error]: Declaration of param changed since entry";
    assert!(editor.has(reason), "{}", editor.texts());
    assert_eq!(executed(&bench, SET), 0);
}

/// The last build is not the project any more, so nothing of it goes to the device.
#[test]
fn a_project_with_errors_has_no_values_beside_the_device() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_errors", &place);
    send(&mut editor, DEVICE_GAIN, "12.5");
    bench.pass_until(&mut editor, |editor| editor.has(REVERT_GAIN));
    editor
        .apply(r#"[{"op": "disconnect", "in": "system.nfgraph", "block": "filt", "input": "in"}]"#);
    editor.settle();
    assert!(!editor.has(DEVICE_GAIN) && !editor.has(REVERT_GAIN) && !editor.has(KEEP_GAIN));
    show(&mut editor, PanelKind::Device);
    let reason = "Project has errors, so it cannot be compared";
    assert!(has_status(&editor, "project has errors") && editor.has(reason));
    assert!(!editor.has("Revert device") && !editor.has("Revert lp/gain on device"));
    assert!(editor.has_part("params of the device"), "they can be read");

    editor.undo();
    bench.pass_until(&mut editor, |editor| has_status(editor, "1 value differs"));
    show(&mut editor, PanelKind::Variables);
    assert_eq!(editor.value(DEVICE_GAIN), "12.5");
    assert_eq!(executed(&bench, SET), 1);
}

/// The netlist on the card takes many requests, between which the window gets the rest.
#[test]
fn a_read_of_the_configuration_goes_on_beside_the_log_and_the_state() {
    let place = Place::new();
    let bench = Bench::running("gui_params_netlist", &place);
    let simulator = bench.device().simulator();
    let netlist = "/ext/nf/bench_lib.nfnet";
    let mut bytes = simulator.file(netlist).expect("device has the netlist");
    // The digest leaves comments out.
    let own = bytes.len();
    let line = b"# A comment that the device skips.\n";
    bytes.extend(line.iter().cycle().take(line.len() * 6000));
    assert!(bytes.len() > own + 200_000);
    simulator.put(netlist, &bytes);
    let mut editor = bench.open(&place);
    editor.apply(r#"[{"op": "set_value", "name": "lp/gain", "value": 12.0}]"#);
    editor.settle();
    // The dialog waits for the state in the time of the simulation.
    bench.run_on();
    simulator.configure(|setup| setup.latency = Duration::from_millis(10));
    bench.connect(&mut editor);
    editor.until(|editor| has_status(editor, "1 value differs"));
    let requests = bench.device().operations(0);
    let is_state = |own: &(u8, u8)| own.0 == 1;
    let longest = requests.split(is_state).map(<[_]>::len).max();
    let parts = requests.iter().filter(|own| **own == (2, 3)).count();
    assert!(parts > 400, "{parts}");
    // The state is due each second, which has the time of 100 requests.
    assert!(longest.is_some_and(|count| count < 130), "{longest:?}");
}

/// A question that opens by itself does not end the entry of a text for the device.
#[test]
fn a_question_about_files_sends_no_text() {
    let place = Place::new();
    let (bench, mut editor) = connected("gui_params_question", &place);
    editor.enter(GAIN, "11.0");
    editor.type_into(DEVICE_GAIN, "20");
    place.edit(VARIABLES, "\"gen/amp\" 1.0", "\"gen/amp\" 2.0");
    editor.signal();
    editor.steps(30);
    assert!(editor.has("Keep mine"), "{}", editor.texts());
    assert_eq!(executed(&bench, SET), 0);
    editor.press("Decide later");
    editor.settle();
    assert_eq!(executed(&bench, SET), 0);
}

/// An AI client changes the project beside a text for the device, and never the device.
#[test]
fn a_client_sends_nothing_to_the_device() {
    let place = ai::place();
    let bench = Bench::running("gui_params_client", &place);
    let mut editor = bench.open(&place);
    let client = ai::admit(&mut editor, "Edit");
    // The message about the copied configuration can lie over the field.
    editor.wait(10.0);
    bench.connect(&mut editor);
    editor.harness.set_size(vec2(1900.0, 900.0));
    show(&mut editor, PanelKind::Variables);
    bench.pass_until(&mut editor, |editor| editor.has(DEVICE_GAIN));
    editor.settle();
    editor.type_into(DEVICE_GAIN, "20");
    assert_eq!(editor.value(DEVICE_GAIN), "20");
    let files = [VARIABLES, TOP, "lib/nf-wave/lowpass1.nfgraph"];
    let batch = r#"[{"op": "set_value", "name": "lp/gain", "value": 12.0}]"#;
    ai::during(&mut editor, || {
        client.json("apply_commands", &ai::batch(&client, &files, batch))
    });
    editor.settle();
    assert_eq!(editor.value(GAIN), "12.0");
    assert_eq!(editor.value(DEVICE_GAIN), "20");
    let refused = ai::during(&mut editor, || {
        client.call(
            "set_panel",
            &serde_json::json!({"panel": "variables", "open": false}),
        )
    });
    let reason = "[view error]: Cannot change view, text entry of user open";
    assert_eq!(ai::error(refused), reason);
    assert_eq!(editor.value(DEVICE_GAIN), "20");
    editor.wait(2.0);
    assert_eq!(executed(&bench, SET), 0);
    editor.key(Modifiers::NONE, Key::Enter);
    bench.pass_until(&mut editor, |editor| shows(editor, DEVICE_GAIN, "20.0"));
    assert_eq!(executed(&bench, SET), 1);
}
