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
//! Files of a device: the tree, the window with a file, and copies on the computer.

#[path = "support/device.rs"]
mod device;
mod support;

use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use nfcp::simulator::{Fault, Port, Trigger};

use device::{Bench, Device};
use support::{Editor, PROJECT, Place};

/// Numbers of the class and of its operations.
const FILE: u8 = 2;
const LIST: u8 = 1;
const OPEN: u8 = 2;
const READ: u8 = 3;
const CLOSE: u8 = 5;
/// Status of the device without a session.
const NO_SESSION: u8 = 13;
const MIB: usize = 1024 * 1024;

/// Returns the operations with files since a request.
fn files(bench: &Bench, start: usize) -> Vec<u8> {
    let operations = bench.device().operations(start).into_iter();
    let files = operations.filter(|(class, _)| *class == FILE);
    files.map(|(_, op)| op).collect()
}

fn count(bench: &Bench) -> usize {
    bench.device().simulator().requests().len()
}

/// Checks every request that the device has got.
#[track_caller]
fn assert_only_reads(bench: &Bench) {
    for request in bench.device().simulator().requests() {
        let (class, op) = (request.packet[0] >> 2, request.packet[1]);
        let is_read = match (class, op) {
            // SESSION_ID
            (0, 0) => true,
            (1, _) | (4, _) => true,
            // SUMMARY and LIST
            (5, 0 | 1) => true,
            (FILE, OPEN) => request.packet[3] == 0,
            (FILE, 0 | LIST | READ | CLOSE | 9) => true,
            _ => false,
        };
        assert!(is_read, "{request:?}");
    }
}

fn bench(name: &str, place: &Place) -> Bench {
    let bench = Bench::running(name, place);
    let simulator = bench.device().simulator();
    simulator.put("/ext/log/a.txt", b"first\nsecond line\n");
    simulator.put("/ext/log/b.bin", &[0, 1, 2, b'A', 0xff]);
    simulator.put("/ext/log/empty", b"");
    bench
}

fn has_button(editor: &Editor, name: &str) -> bool {
    let mut buttons = editor
        .harness
        .query_all_by_role_and_label(Role::Button, name);
    buttons.next().is_some()
}

/// Opens the directories down to `/ext/log`.
fn open_log(bench: &Bench, editor: &mut Editor) {
    bench.act(editor, "Open files", "Open /ext");
    bench.act(editor, "Open /ext", "Open /ext/log");
    bench.act(editor, "Open /ext/log", "Show /ext/log/a.txt");
}

/// Stores a file that takes `parts` requests.
fn slow_file(bench: &Bench, parts: usize) -> Vec<u8> {
    let bytes: Vec<u8> = (0..parts * 504).map(|index| (index / 7) as u8).collect();
    bench.device().simulator().put("/ext/log/slow", &bytes);
    bytes
}

/// Begins the read of the slow file, and stops within it.
fn begin_slow(bench: &Bench, editor: &mut Editor) {
    let simulator = bench.device().simulator();
    // Each part takes a time of the simulation.
    simulator.configure(|setup| setup.latency = Duration::from_millis(2));
    editor.reveal("Show /ext/log/slow");
    editor.press("Show /ext/log/slow");
    bench.pass_until(editor, |editor| {
        editor.has_part(" of 1008000 bytes") && !editor.has_part("Read 0 of")
    });
    assert!(editor.has("Cancel"));
}

#[test]
fn the_device_gets_no_request_before_the_user_opens_a_directory() {
    let place = Place::new();
    let bench = bench("files_quiet", &place);
    let mut editor = bench.connected(&place);
    bench.pass_comparison(&mut editor);
    let start = count(&bench);
    let shown = editor.texts();
    for _ in 0..10 {
        bench.pass(Duration::from_secs(1));
        editor.wait(0.2);
    }
    assert!(files(&bench, start).is_empty(), "{shown}");
    assert!(has_button(&editor, "Open files"));

    bench.act(&mut editor, "Open files", "Open /ext");
    // Two volumes, and the end.
    assert_eq!(files(&bench, start), [LIST; 3]);
    let start = count(&bench);
    bench.pass(Duration::from_secs(2));
    editor.wait(0.5);
    editor.press("Close files");
    assert!(!has_button(&editor, "Open /ext"));
    assert!(files(&bench, start).is_empty());
    assert_only_reads(&bench);
}

#[test]
fn the_tree_has_names_sizes_and_access() {
    let place = Place::new();
    let bench = bench("files_tree", &place);
    let simulator = bench.device().simulator();
    let long = "x".repeat(600);
    simulator.put(&format!("/ext/log/{long}"), b"");
    simulator.put(&format!("/ext/log/{}", "y".repeat(60)), b"");
    simulator.put("/ext/log/bad\u{7}name", b"");
    let mut editor = bench.connected(&place);
    editor.harness.set_size(eframe::egui::vec2(1400.0, 1400.0));
    open_log(&bench, &mut editor);
    // Of the volume `int`.
    assert!(editor.has("read-only"));
    assert!(editor.has("name") && editor.has("bytes") && editor.has("18"));
    assert!(has_button(&editor, "Show /ext/log/bad\\u{7}name"));
    let cut = editor.harness.query_all_by_role(Role::Button);
    let cut = cut.filter_map(|node| {
        let node = node.accesskit_node();
        let name = node.label()?;
        node.is_disabled().then_some(name)
    });
    let cut: Vec<String> = cut.filter(|name| name.starts_with(['x', 'y'])).collect();
    assert_eq!(cut.len(), 2, "{cut:?}");
    assert!(
        cut[0].ends_with("x...") && cut[1] == "y".repeat(60),
        "{cut:?}"
    );

    // A new file appears with another read of the directory only.
    simulator.put("/ext/log/new", b"1");
    bench.pass(Duration::from_secs(2));
    editor.wait(0.5);
    assert!(!has_button(&editor, "Show /ext/log/new"));
    bench.act(&mut editor, "Read /ext/log again", "Show /ext/log/new");

    // The error stands at the directory, and the others stay.
    editor.press("Close /ext/log");
    simulator.inject(Fault::Fail(11), Trigger::on(FILE, LIST));
    let error = "[device error]: FILE LIST: Storage error";
    bench.act(&mut editor, "Open /ext/log", error);
    assert!(has_button(&editor, "Open /int"));
    let row = |name: &str| editor.harness.get_by_label(name).rect();
    let (own, error) = (row("Close /ext/log"), row(error));
    assert!(error.top() >= own.bottom() - 2.0 && error.top() < own.bottom() + 20.0);
    bench.act(&mut editor, "Read /ext/log again", "Show /ext/log/new");
    assert_only_reads(&bench);
}

#[test]
fn a_file_shows_as_text_or_as_bytes() {
    let place = Place::new();
    let bench = bench("files_content", &place);
    let large = vec![0; 70_000];
    bench.device().simulator().put("/ext/log/large", &large);
    let mut editor = bench.connected(&place);
    open_log(&bench, &mut editor);
    bench.act(&mut editor, "Show /ext/log/a.txt", "second line");
    assert!(editor.has("/ext/log/a.txt") && editor.has("18 bytes"));
    assert!(editor.has_part("first") && editor.has("2 ") && !editor.has("3 "));
    bench.act(&mut editor, "Show /ext/log/b.bin", "Not a text:");
    let dump = "00000000  00 01 02 41 ff ";
    assert!(editor.has_part(dump) && editor.has_part("...A."));
    bench.act(&mut editor, "Show /ext/log/empty", "File is empty");
    assert!(editor.has("0 bytes"));
    bench.act(
        &mut editor,
        "Show /ext/log/large",
        "Not a text, first 64 KiB:",
    );
    assert!(editor.has("70000 bytes"));

    // The error is in the window and at the entry.
    let simulator = bench.device().simulator();
    simulator.inject(Fault::Fail(2), Trigger::on(FILE, OPEN));
    let error = "[device error]: FILE OPEN: Not found";
    bench.act(&mut editor, "Show /ext/log/a.txt", error);
    assert_eq!(editor.harness.query_all_by_label(error).count(), 2);
    editor.key(Modifiers::NONE, Key::Escape);
    assert!(!editor.has(error) && !editor.has("File of the device"));
    assert_only_reads(&bench);
}

#[test]
fn a_read_goes_on_beside_the_log_and_the_state() {
    let place = Place::new();
    let bench = bench("files_beside", &place);
    let bytes = slow_file(&bench, 2000);
    let mut editor = bench.connected(&place);
    // Every row of the tree is in view.
    editor.harness.set_size(eframe::egui::vec2(1400.0, 1400.0));
    open_log(&bench, &mut editor);
    editor.click("Log");
    begin_slow(&bench, &mut editor);
    let simulator = bench.device().simulator();
    simulator.log("main", "during the read");
    simulator.configure(|setup| setup.heap_used = 4321);
    let start = count(&bench);
    bench.pass_until(&mut editor, |editor| {
        editor.has("4321 of 65536 bytes") && editor.has_part("main: during the read")
    });
    assert!(editor.has_part("Read ") && editor.has("Cancel"));
    // A listing works beside the open file.
    bench.act(&mut editor, "Open /int", "Open /int/modules");
    assert!(editor.has("Cancel"));
    assert!(!files(&bench, start).contains(&OPEN));
    bench.pass_until(&mut editor, |editor| editor.has_part("Not a text"));
    assert!(editor.has(&format!("{} bytes", bytes.len())));
    assert_eq!(files(&bench, start).last(), Some(&CLOSE));
    assert_only_reads(&bench);
}

#[test]
fn a_cancel_closes_the_file_of_the_device() {
    let place = Place::new();
    let bench = bench("files_cancel", &place);
    slow_file(&bench, 2000);
    let mut editor = bench.connected(&place);
    open_log(&bench, &mut editor);
    for is_window in [false, true] {
        begin_slow(&bench, &mut editor);
        let start = count(&bench);
        if is_window {
            editor.key(Modifiers::NONE, Key::Escape);
            assert!(!editor.has("File of the device"));
        } else {
            editor.press("Cancel");
            assert!(editor.has("[file error]: Read cancelled by user"));
        }
        bench.pass_until(&mut editor, |_| files(&bench, start).contains(&CLOSE));
        let start = count(&bench);
        bench.pass(Duration::from_secs(1));
        editor.wait(0.5);
        assert!(files(&bench, start).is_empty());
    }

    // Another file takes the place of the one that is read.
    begin_slow(&bench, &mut editor);
    bench.act(&mut editor, "Show /ext/log/a.txt", "second line");
    assert!(editor.has("/ext/log/a.txt") && !editor.has("Cancel"));
    assert_only_reads(&bench);
}

#[test]
fn a_lost_link_ends_a_read() {
    let place = Place::new();
    let bench = bench("files_lost", &place);
    slow_file(&bench, 2000);
    let mut editor = bench.connected(&place);
    open_log(&bench, &mut editor);
    begin_slow(&bench, &mut editor);
    bench.device().unplug(Some(0));
    bench.pass_until(&mut editor, |editor| editor.has_part("Link to device lost"));
    assert!(editor.has("[transport error]: Port removed"));
    assert!(!editor.has("Cancel") && !has_button(&editor, "Close files"));
    bench.device().unplug(None);
    bench.pass_until(&mut editor, |editor| editor.has("Device runs this project"));
    // The tree is closed, and nothing is read by itself.
    assert!(has_button(&editor, "Open files"));
    bench.pass_comparison(&mut editor);
    let start = count(&bench);
    bench.pass(Duration::from_secs(2));
    editor.wait(0.5);
    assert!(files(&bench, start).is_empty());
    open_log(&bench, &mut editor);
    bench.act(&mut editor, "Show /ext/log/a.txt", "second line");
    assert_only_reads(&bench);
}

/// On a UART, the link stays, and only the session tells of the restart.
#[test]
fn a_restart_ends_a_read_and_marks_a_file_as_old() {
    let place = Place::new();
    let project = device::project("files_restart", &place);
    for port in [Port::Uart, Port::UsbCdc] {
        let device = Device::with_port(&project.root.join("catalog"), port, true);
        device.hold(&project.built());
        let bench = Bench::new(device);
        let simulator = bench.device().simulator();
        simulator.put("/ext/log/a.txt", b"first\nsecond line\n");
        slow_file(&bench, 2000);
        let mut editor = bench.connected(&place);
        open_log(&bench, &mut editor);
        begin_slow(&bench, &mut editor);
        bench.device().restart();
        bench.pass_until(&mut editor, |editor| {
            editor.has("1 restart since the connection")
        });
        let error = match port {
            Port::Uart => "[session error]: Session state lost",
            Port::UsbCdc => "[transport error]: Port removed",
        };
        assert!(editor.has_part(error), "{}", editor.texts());
        assert!(has_button(&editor, "Open files"));

        let old = "Read before the last restart, load or loss of the link";
        bench.pass_until(&mut editor, |editor| editor.has("complete"));
        open_log(&bench, &mut editor);
        bench.act(&mut editor, "Show /ext/log/a.txt", "second line");
        assert!(!editor.has(old));
        bench.device().restart();
        bench.pass_until(&mut editor, |editor| editor.has(old));
        assert!(editor.has_part("second line"));
        assert_only_reads(&bench);
    }
}

/// The second read has an answer, also when the device never gets it.
#[test]
fn a_restart_between_two_reads_ends_the_second_one() {
    let place = Place::new();
    let project = device::project("files_restart_close", &place);
    let device = Device::with_port(&project.root.join("catalog"), Port::Uart, true);
    device.hold(&project.built());
    let bench = Bench::new(device);
    let simulator = bench.device().simulator();
    simulator.put("/ext/log/a.txt", b"first\nsecond line\n");
    slow_file(&bench, 2000);
    let mut editor = bench.connected(&place);
    open_log(&bench, &mut editor);
    begin_slow(&bench, &mut editor);

    // The close finds no session, and the client asks for a new one.
    simulator.configure(|setup| setup.latency = Duration::from_millis(100));
    simulator.inject(Fault::Fail(NO_SESSION), Trigger::on(FILE, CLOSE));
    let start = count(&bench);
    editor.press("Show /ext/log/a.txt");
    let end = Instant::now() + Duration::from_secs(20);
    while !files(&bench, start).contains(&CLOSE) {
        assert!(Instant::now() < end, "{}", editor.texts());
        bench.pass(Duration::from_millis(10));
        std::thread::sleep(Duration::from_millis(1));
    }
    simulator.inject(Fault::RestartBefore, Trigger::on(0, 0));
    bench.pass_until(&mut editor, |editor| {
        editor.has("1 restart since the connection")
    });
    let error = "[session error]: Session state lost";
    assert!(editor.has_part(error), "{}", editor.texts());
    assert!(editor.has("/ext/log/a.txt") && !editor.has("Cancel"));

    bench.pass_until(&mut editor, |editor| editor.has("complete"));
    open_log(&bench, &mut editor);
    bench.act(&mut editor, "Show /ext/log/a.txt", "second line");
    assert_only_reads(&bench);
}

#[test]
fn a_file_above_the_limit_is_refused_before_the_read() {
    let place = Place::new();
    let bench = bench("files_limit", &place);
    let simulator = bench.device().simulator();
    simulator.put("/ext/log/huge", &vec![b'a'; 16 * MIB + 1]);
    let mut editor = bench.connected(&place);
    open_log(&bench, &mut editor);
    let start = count(&bench);
    let error = "[file error]: File too large, 16777217 bytes, limit 16 MiB";
    bench.act(&mut editor, "Show /ext/log/huge", error);
    assert_eq!(files(&bench, start), [OPEN, CLOSE]);

    // The largest one that is read, with lines of 64 bytes.
    let line = format!("{}\n", "b".repeat(63));
    simulator.put("/ext/log/huge", line.repeat(16 * MIB / 64).as_bytes());
    let start = Instant::now();
    bench.act(&mut editor, "Show /ext/log/huge", "bbbb");
    println!("16 MiB in {:?}", start.elapsed());
    let start = Instant::now();
    editor.steps(10);
    println!("frame with 16 MiB: {:?}", start.elapsed() / 10);
    assert!(editor.has("16777216 bytes"));
    assert_only_reads(&bench);
}

#[test]
fn a_copy_has_the_bytes_of_the_file() {
    let place = Place::new();
    let bench = bench("files_copy", &place);
    let bytes = slow_file(&bench, 100);
    let mut editor = bench.connected(&place);
    open_log(&bench, &mut editor);
    bench.act(&mut editor, "Show /ext/log/slow", "Not a text");
    editor.settle();
    // A cancelled dialog writes nothing.
    editor.press("Save copy...");
    assert_eq!(editor.copy_name.take().as_deref(), Some("slow"));
    assert!(!editor.has("Saved copy"));

    let target = place.path("copy.bin");
    editor.choice.replace(Some(target.clone()));
    editor.press("Save copy...");
    editor.steps(5);
    assert!(editor.has("Saved copy"));
    assert_eq!(fs::read(&target).expect("copy is there"), bytes);

    // The dialog has asked about the file that is there, which is longer.
    bench.act(&mut editor, "Show /ext/log/a.txt", "second line");
    editor.settle();
    editor.choice.replace(Some(target.clone()));
    // The content of the moment of the press counts.
    editor.is_choosing.set(true);
    editor.press("Save copy...");
    bench.act(&mut editor, "Show /ext/log/b.bin", "Not a text:");
    editor.is_choosing.set(false);
    editor.steps(5);
    assert_eq!(
        fs::read(&target).expect("copy is there"),
        b"first\nsecond line\n"
    );

    editor.choice.replace(Some(place.path("missing/copy.bin")));
    editor.press("Save copy...");
    editor.steps(5);
    let error = "[io error]: Cannot write copy, entity not found";
    assert!(editor.has(error), "{}", editor.texts());
    assert_only_reads(&bench);
}

/// The device has one open file, which the read for the comparison would close.
#[test]
fn a_comparison_waits_for_the_end_of_a_read() {
    let place = Place::new();
    let bench = bench("files_digest", &place);
    let bytes = slow_file(&bench, 2000);
    let device = bench.device();
    device.stop_at("/ext/nf/bench_lib.nfnet", 39, "Cannot start block");
    device.restart();
    device.simulator().advance(Duration::from_secs(1));
    // Without a project, there is nothing to compare.
    let mut editor = bench.start(&place, None);
    // The bar below the tree can cover its last row in a lower window.
    editor.harness.set_size(eframe::egui::vec2(1200.0, 900.0));
    bench.connect(&mut editor);
    open_log(&bench, &mut editor);
    begin_slow(&bench, &mut editor);
    let start = count(&bench);
    editor.choice.replace(Some(place.path(PROJECT)));
    editor.key(Modifiers::COMMAND, Key::O);
    editor.until(|editor| editor.has_part("Comparing /ext/nf/bench_lib.nfnet"));
    assert!(editor.has("Cancel"));
    bench.pass_until(&mut editor, |editor| {
        editor.has("Show block filt in system.nfgraph")
    });
    assert!(editor.has(&format!("{} bytes", bytes.len())));
    let own = files(&bench, start);
    let close = own.iter().position(|op| *op == CLOSE);
    assert_eq!(
        own.iter().position(|op| *op == OPEN),
        close.map(|at| at + 1)
    );
    assert_only_reads(&bench);
}

/// Real time after which the window tells that a state is old.
const OLD: Duration = Duration::from_millis(3100);

/// The age of the state grows without a message of the device, also between the press and the
/// release of a button.
#[test]
fn the_age_of_the_state_moves_no_button() {
    let place = Place::new();
    let bench = Bench::running("gui_files_age", &place);
    let mut editor = bench.connected(&place);
    bench.pass_comparison(&mut editor);
    editor.reveal("Open files");
    let before = editor.harness.get_by_label("Open files").rect();
    editor.harness.get_by_label("Open files").click();
    thread::sleep(OLD);
    editor.steps(3);
    assert!(editor.has_part("s old"));
    assert!(!editor.has("Open files"), "the click has missed the button");
    let after = editor.harness.get_by_label("Close files").rect();
    assert_eq!(before.min, after.min);

    // A reading makes the state fresh again.
    bench.pass(Duration::from_secs(2));
    editor.until(|editor| !editor.has_part("s old"));
    let fresh = editor.harness.get_by_label("Close files").rect();
    assert_eq!(before.min, fresh.min);
}
