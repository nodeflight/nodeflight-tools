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

//! Pins and peripherals in the editor without a display.

mod support;

use eframe::egui::{Event, Key, Modifiers, Popup, Rect, Shape, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_phosphor::regular as icon;
use support::common::projects;
use support::{Editor, Files, Place, changes};

const PROJECT: &str = "servo-wave.nfproj";
const HARDWARE: &str = "servo-wave.nfhw";
const TOP: &str = "system.nfgraph";

fn place(edit: impl FnOnce(&mut Files)) -> Place {
    let mut files = projects::servo_wave();
    edit(&mut files);
    Place::with(&files)
}

fn open(place: &Place) -> Editor {
    place.start(Some(&place.path(PROJECT)))
}

/// Runs an action, checks that it is one step whose undo gives the same files, and returns
/// the lines that it changes in the hardware file and the top graph.
#[track_caller]
fn changed(action: impl FnOnce(&mut Editor)) -> Vec<String> {
    let place = place(|_| {});
    let mut editor = open(&place);
    let read = || [place.read(HARDWARE), place.read(TOP)];
    let before = read();
    action(&mut editor);
    editor.save();
    let after = read();
    editor.push("Undo");
    assert!(!editor.is_enabled("Undo"));
    editor.save();
    assert_eq!(read(), before);
    let pairs = before.iter().zip(&after);
    pairs.flat_map(|(a, b)| changes(a, b)).collect()
}

/// Returns the reason that a line of an open list gives, when it is not available.
#[track_caller]
fn reason(editor: &Editor, line: &str) -> Option<String> {
    let node = editor.harness.get_by_label(line);
    let node = node.accesskit_node();
    node.is_disabled()
        .then(|| node.description().expect("a dimmed line has a reason"))
}

/// Chooses a line of a list that is longer than its window.
fn choose(editor: &mut Editor, list: &str, line: &str) {
    editor.push(list);
    editor.push(line);
}

#[test]
fn a_servo_gets_another_pin() {
    let lines = changed(|editor| {
        editor.select("servo_1");
        editor.pick("Slot pin of pwm_out", "pin_a05");
        assert_eq!(editor.value("Slot pin of pwm_out"), "pin_a05");
    });
    let old = "peripheral pwm1 instance=tim2_ch1 pin=pin_a00";
    let new = "peripheral pwm1 instance=tim2_ch1 pin=pin_a05";
    assert_eq!(lines, [format!("-{old}"), format!("+{new}")]);
}

#[test]
fn another_instance_says_which_pin_is_gone() {
    let lines = changed(|editor| {
        editor.select("servo_1");
        choose(editor, "Instance of pwm_out", "tim3_ch4");
        assert!(editor.has_part("Slot pin of pwm1: empty, pin_a00 not accepted"));
        editor.wait(6.0);
        assert!(editor.has_part("pin_a00 not accepted"));
    });
    assert_eq!(lines[1], "+peripheral pwm1 instance=tim3_ch4");
}

#[test]
fn the_message_about_an_empty_slot_goes_with_an_undo() {
    let place = place(|_| {});
    let mut editor = open(&place);
    editor.select("servo_1");
    choose(&mut editor, "Instance of pwm_out", "tim3_ch4");
    assert!(editor.has_part("pin_a00 not accepted"));
    editor.undo();
    editor.settle();
    assert!(!editor.has_part("pin_a00 not accepted"));
}

#[test]
fn a_peripheral_gets_another_name() {
    const NAME: &str = "Name of peripheral of pwm_out";
    let place = place(|_| {});
    let mut editor = open(&place);
    editor.select("servo_1");
    assert_eq!(editor.value(NAME), "pwm1");
    editor.enter(NAME, "left");
    assert_eq!(editor.value(NAME), "left");
    assert_eq!(editor.value("Argument pwm_out"), "left");
    // Another peripheral has the name.
    editor.enter(NAME, "pwm2");
    assert!(editor.has_part("Duplicate peripheral pwm2"));
    assert_eq!(editor.value("Argument pwm_out"), "left");
    editor.save();
    assert!(place.read(TOP).contains("arg pwm_out=left"));
    assert!(
        place
            .read(HARDWARE)
            .contains("peripheral left instance=tim2_ch1")
    );
    editor.undo();
    editor.settle();
    assert_eq!(editor.value("Argument pwm_out"), "pwm1");
}

#[test]
fn a_peripheral_of_the_board_has_no_field_for_its_name() {
    let place = place(|_| {});
    let mut editor = open(&place);
    editor.select("servo_1");
    editor.pick("Argument pwm_out", "none");
    let field = editor
        .harness
        .query_by_label("Name of peripheral of pwm_out");
    assert!(field.is_none());
}

#[test]
fn a_long_name_of_an_argument_is_above_its_field() {
    let place = place(|_| {});
    let mut editor = open(&place);
    editor.select("decim");
    let field = |editor: &Editor, name: &str| {
        let node = editor.harness.get_by_label(name);
        node.rect()
    };
    let long = editor.painted("decimation_factor");
    let below = field(&editor, "Argument decimation_factor");
    assert!(!long.is_cut && long.place.bottom() <= below.top());
    // The fields have one place, and a short name is beside its own.
    let short = editor.painted("schedule_in");
    let beside = field(&editor, "Argument schedule_in");
    assert!(!short.is_cut && short.place.right() <= beside.left());
    assert!((below.left() - beside.left()).abs() < 1.0);
}

#[test]
fn a_block_without_a_tag_gets_a_peripheral_in_one_step() {
    let place = place(|_| {});
    let mut editor = open(&place);
    editor.select("servo_1");
    editor.pick("Argument pwm_out", "none");
    assert!(editor.has("An instance makes a new peripheral"));
    choose(&mut editor, "Instance of pwm_out", "tim3_ch4");
    assert_eq!(editor.value("Argument pwm_out"), "servo_1");
    editor.save();
    assert!(place.read(TOP).contains("arg pwm_out=servo_1"));
    assert!(
        place
            .read(HARDWARE)
            .contains("peripheral servo_1 instance=tim3_ch4")
    );
}

#[test]
fn what_others_use_is_dimmed_with_the_user() {
    let place = place(|files| {
        projects::edit(
            files,
            HARDWARE,
            "gpio_d04 pin=pin_d04",
            "gpio_a05 pin=pin_a05",
        );
    });
    let mut editor = open(&place);
    editor.select("servo_1");
    editor.push("Slot pin of pwm_out");
    let used = "used by motion_cs of motion".to_owned();
    assert_eq!(reason(&editor, "pin_a05"), Some(used));
    assert_eq!(reason(&editor, "pin_a15"), None);
    // A click on a dimmed line does nothing, and the list stays.
    editor.click("pin_a05");
    assert!(editor.has("pin_a15") && !editor.is_enabled("Undo"));
    editor.key(Modifiers::NONE, Key::Escape);

    editor.push("Argument pwm_out");
    assert_eq!(reason(&editor, "pwm2"), Some("used by servo_2".to_owned()));
}

#[test]
fn a_long_list_has_a_filter() {
    let place = place(|_| {});
    let mut editor = open(&place);
    editor.select("motion");
    editor.push("Instance of cs");
    // The filter has the focus.
    editor.write("d05");
    assert!(editor.has("gpio_d05") && !editor.has("gpio_d06"));
    editor.press("gpio_d05");
    editor.settle();
    assert_eq!(editor.value("Slot pin of cs"), "pin_d05");
    assert!(editor.has_part("Slot pin of motion_cs: pin_d05 in place of pin_d04"));
    editor.wait(6.0);
    assert!(!editor.has_part("in place of"));
    editor.push("Instance of cs");
    assert!(editor.has("gpio_d06"));
}

/// Opens the bench with the instances of its timer, in a window with the height `height`.
fn open_timers(place: &Place, height: f32) -> Editor {
    let mut editor = place.start(Some(&place.path("bench.nfproj")));
    editor.harness.set_size(vec2(1200.0, height));
    editor.settle();
    editor.select("fast_src");
    editor.push("Instance of timer");
    editor
}

/// Returns the place of the open list.
fn list(editor: &Editor) -> Rect {
    let context = &editor.harness.ctx;
    let layers = context.memory(|memory| memory.areas().visible_layer_ids());
    let mut layers = layers.iter();
    let open = layers.find(|layer| Popup::is_id_open(context, layer.id));
    let id = open.expect("a list is open").id;
    let place = context.memory(|memory| memory.area_rect(id));
    place.expect("list has a place")
}

#[test]
fn a_filtered_list_grows_again() {
    let place = Place::with(&projects::project("bench"));
    let mut editor = open_timers(&place, 760.0);
    let whole = list(&editor).height();
    assert!(whole > 300.0, "{whole}");
    editor.write("tim3");
    let four = list(&editor);
    let last = editor.harness.get_by_label("tim3_ch4").rect();
    assert!(four.contains_rect(last), "{four} {last}");
    editor.write("spi");
    assert!(editor.has("No match") && list(&editor).height() < four.height());
    editor.write("tim3");
    assert_eq!(list(&editor), four);
    editor.key(Modifiers::NONE, Key::Backspace);
    assert_eq!(list(&editor).height(), whole);
}

/// No frame shows the list away from its button, whose side it keeps.
#[test]
fn a_filtered_list_stays_at_its_button() {
    let place = Place::with(&projects::project("bench"));
    for (height, is_below) in [(760.0, true), (470.0, false)] {
        let mut editor = open_timers(&place, height);
        let button = editor.harness.get_by_label("Instance of timer").rect();
        for text in ["spi", "tim3", "tim", "tim3_ch4"] {
            editor.key(Modifiers::COMMAND, Key::A);
            editor.harness.event(Event::Text(text.to_owned()));
            for _ in 0..4 {
                editor.harness.step();
                let list = list(&editor);
                let gap = if is_below {
                    list.top() - button.bottom()
                } else {
                    button.top() - list.bottom()
                };
                assert!(gap.abs() < 1.5, "{text}: {list} at {button}");
            }
        }
    }
}

/// The catalog does not say whether the module needs a pin.
#[test]
fn a_timer_without_a_pin_has_no_warning() {
    let place = Place::with(&projects::project("bench"));
    let mut editor = place.start(Some(&place.path("bench.nfproj")));
    editor.select("fast_src");
    let details = editor.painted("peripheral, pwm").color;
    assert_eq!(editor.painted("No pin assigned").color, details);
}

#[test]
fn a_conflict_is_shown_and_repaired() {
    let place = place(|files| {
        projects::edit(
            files,
            HARDWARE,
            "tim2_ch1 pin=pin_a00",
            "tim3_ch3 pin=pin_b00",
        );
    });
    let mut editor = open(&place);
    editor.select("servo_1");
    // The pin follows from the instance.
    assert!(editor.has("Conflict: tim3_ch3 also in pwm2 of servo_2"));
    assert!(!editor.has_part("Conflict: pin_b00"));
    editor.pick("Slot pin of pwm_out", "pin_c08");
    assert!(editor.has("Conflict: tim3_ch3 also in pwm2 of servo_2"));
    choose(&mut editor, "Instance of pwm_out", "tim3_ch4");
    assert!(!editor.has_part("Conflict"));
}

#[test]
fn a_pin_of_two_instances_is_a_conflict() {
    let place = place(|files| {
        projects::edit(
            files,
            HARDWARE,
            "gpio_d04 pin=pin_d04",
            "gpio_a00 pin=pin_a00",
        );
    });
    let mut editor = open(&place);
    editor.select("servo_1");
    assert!(editor.has("Conflict: pin_a00 also in motion_cs of motion"));
    editor.pick("Slot pin of pwm_out", "pin_a05");
    assert!(!editor.has_part("Conflict"));
}

/// The list belongs to the state in which it was opened.
#[test]
fn a_choice_from_an_outdated_list_is_refused() {
    let place = place(|_| {});
    let mut editor = open(&place);
    editor.select("servo_1");
    editor.push("Slot pin of pwm_out");
    editor.apply(r#"[{"op": "change_peripheral", "name": "pwm1", "instance": "tim3_ch4", "slot": {"pin": null}}]"#);
    editor.press("pin_a05");
    editor.settle();
    assert!(editor.has_part("[conflict error]"));
    editor.save();
    assert!(place.read(HARDWARE).contains("pwm1 instance=tim3_ch4\n"));
}

/// Opens the panel, which is behind another tab.
fn open_with_panel(place: &Place) -> Editor {
    let mut editor = open(place);
    editor.click("Pins");
    editor.settle();
    editor
}

#[test]
fn a_click_on_a_pin_selects_its_block() {
    let place = place(|_| {});
    let mut editor = open_with_panel(&place);
    editor.press("pin_b00, pwm2 pin, servo_2");
    editor.settle();
    assert_eq!(editor.value("Argument pwm_out"), "pwm2");
    // The panel leads to the top graph from everywhere.
    editor.double_click("gen");
    assert!(!editor.has("servo_1"));
    editor.press("pin_a00, pwm1 pin, servo_1");
    editor.settle();
    assert_eq!(editor.value("Argument pwm_out"), "pwm1");
}

#[test]
fn pins_have_the_order_of_their_numbers_and_a_filter() {
    let place = place(|files| {
        projects::edit(
            files,
            HARDWARE,
            "gpio_d04 pin=pin_d04",
            "gpio_a10 pin=pin_a10",
        );
        projects::edit(
            files,
            HARDWARE,
            "gpio_c00 pin=pin_c00",
            "gpio_a02 pin=pin_a02",
        );
    });
    let mut editor = open_with_panel(&place);
    let top = |editor: &Editor, name: &str| editor.harness.get_by_label(name).rect().top();
    let two = top(&editor, "pin_a02, motion_int pin, motion");
    assert!(two < top(&editor, "pin_a10, motion_cs pin, motion"));
    assert!(editor.has("pin_d02, sdcard_cs pin, device"));
    editor.type_into("Filter pins", "a10");
    assert!(editor.has("pin_a10, motion_cs pin, motion"));
    assert!(!editor.has("pin_a02, motion_int pin, motion"));
    editor.type_into("Filter pins", "a05");
    assert!(!editor.has("Free pin_a05"));
    editor.click("Free pins");
    assert!(editor.has("Free pin_a05"));
}

#[test]
fn a_conflict_is_in_the_panel_until_it_is_repaired() {
    let place = place(|_| {});
    let mut editor = open_with_panel(&place);
    assert!(!editor.has_part("conflict"));
    editor.apply(
        r#"[{"op": "change_peripheral", "name": "pwm1", "instance": "tim3_ch3", "slot": {"pin": "pin_b00"}}]"#,
    );
    editor.settle();
    let shared = "tim3_ch3 is used by pwm1 of servo_1 and pwm2 of servo_2";
    assert!(editor.has_part(shared));
    // One cause has one line.
    assert!(!editor.has_part("1 conflict"));
    // The error of the compiler refuses no edit.
    assert!(editor.has_part("Duplicate instance tim3_ch3, also in pwm1"));
    editor.press("pin_b00, pwm1 pin, servo_1");
    editor.settle();
    // The mark stays under the color of the selection.
    let marked = format!("{} pin_b00", icon::WARNING_CIRCLE);
    let lines = editor.harness.output().shapes.iter();
    let lines = lines
        .filter(|line| matches!(&line.shape, Shape::Text(text) if text.galley.text() == marked));
    assert_eq!(lines.count(), 2);
    choose(&mut editor, "Instance of pwm_out", "tim3_ch4");
    assert!(!editor.has_part("is used by") && !editor.has_part("Duplicate instance"));
}

#[test]
fn an_instance_without_a_pin_is_a_conflict_once_it_is_in_use() {
    let place = place(|files| {
        let more = "peripheral aa instance=gpio_a00 pin=pin_a00
peripheral ab instance=tim2_ch1
peripheral motion_cs";
        projects::edit(files, HARDWARE, "peripheral motion_cs", more);
    });
    let mut editor = open_with_panel(&place);
    assert!(!editor.has_part("conflict") && !editor.has_part("is used by"));
    editor.apply(&format!(
        r#"[{{"op": "set_arg", "in": "{TOP}", "block": "servo_2", "arg": "pwm_out", "value": "ab"}}]"#
    ));
    editor.settle();
    assert!(editor.has_part("tim2_ch1 is used by ab of servo_2 and pwm1 of servo_1"));
    assert!(!editor.has_part("conflict"));
    editor.push("Undo");
    editor.apply(&format!(
        r#"[{{"op": "set_arg", "in": "{TOP}", "block": "motion", "arg": "cs", "value": "aa"}}]"#
    ));
    editor.settle();
    assert!(editor.has_part("1 conflict: pin_a00"));
}

/// A second click at the same place does not remove what has moved there.
#[test]
fn a_repeated_click_removes_one_peripheral() {
    let place = place(|files| {
        let more = "peripheral aa instance=gpio_a03 pin=pin_a03
peripheral ab instance=gpio_a04 pin=pin_a04
peripheral motion_cs";
        projects::edit(files, HARDWARE, "peripheral motion_cs", more);
    });
    let mut editor = open_with_panel(&place);
    editor.reveal("Remove peripheral aa");
    let position = editor.center("Remove peripheral aa");
    editor.click_at(position);
    editor.click_at(position);
    assert!(!editor.has("Unused aa") && editor.has("Unused ab"));
    assert!(!editor.is_enabled("Remove peripheral ab"));
    editor.pointer(position - eframe::egui::vec2(100.0, 0.0));
    editor.settle();
    editor.push("Remove peripheral ab");
    editor.save();
    let text = place.read(HARDWARE);
    assert!(!text.contains("aa") && !text.contains("ab ") && text.contains("motion_cs"));
}

/// A press belongs to the project that the user saw.
#[test]
fn a_peripheral_that_gets_a_block_during_the_press_stays() {
    let place = place(|files| {
        let more = "peripheral aa instance=tim3_ch4\nperipheral motion_cs";
        projects::edit(files, HARDWARE, "peripheral motion_cs", more);
    });
    let mut editor = open_with_panel(&place);
    editor.reveal("Remove peripheral aa");
    let position = editor.center("Remove peripheral aa");
    editor.pointer(position);
    editor.button(position, true, Modifiers::NONE);
    editor.apply(r#"[{"op": "change_peripheral", "name": "aa", "instance": "tim4_ch1"}]"#);
    editor.button(position, false, Modifiers::NONE);
    editor.settle();
    assert!(editor.has_part("[conflict error]") && editor.has("Unused aa"));
}

/// Returns the lines of the text under the pointer at a block that begin with one of the
/// arguments.
fn under_pointer(editor: &mut Editor, block: &str, arguments: &[&str]) -> Vec<String> {
    editor.pointer(editor.center(block));
    editor.wait(1.0);
    let is_own = |line: &&str| {
        let mut arguments = arguments.iter();
        arguments.any(|argument| line.starts_with(&format!("{argument}: ")))
    };
    let texts = editor.harness.query_all_by_label_contains("module ");
    let texts = texts.filter_map(|node| node.accesskit_node().label());
    let lines = texts.flat_map(|text| {
        let lines = text.lines().filter(is_own).map(ToOwned::to_owned);
        lines.collect::<Vec<_>>()
    });
    lines.collect()
}

#[test]
fn the_pins_of_a_block_are_under_the_pointer() {
    let place = place(|_| {});
    let mut editor = open(&place);
    let arguments = ["pwm_out"];
    let lines = under_pointer(&mut editor, "servo_1", &arguments);
    assert_eq!(lines, ["pwm_out: pwm1, pin_a00"]);
    editor.select("servo_1");
    editor.pick("Slot pin of pwm_out", "pin_a05");
    let lines = under_pointer(&mut editor, "servo_1", &arguments);
    assert_eq!(lines, ["pwm_out: pwm1, pin_a05"]);
    editor.pick("Slot pin of pwm_out", "none");
    let lines = under_pointer(&mut editor, "servo_1", &arguments);
    assert_eq!(lines, ["pwm_out: pwm1"]);
    editor.pick("Argument pwm_out", "none");
    assert!(under_pointer(&mut editor, "servo_1", &arguments).is_empty());

    let lines = under_pointer(&mut editor, "motion", &["spi", "cs", "int", "schedule"]);
    let spi = "spi: motion_spi, sck pin_e02, mosi pin_e06, miso pin_e05";
    assert_eq!(
        lines,
        [spi, "cs: motion_cs, pin_d04", "int: motion_int, pin_c00"]
    );
}

/// Adds a schedule of 1000 Hz on `tim4_ch1`, and lets the catalog tell that the servos have
/// 50 Hz.
fn share_timers(files: &mut Files) {
    let servo = "catalog/modules/servo.nfmod";
    let clock = "catalog/modules/sch_timer.nfmod";
    projects::edit(files, servo, "version=1", "version=2");
    projects::edit(files, clock, "version=1", "version=2");
    projects::edit(files, servo, "type=pwm", "type=pwm rate=50");
    projects::edit(files, clock, "type=pwm", "type=pwm rate=frequency");
    let timer = "catalog/hw/timer.nfperiph";
    projects::edit(files, timer, "first=1", "first=1 shared=#true");
    let more = "peripheral clk instance=tim4_ch1\nperipheral motion_cs";
    projects::edit(files, HARDWARE, "peripheral motion_cs", more);
    let more = "schedule tick priority=1
block tick module=sch_timer { at 500 0; arg timer=clk schedule=tick frequency=1000; }
block accel_map";
    projects::edit(files, TOP, "block accel_map", more);
}

#[test]
fn a_timer_with_another_rate_is_dimmed() {
    let place = place(share_timers);
    let mut editor = open(&place);
    editor.select("tick");
    editor.push("Instance of timer");
    editor.write("tim3");
    let rate = "timer at 50 Hz for pwm2 of servo_2".to_owned();
    assert_eq!(reason(&editor, "tim3_ch1"), Some(rate));
    editor.key(Modifiers::NONE, Key::Escape);
    editor.select("servo_1");
    editor.push("Instance of pwm_out");
    editor.write("tim4");
    let rate = "timer at 1000 Hz for clk of tick".to_owned();
    assert_eq!(reason(&editor, "tim4_ch2"), Some(rate));
}

#[test]
fn a_timer_with_two_rates_is_in_the_panel() {
    let place = place(share_timers);
    let mut editor = open_with_panel(&place);
    assert!(!editor.has_part("Different rates"));
    editor.apply(r#"[{"op": "change_peripheral", "name": "clk", "instance": "tim3_ch1"}]"#);
    editor.settle();
    // The panel and the error of the compiler.
    let text =
        "Different rates on one timer, 50 Hz of servo_2 on tim3_ch3, 1000 Hz of tick on tim3_ch1";
    let found = editor.harness.query_all_by_label_contains(text);
    assert!(found.count() >= 2);
    editor.apply(r#"[{"op": "change_peripheral", "name": "clk", "instance": "tim4_ch1"}]"#);
    editor.settle();
    assert!(!editor.has_part("Different rates"));
}
