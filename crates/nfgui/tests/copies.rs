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

//! The clipboard, the arrangement and subsystems in the editor without a display.

mod support;

use eframe::egui::accesskit::Role;
use eframe::egui::{Event, Key, Modifiers, Pos2, ViewportCommand, pos2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use support::{Editor, Place, TOP, changes, common::projects};

const BENCH: &str = "bench.nfproj";

/// Project with a sine of three blocks in its top graph.
fn bench() -> Place {
    Place::with(&projects::project("bench"))
}

fn open_bench(place: &Place) -> Editor {
    place.start(Some(&place.path(BENCH)))
}

/// Returns a place of the canvas without an item.
fn empty(editor: &Editor) -> Pos2 {
    editor.center("fast_src") + vec2(0.0, 60.0)
}

/// Returns the count of the problems in the status bar.
fn problems(editor: &Editor) -> String {
    let labels = [" No problems", " error"];
    let mut labels = labels.iter().flat_map(|part| {
        let nodes = editor.harness.query_all_by_label_contains(part);
        nodes.filter_map(|node| node.accesskit_node().label())
    });
    labels.next().expect("status bar tells the problems")
}

/// Clicks an entry of the menu of the window.
fn menu(editor: &mut Editor, entry: &str) {
    editor.click("Menu");
    editor.press(entry);
}

/// Runs until the window has asked for the text of the clipboard, and gives it.
fn give(editor: &mut Editor, text: &str, open: impl FnOnce(&mut Editor)) {
    open(editor);
    let entry = editor.harness.get_by_role_and_label(Role::Button, "Paste");
    entry.click();
    for _ in 0..5 {
        let viewports = editor.harness.output().viewport_output.values();
        let mut commands = viewports.flat_map(|viewport| &viewport.commands);
        if commands.any(|command| matches!(command, ViewportCommand::RequestPaste)) {
            return editor.paste(text);
        }
        editor.steps(1);
    }
    panic!("no request for the clipboard");
}

/// Three blocks become a graph, a copy of its instance is pasted, and blocks go to
/// another graph and to another project.
#[test]
fn blocks_become_a_subsystem_that_is_copied() {
    let place = bench();
    let mut editor = open_bench(&place);
    let count = problems(&editor);
    editor.select_all(&["gen_ph", "gen_sin", "gen_amp_m"]);
    editor.choose(editor.center("gen_sin"), "Create subsystem");
    assert!(editor.has_part("A new graph takes 3 blocks"));
    assert_eq!(editor.value("Name"), "subsystem");
    // The text is selected, and a refused name stays in the dialog with the reason.
    editor.harness.event(Event::Text("lp".to_owned()));
    editor.key(Modifiers::NONE, Key::Enter);
    assert!(editor.has_part("[edit error]: Duplicate block lp"));
    assert_eq!(editor.value("Name"), "lp");
    editor.write("sine wave");
    editor.key(Modifiers::NONE, Key::Enter);
    assert!(editor.has("[edit error]: Invalid name sine wave"));
    editor.write("wave");
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    assert!(!editor.has_part("A new graph takes"));
    assert!(editor.has("wave") && !editor.has("gen_sin") && editor.has("Graph wave"));
    assert_eq!(editor.value("Name"), "wave");

    let instance = editor.copy().expect("instance is copied");
    editor.pointer(empty(&editor));
    editor.paste(&instance);
    assert_eq!(editor.value("Name"), "wave_2");
    assert_eq!(problems(&editor), count);

    // To the other graph of the project.
    editor.select_all(&["lp_err", "lp_rate", "lp"]);
    let blocks = editor.copy().expect("blocks are copied");
    assert!(editor.has("Copied 3 items"));
    editor.click("Graph wave");
    editor.settle();
    let free = editor.center("gen_sin") + vec2(0.0, 120.0);
    editor.pointer(free);
    editor.paste(&blocks);
    assert!(editor.has("lp") && editor.has("lp_rate") && editor.has("gen_ph"));
    assert!(editor.has_part("New params: lp_gain"));
    assert!(editor.has_part("Inputs without source: lp_err.pos"));
    assert!(editor.has("3 items selected"));
    editor.save();
    let wave = place.read("wave.nfgraph");
    assert!(wave.contains("param lp_gain type=float quantity=\"1/time\" default=10.0"));
    assert!(wave.contains("input neg from=\"lp.out\" {"));
    let top = place.read(TOP);
    assert!(top.contains("block wave_2 graph=\"wave\""));

    // To another project, whose schedules have the same names.
    let other = Place::new();
    let mut second = other.open();
    let free = second.center("slow_src") + vec2(200.0, 0.0);
    second.pointer(free);
    second.paste(&blocks);
    // One name is in use there.
    assert!(second.has("lp_2") && second.has("lp_err") && second.has("lp_rate"));
    second.save();
    let text = other.read(TOP);
    assert!(text.contains("input neg from=\"lp_2.out\" {"));
    assert!(text.contains("param lp_gain"));
    // The project has no graph of this name.
    second.paste(&instance);
    let reason = "[edit error]: Cannot paste blocks, unknown graph wave";
    assert!(second.has_part(reason));
    second.save();
    assert_eq!(other.read(TOP), text);

    for _ in 0..3 {
        editor.press("Undo");
        editor.settle();
    }
    assert!(!editor.is_enabled("Undo"));
}

#[test]
fn each_action_is_one_step() {
    let place = bench();
    let before = place.read(TOP);
    let mut editor = open_bench(&place);
    editor.select_all(&["gen_ph", "gen_sin"]);
    let text = editor.copy().expect("blocks are copied");
    let actions: [&dyn Fn(&mut Editor); 6] = [
        &|editor| {
            editor.clipboard(|harness| harness.event(Event::Cut));
        },
        &|editor| {
            editor.pointer(empty(editor));
            editor.paste(&text);
        },
        &|editor| editor.key(Modifiers::COMMAND, Key::D),
        &|editor| menu(editor, "Duplicate"),
        &|editor| give(editor, &text, |editor| editor.click("Menu")),
        &|editor| {
            let place = empty(editor);
            give(editor, &text, |editor| editor.menu(place));
        },
    ];
    for (index, action) in actions.into_iter().enumerate() {
        editor.select_all(&["gen_ph", "gen_sin"]);
        action(&mut editor);
        editor.settle();
        assert_eq!(editor.has("gen_sin_2"), index > 0, "{index}");
        assert!(!editor.has("gen_sin_3"), "{index}");
        editor.save();
        assert_ne!(place.read(TOP), before, "{index}");
        // Every action leaves the clipboard and the focus to the next one.
        editor.press("Undo");
        editor.settle();
        assert!(!editor.is_enabled("Undo"), "{index}");
        editor.save();
        assert_eq!(place.read(TOP), before, "{index}");
    }
}

#[test]
fn the_menu_arranges_the_selection() {
    let place = bench();
    let before = place.read(TOP);
    let mut editor = open_bench(&place);
    editor.select_all(&["dt", "tf_us"]);
    let arrange = |editor: &mut Editor, entry: &str| {
        editor.click("Menu");
        editor.harness.get_by_label_contains("Arrange").click();
        editor.steps(3);
        editor.press(entry);
        editor.settle();
    };
    // Two items have no gaps to make equal.
    editor.click("Menu");
    editor.harness.get_by_label_contains("Arrange").click();
    editor.steps(3);
    assert!(!editor.is_enabled("Distribute across") && editor.is_enabled("Align left"));
    editor.key(Modifiers::NONE, Key::Escape);
    editor.select_more(&["sine"]);
    arrange(&mut editor, "Align bottom");
    arrange(&mut editor, "Distribute across");
    editor.save();
    let lines = changes(&before, &place.read(TOP));
    assert!(
        lines.iter().all(|line| line[1..].starts_with("at ")),
        "{lines:?}"
    );
    assert_eq!(lines.len(), 4, "{lines:?}");
}

#[test]
fn the_keys_belong_to_a_field_with_the_focus() {
    let place = bench();
    let mut editor = open_bench(&place);
    editor.select("gen_sin");
    let blocks = editor.copy().expect("block is copied");
    editor.type_into("Name", "abc");
    editor.key(Modifiers::COMMAND, Key::A);
    // The pointer is over the graph.
    editor.pointer(empty(&editor));
    let text = editor.copy();
    assert_eq!(text.as_deref(), Some("abc"));
    let text = editor.clipboard(|harness| harness.event(Event::Cut));
    assert_eq!(text.as_deref(), Some("abc"));
    assert_eq!(editor.value("Name"), "");
    editor.paste("other");
    assert_eq!(editor.value("Name"), "other");
    editor.key(Modifiers::COMMAND, Key::D);
    editor.paste(&blocks);
    assert!(editor.has("gen_sin") && !editor.has("gen_sin_2"));
    editor.key(Modifiers::NONE, Key::Escape);
    assert!(!editor.is_enabled("Undo"));
}

/// The menu acts on what the user has typed, as a save does.
#[test]
fn an_entry_comes_before_an_action_of_the_menu() {
    let place = bench();
    let mut editor = open_bench(&place);
    editor.select("gen_sin");
    editor.type_into("Name", "wave");
    let text = editor.clipboard(|harness| {
        // The press on the menu ends the entry.
        harness.get_by_label("Menu").click();
        harness.run_steps(3);
        harness.get_by_role_and_label(Role::Button, "Copy").click();
    });
    assert!(
        text.expect("block is copied")
            .contains("block wave module=sin_f")
    );
    // Here the text arrives in the frame of the action.
    editor.type_into("Name", "ton");
    editor.harness.get_by_label("Menu").click();
    editor.harness.run_steps(3);
    editor.harness.get_by_label("Name").focus();
    editor.steps(1);
    let harness = &mut editor.harness;
    let text = Event::Text("e".to_owned());
    harness.input_mut().events.push(text);
    let entry = harness.get_by_role_and_label(Role::Button, "Duplicate");
    entry.click_accesskit();
    editor.settle();
    assert!(editor.has("tone") && editor.has("tone_2") && !editor.has("wave"));
}

#[test]
fn a_read_only_graph_gives_copies_only() {
    let place = Place::new();
    let mut editor = place.open();
    editor.click("Graph wave/lowpass1");
    editor.settle();
    editor.select_all(&["err", "int", "rate"]);
    let text = editor.copy().expect("blocks are copied");
    assert!(text.starts_with("nodeflight-copy version=1 project=\"bench_lib\""));
    editor.paste(&text);
    assert!(editor.has_part("[access error]: Cannot edit graph of library"));
    editor.click("Menu");
    for entry in ["Cut", "Paste", "Duplicate", "Create subsystem"] {
        assert!(!editor.is_enabled(entry), "{entry}");
    }
    assert!(editor.is_enabled("Copy"));
    editor.key(Modifiers::NONE, Key::Escape);
    editor.click("Graph system");
    editor.settle();
    editor.pointer(editor.center("slow_src") + vec2(200.0, 0.0));
    editor.paste(&text);
    assert!(editor.has("err") && editor.has("rate"));
    assert!(editor.has_part("New params: gain"));
}

#[test]
fn a_cut_block_feeds_its_outport_again() {
    let place = Place::new();
    let graph = "nodeflight-graph version=1\nschedule s\nblock a module=int_f { at 0 0; arg schedule=s; }\noutport out from=\"a.out\" { at 200 0; }\n";
    std::fs::write(place.path("mine.nfgraph"), graph).expect("file is writable");
    let library = "library wave path";
    place.edit(
        support::PROJECT,
        library,
        &format!("graph mine \"mine.nfgraph\"\n{library}"),
    );
    let mut editor = place.open();
    editor.click("Graph mine");
    editor.settle();
    editor.select("a");
    let text = editor.clipboard(|harness| harness.event(Event::Cut));
    let text = text.expect("block is cut");
    assert!(!editor.has("a") && editor.has("out"));
    editor.save();
    assert!(!place.read("mine.nfgraph").contains("from="));
    editor.pointer(editor.center("out") - vec2(200.0, 0.0));
    editor.paste(&text);
    editor.save();
    let mine = place.read("mine.nfgraph");
    assert!(mine.contains("outport out from=\"a.out\""), "{mine}");
    // A port is no item for the clipboard.
    editor.select("out");
    assert_eq!(editor.copy(), None);
    editor.select_more(&["a"]);
    assert!(editor.copy().is_some());
    assert!(editor.has("Copied 1 item without 1 port"));
}

/// The top graph has the source of a schedule, which no other graph can have.
#[test]
fn a_block_of_the_top_graph_stays_there() {
    let (place, mut editor) = open_servo();
    let before = place.read("system.nfgraph");
    let source = before
        .lines()
        .find(|line| line.starts_with("block ") && line.contains("module=servo"))
        .and_then(|line| line.split(' ').nth(1))
        .expect("graph has a servo")
        .to_owned();
    editor.select(&source);
    let text = editor.copy().expect("block is copied");
    menu(&mut editor, "Create subsystem");
    editor.press("Create");
    editor.settle();
    let reason = format!("[edit error]: Cannot move block {source}, hardware block");
    assert!(editor.has_part(&reason));
    editor.press("Cancel");

    editor.apply(r#"[{"op": "add_graph", "name": "mine"}]"#);
    editor.settle();
    editor.click("Graph mine");
    editor.settle();
    editor.pointer(pos2(600.0, 400.0));
    editor.paste(&text);
    assert!(editor.has("[edit error]: Cannot paste blocks, top graph only: hardware block servo"));
    editor.save();
    assert!(!place.read("mine.nfgraph").contains("block "));
}

#[test]
fn a_dialog_belongs_to_the_graph_that_it_was_opened_for() {
    let place = bench();
    let mut editor = open_bench(&place);
    editor.select_all(&["gen_ph", "gen_sin"]);
    menu(&mut editor, "Create subsystem");
    assert!(editor.has_part("A new graph takes 2 blocks"));
    editor.apply(
        r#"[{"op": "move_block", "in": "system.nfgraph", "name": "gen_ph", "at": [40, 90]}]"#,
    );
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    assert!(editor.has_part("[conflict error]: Changed file system.nfgraph"));
    assert!(editor.has("gen_ph") && !editor.has("Graph subsystem"));
    editor.press("Create");
    assert!(editor.has_part("[conflict error]"));
    editor.press("Cancel");
    assert!(!editor.has_part("A new graph takes"));
    // The blocks are still selected, and a new dialog is for the present graph.
    menu(&mut editor, "Create subsystem");
    editor.key(Modifiers::NONE, Key::Escape);
    assert!(!editor.has_part("A new graph takes"));
    menu(&mut editor, "Create subsystem");
    editor.press("Create");
    editor.settle();
    assert!(editor.has("Graph subsystem"));
}

#[test]
fn a_paste_for_an_outdated_graph_is_refused() {
    let place = bench();
    let mut editor = open_bench(&place);
    editor.select("gen_sin");
    let text = editor.copy().expect("block is copied");
    editor.click("Menu");
    editor
        .harness
        .get_by_role_and_label(Role::Button, "Paste")
        .click();
    editor.steps(1);
    let json = r#"[{"op": "move_block", "in": "system.nfgraph", "name": "dt", "at": [360, 300]}]"#;
    let commands = nf_app::command::from_json(json).expect("command is valid");
    let app = editor.harness.state_mut();
    app.apply("Other", &commands, 0.0).expect("command applies");
    editor.paste(&text);
    assert!(!editor.has("gen_sin_2"));
    assert!(editor.has_part("[conflict error]"));
}

/// An undo in the same frame changes what the menu was drawn for.
#[test]
fn an_action_of_the_menu_belongs_to_the_shown_state() {
    let place = bench();
    let mut editor = open_bench(&place);
    editor.select("gen_sin");
    editor.enter("Name", "wave");
    editor.select("wave");
    editor.click("Menu");
    let harness = &mut editor.harness;
    let undo = Event::Key {
        key: Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    harness.input_mut().events.push(undo);
    let entry = harness.get_by_role_and_label(Role::Button, "Duplicate");
    entry.click_accesskit();
    editor.settle();
    assert!(editor.has("[conflict error]: Changed project, not applied: Duplicate"));
    assert!(editor.has("gen_sin") && !editor.has("wave") && !editor.has("gen_sin_2"));
}

#[test]
fn a_param_with_another_declaration_is_reported() {
    let place = bench();
    let mut editor = open_bench(&place);
    editor.select("lp_rate");
    let text = editor.copy().expect("block is copied");
    let text = text.replace("default=10.0", "default=20.0");
    editor.pointer(empty(&editor));
    editor.paste(&text);
    assert!(editor.has_part("New params, names in use: lp_gain as lp_gain_2"));
    editor.save();
    let after = place.read(TOP);
    assert!(after.contains("param lp_gain type=float quantity=\"1/time\" default=10.0"));
    assert!(after.contains("param lp_gain_2 type=float quantity=\"1/time\" default=20.0"));
    assert!(after.contains("input b param=lp_gain_2"));
}

/// Only the paste of a cut leads the wires back, once.
#[test]
fn a_paste_after_a_cut_reconnects_the_readers() {
    let place = bench();
    let before = place.read(TOP);
    let wire = "from=\"gen_ph.out\"";
    let count = |text: &str| text.matches(wire).count();
    assert!(count(&before) > 0);
    let mut editor = open_bench(&place);
    editor.select("gen_ph");
    let copied = editor.copy().expect("block is copied");
    let text = editor.clipboard(|harness| harness.event(Event::Cut));
    let text = text.expect("block is cut");
    editor.save();
    let cut = place.read(TOP);
    assert!(count(&cut) < count(&before));

    // The text of the copy leads no wire back.
    editor.pointer(empty(&editor));
    editor.paste(&copied);
    editor.save();
    assert_eq!(count(&place.read(TOP)), count(&cut));
    editor.press("Undo");
    editor.settle();

    editor.pointer(empty(&editor));
    editor.paste(&text);
    assert!(!editor.has_part("Wires not restored"));
    editor.save();
    assert_eq!(count(&place.read(TOP)), count(&before));

    editor.pointer(empty(&editor));
    editor.paste(&text);
    assert!(editor.has("gen_ph_2"));
    assert!(editor.has_part("Wires not restored: gen_ph.out to "));
    assert!(editor.has_part("(input in use)"));
    // Each paste is one step.
    for _ in 0..2 {
        editor.press("Undo");
        editor.settle();
    }
    editor.save();
    assert_eq!(place.read(TOP), cut);
    // The request of the menu takes the same way.
    give(&mut editor, &text, |editor| editor.click("Menu"));
    editor.settle();
    editor.save();
    assert_eq!(count(&place.read(TOP)), count(&before));
}

/// Two stages of `system.nfgraph`, `sensors` and `wave`.
fn open_servo() -> (Place, Editor) {
    let place = Place::with(&projects::servo_wave());
    let editor = place.start(Some(&place.path("servo-wave.nfproj")));
    (place, editor)
}

fn cut(editor: &mut Editor) -> String {
    let text = editor.clipboard(|harness| harness.event(Event::Cut));
    text.expect("blocks are cut")
}

#[test]
fn a_paste_after_a_cut_keeps_the_stage() {
    let (_place, mut editor) = open_servo();
    let line = "Stages not restored";
    editor.select("gen");
    assert_eq!(editor.value("Stage"), "wave");
    let copied = editor.copy().expect("block is copied");
    let free = editor.center("gen");
    let text = cut(&mut editor);
    editor.pointer(free);
    editor.paste(&text);
    editor.settle();
    assert_eq!(editor.value("Name"), "gen");
    assert_eq!(editor.value("Stage"), "wave");
    assert!(!editor.has_part(line));
    // The paste is one step after the cut.
    editor.undo();
    editor.settle();
    assert!(!editor.has("gen"));

    editor.pointer(free);
    editor.paste(&copied);
    editor.settle();
    assert_eq!(editor.value("Stage"), "sensors");
    assert!(!editor.has_part(line));
}

#[test]
fn a_paste_after_a_cut_names_a_stage_that_is_gone() {
    let (_place, mut editor) = open_servo();
    let free = editor.center("gen");
    editor.select_all(&["decim", "gen", "servo_1"]);
    let text = cut(&mut editor);
    assert!(editor.has("Stage wave removed with its last block"));
    editor.pointer(free);
    editor.paste(&text);
    editor.settle();
    assert!(editor.has("gen") && editor.has("servo_1") && editor.has("decim"));
    let line = "Stages not restored, blocks in first stage: wave (removed since cut)";
    assert!(editor.has_part(line));
}
