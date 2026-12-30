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

//! Labels and their tags in the editor without a display.

mod support;

use eframe::egui::{Event, Key, Modifiers, Pos2, vec2};
use egui_kittest::kittest::Queryable;
use nf_core::model::SourceFile;
use support::common::labels::{Tags, with_labels};
use support::common::projects::{model_text, project};
use support::{Editor, PROJECT, Place, changes};

/// Path of the graph that the tests edit.
const PATH: &str = "mine.nfgraph";

/// Output `src.out` with two readers and an input without a wire.
const WIRED: &str = r#"nodeflight-graph version=1
schedule loop
inport in quantity="x" { at 0 60; }
outport out from="last.out" { at 720 60; }
block src module=int_f { at 120 50; arg schedule=loop; input in from="in"; }
block mid module=mul_f { at 420 50; arg schedule=loop; input a from="src.out"; }
block last module=sub_f { at 580 50; arg schedule=loop; input pos from="mid.out"; input neg from="src.out"; }
block test module=nfcp { at 420 300; }
"#;

/// Label `speed` with a tag for each of its two readers, and `empty` without a source.
const LABELLED: &str = r#"nodeflight-graph version=1
schedule loop
inport in quantity="x" { at 0 60; }
outport out from="last.out" { at 720 60; }
label empty { at 120 300; tag t1 { at 480 200; }; }
label speed from="src.out" { at 260 60; tag t1 { at 340 60; }; tag t2 { at 480 130; }; }
block src module=int_f { at 120 50; arg schedule=loop; input in from="in"; }
block mid module=mul_f { at 420 50; arg schedule=loop; input a from="speed.t1"; }
block last module=sub_f { at 580 50; arg schedule=loop; input pos from="mid.out"; input neg from="speed.t2"; }
block test module=nfcp { at 420 300; }
"#;

/// Moves a block, as another part of the program does.
const OTHER: &str =
    r#"[{"op": "move_block", "in": "mine.nfgraph", "name": "test", "at": [420, 360]}]"#;

fn canonical(text: &str) -> String {
    let file = SourceFile {
        name: PATH.to_owned(),
        bytes: text.as_bytes().to_vec(),
    };
    model_text(&file).expect("text is valid")
}

/// Creates a project with a graph `mine` of its own.
fn place(graph: &str) -> Place {
    let place = Place::new();
    let library = "library wave path";
    let list = format!("graph mine \"{PATH}\"\n{library}");
    std::fs::write(place.path(PATH), canonical(graph)).expect("file is writable");
    place.edit(PROJECT, library, &list);
    place
}

fn open(place: &Place) -> Editor {
    let mut editor = place.open();
    editor.click("Graph mine");
    editor.settle();
    editor
}

/// Returns the place on the screen of a place in the graph.
fn at(editor: &Editor, x: f32, y: f32) -> Pos2 {
    let corner = |name| editor.harness.get_by_label(name).rect().min;
    let (left, right) = (corner("in"), corner("out"));
    let scale = (right.x - left.x) / 720.0;
    left + vec2(x, y - 60.0) * scale
}

/// Returns the centres of the flags with a name: the label, then its tags.
fn flags(editor: &Editor, name: &str) -> Vec<Pos2> {
    let found = editor.harness.query_all_by_label(name);
    found.map(|node| node.rect().center()).collect()
}

/// Runs one action of the user and returns the lines that it changes in the file.
/// Checks that it is one step whose undo gives the bytes back.
#[track_caller]
fn changed(graph: &str, action: impl FnOnce(&mut Editor)) -> Vec<String> {
    let place = place(graph);
    let before = place.read(PATH);
    let mut editor = open(&place);
    action(&mut editor);
    editor.settle();
    for code in ["edit", "conflict", "access"] {
        assert!(!editor.has_part(&format!("[{code} error]")), "{code}");
    }
    editor.save();
    let after = place.read(PATH);
    editor.undo();
    assert!(!editor.is_enabled("Undo"));
    editor.save();
    assert_eq!(place.read(PATH), before);
    changes(&before, &after)
}

/// Names the new label in the dialog.
fn create(editor: &mut Editor, name: &str) {
    editor.write(name);
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
}

#[test]
fn a_label_takes_the_place_of_a_wire() {
    let lines = changed(WIRED, |editor| {
        let wire = at(editor, 390.0, 70.0);
        editor.choose(wire, "Replace by label");
        assert!(editor.has("Replace wire by label"));
        assert!(editor.has_part("takes the place of the wire from src.out to mid.a."));
        assert_eq!(editor.value("Name"), "src_out");
        create(editor, "mid");
        assert!(editor.has_part("[edit error]: Duplicate"));
        create(editor, "speed");
        assert!(!editor.has("Replace wire by label"));
        assert_eq!(flags(editor, "speed").len(), 2);
    });
    assert!(lines.contains(&"+label speed from=\"src.out\" {".to_owned()));
    assert!(lines.contains(&"+input a from=\"speed.t1\"".to_owned()));
    // The other reader keeps its wire.
    assert!(!lines.iter().any(|line| line.contains("input neg")));
}

/// The signal has its name already, so there is no question for one.
#[test]
fn a_wire_of_a_named_signal_goes_to_its_label() {
    let graph = WIRED.replace(
        "block src ",
        "label speed from=\"src.out\" { at 260 200; }\nblock src ",
    );
    let lines = changed(&graph, |editor| {
        let wire = at(editor, 390.0, 70.0);
        editor.choose(wire, "Replace by label");
        assert!(!editor.has("Name of the label"));
        assert_eq!(flags(editor, "speed").len(), 2);
    });
    assert!(lines.contains(&"+input a from=\"speed.t1\"".to_owned()));
    assert!(!lines.iter().any(|line| line.contains("input neg")));
    let lines = changed(&graph, |editor| {
        editor.choose(editor.center("src: out"), "Replace wires by label");
        assert!(!editor.has("Name of the label"));
        assert_eq!(flags(editor, "speed").len(), 3);
    });
    assert!(lines.contains(&"+input neg from=\"speed.t1\"".to_owned()));
    assert!(lines.contains(&"+input a from=\"speed.t2\"".to_owned()));
}

/// Typing replaces the suggested name.
#[test]
fn the_suggested_name_is_selected() {
    let lines = changed(WIRED, |editor| {
        editor.choose(editor.center("src: out"), "Add label");
        editor.harness.event(Event::Text("speed".to_owned()));
        editor.settle();
        editor.key(Modifiers::NONE, Key::Enter);
    });
    assert_eq!(lines[0], "+label speed from=\"src.out\" {");
}

#[test]
fn a_label_takes_the_place_of_all_wires_of_an_output() {
    let lines = changed(WIRED, |editor| {
        editor.choose(editor.center("src: out"), "Replace wires by label");
        assert!(editor.has_part("takes the place of the direct wires from src.out."));
        create(editor, "speed");
        assert_eq!(flags(editor, "speed").len(), 3);
    });
    for line in ["+input neg from=\"speed.t1\"", "+input a from=\"speed.t2\""] {
        assert!(lines.contains(&line.to_owned()), "{lines:#?}");
    }
}

#[test]
fn a_label_is_added_by_hand() {
    let lines = changed(WIRED, |editor| {
        editor.choose(at(editor, 200.0, 300.0), "Add label");
        assert!(editor.has_part("The label has no source yet."));
        assert_eq!(editor.value("Name"), "label");
        create(editor, "speed");
        assert_eq!(editor.value("Source of label"), "none");
    });
    assert_eq!(lines[0], "+label speed {");
    let lines = changed(WIRED, |editor| {
        editor.choose(editor.center("src: out"), "Add label");
        assert!(editor.has_part("The label reads src.out."));
        create(editor, "speed");
        assert_eq!(editor.value("Source of label"), "src.out");
    });
    assert_eq!(lines[0], "+label speed from=\"src.out\" {");
}

/// The user asks for a name that a block has, goes to the block, and chooses another one.
#[test]
fn a_taken_name_leads_to_its_item() {
    let lines = changed(WIRED, |editor| {
        let place = at(editor, 200.0, 300.0);
        editor.choose(place, "Add label");
        create(editor, "mid");
        assert!(editor.has("[edit error]: Duplicate label mid, used by block mid"));
        editor.press("Show block mid");
        editor.settle();
        assert!(!editor.has("Name of the label"));
        assert_eq!(editor.value("Name"), "mid");
        editor.choose(place, "Add label");
        create(editor, "speed");
    });
    assert_eq!(lines[0], "+label speed {");

    let place = place(LABELLED);
    let mut editor = open(&place);
    let label = flags(&editor, "empty")[0];
    editor.choose(label, "Rename");
    editor.write("mid");
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    editor.press("Show block mid");
    editor.settle();
    assert_eq!(editor.value("Name"), "mid");
    editor.enter("Name", "speed");
    assert!(editor.has("[edit error]: Duplicate block speed, used by label speed"));
    editor.press("Show label speed");
    editor.settle();
    assert_eq!(editor.value("Name of label"), "speed");
    assert!(!editor.has_part("Duplicate"));
    assert!(!editor.is_enabled("Undo"));
}

#[test]
fn a_tap_is_added_and_wired() {
    let lines = changed(LABELLED, |editor| {
        editor.menu(at(editor, 200.0, 240.0));
        editor.click("Add tap");
        editor.press("Tap label empty");
        editor.settle();
        assert_eq!(flags(editor, "empty").len(), 3);
        assert!(editor.has("Tap of label") && editor.has("0 readers"));
    });
    assert!(lines.contains(&"+tag t2 {".to_owned()), "{lines:#?}");
}

#[test]
fn an_input_is_connected_to_a_label() {
    let lines = changed(LABELLED, |editor| {
        editor.menu(editor.center("mid: b"));
        editor.click("Connect to label");
        editor.press("speed");
        editor.settle();
        assert_eq!(flags(editor, "speed").len(), 4);
    });
    assert!(lines.contains(&"+tag t3 {".to_owned()), "{lines:#?}");
    assert!(
        lines.contains(&"+input b from=\"speed.t3\" side=bottom".to_owned()),
        "{lines:#?}"
    );
}

/// The question names the readers, and `Cancel` leaves everything.
#[test]
fn the_deletion_of_a_label_names_the_readers() {
    let lines = changed(LABELLED, |editor| {
        let label = flags(editor, "speed")[0];
        editor.choose(label, "Delete label speed");
        assert!(editor.has("Delete label speed?"));
        assert!(editor.has("Without a source afterwards: 2 readers"));
        assert!(editor.has("- mid.a") && editor.has("- last.neg"));
        editor.press("Cancel");
        editor.settle();
        assert_eq!(flags(editor, "speed").len(), 3);
        assert!(!editor.is_enabled("Undo"));

        editor.click_at(label);
        editor.key(Modifiers::NONE, Key::Delete);
        assert!(editor.has("Delete label speed?"));
        editor.press("Delete");
        editor.settle();
        assert_eq!(flags(editor, "speed").len(), 0);
    });
    assert!(lines.contains(&"-label speed from=\"src.out\" {".to_owned()));
    assert!(lines.contains(&"-input a from=\"speed.t1\"".to_owned()));
    assert!(lines.contains(&"-input neg from=\"speed.t2\"".to_owned()));
}

#[test]
fn a_tag_goes_with_its_wire() {
    let lines = changed(LABELLED, |editor| {
        editor.choose(flags(editor, "speed")[1], "Delete tap of label speed");
        assert!(editor.has("Delete tap of label speed?"));
        assert!(editor.has("Without a source afterwards: 1 reader") && editor.has("- mid.a"));
        editor.press("Delete");
    });
    assert!(lines.contains(&"-tag t1 {".to_owned()), "{lines:#?}");
    // Nothing reads the label, so there is no question.
    let lines = changed(LABELLED, |editor| {
        editor.choose(flags(editor, "empty")[0], "Delete label empty");
        assert!(!editor.has("Delete label empty?"));
    });
    assert!(lines.contains(&"-label empty {".to_owned()));
}

#[test]
fn an_answer_to_an_outdated_question_changes_nothing() {
    let place = place(LABELLED);
    let mut editor = open(&place);
    editor.choose(flags(&editor, "speed")[0], "Delete label speed");
    editor.apply(OTHER);
    assert!(editor.has_part("The project has changed since this question."));
    assert!(!editor.is_enabled("Delete"));
    editor.press("Cancel");
    editor.settle();
    assert_eq!(flags(&editor, "speed").len(), 3);

    // The name dialog keeps the state of the graph that its user saw.
    editor.choose(editor.center("mid: out"), "Add label");
    editor.apply(&OTHER.replace("360", "420"));
    create(&mut editor, "other");
    assert!(editor.has_part("[conflict error]: Changed file mine.nfgraph"));
    assert!(editor.has("Name of the label"));
    editor.press("Cancel");
    assert_eq!(flags(&editor, "other").len(), 0);
}

#[test]
fn a_rename_reaches_every_reader() {
    let expected = canonical(LABELLED)
        .replace("label speed", "label rate")
        .replace("\"speed.", "\"rate.");
    let start = canonical(LABELLED);
    let from_canvas = changed(LABELLED, |editor| {
        editor.choose(flags(editor, "speed")[2], "Rename label");
        editor.write("rate");
        editor.key(Modifiers::NONE, Key::Enter);
        editor.settle();
        assert_eq!(flags(editor, "rate").len(), 3);
    });
    let from_inspector = changed(LABELLED, |editor| {
        editor.click_at(flags(editor, "speed")[0]);
        editor.enter("Name of label", "rate");
    });
    let mut sorted = [from_canvas, from_inspector, changes(&start, &expected)];
    sorted.iter_mut().for_each(|lines| lines.sort());
    assert_eq!(sorted[0], sorted[2]);
    assert_eq!(sorted[1], sorted[2]);
}

#[test]
fn a_cut_label_keeps_its_readers_when_it_comes_back() {
    let place = place(LABELLED);
    let before = place.read(PATH);
    let mut editor = open(&place);
    editor.click_at(flags(&editor, "speed")[0]);
    let cut = |harness: &mut egui_kittest::Harness<'static, nfgui::App>| {
        harness.event(Event::Cut);
    };
    assert_eq!(editor.clipboard(cut), None);
    assert!(editor.has("Without a source afterwards: 2 readers"));
    let text = editor.clipboard(|harness| {
        let role = eframe::egui::accesskit::Role::Button;
        harness.get_by_role_and_label(role, "Cut").click();
    });
    let text = text.expect("label is cut");
    assert_eq!(flags(&editor, "speed").len(), 0);
    editor.pointer(at(&editor, 260.0, 140.0));
    editor.paste(&text);
    assert_eq!(flags(&editor, "speed").len(), 3);
    editor.save();
    let after = place.read(PATH);
    assert!(after.contains("input a from=\"speed.t1\""));
    assert!(after.contains("input neg from=\"speed.t2\""));
    editor.undo();
    editor.undo();
    assert!(!editor.is_enabled("Undo"));
    editor.save();
    assert_eq!(place.read(PATH), before);
}

#[test]
fn a_pasted_label_of_a_named_signal_becomes_taps() {
    let place = place(LABELLED);
    let mut editor = open(&place);
    editor.click_at(flags(&editor, "speed")[0]);
    let text = editor.copy().expect("label is copied");
    editor.pointer(at(&editor, 260.0, 240.0));
    editor.paste(&text);
    assert_eq!(flags(&editor, "speed").len(), 4);
    assert!(editor.has_part("Labels merged, signal has label: speed"));
    editor.save();
    let after = place.read(PATH);
    assert_eq!(after.matches("from=\"src.out\"").count(), 1);
}

#[test]
fn the_inspector_names_the_label_of_a_wire() {
    let place = place(LABELLED);
    let mut editor = open(&place);
    editor.click("Changes");
    editor.apply(
        r#"[{"op": "connect", "in": "mine.nfgraph", "block": "last", "input": "pos", "from": "src.out"}]"#,
    );
    editor.settle();
    editor.click("last.pos: mid.out -> src.out");
    editor.settle();
    assert_eq!(editor.value("Source"), "src.out");
    assert_eq!(editor.value("Label"), "speed");
}

#[test]
fn a_tag_stays_out_of_a_graph_without_its_label() {
    let place = place(LABELLED);
    let mut editor = open(&place);
    editor.click_at(flags(&editor, "speed")[1]);
    editor.select_more(&["mid"]);
    let text = editor.copy().expect("items are copied");
    editor.click("Graph system");
    editor.settle();
    editor.pointer(editor.center("fast_src") + vec2(0.0, 60.0));
    editor.paste(&text);
    assert!(editor.has("mid"));
    assert_eq!(flags(&editor, "speed").len(), 0);
    assert!(editor.has_part("Taps left out, no such label: speed"));
    assert!(editor.has_part("Inputs without source: mid.a"));
}

#[test]
fn a_label_becomes_wires_and_a_port() {
    let lines = changed(LABELLED, |editor| {
        editor.choose(flags(editor, "speed")[0], "Replace by wires");
        assert_eq!(flags(editor, "speed").len(), 0);
    });
    assert!(lines.contains(&"+input a from=\"src.out\"".to_owned()));
    assert!(lines.contains(&"+input neg from=\"src.out\"".to_owned()));

    let place = place(LABELLED);
    let before = place.read(PATH);
    let mut editor = open(&place);
    editor.select("mid");
    editor.choose(editor.center("mid"), "Create subsystem");
    editor.write("part");
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    editor.save();
    let part = place.read("part.nfgraph");
    assert!(part.contains("inport speed"), "{part}");
    let after = place.read(PATH);
    assert!(after.contains("input neg from=\"speed.t2\""), "{after}");
    editor.undo();
    assert!(!editor.is_enabled("Undo"));
    editor.save();
    assert_eq!(place.read(PATH), before);
}

#[test]
fn the_inspector_shows_a_label_and_a_tag() {
    let lines = changed(LABELLED, |editor| {
        editor.click_at(flags(editor, "speed")[0]);
        assert_eq!(editor.value("Name of label"), "speed");
        assert_eq!(editor.value("Source of label"), "src.out");
        assert!(editor.has("2 readers"));
        editor.click_at(flags(editor, "speed")[1]);
        assert!(editor.has("Tap of label") && editor.has("1 reader"));
        editor.click_at(flags(editor, "speed")[0]);
        editor.enter("Description of label", "Speed of the wheel.");
    });
    assert_eq!(lines, ["+doc \"Speed of the wheel.\""]);
    let lines = changed(LABELLED, |editor| {
        editor.click_at(flags(editor, "empty")[0]);
        editor.pick("Source of label", "mid.out");
    });
    assert_eq!(lines, ["-label empty {", "+label empty from=\"mid.out\" {"]);
}

#[test]
fn labels_of_a_library_are_read_only() {
    let (files, _) = with_labels(&project("bench-lib"), Tags::PerReader);
    let place = Place::with(&files);
    let mut editor = place.open();
    editor.double_click("lp");
    editor.settle();
    let reason = "[access error]: Cannot edit graph of library";
    let mut check = |action: &dyn Fn(&mut Editor)| {
        action(&mut editor);
        editor.settle();
        assert!(editor.has_part(reason));
        assert!(!editor.is_enabled("Undo"));
        editor.press("Dismiss");
        assert!(!editor.has("Cancel"));
    };
    check(&|editor| editor.choose(editor.center("err: out"), "Add tap"));
    check(&|editor| {
        editor.click_at(flags(editor, "label_0")[0]);
        editor.key(Modifiers::NONE, Key::Delete);
    });
    check(&|editor| editor.choose(flags(editor, "label_0")[0], "Replace by wires"));
}
