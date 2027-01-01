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

//! Connection with a device: the choice of its port, its state, and what the window tells of
//! a device that is silent, gone, restarted or another one.

#[path = "support/device.rs"]
mod device;
mod support;

use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui::Rect;
use eframe::egui::accesskit::{Role, Toggled};
use eframe::egui::{Key, Modifiers, ViewportId, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use nfcp::Clock;
use nfcp::param::Setting;
use nfcp::simulator::{Fault, Trigger};
use nfgui::{PanelKind, Start, ViewCommand};

use device::{Bench, Device, PORT, ask, uart, usb, usb_port};
use support::{Editor, PROJECT, Place};

const PROBE: &str = "sim, Maker Probe, serial 77";
const LAST: &str = " (last used with this project)";
/// Change of the netlist.
const OTHER_ARGUMENT: &str =
    r#"[{"op": "set_arg", "in": "system.nfgraph", "block": "filt", "arg": "every", "value": 11}]"#;
const RUNS: &str = "Device runs this project";
/// End of the program without a hang: less than one attempt of a request, three of which a
/// silent device would get.
const PROMPT: Duration = Duration::from_millis(1000);

fn is_chosen(editor: &Editor, port: &str) -> bool {
    let radio = editor
        .harness
        .get_by_role_and_label(Role::RadioButton, port);
    radio.accesskit_node().toggled() == Some(Toggled::True)
}

/// Returns whether the status bar has the text for the device.
fn has_status(editor: &Editor, text: &str) -> bool {
    let mut buttons = editor
        .harness
        .query_all_by_role_and_label(Role::Button, text);
    buttons.next().is_some()
}

fn target(short: &str) -> String {
    format!("nodeflight-stm32f746xg: {short}")
}

fn open_panel(editor: &mut Editor) {
    let command = ViewCommand::OpenPanel(PanelKind::Device);
    let shown = editor.harness.state_mut().view(command);
    shown.expect("panel opens");
    editor.steps(2);
}

#[test]
fn no_port_opens_before_the_user_confirms() {
    let place = Place::new();
    let bench = Bench::running("gui_confirm", &place);
    let mut editor = bench.open(&place);
    assert!(has_status(&editor, "Not connected"));
    editor.press("Not connected");
    assert!(
        editor.has("Connect..."),
        "a click in the bar opens the panel"
    );

    editor.press("Connect...");
    editor.until(|editor| editor.has(PROBE));
    assert!(!is_chosen(&editor, PROBE) && !is_chosen(&editor, "ttyS0"));
    assert!(!editor.is_enabled("Connect"));
    let row = |name: &str| editor.harness.get_by_label(name).rect().top();
    assert!(row(PROBE) < row("ttyS0"), "USB devices come first");
    editor.press_radio("ttyS0");
    editor.steps(2);
    assert!(is_chosen(&editor, "ttyS0") && editor.is_enabled("Connect"));
    editor.key(Modifiers::NONE, Key::Escape);
    assert!(!editor.has(PROBE));

    ask(&mut editor);
    // Enter is down from the last action, and chooses at most.
    editor.key(Modifiers::NONE, Key::Enter);
    editor.steps(5);
    assert!(editor.has("Cancel"));
    assert_eq!(bench.opened(), Vec::<&Path>::new());
    editor.press_radio(PROBE);
    editor.steps(2);
    editor.press("Connect");
    editor.until(|editor| editor.has("Target"));
    assert_eq!(bench.opened(), [Path::new(PORT)]);
}

#[test]
fn the_dialog_works_by_keyboard() {
    let place = Place::new();
    let bench = Bench::running("gui_keyboard", &place);
    let mut editor = bench.open(&place);
    ask(&mut editor);
    let focus = |editor: &Editor| {
        let nodes = editor.harness.query_all_by_role(Role::RadioButton);
        let mut nodes = nodes.chain(editor.harness.query_all_by_role(Role::Button));
        let node = nodes.find(|node| node.accesskit_node().is_focused());
        node.and_then(|node| node.accesskit_node().label())
    };
    assert_eq!(focus(&editor).as_deref(), Some(PROBE));
    editor.key(Modifiers::NONE, Key::Space);
    assert!(is_chosen(&editor, PROBE));
    for name in ["ttyS0", "Connect"] {
        editor.key(Modifiers::NONE, Key::Tab);
        assert_eq!(focus(&editor).as_deref(), Some(name));
    }
    editor.key(Modifiers::NONE, Key::Enter);
    editor.until(|editor| editor.has("Target"));
}

#[test]
fn a_computer_without_ports_says_so() {
    let place = Place::new();
    let mut editor = place.open();
    ask(&mut editor);
    assert!(editor.has("The computer has no serial port"));
    assert!(!editor.is_enabled("Connect"));
    editor.press("Cancel");
    assert!(!editor.has("List again"));
}

#[test]
fn the_last_board_is_proposed_and_not_opened() {
    let place = Place::new();
    let bench = Bench::running("gui_last", &place);
    let mut editor = bench.connected(&place);
    editor.close();
    drop(editor);
    let count = bench.opened().len();

    // The board has another path, and a second one has the old path.
    bench.set_ports(vec![usb(PORT, "Other", "78"), usb("new", "Probe", "77")]);
    let mut editor = bench.open(&place);
    editor.steps(20);
    ask(&mut editor);
    assert!(is_chosen(
        &editor,
        &format!("new, Maker Probe, serial 77{LAST}")
    ));
    assert!(!is_chosen(&editor, "sim, Maker Other, serial 78"));
    assert!(editor.is_enabled("Connect"));
    assert_eq!(bench.opened().len(), count);

    bench.set_ports(vec![uart(PORT)]);
    editor.press("List again");
    editor.until(|editor| editor.has(PORT));
    assert!(!is_chosen(&editor, PORT) && !editor.is_enabled("Connect"));
    assert!(editor.has("Last device of the project is not there: serial 77"));
    editor.press("Cancel");

    // Another project has a memory of its own, and an empty window has none.
    let other = Place::new();
    for start in [Some(Start::of(other.path(PROJECT))), None] {
        bench.set_ports(vec![usb(PORT, "Probe", "77")]);
        let mut editor = bench.start(&place, start);
        ask(&mut editor);
        assert!(!is_chosen(&editor, PROBE));
    }
    assert_eq!(bench.opened().len(), count);
}

#[test]
fn the_panel_shows_the_state_in_the_words_of_nfdevice() {
    let place = Place::new();
    let bench = Bench::running("gui_state", &place);
    let mut editor = bench.connected(&place);
    let text = editor.texts();
    for line in [
        RUNS,
        "nodeflight-stm32f746xg",
        "B2A1",
        "sim\nMaker Probe, serial 77",
        "complete",
        "1024 of 65536 bytes",
        "schedule",
        "period us",
        "fast",
        "slow",
    ] {
        assert!(text.contains(line), "{line} in:\n{text}");
    }
    assert!(!text.contains("State is"), "{text}");
    assert!(!text.contains("Other firmware"), "{text}");
    assert!(has_status(&editor, &target("runs the project")));

    // The state follows the device.
    bench
        .device()
        .simulator()
        .configure(|setup| setup.heap_used = 2048);
    bench.pass_until(&mut editor, |editor| editor.has("2048 of 65536 bytes"));
    editor.open_device_menu();
    assert!(!editor.is_enabled_field("Connect device"));
    editor.key(Modifiers::NONE, Key::Escape);
    editor.key(Modifiers::NONE, Key::Escape);
    editor.press("Disconnect");
    assert!(has_status(&editor, "Not connected"));
    assert!(editor.has("Connect..."));
}

#[test]
fn the_window_works_without_a_project() {
    let place = Place::new();
    let bench = Bench::running("gui_no_project", &place);
    let mut editor = bench.start(&place, None);
    bench.connect(&mut editor);
    assert!(editor.has("No open project to compare with"));
    assert!(has_status(&editor, &target("connected")));

    // The connection belongs to the window, not to the project.
    let path = place.path(PROJECT);
    editor.choice.replace(Some(path));
    editor.key(Modifiers::COMMAND, Key::O);
    editor.until(|editor| editor.has(RUNS));
    assert_eq!(bench.opened().len(), 1);
}

#[test]
fn every_comparison_has_its_text() {
    let place = Place::new();
    let bench = Bench::running("gui_compare", &place);
    let mut editor = bench.connected(&place);
    let unsaved = "Compared with the unsaved changes of the project";
    assert!(editor.has(RUNS) && !editor.has(unsaved));

    // The digest of the netlist covers the values that a load begins with.
    let other = "Device runs another configuration: blocks, wires or start values differ";
    editor.apply(r#"[{"op": "set_value", "name": "lp/gain", "value": 12.0}]"#);
    bench.pass_until(&mut editor, |editor| {
        editor.has("Device runs this configuration, 1 value differs")
    });
    assert!(has_status(&editor, &target("1 value differs")));
    assert!(editor.has(unsaved));
    editor.undo();
    editor.settle();
    assert!(editor.has(RUNS));

    editor.apply(OTHER_ARGUMENT);
    bench.pass_until(&mut editor, |editor| editor.has(other));
    assert!(has_status(&editor, &target("other configuration")));
    editor.undo();

    editor
        .apply(r#"[{"op": "disconnect", "in": "system.nfgraph", "block": "filt", "input": "in"}]"#);
    editor.settle();
    assert!(editor.has("Project has errors, so it cannot be compared"));
    assert!(has_status(&editor, &target("project has errors")));
    editor.undo();
    editor.settle();
    assert!(editor.has(RUNS));

    let simulator = bench.device().simulator();
    simulator.configure(|setup| setup.reports_param_digest = false);
    let text = "Device runs this configuration with the values of the project";
    bench.pass_until(&mut editor, |editor| editor.has(text));
    simulator.configure(|setup| setup.reports_param_digest = true);

    let set_gain = || {
        simulator.configure(|setup| {
            let gain = setup.parameters.iter_mut();
            let gain = { gain }.find(|own| own.name.as_str() == "lp/gain");
            if let Setting::Float { value, .. } = &mut gain.expect("device has the param").setting {
                *value = 12.0;
            }
        });
    };
    bench.device().restart();
    set_gain();
    let text = "Device runs this configuration, 1 value differs";
    bench.pass_until(&mut editor, |editor| editor.has(text));
    bench.device().restart();
    bench.pass_until(&mut editor, |editor| editor.has(RUNS));

    bench.device().set_program_id([7; 20]);
    let firmware = "Other firmware than the catalog of the project: device 0707";
    bench.pass_until(&mut editor, |editor| editor.has_part(firmware));
    assert!(editor.has(RUNS), "the firmware has a line of its own");

    // The digests alone tell less than the values, which this device does not give.
    simulator.configure(|setup| setup.reports_param_digest = false);
    simulator.inject(Fault::Fail(5), Trigger::on(5, 0).times(1000));
    bench.device().restart();
    let text = "Device runs this configuration, its values are not known";
    bench.pass_until(&mut editor, |editor| editor.has(text));
    simulator.configure(|setup| setup.reports_param_digest = true);
    bench.device().restart();
    set_gain();
    let text = "Device runs this configuration with other values";
    bench.pass_until(&mut editor, |editor| editor.has(text));
    assert!(has_status(&editor, &target("other values")));
}

#[test]
fn a_restart_shows_and_the_load_that_follows() {
    let place = Place::new();
    let bench = Bench::running("gui_restart", &place);
    let mut editor = bench.connected(&place);
    let load = Duration::from_secs(1000);
    let simulator = bench.device().simulator();
    simulator.configure(|setup| setup.load_time = load);
    bench.device().restart();
    let loading = "Load still runs, comparison follows";
    bench.pass_until(&mut editor, |editor| editor.has(loading));
    assert!(has_status(&editor, &target("loading")));
    assert!(editor.has("1 restart since the connection"));
    simulator.advance(load);
    bench.pass_until(&mut editor, |editor| editor.has(RUNS));
    assert!(editor.has("1 restart since the connection"));
}

/// Lines of the netlist: one of a block of the top graph, one inside an instance, and one
/// without an item.
const FILT: u32 = 39;
const INT: u32 = 23;
const SCHEDULE: u32 = 5;
const NETLIST: &str = "/ext/nf/bench_lib.nfnet";
const REASON: &str = "Cannot start block";

/// Returns whether the mark beside a block of the open graph names a stopped load.
fn is_marked(editor: &mut Editor, block: &str) -> bool {
    let place = editor.harness.get_by_label(block).rect();
    editor.pointer(place.right_top() + vec2(12.0, -5.0));
    editor.wait(1.0);
    let has = editor.has_part("error: Load of device stopped, Cannot start block");
    editor.pointer(editor.harness.ctx.content_rect().left_top());
    editor.wait(0.5);
    has
}

#[test]
fn a_stopped_load_marks_its_block() {
    let place = Place::new();
    let bench = Bench::running("gui_stop", &place);
    let device = bench.device();
    device.stop_at(NETLIST, FILT, REASON);
    device.restart();
    device.simulator().advance(Duration::from_secs(1));
    let mut editor = bench.connected(&place);
    let jump = "Show block filt in system.nfgraph";
    bench.pass_until(&mut editor, |editor| editor.has(jump));
    assert!(editor.has(&format!("stopped at {NETLIST}:{FILT}: {REASON}")));
    assert!(editor.has("Load stopped, device runs no complete configuration"));
    let follows = "Reading the configuration of the device, comparison follows";
    assert!(!editor.has(follows), "no comparison follows");
    assert!(has_status(&editor, &target("load stopped")));
    assert!(is_marked(&mut editor, "filt"));
    assert!(!is_marked(&mut editor, "sine"));
    editor.press(jump);
    // The panel is a tab behind the one that the selection fills.
    editor.press("Inspector");
    assert_eq!(editor.value("Name"), "filt");
    open_panel(&mut editor);

    // A move changes no line, so the mark stays.
    editor.drag("filt", vec2(0.0, 40.0));
    editor.until(|editor| editor.has(jump));
    assert!(is_marked(&mut editor, "filt"));

    editor.apply(OTHER_ARGUMENT);
    editor.settle();
    let differs = format!("File {NETLIST} of the device differs from the one of the project");
    assert!(editor.has_part(&differs));
    assert!(!editor.has(jump) && !is_marked(&mut editor, "filt"));
    editor.undo();
    editor.settle();
    assert!(is_marked(&mut editor, "filt"));

    // A stop inside an instance marks the instance.
    device.stop_at(NETLIST, INT, REASON);
    device.restart();
    let inside = "Show block int in lib/nf-wave/lowpass1.nfgraph";
    bench.pass_until(&mut editor, |editor| editor.has(inside));
    assert!(is_marked(&mut editor, "lp"));
    assert!(!is_marked(&mut editor, "filt"));

    device.stop_at(NETLIST, SCHEDULE, REASON);
    device.restart();
    let none = "Line comes from no item of the project";
    bench.pass_until(&mut editor, |editor| editor.has(none));

    device.stop_no_more();
    device.restart();
    bench.pass_until(&mut editor, |editor| editor.has(RUNS));
    assert!(!is_marked(&mut editor, "lp"));
}

#[test]
fn the_mark_ends_with_the_connection() {
    let place = Place::new();
    let bench = Bench::running("gui_stop_end", &place);
    bench.device().stop_at(NETLIST, FILT, REASON);
    bench.device().restart();
    bench.device().simulator().advance(Duration::from_secs(1));
    let mut editor = bench.connected(&place);
    bench.pass_until(&mut editor, |editor| {
        editor.has("Show block filt in system.nfgraph")
    });
    assert!(is_marked(&mut editor, "filt"));
    editor.press("Disconnect");
    assert!(!is_marked(&mut editor, "filt"));
}

#[test]
fn a_stop_in_another_file_has_a_text_only() {
    let place = Place::new();
    let bench = Bench::running("gui_stop_other", &place);
    place.edit("system.nfgraph", "every=10", "every=12");
    let device = bench.device();
    device.stop_at(NETLIST, FILT, REASON);
    device.restart();
    device.simulator().advance(Duration::from_secs(1));
    let mut editor = bench.connected(&place);
    let differs = format!("File {NETLIST} of the device differs from the one of the project");
    bench.pass_until(&mut editor, |editor| editor.has_part(&differs));
    assert!(editor.has(&format!("stopped at {NETLIST}:{FILT}: {REASON}")));
    assert!(!is_marked(&mut editor, "filt"));

    // A file that no project has.
    device.stop_at("/int/boot.nfnet", 1, REASON);
    device.restart();
    let text = "Project has no file /int/boot.nfnet";
    bench.pass_until(&mut editor, |editor| editor.has(text));
}

#[test]
fn a_stop_without_a_line_has_its_reason() {
    use nfcp::state::LoadStatus;

    let place = Place::new();
    let bench = Bench::running("gui_stop_link", &place);
    let mut editor = bench.connected(&place);
    let reason = "Missing source of link".to_owned();
    for (load, text) in [
        (
            LoadStatus::StoppedAtLink {
                reason: reason.clone(),
            },
            "stopped at links: Missing source of link",
        ),
        (
            LoadStatus::StoppedAtSchedule { reason },
            "stopped at schedules: Missing source of link",
        ),
    ] {
        // The load ends some time after the restart.
        bench.device().restart();
        let simulator = bench.device().simulator();
        simulator.configure(|setup| {
            setup.load = load;
            setup.stages = 2;
        });
        bench.pass_until(&mut editor, |editor| editor.has(text));
        // The run is degraded: these stages go on.
        assert!(editor.has("2 started"));
        assert!(!editor.has_part("Line comes") && !editor.has_part("Comparing"));
    }
}

#[test]
fn a_silent_device_does_not_hold_the_window() {
    let place = Place::new();
    let bench = Bench::running("gui_silent", &place);
    let mut editor = bench.connected(&place);
    bench.silence(true);
    bench.pass(Duration::from_millis(1500));
    // The request of the thread waits, and the window goes on.
    let start = Instant::now();
    editor.drag("filt", vec2(0.0, 40.0));
    editor.undo();
    assert!(editor.has("Target"));
    assert!(start.elapsed() < Duration::from_secs(10));

    bench.pass_until(&mut editor, |editor| {
        editor.has("Link to device lost, next attempts at USB device with serial 77")
    });
    assert!(has_status(&editor, &target("link lost")));
    assert!(editor.has("Last state") && editor.has("B2A1"));
    bench.silence(false);
    bench.pass_until(&mut editor, |editor| editor.has(RUNS));
    assert!(!editor.has_part("restart since"), "the device ran on");
    // The port of another choice never opens.
    assert!(bench.opened().iter().all(|port| port == Path::new(PORT)));
}

#[test]
fn an_old_state_shows_its_age() {
    let place = Place::new();
    let bench = Bench::running("gui_age", &place);
    let mut editor = bench.connected(&place);
    // The time of the device stands still.
    editor.until(|editor| editor.has("State is 3 s old"));
    bench.pass_until(&mut editor, |editor| !editor.has_part("State is"));
}

#[test]
fn a_port_that_vanishes_comes_back() {
    let place = Place::new();
    let bench = Bench::running("gui_unplug", &place);
    let mut editor = bench.connected(&place);
    bench.device().unplug(Some(0));
    bench.pass_until(&mut editor, |editor| editor.has_part("Link to device lost"));
    assert!(editor.has_part("Port removed"));
    bench.device().simulator().restart();
    bench.device().unplug(None);
    bench.pass_until(&mut editor, |editor| editor.has(RUNS));
    assert!(editor.has("1 restart since the connection"));

    bench.device().unplug(Some(0));
    bench.pass_until(&mut editor, |editor| editor.has_part("Link to device lost"));
    editor.press("Disconnect");
    assert!(has_status(&editor, "Not connected"));
}

#[test]
fn the_serial_number_of_the_chip_is_shown_once() {
    let place = Place::new();
    let bench = Bench::running("gui_serial", &place);
    bench.set_ports(vec![usb(PORT, "Probe", "B2A1")]);
    let mut editor = bench.open(&place);
    ask(&mut editor);
    let port = "sim, Maker Probe, serial B2A1";
    assert!(editor.has(port));
    editor.press_radio(port);
    editor.steps(2);
    editor.press("Connect");
    editor.until(|editor| editor.has("Target"));
    assert!(editor.has("B2A1") && editor.has("sim\nMaker Probe"));
}

#[test]
fn an_old_firmware_ends_the_connection() {
    let place = Place::new();
    let bench = Bench::running("gui_old_firmware", &place);
    let simulator = bench.device().simulator();
    simulator.configure(|setup| setup.reports_reset_cause = false);
    let mut editor = bench.open(&place);
    ask(&mut editor);
    editor.press_radio(PROBE);
    editor.steps(2);
    editor.press("Connect");
    let text = "[protocol error]: Firmware too old for this program";
    editor.until(|editor| editor.has(text));
}

#[test]
fn another_board_at_the_same_probe_ends_the_connection() {
    let place = Place::new();
    let bench = Bench::running("gui_other", &place);
    let mut editor = bench.connected(&place);
    bench.device().unplug(Some(0));
    bench.pass_until(&mut editor, |editor| editor.has_part("Link to device lost"));
    let simulator = bench.device().simulator();
    simulator.configure(|setup| setup.chip_id = vec![0xc3, 0xd4]);
    let count = simulator.requests().len();
    bench.device().unplug(None);
    let text = "[device error]: Connection ended, other chip at sim: expected ID B2A1, found D4C3";
    bench.pass_until(&mut editor, |editor| editor.has(text));
    assert!(has_status(&editor, "Connection ended"));
    assert!(editor.has("Connect...") && !editor.has("Target"));
    // Only the session and the chip ID.
    let operations = bench.device().operations(count);
    let others = operations.iter().filter(|(class, op)| {
        let is_chip = (*class, *op) == (4, 4);
        !is_chip && *class != 0
    });
    assert_eq!(others.count(), 0, "{operations:?}");
    let now = simulator.clock().now();
    bench.pass(Duration::from_secs(5));
    editor.steps(20);
    assert_eq!(simulator.clock().now(), now, "no thread is left");
}

/// Removes the device from its port, and waits until the window has noticed.
fn unplug(bench: &Bench, editor: &mut Editor) {
    bench.device().unplug(Some(0));
    bench.pass_until(editor, |editor| editor.has_part("Link to device lost"));
}

#[test]
fn a_usb_device_comes_back_at_another_path() {
    let place = Place::new();
    let bench = Bench::running("gui_moved", &place);
    let mut editor = bench.connected(&place);
    assert_eq!(bench.open_ports(), 1);
    unplug(&bench, &mut editor);
    assert!(editor.has("Link to device lost, next attempts at USB device with serial 77"));
    // The port closes before the first attempt, for which the time has not come.
    editor.until(|_| bench.open_ports() == 0);

    // Another device has the path of the first one.
    bench.set_ports(vec![usb(PORT, "Other", "78"), uart("ttyS0")]);
    bench.move_to("new");
    bench.device().simulator().restart();
    bench.device().unplug(None);
    let missing = "[port error]: Missing port with USB serial number 77";
    bench.pass_until(&mut editor, |editor| editor.has(missing));
    bench.pass(Duration::from_secs(5));
    editor.steps(20);
    assert_eq!(bench.opened(), [Path::new(PORT)]);

    let ports = vec![usb(PORT, "Other", "78"), usb("new", "Probe", "77")];
    bench.set_ports(ports);
    bench.pass_until(&mut editor, |editor| editor.has(RUNS));
    assert_eq!(bench.opened(), [PORT, "new"].map(Path::new));
    assert!(editor.has("new\nMaker Probe, serial 77"));
    assert!(editor.has("1 restart since the connection"));
    editor.close();
    drop(editor);

    // Of two ports of the device, the project has the last one.
    bench.set_ports(vec![usb(PORT, "Probe", "77"), usb("new", "Probe", "77")]);
    let mut editor = bench.open(&place);
    ask(&mut editor);
    let last = format!("new, Maker Probe, serial 77{LAST}");
    assert!(is_chosen(&editor, &last));
}

#[test]
fn a_new_path_belongs_to_the_project_of_the_board() {
    let place = Place::new();
    let other = Place::new();
    let bench = Bench::running("gui_moved_other", &place);
    let mut editor = bench.connected(&place);
    editor.choice.replace(Some(other.path(PROJECT)));
    editor.key(Modifiers::COMMAND, Key::O);
    editor.until(|editor| editor.has(RUNS));
    unplug(&bench, &mut editor);
    bench.set_ports(vec![usb("new", "Probe", "77")]);
    bench.move_to("new");
    bench.device().unplug(None);
    bench.pass_until(&mut editor, |editor| editor.has(RUNS));
    editor.press("Disconnect");
    ask(&mut editor);
    assert!(!is_chosen(&editor, "new, Maker Probe, serial 77"));
}

/// A board has a port for its log beside the one of the connection.
#[test]
fn the_interface_tells_two_ports_of_a_device_apart() {
    let place = Place::new();
    let bench = Bench::running("gui_interface", &place);
    let port = |path: &str, interface| usb_port(path, "Probe", "77", Some(interface));
    bench.set_ports(vec![port(PORT, 0), port("log", 2)]);
    let mut editor = bench.connected(&place);
    unplug(&bench, &mut editor);

    // The log is back first, at the old path of the other port.
    bench.set_ports(vec![port(PORT, 2)]);
    bench.move_to("new");
    bench.device().unplug(None);
    let missing = "[port error]: Missing port with USB serial number 77, interface 0";
    bench.pass_until(&mut editor, |editor| editor.has(missing));
    bench.set_ports(vec![port(PORT, 2), port("new", 0)]);
    bench.pass_until(&mut editor, |editor| editor.has(RUNS));
    assert_eq!(bench.opened(), [PORT, "new"].map(Path::new));
    editor.close();
    drop(editor);

    bench.set_ports(vec![port("new", 2), port("other", 0)]);
    let mut editor = bench.open(&place);
    ask(&mut editor);
    let last = format!("other, Maker Probe, serial 77, interface 0{LAST}");
    assert!(is_chosen(&editor, &last));
}

#[test]
fn a_usb_device_without_interfaces_is_tried_at_each_port() {
    let place = Place::new();
    let bench = Bench::running("gui_two", &place);
    let two = |a, b| {
        vec![
            usb("0", "Other", "78"),
            usb(a, "Probe", "77"),
            usb(b, "Probe", "77"),
        ]
    };
    bench.set_ports(two("a", PORT));
    let mut editor = bench.connected(&place);
    unplug(&bench, &mut editor);
    bench.device().unplug(None);
    bench.pass_until(&mut editor, |editor| editor.has(RUNS));
    // The last path is the first one.
    assert_eq!(bench.opened(), [PORT, PORT].map(Path::new));

    unplug(&bench, &mut editor);
    bench.set_ports(two("b", "c"));
    bench.move_to("c");
    bench.device().unplug(None);
    bench.pass_until(&mut editor, |editor| editor.has(RUNS));
    let opened = bench.opened();
    assert_eq!(opened[2..], ["b", "c"].map(Path::new));
    assert_eq!(bench.open_ports(), 1);
}

#[test]
fn a_port_without_a_serial_number_keeps_its_path() {
    let place = Place::new();
    let bench = Bench::running("gui_uart", &place);
    bench.set_ports(vec![uart(PORT)]);
    let mut editor = bench.connected(&place);
    unplug(&bench, &mut editor);
    assert!(editor.has("Link to device lost, next attempts at sim"));
    bench.set_ports(vec![uart("new")]);
    bench.move_to("new");
    bench.device().unplug(None);
    let missing = "[port error]: Missing port sim";
    bench.pass_until(&mut editor, |editor| editor.has(missing));

    // A USB device with a serial number at the path is another one, and is not opened.
    bench.set_ports(vec![usb(PORT, "Other", "78")]);
    let other = "[port error]: Other device at sim, USB serial number 78";
    bench.pass_until(&mut editor, |editor| editor.has(other));
    let count = bench.opened().len();
    bench.pass(Duration::from_secs(5));
    editor.steps(20);
    assert_eq!(bench.opened().len(), count);
    bench.set_ports(vec![uart(PORT)]);
    bench.move_to(PORT);
    bench.pass_until(&mut editor, |editor| editor.has(RUNS));
    assert!(bench.opened().iter().all(|port| port == Path::new(PORT)));
}

#[test]
fn the_list_is_in_the_order_of_the_numbers() {
    let place = Place::new();
    let bench = Bench::running("gui_order", &place);
    let port = |path: &str, serial, interface| usb_port(path, "Probe", serial, Some(interface));
    let listed = [
        uart("ttyS10"),
        port("ttyACM10", "77", 0),
        uart("ttyS2"),
        port("ttyACM2", "77", 2),
        port("ttyACM1", "78", 0),
    ];
    bench.set_ports(listed.to_vec());
    let mut editor = bench.open(&place);
    ask(&mut editor);
    let mut ports: Vec<(f32, String)> = Vec::new();
    for radio in editor.harness.query_all_by_role(Role::RadioButton) {
        let label = radio.accesskit_node().label().expect("port has a name");
        ports.push((radio.rect().top(), label));
    }
    ports.sort_by(|a, b| a.0.total_cmp(&b.0));
    let ports: Vec<&str> = ports.iter().map(|(_, port)| port.as_str()).collect();
    // The interface is there for a device with several ports.
    let expected = [
        "ttyACM1, Maker Probe, serial 78",
        "ttyACM2, Maker Probe, serial 77, interface 2",
        "ttyACM10, Maker Probe, serial 77, interface 0",
        "ttyS2",
        "ttyS10",
    ];
    assert_eq!(ports, expected);
}

#[test]
fn a_long_list_shows_the_proposed_port() {
    let place = Place::new();
    let bench = Bench::running("gui_long", &place);
    let mut editor = bench.connected(&place);
    editor.press("Disconnect");
    let others = (0..40).map(|index| usb(&format!("a{index}"), "Other", "78"));
    bench.set_ports(others.chain([usb(PORT, "Probe", "77")]).collect());
    ask(&mut editor);
    editor.wait(1.0);
    let place = |role, name: &str| editor.harness.get_by_role_and_label(role, name).rect();
    let proposed = place(Role::RadioButton, &format!("{PROBE}{LAST}"));
    let first = place(Role::RadioButton, "a0, Maker Other, serial 78");
    let heading = editor.harness.get_by_label("Port of the device:").rect();
    let button = place(Role::Button, "List again");
    assert!(proposed.top() > heading.bottom() && proposed.bottom() < button.top());
    assert!(first.bottom() < heading.top());
}

#[test]
fn a_silent_port_names_the_other_one_of_the_device() {
    let place = Place::new();
    let bench = Bench::running("gui_sibling", &place);
    let port = |path: &str, interface| usb_port(path, "Probe", "77", Some(interface));
    let connect = |editor: &mut Editor| {
        ask(editor);
        let name = editor.harness.query_all_by_role(Role::RadioButton);
        let mut names = name.filter_map(|node| node.accesskit_node().label());
        let name = names.find(|name| name.starts_with("log"));
        drop(names);
        editor.press_radio(&name.expect("port is in the list"));
        editor.steps(2);
        editor.press("Connect");
    };
    let mut editor = bench.open(&place);
    let silent = "[timeout error]: No reply to MGMT SESSION_ID: other protocol version possible, \
                  try tool of firmware release";
    for (ports, line) in [
        (
            vec![port("log", 2), port(PORT, 0)],
            Some("Device has another port: sim"),
        ),
        (
            vec![port("log", 2), port(PORT, 0), port("third", 4)],
            Some("Device has other ports: sim, third"),
        ),
        (vec![port("log", 2)], None),
    ] {
        bench.set_ports(ports);
        connect(&mut editor);
        bench.pass_until(&mut editor, |editor| editor.has(silent));
        match line {
            Some(line) => assert!(editor.has(line), "{}", editor.texts()),
            None => assert!(!editor.has_part("Device has")),
        }
    }
    assert!(bench.opened().iter().all(|port| port == Path::new("log")));
}

#[test]
fn a_port_that_does_not_open_gives_the_reason() {
    let place = Place::new();
    let bench = Bench::running("gui_no_open", &place);
    let mut editor = bench.open(&place);
    ask(&mut editor);
    editor.press_radio("ttyS0");
    editor.steps(2);
    editor.press("Connect");
    editor.until(|editor| editor.has("[port error]: Missing port ttyS0"));
    assert!(has_status(&editor, "Connection ended"));
    editor.press("Connect...");
    editor.until(|editor| editor.has("ttyS0"));
    assert!(!is_chosen(&editor, "ttyS0"), "no device has answered there");
}

#[test]
fn a_disconnect_ends_a_request_that_waits() {
    let place = Place::new();
    let bench = Bench::running("gui_disconnect", &place);
    let mut editor = bench.connected(&place);
    bench.silence(true);
    bench.pass(Duration::from_millis(1500));
    editor.steps(5);
    editor.press("Disconnect");
    assert!(has_status(&editor, "Not connected"));

    // The next connection waits for the port of the last one.
    bench.silence(false);
    bench.run_on();
    let closed = |bench: &Bench| {
        let now = bench.device().simulator().clock().now();
        std::thread::sleep(Duration::from_millis(5));
        bench.device().simulator().clock().now() == now
    };
    editor.until(|_| closed(&bench));
    bench.pass(Duration::ZERO);
    bench.connect(&mut editor);
    assert!(editor.has(RUNS));
}

#[test]
fn a_disconnect_ends_the_session_of_the_device() {
    let place = Place::new();
    let bench = Bench::running("gui_farewell", &place);
    let mut editor = bench.connected(&place);
    let count = bench.device().simulator().requests().len();
    let start = Instant::now();
    editor.close();
    assert!(start.elapsed() < PROMPT, "{:?}", start.elapsed());
    let requests = bench.device().simulator().requests();
    let last = &requests[count..].last().expect("thread sends a request");
    // MGMT SESSION with the ID 0.
    assert_eq!(last.packet[last.packet.len() - 4..], [0; 4], "{last:?}");
}

#[test]
fn the_window_closes_while_a_device_is_silent() {
    let place = Place::new();
    for is_stuck in [false, true] {
        let bench = Bench::running("gui_close", &place);
        let mut editor = bench.connected(&place);
        bench.silence(true);
        bench.pass(Duration::from_millis(1500));
        editor.steps(5);
        if !is_stuck {
            bench.run_on();
        }
        let start = Instant::now();
        editor.close();
        assert!(start.elapsed() < PROMPT, "{:?}", start.elapsed());
        bench.run_on();
    }
}

#[test]
fn a_window_without_a_device_rests() {
    let place = Place::new();
    let bench = Bench::running("gui_rest", &place);
    let mut editor = bench.open(&place);
    open_panel(&mut editor);
    editor.settle();
    editor.wait(4.0);
    let delay = |editor: &Editor| {
        let outputs = &editor.harness.output().viewport_output;
        outputs[&ViewportId::ROOT].repaint_delay
    };
    assert_eq!(delay(&editor), Duration::MAX);
    bench.connect(&mut editor);
    editor.settle();
    // The next state wakes the window.
    editor.wait(2.0);
    assert!(delay(&editor) >= Duration::from_millis(900));
}

#[test]
fn the_smallest_window_has_the_state_of_the_device() {
    let place = Place::new();
    let bench = Bench::running("gui_small", &place);
    let mut editor = bench.connected(&place);
    editor.harness.set_size(vec2(720.0, 440.0));
    editor.apply(OTHER_ARGUMENT);
    bench.pass_until(&mut editor, |editor| {
        has_status(editor, &target("other configuration"))
    });
    let window = editor.harness.ctx.content_rect();
    let place = |name: &str| editor.harness.get_by_label(name).rect();
    let device = place(&target("other configuration"));
    assert!(window.contains_rect(device), "{device:?}");
    let problems = editor.harness.get_by_label_contains("No problems").rect();
    let unsaved = editor
        .harness
        .get_by_label_contains("Unsaved changes")
        .rect();
    assert!(unsaved.right() <= device.left() && device.right() <= problems.left());
}

#[test]
fn a_device_with_nothing_loaded_runs_no_project() {
    let place = Place::new();
    let catalog = place.path("catalog");
    let bench = Bench::new(Device::new(&catalog));
    let editor = bench.connected(&place);
    // The boot file includes a file that the card does not have.
    assert!(editor.has_part("stopped at "), "{}", editor.texts());
    assert!(editor.has("Load stopped, device runs no complete configuration"));
}

/// Returns the places of what the panel has in every state of a connection.
fn head(editor: &Editor) -> [Rect; 5] {
    let names = [
        "Disconnect",
        "Update firmware...",
        "Live values",
        "Deploy...",
        "Restart device...",
    ];
    names.map(|name| {
        let nodes = editor.harness.query_all_by_label(name);
        // The menu of the window is closed, so the panel has the only one.
        let places: Vec<Rect> = nodes.map(|node| node.rect()).collect();
        assert_eq!(places.len(), 1, "{name}");
        places[0]
    })
}

#[test]
fn a_lost_link_moves_no_button() {
    let place = Place::new();
    let bench = Bench::running("gui_steady_lost", &place);
    let mut editor = bench.connected(&place);
    bench.pass_comparison(&mut editor);
    let before = head(&editor);
    let files = editor.harness.get_by_label("Open files").rect();
    bench.device().unplug(Some(0));
    bench.pass_until(&mut editor, |editor| editor.has_part("Link to device lost"));
    editor.steps(2);
    assert_eq!(head(&editor), before);
    let lost = editor.harness.get_by_label_contains("Link to device lost");
    assert!(lost.rect().top() > before[4].bottom());

    bench.device().unplug(None);
    bench.pass_until(&mut editor, |editor| editor.has(RUNS));
    editor.steps(2);
    assert_eq!(head(&editor), before);
    let after = editor.harness.get_by_label("Open files").rect();
    assert_eq!(after, files);

    // The way to a connection has the place of the way out of it.
    editor.press("Disconnect");
    let connect = editor.harness.get_by_label("Connect...").rect();
    assert_eq!(connect.min, before[0].min);
    for (name, place) in [
        ("Update firmware...", before[1]),
        ("Live values", before[2]),
    ] {
        assert_eq!(editor.harness.get_by_label(name).rect(), place, "{name}");
    }
}

#[test]
fn the_end_of_the_comparison_moves_no_button() {
    let place = Place::new();
    let bench = Bench::running("gui_steady_compared", &place);
    let mut editor = bench.connected(&place);
    assert!(!editor.has("Device has the values of the project"));
    let before = head(&editor);
    let files = editor.harness.get_by_label("Open files").rect();
    bench.pass_comparison(&mut editor);
    editor.steps(2);
    assert_eq!(head(&editor), before);
    let after = editor.harness.get_by_label("Open files").rect();
    assert_eq!(after, files);
}

/// The buttons stay when the user scrolls to the end of the panel. In a low panel, they would
/// leave no place for the rest, and scroll with it.
#[test]
fn a_scroll_leaves_the_buttons() {
    const LAST: &str = "Device has the values of the project";
    let place = Place::new();
    let bench = Bench::running("gui_steady_scroll", &place);
    let mut editor = bench.connected(&place);
    bench.pass_comparison(&mut editor);
    for (height, stays) in [(480.0, true), (260.0, false)] {
        editor.harness.set_size(vec2(1200.0, height));
        editor.steps(3);
        editor.reveal("Disconnect");
        let before = head(&editor);
        let files = editor.harness.get_by_label("Open files").rect();
        editor.reveal(LAST);
        let after = editor.harness.get_by_label("Open files").rect();
        assert!(after.top() < files.top(), "no scroll at {height}");
        assert_eq!(head(&editor) == before, stays, "{height}");
        let last = editor.harness.get_by_label(LAST).rect();
        assert!(last.bottom() < height, "{last} at {height}");
    }
}
