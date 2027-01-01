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

//! Stages of the netlist in the editor without a display.

mod support;

use eframe::egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use nfgui::{PanelKind, ViewCommand};
use support::common::projects::{servo_wave, unmark_stages};
use support::{Editor, Place, TOP, changes};

const SERVO: &str = "servo-wave.nfproj";
/// State of the project without an error. A value of `gen` can leave the range of `servo_1`.
const ONE_WARNING: &str = "0 errors, 1 warning";
const SENSORS: &str = "accel_map, motion, servo_2";
const WAVE: &str = "decim, gen, servo_1";
/// Commands that another part of the program applies in between.
const OTHER: &str = r#"[{"op": "set_block_stage", "blocks": ["servo_2"], "stage": "wave"}]"#;

fn servo() -> (Place, Editor) {
    let place = Place::with(&servo_wave());
    let editor = open(&place, SERVO);
    (place, editor)
}

/// Returns the project with `decim` in the first stage. The blocks of `wave` then use a schedule
/// of an earlier stage, which the firmware of its catalog permits.
fn crossing() -> (Place, Editor) {
    // The tests count the uses across the border while blocks move one by one. With marks,
    // the schedule from the other stage is an error in every arrangement.
    let mut files = servo_wave();
    unmark_stages(&mut files);
    let place = Place::with(&files);
    place.edit(SERVO, "include decim gen servo_1", "include gen servo_1");
    let editor = open(&place, SERVO);
    (place, editor)
}

fn open(place: &Place, project: &str) -> Editor {
    let mut editor = place.start(Some(&place.path(project)));
    editor.click("Stages");
    editor
}

/// Returns the stages that the panel lists, with their blocks.
fn stages(editor: &Editor) -> Vec<(String, String)> {
    let nodes = editor
        .harness
        .query_all_by_label_contains("Blocks of stage ");
    let mut found: Vec<_> = nodes
        .map(|node| {
            let label = node.accesskit_node().label().unwrap_or_default();
            let name = label.replace("Blocks of stage ", "");
            let blocks = node.accesskit_node().value().unwrap_or_default();
            (node.rect().top(), name, blocks)
        })
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found
        .into_iter()
        .map(|(_, name, blocks)| (name, blocks))
        .collect()
}

#[track_caller]
fn assert_stages(editor: &Editor, expected: &[(&str, &str)]) {
    let found = stages(editor);
    let found: Vec<(&str, &str)> = found
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    assert_eq!(found, expected);
}

/// Checks that what was done is one step with a label, and that its undo gives the
/// stages back.
#[track_caller]
fn assert_step(editor: &mut Editor, before: &[(&str, &str)]) {
    editor.undo();
    editor.settle();
    assert_stages(editor, before);
    assert!(!editor.is_enabled("Undo"));
}

/// Presses a button that has been at its place for long enough.
fn press(editor: &mut Editor, button: &str) {
    editor.wait(0.6);
    editor.press(button);
    editor.settle();
}

#[test]
fn a_stage_is_added_from_the_selected_blocks() {
    let (place, mut editor) = servo();
    let before = place.read(SERVO);
    let first = [("sensors", SENSORS), ("wave", WAVE)];
    assert_stages(&editor, &first);
    assert!(!editor.is_enabled("Add stage"));
    assert!(editor.has("A stage needs a block: select blocks of the top graph"));

    editor.select_all(&["servo_2", "gen"]);
    assert!(editor.has("Takes 2 selected blocks"));
    press(&mut editor, "Add stage");
    assert!(editor.has("The new stage loads last and takes 2 blocks: gen, servo_2."));
    assert_eq!(editor.value("Name"), "stage");
    // A refused name stays with the reason.
    editor.write("WAVE");
    editor.key(Modifiers::NONE, Key::Enter);
    assert!(editor.has("[edit error]: Duplicate stage WAVE"));
    editor.write("main");
    editor.key(Modifiers::NONE, Key::Enter);
    assert!(editor.has_part("Invalid stage name main"));
    editor.write("view");
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    assert_stages(
        &editor,
        &[
            ("sensors", "accel_map, motion"),
            ("wave", "decim, servo_1"),
            ("view", "gen, servo_2"),
        ],
    );
    editor.save();
    let lines = changes(&before, &place.read(SERVO));
    assert_eq!(
        lines,
        [
            "-include decim gen servo_1",
            "+include decim servo_1",
            "+stage view {",
            "+include gen servo_2",
            "+}"
        ]
    );
    editor.undo();
    editor.save();
    assert_eq!(place.read(SERVO), before);
}

#[test]
fn a_question_for_a_name_ends_without_a_change() {
    let (_place, mut editor) = servo();
    editor.select("gen");
    for key in ["Add stage", "Rename stage wave"] {
        press(&mut editor, key);
        assert!(editor.has("Name"));
        editor.key(Modifiers::NONE, Key::Escape);
        assert!(!editor.is_enabled("Undo"));
        assert_stages(&editor, &[("sensors", SENSORS), ("wave", WAVE)]);
    }
}

#[test]
fn a_stage_is_renamed_and_moved() {
    let (_place, mut editor) = servo();
    let first = [("sensors", SENSORS), ("wave", WAVE)];
    press(&mut editor, "Rename stage sensors");
    assert_eq!(editor.value("Name"), "sensors");
    editor.write("base");
    press(&mut editor, "Rename");
    assert_stages(&editor, &[("base", SENSORS), ("wave", WAVE)]);
    assert!(!editor.has_part("removed with its last block"));
    assert_step(&mut editor, &first);

    editor.wait(0.6);
    for (enabled, button) in [
        (false, "Move stage sensors up"),
        (true, "Move stage sensors down"),
        (true, "Move stage wave up"),
        (false, "Move stage wave down"),
    ] {
        assert_eq!(editor.is_enabled(button), enabled, "{button}");
    }
    for button in ["Move stage sensors down", "Move stage wave up"] {
        press(&mut editor, button);
        assert_stages(&editor, &[("wave", WAVE), ("sensors", SENSORS)]);
        assert_step(&mut editor, &first);
    }
}

/// A move that makes a block read a later stage opens the panel with the errors.
#[test]
fn a_wrong_order_leads_to_the_problems() {
    let (_place, mut editor) = crossing();
    let close = ViewCommand::ClosePanel(PanelKind::Problems);
    editor
        .harness
        .state_mut()
        .view(close)
        .expect("panel is open");
    editor.settle();
    let late = "defined in later stage";
    press(&mut editor, "Move stage wave up");
    let message = "[stage error]: Invalid order of stages, 2 uses of another stage, see Problems";
    assert!(editor.has(message));
    assert!(editor.has_part(late), "panel shows the error");
    editor.press("Dismiss");
    editor.undo();
    editor.settle();
    assert!(!editor.has_part(late));

    // The same for a block. A move without a late read says nothing.
    editor.select("motion");
    editor.pick("Stage", "wave");
    assert!(editor.has_part("Invalid order of stages"));
    assert!(editor.has_part("Invalid read of motion.accel_z in stage sensors, defined in later"));
    editor.press("Dismiss");
    editor.undo();
    editor.settle();
    editor.select("servo_2");
    editor.pick("Stage", "wave");
    assert!(!editor.has_part("Invalid order of stages"));
}

/// The catalog marks the argument that can cross the border of a stage. That of an older
/// firmware has no marks, and no check.
#[test]
fn a_schedule_of_an_earlier_stage_leads_to_the_problems() {
    let mut old = servo_wave();
    unmark_stages(&mut old);
    let mut editor = open(&Place::with(&old), SERVO);
    editor.select("servo_2");
    editor.pick("Stage", "wave");
    assert!(!editor.has_part("Invalid order of stages") && editor.has_part(ONE_WARNING));

    let place = Place::with(&servo_wave());
    let mut editor = open(&place, SERVO);
    assert!(editor.has_part(ONE_WARNING));
    editor.select("servo_2");
    editor.pick("Stage", "wave");
    assert!(editor.has(ONE_READ));
    let error = "Invalid use of schedule gyro in stage wave, defined in earlier stage sensors";
    assert!(editor.has_part(error));
}

const TWO_READS: &str =
    "[stage error]: Invalid order of stages, 2 uses of another stage, see Problems";
const ONE_READ: &str =
    "[stage error]: Invalid order of stages, 1 use of another stage, see Problems";

#[test]
fn the_message_about_a_wrong_order_goes_with_an_undo() {
    let (_place, mut editor) = crossing();
    press(&mut editor, "Move stage wave up");
    assert!(editor.has(TWO_READS));
    editor.undo();
    editor.settle();
    assert!(!editor.has_part("Invalid order of stages"));
}

#[test]
fn the_message_about_a_wrong_order_follows_the_reads() {
    let (_place, mut editor) = crossing();
    press(&mut editor, "Move stage wave up");
    // A block before the others moves their lines in the file, and mends nothing.
    editor.apply(&format!(
        r#"[{{"op": "add_block", "in": "{TOP}", "name": "a", "module": "sch_decim", "at": [0, 700]}}]"#
    ));
    editor.settle();
    assert!(editor.has(TWO_READS));
    editor.select("servo_1");
    editor.pick("Stage", "sensors");
    assert!(editor.has(ONE_READ) && !editor.has(TWO_READS));
    // The last read goes without an undo.
    editor.select("gen");
    editor.pick("Stage", "sensors");
    assert!(!editor.has_part("Invalid order of stages"));
}

/// The state of a project says nothing about the next one.
#[test]
fn the_message_about_a_wrong_order_goes_with_its_project() {
    let (_place, mut editor) = crossing();
    press(&mut editor, "Move stage wave up");
    assert!(editor.has(TWO_READS));
    let other = Place::new();
    *editor.choice.borrow_mut() = Some(other.path(support::PROJECT));
    editor.key(Modifiers::COMMAND, Key::O);
    editor.press("Discard");
    editor.settle();
    assert!(editor.has("sine") && !editor.has_part("Invalid order of stages"));
}

#[test]
fn the_stage_of_blocks_is_chosen_in_the_inspector() {
    let (_place, mut editor) = servo();
    let first = [("sensors", SENSORS), ("wave", WAVE)];
    editor.select("gen");
    assert_eq!(editor.value("Stage"), "wave");
    assert!(!editor.has_part("Another choice removes"));
    editor.pick("Stage", "sensors");
    assert_eq!(editor.value("Stage"), "sensors");
    assert_stages(
        &editor,
        &[
            ("sensors", "accel_map, gen, motion, servo_2"),
            ("wave", "decim, servo_1"),
        ],
    );
    // The last block takes its stage along, and the user can read it before.
    editor.select("decim");
    editor.pick("Stage", "sensors");
    editor.select("servo_1");
    assert!(editor.has("Another choice removes stage wave, which has no other block"));
    editor.pick("Stage", "sensors");
    assert_eq!(stages(&editor).len(), 1);
    assert!(editor.has("Stage wave removed with its last block"));
    assert!(editor.has("The only stage. The panel Stages adds others."));
    editor.press("Dismiss");
    editor.undo();
    editor.undo();
    assert_step(&mut editor, &first);

    // Several blocks, with a port or a note among them or not.
    editor.select_all(&["gen", "motion"]);
    assert_eq!(editor.value("Stage"), "several stages");
    editor.pick("Stage", "wave");
    assert_eq!(editor.value("Stage"), "wave");
    assert_stages(
        &editor,
        &[
            ("sensors", "accel_map, servo_2"),
            ("wave", "decim, gen, motion, servo_1"),
        ],
    );
    assert_step(&mut editor, &first);
}

/// A deletion in the graph takes the stage along as well.
#[test]
fn a_stage_that_goes_with_a_deleted_block_is_named() {
    let (_place, mut editor) = servo();
    editor.select_all(&["decim", "gen", "servo_1"]);
    editor.key(Modifiers::NONE, Key::Delete);
    editor.settle();
    assert_stages(&editor, &[("sensors", SENSORS)]);
    assert!(editor.has("Stage wave removed with its last block"));
    editor.undo();
    editor.settle();
    assert_stages(&editor, &[("sensors", SENSORS), ("wave", WAVE)]);
    assert!(!editor.has("Stage wave removed with its last block"));
}

#[test]
fn a_block_below_the_top_graph_has_the_stage_of_its_instance() {
    let (_place, mut editor) = servo();
    editor.double_click("gen");
    editor.select("add");
    assert_eq!(editor.value("Stage"), "wave of instance gen");
    // The library graph is read-only. The stages belong to the project.
    assert!(!editor.is_enabled("Add stage"));
    assert!(editor.has("A stage takes blocks of the top graph, which is not open"));
    let first = [("sensors", SENSORS), ("wave", WAVE)];
    press(&mut editor, "Rename stage wave");
    editor.write("view");
    press(&mut editor, "Rename");
    assert_stages(&editor, &[("sensors", SENSORS), ("view", WAVE)]);
    assert_step(&mut editor, &first);
    press(&mut editor, "Move stage wave up");
    assert_stages(&editor, &[("wave", WAVE), ("sensors", SENSORS)]);
    assert_step(&mut editor, &first);
    press(&mut editor, "Remove stage wave");
    press(&mut editor, "Merge into previous stage sensors");
    assert_eq!(stages(&editor).len(), 1);
    assert_step(&mut editor, &first);
}

/// Stages of one block each, whose rows have the same height.
const ROWS: [(&str, &str); 4] = [("a", "m0"), ("b", "m1"), ("c", "m2"), ("d", "m3")];

/// Opens a project whose last stages are those of [`ROWS`].
fn rows() -> (Place, Editor) {
    let (place, mut editor) = servo();
    let stages = ROWS.iter().enumerate().map(|(index, (name, block))| {
        format!(
            r#"{{"op": "add_block", "in": "{TOP}", "name": "{block}", "module": "sch_decim", "at": [{}, 700]}},
               {{"op": "add_stage", "name": "{name}", "blocks": ["{block}"]}}"#,
            index * 160
        )
    });
    editor.apply(&format!("[{}]", stages.collect::<Vec<_>>().join(",")));
    editor.settle();
    // The buttons act after a time at their places.
    editor.wait(0.6);
    (place, editor)
}

#[track_caller]
fn assert_rows(editor: &Editor, order: &str) {
    let names: String = stages(editor)
        .into_iter()
        .skip(2)
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names, order);
}

/// The arrow of the neighbour is under the pointer after a move.
#[test]
fn a_repeated_click_on_an_arrow_moves_no_other_stage() {
    let (_place, mut editor) = rows();
    assert_rows(&editor, "abcd");
    let place = editor.center("Move stage b down");
    editor.click_at(place);
    assert_rows(&editor, "acbd");
    assert_eq!(editor.center("Move stage c down"), place);
    editor.click_at(place);
    assert_rows(&editor, "acbd");
    // Every button of the two stages is at the place of another one.
    for button in ["Move stage c down", "Move stage b up", "Rename stage c"] {
        assert!(!editor.is_enabled(button), "{button}");
    }
    assert!(editor.is_enabled("Move stage d up"));

    // The pointer can stay for the next click.
    editor.wait(0.6);
    assert!(editor.is_enabled("Move stage c down"));
    editor.click_at(place);
    assert_rows(&editor, "abcd");
}

/// A command of an AI client moves the rows as well, without a click.
#[test]
fn a_click_on_a_row_that_has_just_moved_does_nothing() {
    let (_place, mut editor) = rows();
    let before = editor.center("Move stage c down");
    editor.apply(r#"[{"op": "move_stage", "name": "a", "before": null}]"#);
    assert_rows(&editor, "bcda");
    let place = editor.center("Move stage c down");
    assert_ne!(place, before);
    assert!(!editor.is_enabled("Move stage c down"));
    editor.click_at(place);
    assert_rows(&editor, "bcda");
}

#[test]
fn a_repeated_key_moves_the_same_stage_on() {
    let (_place, mut editor) = rows();
    editor.harness.get_by_label("Move stage a down").focus();
    editor.steps(2);
    for (key, order) in [
        (Key::Enter, "bacd"),
        (Key::Space, "bcad"),
        (Key::Enter, "bcda"),
        // The stage is the last one now.
        (Key::Enter, "bcda"),
        (Key::Space, "bcda"),
    ] {
        editor.key(Modifiers::NONE, key);
        editor.settle();
        assert_rows(&editor, order);
    }
}

#[test]
fn a_removed_stage_merges_into_a_neighbour() {
    let (_place, mut editor) = servo();
    let first = [("sensors", SENSORS), ("wave", WAVE)];
    let all = "accel_map, decim, gen, motion, servo_1, servo_2";
    press(&mut editor, "Remove stage wave");
    assert!(editor.has("Remove stage wave?"));
    assert!(editor.has("The stage has 3 blocks: decim, gen, servo_1."));
    assert!(editor.has("sensors takes 3 blocks. The graph stays the same."));
    assert!(!editor.is_enabled("Merge into next stage"));
    assert!(editor.has("Not available: wave is the last stage"));
    press(&mut editor, "Merge into previous stage sensors");
    assert_stages(&editor, &[("sensors", all)]);
    assert!(
        !editor.has_part("removed with its last block"),
        "the user has asked for it"
    );
    assert_step(&mut editor, &first);

    press(&mut editor, "Remove stage sensors");
    assert!(!editor.is_enabled("Merge into previous stage"));
    assert!(editor.has("Not available: sensors is the first stage"));
    press(&mut editor, "Merge into next stage wave");
    assert_stages(&editor, &[("wave", all)]);
    assert_step(&mut editor, &first);
}

#[test]
fn the_content_of_a_stage_is_deleted_with_its_wires_and_values() {
    let (place, mut editor) = servo();
    let before = [SERVO, TOP, "variables.nfvars"].map(|path| place.read(path));
    press(&mut editor, "Remove stage wave");
    assert!(editor.has("Removes 3 blocks, 1 wire, 2 values."));
    press(&mut editor, "Delete 3 blocks");
    assert_stages(&editor, &[("sensors", SENSORS)]);
    assert!(!editor.has("gen"));
    editor.save();
    assert!(!place.read("variables.nfvars").contains("gen/"));
    editor.undo();
    assert!(!editor.is_enabled("Undo"));
    editor.save();
    assert_eq!(
        [SERVO, TOP, "variables.nfvars"].map(|path| place.read(path)),
        before
    );

    // The text names the inputs of other stages that lose their source.
    editor.select("accel_map");
    editor.pick("Stage", "wave");
    press(&mut editor, "Remove stage wave");
    assert!(editor.has_part("Without a source then: servo_2.value."));
}

#[test]
fn cancel_is_the_default_of_a_removal() {
    for key in [Key::Escape, Key::Enter] {
        let (_place, mut editor) = servo();
        press(&mut editor, "Remove stage wave");
        editor.key(Modifiers::NONE, key);
        editor.settle();
        assert!(!editor.has("Remove stage wave?"), "{key:?}");
        assert_stages(&editor, &[("sensors", SENSORS), ("wave", WAVE)]);
        assert!(!editor.is_enabled("Undo"));
    }
}

#[test]
fn an_outport_stays_without_the_blocks_of_its_stage() {
    let place = Place::with(&servo_wave());
    let port = "outport end from=\"gen.out\" {\n    at 700 600\n}\nblock ";
    place.edit(TOP, "block ", port);
    let mut editor = open(&place, SERVO);
    press(&mut editor, "Remove stage wave");
    assert!(editor.has_part("Without a source then: end."));
    press(&mut editor, "Delete 3 blocks");
    editor.save();
    let top = place.read(TOP);
    assert!(top.contains("outport end {") && !top.contains("block gen "));
}

/// The question keeps what the user has read. After a change, no choice applies.
#[test]
fn a_removal_belongs_to_the_project_that_it_shows() {
    let (_place, mut editor) = servo();
    let after = [
        ("sensors", "accel_map, motion"),
        ("wave", "decim, gen, servo_1, servo_2"),
    ];
    let choices = ["Merge into previous stage sensors", "Delete 3 blocks"];
    press(&mut editor, "Remove stage wave");
    editor.apply(OTHER);
    assert!(editor.has("The stage has 3 blocks: decim, gen, servo_1."));
    assert!(editor.has_part("The project has changed since this question."));
    for choice in choices {
        assert!(!editor.is_enabled(choice), "{choice}");
    }
    assert!(editor.has("Not available: the project has changed"));
    press(&mut editor, "Cancel");
    assert_stages(&editor, &after);
    // The next question shows the present state.
    press(&mut editor, "Remove stage wave");
    assert!(editor.has("The stage has 4 blocks: decim, gen, servo_1, servo_2."));
    press(&mut editor, "Cancel");
    editor.undo();
    editor.settle();

    // The change arrives in the frame of the click.
    for choice in choices {
        press(&mut editor, "Remove stage wave");
        editor.press_later(choice);
        editor.apply(OTHER);
        editor.settle();
        press(&mut editor, "Cancel");
        assert_stages(&editor, &after);
        editor.undo();
        editor.settle();
    }

    // So does a value that the question counts.
    press(&mut editor, "Remove stage wave");
    editor.apply(r#"[{"op": "set_value", "name": "gen/amp", "value": 0.125}]"#);
    assert!(!editor.is_enabled("Delete 3 blocks"));
}

/// A choice applies to the open state, and the save asks before it overwrites others.
#[test]
fn a_change_on_the_disk_during_a_removal_is_not_lost() {
    let (place, mut editor) = servo();
    press(&mut editor, "Remove stage wave");
    place.edit(
        SERVO,
        "include decim gen servo_1",
        "include decim gen servo_1 servo_2",
    );
    let disk = place.read(SERVO);
    editor.signal();
    assert!(editor.has("The stage has 3 blocks: decim, gen, servo_1."));
    press(&mut editor, "Merge into previous stage sensors");
    assert!(editor.has("Files changed on disk"));
    assert_eq!(place.read(SERVO), disk);
    press(&mut editor, "Reload");
    assert_stages(
        &editor,
        &[
            ("sensors", "accel_map, motion"),
            ("wave", "decim, gen, servo_1, servo_2"),
        ],
    );
}

#[test]
fn a_name_belongs_to_the_project_that_the_question_shows() {
    let (_place, mut editor) = servo();
    editor.select("servo_2");
    for (button, answer) in [("Add stage", "Create"), ("Rename stage wave", "Rename")] {
        press(&mut editor, button);
        editor.write("view");
        editor.apply(OTHER);
        press(&mut editor, answer);
        assert!(
            editor.has_part("[conflict error]: Changed file"),
            "{button}"
        );
        press(&mut editor, "Cancel");
        assert!(!stages(&editor).iter().any(|(name, _)| name == "view"));
        editor.undo();
        editor.settle();
    }
}

/// A button belongs to the project in which it is pressed.
#[test]
fn a_change_between_press_and_release_stops_a_button() {
    let (_place, mut editor) = servo();
    editor.select("gen");
    for button in [
        "Move stage wave up",
        "Remove stage wave",
        "Rename stage wave",
        "Add stage",
    ] {
        editor.wait(0.6);
        let place = editor.center(button);
        editor.pointer(place);
        editor.button(place, true, Modifiers::NONE);
        editor.apply(OTHER);
        editor.release(place);
        assert!(
            editor.has_part("[conflict error]: Changed project, not applied"),
            "{button}"
        );
        assert!(!editor.has("Cancel"), "{button} asks nothing");
        editor.press("Dismiss");
        assert_eq!(
            stages(&editor)[1].1,
            "decim, gen, servo_1, servo_2",
            "{button}"
        );
        editor.undo();
        editor.settle();
        assert!(!editor.is_enabled("Undo"), "{button}");
    }
}

/// A list belongs to the project in which it opens.
#[test]
fn a_change_behind_the_open_list_refuses_the_choice() {
    let (_place, mut editor) = servo();
    editor.select("gen");
    editor.reveal("Stage");
    editor.click("Stage");
    editor.apply(OTHER);
    press(&mut editor, "sensors");
    assert!(editor.has_part("[conflict error]: Changed file"));
    assert_eq!(stages(&editor)[1].1, "decim, gen, servo_1, servo_2");
}

/// The press ends the entry of a text, which is no change by others.
#[test]
fn a_press_applies_the_text_of_a_field_first() {
    let (_place, mut editor) = servo();
    editor.select("gen");
    editor.type_into("Name", "tone");
    press(&mut editor, "Add stage");
    assert!(editor.has("The new stage loads last and takes 1 block: tone."));
    press(&mut editor, "Create");
    assert_stages(
        &editor,
        &[
            ("sensors", SENSORS),
            ("wave", "decim, servo_1"),
            ("stage", "tone"),
        ],
    );
}

#[test]
fn the_implicit_stage_is_like_any_other() {
    let place = Place::new();
    let mut editor = open(&place, support::PROJECT);
    let before = stages(&editor);
    let [(name, blocks)] = before.as_slice() else {
        panic!("project has one stage");
    };
    assert!(!place.read(support::PROJECT).contains("stage "));
    assert!(blocks.contains("sine"));
    assert!(!editor.is_enabled(&format!("Remove stage {name}")));
    let reason = format!("{name} is the only stage. It has every block and cannot be removed.");
    assert!(editor.has(&reason));
    for direction in ["up", "down"] {
        assert!(!editor.is_enabled(&format!("Move stage {name} {direction}")));
    }
    editor.select("sine");
    assert_eq!(editor.value("Stage"), *name);
    press(&mut editor, "Add stage");
    press(&mut editor, "Create");
    let after = stages(&editor);
    assert_eq!(after.len(), 2);
    assert_eq!(after[1], ("stage".to_owned(), "sine".to_owned()));
    editor.undo();
    press(&mut editor, &format!("Rename stage {name}"));
    editor.write("all");
    press(&mut editor, "Rename");
    assert_eq!(stages(&editor), [("all".to_owned(), blocks.clone())]);
    editor.undo();
    editor.settle();
    assert_eq!(stages(&editor), before);
    assert!(!editor.is_enabled("Undo"));
}

#[test]
fn a_first_stage_without_blocks_stays_first_and_goes_without_a_question() {
    let (_place, mut editor) = servo();
    editor.apply(r#"[{"op": "add_stage", "name": "base", "before": "sensors"}]"#);
    editor.settle();
    let first = [("base", "No block"), ("sensors", SENSORS), ("wave", WAVE)];
    assert_stages(&editor, &first);
    editor.wait(0.6);
    for button in ["Move stage base down", "Move stage sensors up"] {
        assert!(!editor.is_enabled(button), "{button}");
    }
    assert!(editor.is_enabled("Move stage wave up"));
    press(&mut editor, "Remove stage base");
    assert!(!editor.has("Cancel"));
    assert_stages(&editor, &[("sensors", SENSORS), ("wave", WAVE)]);
    editor.undo();
    editor.settle();
    assert_stages(&editor, &first);
}

#[test]
fn a_project_has_at_most_13_stages() {
    let (_place, mut editor) = servo();
    let stages = (2..13).map(|index| {
        format!(
            r#"{{"op": "add_block", "in": "{TOP}", "name": "b{index}", "module": "sch_decim", "at": [{}, 700]}},
               {{"op": "add_stage", "name": "s{index}", "blocks": ["b{index}"]}}"#,
            index * 160
        )
    });
    editor.apply(&format!("[{}]", stages.collect::<Vec<_>>().join(",")));
    editor.settle();
    editor.select("gen");
    assert!(!editor.is_enabled("Add stage"));
    assert!(editor.has("A project has at most 13 stages"));
    // The last one is below the visible part of the panel.
    editor.reveal("Remove stage s12");
    press(&mut editor, "Remove stage s12");
    assert!(editor.is_enabled("Merge into previous stage s11"));
    press(&mut editor, "Delete 1 block");
    assert!(editor.is_enabled("Add stage"));
}

/// Errors in the stages leave the project editable, so the panel mends them.
#[test]
fn wrong_stages_are_mended() {
    let place = Place::with(&servo_wave());
    let wrong = "stage sensors {\n        include gen motion\n    }\n    stage main {";
    place.edit(SERVO, "stage wave {", wrong);
    place.edit(SERVO, "    stage sensors\n", "");
    let mut editor = open(&place, SERVO);
    assert!(editor.has_part("Invalid stage name main"));
    assert!(editor.has_part("Duplicate block gen"));
    press(&mut editor, "Rename stage main");
    editor.write("wave");
    press(&mut editor, "Rename");
    assert!(!editor.has_part("Invalid stage name"));
    // Both stages name the block, and either can take it.
    editor.select("gen");
    assert_eq!(editor.value("Stage"), "several stages");
    editor.pick("Stage", "wave");
    assert!(!editor.has_part("Duplicate block"));
    press(&mut editor, "Move stage sensors down");
    press(&mut editor, "Move stage sensors up");
    assert!(!editor.has_part("Invalid include in first stage"));
    assert!(editor.has_part(ONE_WARNING));
    assert_stages(&editor, &[("sensors", SENSORS), ("wave", WAVE)]);
}

#[test]
fn a_project_with_text_errors_shows_its_last_stages_only() {
    let (place, mut editor) = servo();
    editor.select("gen");
    place.edit(TOP, "nodeflight-graph", "nodeflight-graph (");
    editor.signal();
    press(&mut editor, "Reload");
    assert!(editor.has_part("Read-only: the project has errors"));
    assert_stages(&editor, &[("sensors", SENSORS), ("wave", WAVE)]);
    for button in [
        "Add stage",
        "Rename stage wave",
        "Remove stage wave",
        "Move stage wave up",
    ] {
        assert!(!editor.is_enabled(button), "{button}");
    }
}

#[test]
fn blocks_of_another_graph_make_no_stage() {
    let place = Place::with(&servo_wave());
    let mut editor = open(&place, SERVO);
    let graph = r#"[{"op": "add_graph", "name": "mine"}]"#;
    editor.apply(graph);
    editor.click("Project");
    editor.click("Graph mine");
    editor.click("Stages");
    editor.wait(0.6);
    editor.settle();
    assert!(!editor.is_enabled("Add stage"));
    assert!(editor.has("A stage takes blocks of the top graph, which is not open"));
    assert!(editor.is_enabled("Rename stage wave"));
    assert!(editor.is_enabled("Remove stage wave"));
}
