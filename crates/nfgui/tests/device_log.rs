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
//! Panel with the log of a device: its lines, its gaps, the search and the scrolling.

#[path = "support/device.rs"]
mod device;
mod support;

use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::{Role, Toggled};
use eframe::egui::{Event, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use nfcp::Clock;
use nfcp::simulator::Port;

use device::{Bench, Device};
use support::{Editor, Place};

const CONNECTED: &str = "-- Connected --";
const LOST: &str = "-- Link lost --";
const AGAIN: &str = "-- Connected again, log lines missed --";
const RESTARTED: &str = "-- Device restarted, first log lines missed --";
/// Characters before the text of a row: the time and a space.
const TIME: usize = 11;

/// Returns the rows of the panel in view with their times, from the top.
fn timed_rows(editor: &Editor) -> Vec<(f64, String)> {
    let mut rows = Vec::new();
    for node in editor.harness.query_all_by_role(Role::Label) {
        let own = node.accesskit_node();
        let Some(text) = own.value().or_else(|| own.label()) else {
            continue;
        };
        let time = text.get(..TIME).and_then(|time| time.strip_suffix("  "));
        if let Some(time) = time.and_then(|time| time.trim().parse().ok()) {
            rows.push((node.rect().top(), (time, text[TIME..].to_owned())));
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, row)| row).collect()
}

fn rows(editor: &Editor) -> Vec<String> {
    timed_rows(editor).into_iter().map(|(_, row)| row).collect()
}

/// Returns the height at which a row is.
fn top_of(editor: &Editor, text: &str) -> f32 {
    editor.harness.get_by_label_contains(text).rect().top()
}

fn has_row(editor: &Editor, text: &str) -> bool {
    rows(editor).iter().any(|row| row == text)
}

fn show_log(editor: &mut Editor) {
    editor.click("Log");
    // More rows than the default height has.
    let edge = editor.harness.get_by_label("Log").rect().top() - 2.0;
    let x = editor.harness.ctx.content_rect().center().x;
    editor.drag_at((x, edge).into(), (x, edge - 250.0).into());
}

fn log(bench: &Bench, text: &str) {
    bench.device().simulator().log("main", text);
}

/// Lets time pass until `last` is the last line of the list, which can be out of view.
#[track_caller]
fn receive(bench: &Bench, editor: &mut Editor, last: &str) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        bench.pass(Duration::from_millis(200));
        let copied = editor.clipboard(|harness| {
            let button = harness.get_by_role_and_label(Role::Button, "Copy log");
            // The pointer stays, so that the list has no other input.
            button.click_accesskit();
        });
        let copied = copied.expect("lines are on the clipboard");
        if copied.lines().last().map(|line| &line[TIME..]) == Some(last) {
            break;
        }
        assert!(Instant::now() < end, "{last} is not in the list");
        thread::sleep(Duration::from_millis(1));
    }
    // A change of the view can need a frame after the one with the lines.
    editor.steps(3);
}

fn is_following(editor: &Editor) -> bool {
    let button = editor
        .harness
        .get_by_role_and_label(Role::Button, "Follow log");
    button.accesskit_node().toggled() == Some(Toggled::True)
}

fn wheel(editor: &mut Editor, lines: f32) {
    let place = editor.harness.get_by_label("Search log").rect();
    editor.pointer(place.left_bottom() + vec2(30.0, 60.0));
    editor.harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, lines),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    });
    // egui spreads a turn of the wheel over some frames.
    editor.wait(0.5);
}

#[test]
fn an_empty_panel_tells_how_to_connect() {
    let place = Place::new();
    let bench = Bench::running("log_empty", &place);
    let mut editor = bench.open(&place);
    editor.click("Log");
    assert!(editor.has_part("Connect device in the menu"));
    assert!(!editor.has("Search log"));
    bench.connect(&mut editor);
    assert_eq!(rows(&editor), [CONNECTED]);
}

#[test]
fn the_lines_have_the_order_and_the_time_of_their_arrival() {
    let place = Place::new();
    let bench = Bench::running("log_order", &place);
    let mut editor = bench.connected(&place);
    show_log(&mut editor);
    log(&bench, "a\tb\u{1b}[1m");
    bench.pass_until(&mut editor, |editor| rows(editor).len() == 2);
    bench.pass(Duration::from_secs(5));
    let clock = bench.device().simulator().clock();
    let end = Instant::now() + Duration::from_secs(20);
    let start = clock.now();
    while clock.now() < start + Duration::from_secs(4) {
        assert!(Instant::now() < end);
        editor.steps(1);
    }
    log(&bench, "second");
    log(&bench, "third");
    bench.pass_until(&mut editor, |editor| rows(editor).len() == 4);
    let shown = timed_rows(&editor);
    let texts: Vec<&str> = shown.iter().map(|(_, text)| text.as_str()).collect();
    // A control character cannot act on the window.
    let first = "main: a b\\u{1b}[1m";
    assert_eq!(texts, [CONNECTED, first, "main: second", "main: third"]);
    assert!(shown.is_sorted_by(|a, b| a.0 <= b.0), "{shown:?}");
    assert!(shown[2].0 - shown[1].0 >= 3.0, "{shown:?}");
}

#[test]
fn a_lost_link_and_a_restart_have_marks() {
    let place = Place::new();
    let bench = Bench::running("log_gaps", &place);
    let mut editor = bench.connected(&place);
    show_log(&mut editor);
    log(&bench, "last");
    bench.pass_until(&mut editor, |editor| has_row(editor, "main: last"));
    bench.silence(true);
    bench.pass_until(&mut editor, |editor| has_row(editor, LOST));
    bench.silence(false);
    bench.pass_until(&mut editor, |editor| has_row(editor, AGAIN));
    let mut expected = vec![CONNECTED, "main: last", LOST, AGAIN];
    assert_eq!(rows(&editor), expected);

    // The port of the device goes with its restart.
    log(&bench, "crash");
    bench.pass_until(&mut editor, |editor| has_row(editor, "main: crash"));
    bench.device().restart();
    bench.pass_until(&mut editor, |editor| has_row(editor, RESTARTED));
    log(&bench, "boot");
    bench.pass_until(&mut editor, |editor| has_row(editor, "main: boot"));
    expected.extend(["main: crash", LOST, AGAIN, RESTARTED, "main: boot"]);
    assert_eq!(rows(&editor), expected);
}

/// The link stays, and the lines of both sessions come one after the other.
#[test]
fn a_restart_on_a_uart_divides_the_lines() {
    let place = Place::new();
    let project = device::project("log_uart", &place);
    let device = Device::with_port(&project.root.join("catalog"), Port::Uart, true);
    device.hold(&project.built());
    let bench = Bench::new(device);
    let mut editor = bench.connected(&place);
    show_log(&mut editor);
    let simulator = bench.device().simulator();
    simulator.configure(|setup| {
        setup.boot_time = Duration::from_millis(100);
        setup.load_time = Duration::from_millis(100);
    });
    log(&bench, "crash");
    bench.device().restart();
    simulator.log_every(Duration::from_millis(10));
    // The first line of the new session can come after the mark.
    let is_tick = |row: &String| row.starts_with("timer: tick ");
    bench.pass_until(&mut editor, |editor| rows(editor).iter().any(is_tick));
    let shown = rows(&editor);
    assert_eq!(
        shown[..3],
        [CONNECTED, "main: crash", RESTARTED],
        "{shown:?}"
    );
    assert!(is_tick(&shown[3]), "{shown:?}");
}

/// The thread learns of the new session at different times after the last line of the old one,
/// also before it has taken this line.
#[test]
fn the_last_line_of_a_session_is_before_its_restart() {
    let place = Place::new();
    let project = device::project("log_last", &place);
    let device = Device::with_port(&project.root.join("catalog"), Port::Uart, true);
    device.hold(&project.built());
    let bench = Bench::new(device);
    let mut editor = bench.connected(&place);
    show_log(&mut editor);
    let simulator = bench.device().simulator();
    simulator.configure(|setup| {
        setup.boot_time = Duration::ZERO;
        setup.load_time = Duration::ZERO;
    });
    let clock = simulator.clock();
    for round in 0..40 {
        let start = clock.now();
        let step = Duration::from_millis(13) * round;
        bench.pass(step);
        let end = Instant::now() + Duration::from_secs(20);
        while clock.now() < start + step {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(1));
        }
        editor.press("Clear log");
        log(&bench, "crash");
        bench.device().restart();
        bench.pass_until(&mut editor, |editor| has_row(editor, RESTARTED));
        assert_eq!(rows(&editor), ["main: crash", RESTARTED], "round {round}");
    }
}

#[test]
fn the_lines_stay_after_the_end_of_the_connection() {
    let place = Place::new();
    let bench = Bench::running("log_stay", &place);
    let mut editor = bench.connected(&place);
    show_log(&mut editor);
    log(&bench, "first");
    bench.pass_until(&mut editor, |editor| has_row(editor, "main: first"));
    editor.click("Device");
    editor.press("Disconnect");
    assert_eq!(rows(&editor), [CONNECTED, "main: first"]);

    bench.run_on();
    editor.until(|_| bench.open_ports() == 0);
    bench.pass(Duration::ZERO);
    bench.connect(&mut editor);
    let mut expected = vec![CONNECTED, "main: first", CONNECTED];
    assert_eq!(rows(&editor), expected);

    // Another chip ends the connection, and its lines do not appear.
    bench.device().unplug(Some(0));
    bench.pass_until(&mut editor, |editor| has_row(editor, LOST));
    let simulator = bench.device().simulator();
    simulator.configure(|setup| setup.chip_id = vec![0xc3]);
    simulator.log_every(Duration::from_millis(1));
    simulator.configure(|setup| setup.latency = Duration::from_millis(5));
    bench.device().unplug(None);
    bench.pass_until(&mut editor, |editor| editor.has_part("other chip"));
    editor.steps(5);
    expected.push(LOST);
    assert_eq!(rows(&editor), expected);
    assert!(simulator.logs_sent() > 1);
}

#[test]
fn a_flood_of_lines_holds_nothing_up() {
    let place = Place::new();
    let bench = Bench::running("log_flood", &place);
    let mut editor = bench.connected(&place);
    show_log(&mut editor);
    editor.click("Device");
    let simulator = bench.device().simulator();
    simulator.log_every(Duration::from_micros(50));
    simulator.configure(|setup| setup.heap_used = 4321);
    let start = Instant::now();
    bench.pass_until(&mut editor, |editor| editor.has_part("older line"));
    let sent = simulator.logs_sent();
    println!("{sent} lines in {:?}", start.elapsed());
    // The state of each second goes on.
    bench.pass_until(&mut editor, |editor| editor.has("4321 of 65536 bytes"));
    let shown = rows(&editor);
    assert!(shown.len() < 60, "{} rows drawn", shown.len());
    let numbers: Vec<u32> = shown
        .iter()
        .map(|row| {
            let number = row.strip_prefix("timer: tick ").expect("row is a line");
            number.parse().expect("line has a number")
        })
        .collect();
    assert!(numbers.is_sorted_by(|a, b| a + 1 == *b), "{numbers:?}");

    // The thread runs as fast as it can, and the device has lines without end.
    bench.run_on();
    let mut slowest = Duration::ZERO;
    for _ in 0..50 {
        let start = Instant::now();
        editor.steps(1);
        slowest = slowest.max(start.elapsed());
    }
    println!("slowest frame {slowest:?}, {} lines", simulator.logs_sent());
    assert!(slowest < Duration::from_secs(1), "{slowest:?}");
    editor.press("Disconnect");
    assert!(editor.has("Connect..."));
    editor.until(|_| bench.open_ports() == 0);
}

#[test]
fn the_search_filters_and_the_buttons_act_on_the_list() {
    let place = Place::new();
    let bench = Bench::running("log_search", &place);
    let mut editor = bench.connected(&place);
    show_log(&mut editor);
    for text in ["Alpha", "beta", "ALPHA beta"] {
        log(&bench, text);
    }
    bench.pass_until(&mut editor, |editor| rows(editor).len() == 4);
    editor.type_into("Search log", "alpha");
    assert_eq!(rows(&editor), ["main: Alpha", "main: ALPHA beta"]);
    assert!(editor.has("2 of 4"));
    let copied = editor.clipboard(|harness| {
        let button = harness.get_by_role_and_label(Role::Button, "Copy log");
        button.click();
    });
    let copied = copied.expect("lines are on the clipboard");
    let copied: Vec<&str> = copied.lines().map(|line| &line[TIME..]).collect();
    assert_eq!(copied, ["main: Alpha", "main: ALPHA beta"]);

    editor.type_into("Search log", "gamma");
    assert!(editor.has("No match") && editor.has("0 of 4"));
    log(&bench, "Gamma");
    bench.pass_until(&mut editor, |editor| has_row(editor, "main: Gamma"));
    editor.type_into("Search log", "");
    assert_eq!(rows(&editor).len(), 5);
    assert!(!editor.has_part(" of 5"));
    editor.press("Clear log");
    assert!(editor.has("No log lines") && rows(&editor).is_empty());
}

#[test]
fn a_scroll_stops_and_starts_the_following() {
    let place = Place::new();
    let bench = Bench::running("log_follow", &place);
    let mut editor = bench.connected(&place);
    show_log(&mut editor);
    let mut count = 0;
    let mut more = |editor: &mut Editor, lines: usize| {
        for _ in 0..lines {
            log(&bench, &format!("line {count}"));
            count += 1;
        }
        let last = format!("main: line {}", count - 1);
        receive(&bench, editor, &last);
        last
    };
    let last = more(&mut editor, 100);
    assert!(is_following(&editor) && has_row(&editor, &last));

    wheel(&mut editor, 3.0);
    assert!(!is_following(&editor));
    let shown = rows(&editor);
    let last = more(&mut editor, 50);
    assert_eq!(rows(&editor), shown, "the lines in view stay");
    // The oldest lines go, and those in view stay at their places.
    more(&mut editor, 9900);
    assert!(editor.has_part("older lines gone") && !is_following(&editor));
    assert_eq!(rows(&editor), shown);
    assert!(!has_row(&editor, &last));

    editor.press("Follow log");
    let last = more(&mut editor, 1);
    assert!(is_following(&editor) && has_row(&editor, &last));
    wheel(&mut editor, 2.0);
    assert!(!is_following(&editor));
    wheel(&mut editor, -40.0);
    assert!(is_following(&editor));
    let last = more(&mut editor, 1);
    assert!(has_row(&editor, &last));

    editor.press("Follow log");
    assert!(!is_following(&editor));
    // At the end of the list, egui draws the row above the first one in view as well.
    let top = top_of(&editor, &last);
    let next = more(&mut editor, 5);
    // A list at its end is not aligned to whole pixels.
    let moved = top_of(&editor, &last) - top;
    assert!(moved.abs() < 1.0, "{moved}");
    assert!(!has_row(&editor, &next));
}
