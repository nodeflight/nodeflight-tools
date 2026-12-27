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

use eframe::egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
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
    assert!(editor.has("Conflict: pin_b00 also in pwm2 of servo_2"));
    editor.pick("Slot pin of pwm_out", "pin_c08");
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
