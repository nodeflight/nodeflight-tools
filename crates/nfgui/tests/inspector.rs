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

//! Fields of the inspector in the editor without a display.

mod support;

use std::collections::BTreeSet;

use eframe::egui::accesskit::{Role, Toggled};
use eframe::egui::{Key, Modifiers, Pos2, vec2};
use egui_kittest::kittest::Queryable;
use egui_phosphor::regular as icon;
use nf_core::model::SourceFile;
use support::common::projects::{model_text, servo_wave};
use support::common::{arming, filters, flat, lists, recorders};
use support::{Editor, Files, Place, changes};

const TOP: &str = "top.nfgraph";
const VALUES: &str = "b.nfvars";

const GRAPH: &str = r#"nodeflight-graph version=1
doc "Graph with every kind of field."
schedule fast priority=4
schedule slow priority=2
param level type=float quantity="1" default=2.0 min=0.0 max=10.0 { doc "Level."; }
param number type=int quantity="1" default=3
param state type=bool default=#true
param rate type=float quantity="angle/time" default=1.0
block clock module=clock { at 0 0; arg s=fast f=1000.0; }
block divide module=divide { at 0 100; arg in=fast out=slow f=100; }
block time module=elapsed { at 0 200; arg s=fast; }
block scaled module=gain { at 200 200; arg s=fast; input in from="time.t"; input k param=level; }
block view module=show { at 400 200; arg s=slow; input in from="scaled.out"; }
block port module=send { at 200 0; arg port=ser; }
block const module=every { at 200 100; arg count=3; }
block part graph=part { at 400 0; arg loop=fast; input in from="time.t"; }
note "Words" { at 400 100; }
"#;

const PART: &str = r#"nodeflight-graph version=1
schedule loop
param gain type=float quantity="1" default=1.5
param other type=float quantity="1" default=2.5
inport in quantity="time" { at 0 0; }
outport out from="keep.out" { at 400 0; }
block keep module=gain { at 200 0; arg s=loop; input in from="in"; input k param=gain; }
block run module=elapsed { at 200 100; arg s=loop; }
"#;

/// Returns the canonical text, so that an edit changes only its lines.
fn canonical(name: &str, text: &str) -> Vec<u8> {
    let file = SourceFile {
        name: name.to_owned(),
        bytes: text.as_bytes().to_vec(),
    };
    model_text(&file).expect("text is valid").into_bytes()
}

fn files() -> Files {
    let graph = "graph part \"part.nfgraph\"\ntop \"top.nfgraph\"";
    let mut files = flat::edited(&[(flat::NAME, "top \"top.nfgraph\"", graph)]);
    files.insert(TOP.to_owned(), canonical(TOP, GRAPH));
    files.insert("part.nfgraph".to_owned(), canonical("part.nfgraph", PART));
    let hardware = "nodeflight-hw version=1
peripheral pin instance=gpio_a03 pin=pin_a03
peripheral ser instance=uart2 pin_tx=pin_a02
";
    files.insert("flat.nfhw".to_owned(), canonical("flat.nfhw", hardware));
    files
}

fn place() -> Place {
    Place::with(&files())
}

fn open(place: &Place) -> Editor {
    place.start(Some(&place.path(flat::NAME)))
}

/// Runs one action of the user and returns the lines that it changes in a file.
/// Checks that it is one step whose undo gives the bytes of every file back.
#[track_caller]
fn changed_in(path: &str, action: impl FnOnce(&mut Editor)) -> Vec<String> {
    let place = place();
    let mut editor = open(&place);
    let read = |place: &Place| -> Vec<String> {
        [TOP, "part.nfgraph", "a.nfvars", VALUES]
            .map(|path| place.read(path))
            .to_vec()
    };
    let (before, all) = (place.read(path), read(&place));
    action(&mut editor);
    for code in ["edit", "conflict", "type", "range"] {
        assert!(!editor.has_part(&format!("[{code} error]")), "{code}");
    }
    editor.save();
    let after = place.read(path);
    // The keys belong to a text field that has the focus.
    editor.push("Undo");
    assert!(!editor.is_enabled("Undo"));
    editor.save();
    assert_eq!(read(&place), all);
    changes(&before, &after)
}

#[track_caller]
fn check(action: impl FnOnce(&mut Editor), lines: &[&str]) {
    assert_eq!(changed_in(TOP, action), lines);
}

/// Checks that an action in a field changes nothing and shows the reason there.
#[track_caller]
fn refused(editor: &mut Editor, reason: &str, action: impl FnOnce(&mut Editor)) {
    let could_undo = editor.is_enabled("Undo");
    action(editor);
    editor.settle();
    assert!(editor.has_part(reason), "{reason}");
    assert_eq!(editor.is_enabled("Undo"), could_undo);
}

fn enter<'a>(item: &'a str, field: &'a str, text: &'a str) -> impl FnOnce(&mut Editor) + 'a {
    move |editor| {
        editor.select(item);
        editor.enter(field, text);
    }
}

fn pick<'a>(item: &'a str, list: &'a str, line: &'a str) -> impl FnOnce(&mut Editor) + 'a {
    move |editor| {
        editor.select(item);
        editor.pick(list, line);
    }
}

#[test]
fn a_block_shows_its_module_and_its_arguments() {
    let place = place();
    let mut editor = open(&place);
    editor.select("const");
    assert!(editor.has("Module every") && editor.has("Constants."));
    assert_eq!(editor.value("Name"), "const");
    assert_eq!(editor.value("Argument count"), "3");
    // An argument without a value is empty, and its line has the default.
    assert_eq!(editor.value("Argument real"), "");
    for text in [
        "float, -1 to 1, default 0.5",
        "int, 1 to 10",
        "bool, default true",
        "int, optional",
        "bool, optional",
    ] {
        assert!(editor.has(text), "{text}");
    }
    editor.select("clock");
    assert!(editor.has("float, 1/time, 1 to inf"));
    editor.select("port");
    assert_eq!(editor.value("Argument port"), "ser");
    assert!(editor.has("peripheral, serial") && editor.has("peripheral, any, optional"));
}

#[test]
fn a_missing_argument_and_input_are_marked() {
    let place = place();
    let mut editor = open(&place);
    editor.select("const");
    assert!(!editor.has_part("Missing: "));
    editor.enter("Argument count", "");
    assert!(editor.has("Missing: int, 1 to 10"));
    editor.select("scaled");
    editor.pick("Input k", "none");
    assert!(editor.has("Missing: float, y"));
}

#[test]
fn a_list_has_a_row_for_a_further_input() {
    let nodes = "block sum module=total { at 0 200; arg s=fast; }
block both module=all { at 300 200; arg s=fast; }
";
    let place = Place::with(&lists::files(nodes));
    let mut editor = open(&place);
    editor.select("sum");
    assert!(editor.has("float, x, list of zero or more"));
    assert!(!editor.has_part("Missing: "));
    editor.pick("Input a", "wire time.t");
    assert_eq!(editor.value("Input a"), "wire time.t");
    editor.pick("Input b", "wire time.t");
    assert!(editor.has("Input c") && !editor.has("Input d"));
    editor.pick("Input a", "none");
    assert!(editor.has("Input a") && editor.has("Input b") && !editor.has("Input c"));

    editor.select("both");
    assert!(editor.has("Missing: bool, list of one or more"));
    editor.pick("Input a", "param on");
    assert!(editor.has("Input b") && !editor.has_part("Missing: "));
    editor.pick("Input a", "none");
    assert!(editor.has("Missing: bool, list of one or more"));
}

#[test]
fn every_kind_of_argument_is_set() {
    check(
        enter("const", "Argument real", "0.25"),
        &["-arg count=3", "+arg real=0.25 count=3"],
    );
    check(
        enter("const", "Argument count", "7"),
        &["-arg count=3", "+arg count=7"],
    );
    // An empty text leaves the argument out.
    check(enter("const", "Argument count", ""), &["-arg count=3"]);
    check(
        pick("const", "Argument flag", "false"),
        &["-arg count=3", "+arg count=3 flag=#false"],
    );
    check(
        enter("view", "Argument label", "a b"),
        &["-arg s=slow", "+arg s=slow label=\"a b\""],
    );
    check(
        pick("view", "Argument s", "fast"),
        &["-arg s=slow", "+arg s=fast"],
    );
    check(
        pick("port", "Argument other", "pin"),
        &["-arg port=ser", "+arg port=ser other=pin"],
    );
    check(pick("port", "Argument port", "none"), &["-arg port=ser"]);
    check(
        pick("part", "Argument loop", "slow"),
        &["-arg loop=fast", "+arg loop=slow"],
    );
}

/// The list has only the peripherals of the type that the argument takes.
#[test]
fn a_peripheral_is_chosen_from_the_hardware_file() {
    let place = place();
    let mut editor = open(&place);
    editor.select("port");
    editor.push("Argument port");
    assert!(editor.has("ser") && !editor.has("pin"));
    drop(editor);
    // Without a hardware file, there is no peripheral to choose.
    let mut files = files();
    let project = files.get_mut(flat::NAME).expect("file exists");
    let text = String::from_utf8(project.clone()).expect("file is UTF-8");
    *project = text.replace("hardware \"flat.nfhw\"\n", "").into_bytes();
    let place = Place::with(&files);
    let mut editor = open(&place);
    editor.select("port");
    assert_eq!(editor.value("Argument port"), "ser");
    assert!(editor.has("Not available: project without hardware file"));
    assert!(!editor.has("Instance of port"));
}

#[test]
fn an_input_is_bound_and_released() {
    check(pick("scaled", "Input k", "none"), &["-input k param=level"]);
    check(
        pick("scaled", "Input k", "param rate"),
        &["-input k param=level", "+input k param=rate"],
    );
    // A bound input replaces its wire.
    check(
        pick("scaled", "Input in", "param level"),
        &["-input in from=\"time.t\"", "+input in param=level"],
    );
    check(
        pick("scaled", "Input in", "none"),
        &["-input in from=\"time.t\""],
    );
    check(
        pick("const", "Input on", "param state"),
        &["+input on param=state"],
    );
    let place = place();
    let mut editor = open(&place);
    editor.select("scaled");
    // The list has the wire that is there, and only params of the type.
    editor.push("Input in");
    assert!(editor.has("wire time.t") && editor.has("param level"));
    assert!(!editor.has("param number") && !editor.has("param state"));
}

#[test]
fn an_input_is_wired_from_the_list() {
    check(
        pick("view", "Input in", "wire time.t"),
        &["-input in from=\"scaled.out\"", "+input in from=\"time.t\""],
    );
    let place = place();
    let mut editor = open(&place);
    editor.select("scaled");
    editor.push("Input in");
    // The present wire is there once. The output of the block is a truth value.
    assert!(editor.has("wire time.t") && !editor.has_part("wire const."));
}

#[test]
fn a_block_gets_a_name_and_a_description() {
    let lines = changed_in(TOP, |editor| {
        editor.select("scaled");
        editor.enter("Name", "product");
        // The block stays selected under its new name.
        assert_eq!(editor.value("Name"), "product");
        assert!(editor.has("product") && !editor.has("scaled"));
    });
    assert_eq!(lines.len(), 4, "{lines:?}");
    check(
        enter("view", "Description", "One\nTwo"),
        &["+doc \"One\\nTwo\""],
    );
}

#[test]
fn the_params_of_an_instance_are_bound() {
    check(
        pick("part", "Param gain", "param level"),
        &["+param gain from=level"],
    );
    let place = place();
    let mut editor = open(&place);
    editor.select("part");
    assert_eq!(editor.value("Value of part/gain"), "1.5");
    editor.pick("Param gain", "param level");
    // The value is that of the param that it follows.
    assert_eq!(editor.value("Value of part/gain"), "of level");
    // The value stays without the binding, in one step.
    let values = place.read(VALUES);
    editor.pick("Param gain", "own value");
    assert_eq!(editor.value("Value of part/gain"), "2.0");
    assert!(!editor.has_part("Values not set"));
    editor.save();
    assert_eq!(place.read(TOP).into_bytes(), canonical(TOP, GRAPH));
    let lines = changes(&values, &place.read(VALUES));
    assert!(
        lines.contains(&"+value \"part/gain\" 2.0".to_owned()),
        "{lines:?}"
    );
    editor.push("Undo");
    assert_eq!(editor.value("Value of part/gain"), "of level");
}

#[test]
fn a_value_that_is_lost_with_a_binding_is_named() {
    let place = place();
    place.edit(flat::NAME, "variables \"a.nfvars\"\n", "");
    place.edit(flat::NAME, "variables \"b.nfvars\"\n", "");
    let mut editor = open(&place);
    editor.select("part");
    editor.pick("Param gain", "param level");
    editor.pick("Param gain", "own value");
    editor.wait(30.0);
    let message = "Unbind part/gain\nValues not set: part/gain 2.0 (no variables file)";
    assert!(editor.has(message));
    editor.undo();
    editor.settle();
    assert!(!editor.has(message));
}

#[test]
fn a_value_goes_to_the_variables_file_that_has_it() {
    let lines = changed_in(VALUES, |editor| {
        editor.select("part");
        assert!(editor.has("part/gain, default"));
        editor.enter("Value of part/gain", "4.0");
        assert_eq!(editor.value("Value of part/gain"), "4.0");
        assert!(editor.has("part/gain, from b.nfvars"));
    });
    assert_eq!(lines, ["+", "+value \"part/gain\" 4.0"]);
    let place = place();
    std::fs::write(
        place.path("a.nfvars"),
        "nodeflight-vars version=1\n\nvalue level 5.0\n",
    )
    .expect("file is writable");
    let mut editor = open(&place);
    editor.push("Param level");
    assert_eq!(editor.value("Value of level"), "5.0");
    assert!(editor.has("level, from a.nfvars"));
    editor.enter("Value of level", "6.0");
    editor.save();
    assert!(place.read("a.nfvars").contains("value level 6.0"));
    assert!(!place.read(VALUES).contains("level"));
    // The range of the declaration holds for the value as well.
    let reason = "[range error]: Invalid value 11.0 of level, range 0 to 10";
    refused(&mut editor, reason, |editor| {
        editor.enter("Value of level", "11.0")
    });
    editor.push("Remove value of level");
    assert_eq!(editor.value("Value of level"), "2.0");
    assert!(editor.has("level, default"));
    editor.push("Param state");
    editor.pick("Value of state", "false");
    editor.save();
    assert!(place.read(VALUES).contains("value state #false"));
}

#[test]
fn a_param_changes_its_fields() {
    let change = |field: &'static str, text: &'static str| {
        move |editor: &mut Editor| {
            editor.push("Param level");
            editor.enter(&format!("{field} of param level"), text);
        }
    };
    let node = |rest: &str| format!("param level type={rest} {{");
    let old = format!(
        "-{}",
        node("float quantity=\"1\" default=2.0 min=0.0 max=10.0")
    );
    for (field, text, new) in [
        (
            "Quantity",
            "angle",
            "float quantity=\"angle\" default=2.0 min=0.0 max=10.0",
        ),
        (
            "Default",
            "3.5",
            "float quantity=\"1\" default=3.5 min=0.0 max=10.0",
        ),
        (
            "Range",
            "-1.0 to 20.0",
            "float quantity=\"1\" default=2.0 min=-1.0 max=20.0",
        ),
        ("Range", "", "float quantity=\"1\" default=2.0"),
    ] {
        check(change(field, text), &[&old, &format!("+{}", node(new))]);
    }
    check(
        change("Description", "Other."),
        &["-doc \"Level.\"", "+doc \"Other.\""],
    );
    let renamed = changed_in(TOP, |editor| {
        change("Name", "height")(editor);
        // The fields stay open under the new name.
        assert_eq!(editor.value("Default of param height"), "2.0");
    });
    assert_eq!(renamed.len(), 4, "{renamed:?}");
}

#[test]
fn a_param_changes_its_type() {
    let to = |name: &'static str, kind: &'static str| {
        move |editor: &mut Editor| {
            editor.push(&format!("Param {name}"));
            editor.pick(&format!("Type of param {name}"), kind);
        }
    };
    check(
        to("number", "float"),
        &[
            "-param number type=int quantity=\"1\" default=3",
            "+param number type=float quantity=\"1\" default=3.0",
        ],
    );
    check(
        to("number", "bool"),
        &[
            "-param number type=int quantity=\"1\" default=3",
            "+param number type=bool default=#false",
        ],
    );
    check(
        to("state", "int"),
        &[
            "-param state type=bool default=#true",
            "+param state type=int quantity=\"1\" default=0",
        ],
    );
    check(
        to("rate", "int"),
        &[
            "-param rate type=float quantity=\"angle/time\" default=1.0",
            "+param rate type=int quantity=\"angle/time\" default=1",
        ],
    );
    check(
        |editor| {
            editor.push("Param state");
            editor.pick("Default of param state", "false");
        },
        &[
            "-param state type=bool default=#true",
            "+param state type=bool default=#false",
        ],
    );
}

#[test]
fn a_schedule_changes_its_fields() {
    check(
        |editor| {
            editor.push("Schedule fast");
            editor.enter("Priority of schedule fast", "6");
        },
        &["-schedule fast priority=4", "+schedule fast priority=6"],
    );
    check(
        |editor| {
            editor.push("Schedule fast");
            assert_eq!(editor.value("Rate of fast"), "1000 Hz");
            editor.enter("Description of schedule fast", "Quick.");
        },
        &[
            "-schedule fast priority=4",
            "+schedule fast priority=4 {",
            "+doc \"Quick.\"",
            "+}",
        ],
    );
    let lines = changed_in(TOP, |editor| {
        editor.push("Schedule slow");
        editor.enter("Name of schedule slow", "late");
    });
    assert!(lines.contains(&"+schedule late priority=2".to_owned()));
    assert_eq!(lines.len(), 6, "{lines:?}");
}

#[test]
fn items_are_added_moved_and_removed() {
    check(
        |editor| editor.push("Add schedule"),
        &["+schedule schedule priority=1"],
    );
    check(
        |editor| {
            editor.push("Add param");
            // The new one shows its fields.
            assert_eq!(editor.value("Default of param param"), "0.0");
        },
        &["+param param type=float quantity=\"1\" default=0.0"],
    );
    check(
        |editor| editor.push("Remove param number"),
        &["-param number type=int quantity=\"1\" default=3"],
    );
    let order = |button: &'static str| {
        let place = place();
        let mut editor = open(&place);
        editor.push(button);
        editor.save();
        let text = place.read(TOP);
        let names = text.lines().filter_map(|line| line.strip_prefix("param "));
        let names = names.filter_map(|line| line.split(' ').next().map(str::to_owned));
        names.collect::<Vec<_>>()
    };
    assert_eq!(
        order("Move up param state"),
        ["level", "state", "number", "rate"]
    );
    assert_eq!(
        order("Move down param level"),
        ["number", "level", "state", "rate"]
    );
    let place = place();
    let mut editor = open(&place);
    assert!(!editor.is_enabled("Move up param level"));
    assert!(!editor.is_enabled("Move down param rate"));
    let reason = "Cannot remove param level, used by";
    refused(&mut editor, reason, |editor| {
        editor.push("Remove param level")
    });
}

#[test]
fn the_name_of_an_item_comes_before_its_summary() {
    let long = "a_param_with_a_name_that_is_longer_than_the_row";
    let place = Place::with(&support::common::projects::project("bench"));
    place.edit(support::TOP, "param gen_offset", &format!("param {long}"));
    place.edit(support::TOP, "param=gen_offset", &format!("param={long}"));
    let mut editor = place.start(Some(&place.path("bench.nfproj")));
    editor.harness.set_size(vec2(1400.0, 760.0));
    editor.settle();
    let title = |name: &str| format!("{} {name}", icon::CARET_RIGHT);
    let buttons = |editor: &Editor, name: &str| {
        let button = format!("Move up param {name}");
        editor.harness.get_by_label(&button).rect().left()
    };

    let summary = "float, angle/time, -1000.0 to 1000.0, default 6.2831855";
    assert!(!editor.painted(&title("gen_omega")).is_cut);
    let text = editor.painted(summary);
    assert!(text.is_cut && text.place.right() <= buttons(&editor, "gen_omega"));
    let row = editor.center("Param gen_omega");
    editor.pointer(row);
    editor.wait(1.0);
    assert!(editor.has(&format!("gen_omega\n{summary}")));

    let text = editor.painted(&title(long));
    assert!(text.is_cut && text.place.right() <= buttons(&editor, long));
    let row = editor.center(&format!("Param {long}"));
    editor.pointer(row);
    editor.wait(1.0);
    assert!(editor.has_part(&format!("{long}\nfloat, -100.0 to 100.0")));

    // A narrow panel has room for a short name.
    editor.harness.set_size(vec2(760.0, 760.0));
    editor.settle();
    editor.reveal("Schedule fast");
    assert!(!editor.painted(&title("fast")).is_cut);
    editor.harness.set_size(vec2(1400.0, 760.0));
    editor.settle();

    // A row that is whole needs no help.
    let row = editor.center("Schedule fast");
    editor.pointer(row);
    editor.wait(1.0);
    assert!(!editor.has_part("priority 4"));
}

#[test]
fn the_graph_and_a_note_have_a_text() {
    check(
        |editor| editor.enter("Description", "Other."),
        &[
            "-doc \"Graph with every kind of field.\"",
            "+doc \"Other.\"",
        ],
    );
    check(
        |editor| {
            editor.select("Words");
            editor.enter("Text of note", "More words");
            assert_eq!(editor.value("Text of note"), "More words");
        },
        &["-note \"Words\" {", "+note \"More words\" {"],
    );
    let lines = changed_in(TOP, |editor| {
        editor.push("Add note");
        editor.settle();
        // The new note is selected.
        assert_eq!(editor.value("Text of note"), "Note");
    });
    assert!(lines.contains(&"+note \"Note\" {".to_owned()), "{lines:?}");
}

#[test]
fn a_note_is_added_at_the_pointer() {
    let lines = changed_in(TOP, |editor| {
        let position = empty(editor);
        editor.menu(position);
        // The inspector has a button of this name.
        let buttons = editor
            .harness
            .get_all_by_role_and_label(Role::Button, "Add note");
        buttons.last().expect("menu has the entry").click();
        editor.settle();
        assert_eq!(editor.value("Text of note"), "Note");
        let mut notes = editor.harness.query_all_by_label("Note");
        assert!(notes.any(|note| note.rect().center().distance(position) < 40.0));
    });
    assert_eq!(lines[0], "+note \"Note\" {", "{lines:?}");
}

/// A param cannot take a name that a value has already, but it can begin with it.
#[test]
fn a_param_is_added_for_a_value_without_one() {
    let mut files = files();
    let values = String::from_utf8(files[VALUES].clone()).expect("file is a text");
    let values = format!("{values}value offset 2.5\nvalue quiet #true\nvalue \"part/gain\" 4.0\n");
    files.insert(VALUES.to_owned(), values.into_bytes());
    let place = Place::with(&files);
    let mut editor = open(&place);
    editor.push("Add param");
    editor.enter("Name of param param", "offset");
    assert!(editor.has_part("offset used by value offset"));
    editor.key(Modifiers::NONE, Key::Escape);
    editor.push("Remove param param");
    // The value of an instance that has its param is none of them.
    editor.push("Add param of value");
    assert!(!editor.has("gain"));
    editor.press("offset");
    editor.settle();
    assert_eq!(editor.value("Value of offset"), "2.5");
    editor.pick("Add param of value", "quiet");
    assert_eq!(editor.value("Type of param quiet"), "bool");
    assert!(!editor.has("Add param of value"));
}

fn open_part(editor: &mut Editor) {
    editor.click("Graph part");
    editor.settle();
}

/// The compiler refuses ports of the top graph, and the panel can take them away.
#[test]
fn the_top_graph_shows_why_it_has_no_ports() {
    const REASON: &str = "Not available: only graphs below the top graph have ports";
    let reasons = |editor: &Editor| editor.harness.query_all_by_label(REASON).count();
    let mut files = files();
    let place = Place::with(&files);
    let mut editor = open(&place);
    for name in ["Inports", "Add inport", "Outports", "Add outport"] {
        assert!(editor.has(name), "{name}");
    }
    assert!(!editor.is_enabled("Add inport") && !editor.is_enabled("Add outport"));
    assert_eq!(reasons(&editor), 2);
    editor.push("Add inport");
    editor.push("Add outport");
    assert!(!editor.is_enabled("Undo"));
    open_part(&mut editor);
    assert!(editor.is_enabled("Add inport"));
    assert_eq!(reasons(&editor), 0);
    drop(editor);

    let ports = "inport in { at 0 300; }\noutport out from=\"time.t\" { at 0 400; }\n";
    files.insert(TOP.to_owned(), canonical(TOP, &format!("{GRAPH}{ports}")));
    let place = Place::with(&files);
    let mut editor = open(&place);
    assert!(!editor.is_enabled("Add inport") && !editor.is_enabled("Add outport"));
    editor.push("Remove inport in");
    editor.push("Remove outport out");
    editor.save();
    let text = place.read(TOP);
    assert!(
        !text.contains("inport") && !text.contains("outport"),
        "{text}"
    );
}

#[test]
fn ports_are_added_and_changed() {
    let part = |action: fn(&mut Editor)| {
        changed_in("part.nfgraph", |editor| {
            open_part(editor);
            action(editor);
        })
    };
    let lines = part(|editor| {
        editor.push("Add inport");
        assert_eq!(editor.value("Name of inport in_2"), "in_2");
    });
    assert_eq!(lines[0], "+inport in_2 {", "{lines:?}");
    let lines = part(|editor| {
        editor.pick("Add outport", "run.t");
        assert!(!editor.has("Source of outport out_2"));
        // No other wire reads the output.
        assert_eq!(editor.value("Type of outport out_2"), "float");
        assert_eq!(editor.value("Quantity of outport out_2"), "time (s)");
    });
    assert_eq!(lines[0], "+outport out_2 from=\"run.t\" {", "{lines:?}");
    let lines = part(|editor| {
        editor.push("Inport in");
        editor.enter("Quantity of inport in", "");
    });
    assert_eq!(lines, ["-inport in quantity=\"time\" {", "+inport in {"]);
    let lines = part(|editor| {
        editor.painted("from keep.out");
        editor.push("Outport out");
        assert_eq!(editor.value("Quantity of outport out"), "time (s)");
        editor.enter("Description of outport out", "Result.");
    });
    assert_eq!(lines, ["+doc \"Result.\""]);
    let lines = part(|editor| {
        editor.push("Schedule loop");
        assert_eq!(editor.value("Schedule of part"), "fast at 1000 Hz");
        editor.push("Add schedule");
    });
    assert_eq!(lines, ["+schedule schedule"]);
}

#[test]
fn a_wire_shows_its_ends_and_what_the_compiler_finds() {
    let place = place();
    let mut editor = open(&place);
    let (from, to) = (editor.center("scaled: out"), editor.center("view: in"));
    editor.click_at(from + (to - from) * 0.5);
    assert!(editor.has("Wire"));
    assert_eq!(editor.value("Source"), "scaled.out");
    assert_eq!(editor.value("Target"), "view.in");
    // The rows lie below each other, whatever the height of the panel.
    let distance = editor.center("Target").y - editor.center("Source").y;
    assert!((10.0..40.0).contains(&distance), "{distance}");
    assert_eq!(editor.value("Quantity"), "time (s)");
    assert_eq!(
        editor.value("Rate transition"),
        "from fast at 1000 Hz to slow at 100 Hz"
    );
    let (from, to) = (editor.center("time: t"), editor.center("scaled: in"));
    editor.click_at(from + (to - from) * 0.5);
    assert_eq!(editor.value("Transfer"), "same run");
    editor.select("scaled");
    assert!(
        editor
            .value("Execution of scaled")
            .ends_with(" on fast at 1000 Hz")
    );
    editor.select("view");
    assert_eq!(
        editor.value("Rate transition"),
        "from fast at 1000 Hz to slow at 100 Hz"
    );
}

/// The servo takes -1 to 1, which the problem list says as well.
#[test]
fn a_wire_shows_the_range_of_its_values() {
    let place = Place::with(&servo_wave());
    let mut editor = place.start(Some(&place.path("servo-wave.nfproj")));
    let (from, to) = (editor.center("gen: out"), editor.center("servo_1: value"));
    editor.click_at(from + (to - from) * 0.5);
    assert_eq!(editor.value("Source"), "gen.out");
    assert_eq!(editor.value("Values"), "-200 to 200");
    editor.select("servo_2");
    assert_eq!(editor.value("Values of value"), "-1 to 1");
    // The sensor has no range.
    editor.select("accel_map");
    assert!(!editor.has("Values of in"));
}

/// A reader of single samples hides no warning, and has the mark in its text.
#[test]
fn the_marks_of_a_module_show_in_the_fields() {
    const MODULES: &str = "catalog/modules/m.nfmod";
    let mut files = files();
    let graph = GRAPH.replace("arg loop=fast;", "arg loop=slow;");
    files.insert(TOP.to_owned(), canonical(TOP, &graph));
    let modules = String::from_utf8(files[MODULES].clone()).expect("file is UTF-8");
    let modules = modules
        .replace(
            "kind=link type=float quantity=\"x\" {",
            "kind=link type=float quantity=\"x\" downsample=#true {",
        )
        .replacen("dir=out {", "dir=out rate=8000 {", 1);
    files.insert(MODULES.to_owned(), modules.into_bytes());
    let place = Place::with(&files);
    let mut editor = open(&place);
    editor.select("clock");
    assert!(editor.has("schedule, out, 8000 Hz"));
    editor.select("view");
    assert!(editor.has("float, x, downsample"));
    assert_eq!(
        editor.value("Rate transition"),
        "from fast at 8000 Hz to slow at 100 Hz"
    );
    editor.select("part");
    assert!(!editor.has("Rate transition"));
}

/// The inport of an instance hides a reader at a lower rate.
#[test]
fn an_input_of_an_instance_shows_the_rate_transition_inside() {
    const INSIDE: &str = "part/keep.in: from fast at 1000 Hz to slow at 100 Hz";
    let mut files = files();
    let graph = GRAPH.replace("arg loop=fast;", "arg loop=slow;");
    files.insert(TOP.to_owned(), canonical(TOP, &graph));
    let place = Place::with(&files);
    let mut editor = open(&place);
    editor.select("part");
    assert_eq!(editor.value("Rate transition"), INSIDE);
    // The last part of the wire is level.
    editor.click_at(editor.center("part: in") - vec2(12.0, 0.0));
    assert_eq!(editor.value("Target"), "part.in");
    assert_eq!(editor.value("Rate transition"), INSIDE);
    assert!(!editor.has("Transfer"));

    let place = self::place();
    let mut editor = open(&place);
    editor.select("part");
    assert!(!editor.has("Rate transition"));
}

#[test]
fn several_items_show_what_is_common() {
    let place = place();
    let mut editor = open(&place);
    editor.select("time");
    let other = editor.center("scaled");
    editor.pointer(other);
    editor.button(other, true, Modifiers::SHIFT);
    editor.button(other, false, Modifiers::SHIFT);
    editor.settle();
    assert!(editor.has("2 items selected") && editor.has("2 blocks"));
    assert_eq!(editor.value("Common s"), "fast");
    assert!(!editor.has("Common Module"));
}

#[test]
fn a_refused_value_stays_at_its_field_with_the_reason() {
    let place = place();
    let mut editor = open(&place);
    editor.select("const");
    for (field, text, reason) in [
        (
            "Argument count",
            "2.5",
            "[type error]: Expected int for count, found 2.5",
        ),
        (
            "Argument count",
            "0",
            "[range error]: Invalid value 0 of count, range 1 to 10",
        ),
        (
            "Argument real",
            "x",
            "[type error]: Expected float for real, found x",
        ),
        ("Name", "time", "Duplicate"),
        ("Name", "1 x", "[edit error]: Invalid name"),
    ] {
        refused(&mut editor, reason, |editor| editor.enter(field, text));
        assert_eq!(editor.value(field), text);
    }
    // The text is taken up again, and Escape gives the present one back.
    editor.push("Name");
    editor.key(Modifiers::NONE, Key::Escape);
    assert_eq!(editor.value("Name"), "const");
    assert!(!editor.has_part("[edit error]: Invalid name"));
    editor.click_at(empty(&editor));
    editor.push("Param level");
    for (field, text, reason) in [
        (
            "Range",
            "1",
            "[type error]: Expected <min> to <max> for range, found 1",
        ),
        (
            "Range",
            "5 to 1",
            "[range error]: Invalid range 5 to 1, min above max",
        ),
        ("Quantity", "1/", "[quantity error]: Invalid quantity 1/"),
        (
            "Default",
            "12",
            "[range error]: Invalid value 12 of level, range 0 to 10",
        ),
    ] {
        refused(&mut editor, reason, |editor| {
            editor.enter(&format!("{field} of param level"), text);
        });
    }
    editor.push("Schedule fast");
    refused(
        &mut editor,
        "[range error]: Invalid value 8 of priority, range 0 to 7",
        |editor| {
            editor.enter("Priority of schedule fast", "8");
        },
    );
    assert_eq!(place.read(TOP).into_bytes(), canonical(TOP, GRAPH));
}

#[test]
fn a_refused_text_that_another_change_drives_away_leaves_a_message() {
    let place = place();
    let mut editor = open(&place);
    editor.select("const");
    editor.enter("Name", "1 x");
    assert!(!editor.has_part("Not applied"));
    editor.enter("Argument real", "0.5");
    assert!(editor.has_part("Not applied: Rename const"));
    assert_eq!(editor.value("Name"), "const");
}

/// Returns a place of the canvas without an item.
fn empty(editor: &Editor) -> Pos2 {
    editor.center("clock") + vec2(0.0, -60.0)
}

#[test]
fn an_entry_is_one_step_and_ends_in_many_ways() {
    type End = fn(&mut Editor);
    let ends: [End; 5] = [
        |editor| editor.key(Modifiers::NONE, Key::Enter),
        |editor| editor.key(Modifiers::NONE, Key::Tab),
        // The selection changes with the click that ends the entry.
        |editor| editor.click_at(editor.center("view")),
        |editor| editor.click_at(empty(editor)),
        // The panel goes away.
        |editor| {
            editor.open_panel_menu();
            editor.press("Panel Inspector");
        },
    ];
    for end in ends {
        check(
            |editor| {
                editor.select("const");
                editor.type_into("Argument count", "5");
                editor
                    .harness
                    .event(eframe::egui::Event::Text("0".to_owned()));
                editor.steps(2);
                editor.key(Modifiers::NONE, Key::Backspace);
                // Nothing is in the history before the end.
                assert!(!editor.is_enabled("Undo"));
                end(editor);
                editor.settle();
            },
            &["-arg count=3", "+arg count=5"],
        );
    }
    let place = place();
    let mut editor = open(&place);
    editor.select("const");
    editor.type_into("Argument count", "5");
    editor.key(Modifiers::NONE, Key::Escape);
    assert_eq!(editor.value("Argument count"), "3");
    assert!(!editor.is_enabled("Undo"));
    // The same text is no change.
    editor.enter("Argument count", "3");
    assert!(!editor.is_enabled("Undo"));
}

#[test]
fn a_save_and_a_close_take_the_entry_first() {
    let place = place();
    let mut editor = open(&place);
    editor.select("const");
    editor.type_into("Argument count", "5");
    editor.save();
    assert!(place.read(TOP).contains("arg count=5"));
    assert!(!editor.has_part("Unsaved changes"));
    editor.type_into("Argument count", "6");
    editor.close();
    assert!(editor.has("Discard"));
    // The other one is in the toolbar, behind the dialog.
    let buttons = editor
        .harness
        .get_all_by_role_and_label(Role::Button, "Save");
    buttons.last().expect("dialog has the button").click();
    editor.steps(3);
    assert!(place.read(TOP).contains("arg count=6"));
    // A refused text stops both, and is not lost without a word.
    let mut editor = open(&place);
    editor.select("const");
    editor.enter("Argument real", "0.5");
    let before = place.read(TOP);
    for action in [Editor::save, Editor::close] {
        editor.type_into("Argument count", "99");
        action(&mut editor);
        assert!(editor.has_part("[range error]: Invalid value 99 of count"));
        assert!(!editor.has("Discard"));
        assert_eq!(place.read(TOP), before);
    }
}

/// The press that ends an entry begins the next action already.
#[test]
fn a_press_ends_an_entry_and_begins_an_action() {
    let place = place();
    let mut editor = open(&place);
    editor.select("const");
    editor.type_into("Argument count", "5");
    editor.drag("view", vec2(0.0, 40.0));
    editor.save();
    let text = place.read(TOP);
    assert!(text.contains("arg count=5"));
    assert!(!text.contains("at 400 200"), "{text}");
    // A button beside the field.
    editor.click_at(empty(&editor));
    editor.type_into("Description", "Other.");
    editor.push("Remove param number");
    editor.save();
    let text = place.read(TOP);
    assert!(text.contains("doc \"Other.\"") && !text.contains("param number"));
    assert!(!editor.has_part("error]: "));
    // The button of the bar takes the entry back that its press has ended.
    editor.type_into("Description", "Third.");
    editor.click("Undo");
    assert_eq!(editor.value("Description"), "Other.");
}

const COUNT: &str =
    r#"[{"op": "set_arg", "in": "top.nfgraph", "block": "const", "arg": "count", "value": 9}]"#;
const MOVE: &str =
    r#"[{"op": "move_block", "in": "top.nfgraph", "name": "view", "at": [400, 260]}]"#;
const RENAME: &str =
    r#"[{"op": "rename_block", "in": "top.nfgraph", "name": "const", "to": "fixed"}]"#;
/// Gives the name of the block to another one.
const SWAP: &str = r#"[{"op": "rename_block", "in": "top.nfgraph", "name": "const", "to": "fixed"},
    {"op": "add_block", "in": "top.nfgraph", "name": "const", "module": "every", "at": [200, 400],
     "arg": {"count": 1}}]"#;
const REMOVE: &str = r#"[{"op": "remove_block", "in": "top.nfgraph", "name": "const"}]"#;

/// Changes the graph while the user is in the middle of an entry or a choice, and
/// checks that the end of it changes nothing.
#[track_caller]
fn interrupted(other: &str, begin: impl Fn(&mut Editor), end: impl Fn(&mut Editor)) -> Editor {
    let expected = {
        let place = place();
        let mut editor = open(&place);
        editor.apply(other);
        editor.save();
        place.read(TOP)
    };
    let place = place();
    let mut editor = open(&place);
    begin(&mut editor);
    editor.apply(other);
    end(&mut editor);
    editor.settle();
    editor.save();
    assert_eq!(place.read(TOP), expected);
    editor
}

#[test]
fn an_entry_in_an_outdated_view_changes_nothing() {
    let conflict = "[conflict error]: Changed file top.nfgraph";
    let begin = |editor: &mut Editor| {
        editor.select("const");
        editor.type_into("Argument count", "5");
    };
    let enter = |editor: &mut Editor| editor.key(Modifiers::NONE, Key::Enter);
    // The item is still there: the reason is at the field, and the text stays.
    for other in [COUNT, MOVE, SWAP] {
        let editor = interrupted(other, begin, enter);
        assert!(editor.has_part(conflict));
        assert!(!editor.has_part("Not applied"));
        assert_eq!(editor.value("Argument count"), "5");
    }
    // The item is gone: a message names the change that is lost.
    for other in [RENAME, REMOVE] {
        let editor = interrupted(other, begin, |_| {});
        assert!(editor.has_part(conflict), "{other}");
        assert!(editor.has_part("Not applied: Set count of const"));
        assert!(!editor.has("Argument count"));
    }
    // The end of the entry leads to another item.
    let editor = interrupted(COUNT, begin, |editor| editor.select("view"));
    assert!(editor.has_part("Not applied: Set count of const"));
}

/// A second try is for the state that the user sees by then.
#[test]
fn a_refused_entry_can_be_repeated() {
    let place = place();
    let mut editor = open(&place);
    editor.select("const");
    editor.type_into("Argument count", "5");
    editor.apply(MOVE);
    // A key that is held down is no second try.
    editor.harness.key_down(Key::Enter);
    editor.steps(2);
    assert!(editor.has_part("[conflict error]"));
    editor.harness.key_down(Key::Enter);
    editor.steps(2);
    editor.harness.key_up(Key::Enter);
    editor.settle();
    assert!(editor.has_part("[conflict error]"));
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    assert!(!editor.has_part("[conflict error]"));
    editor.save();
    let text = place.read(TOP);
    assert!(text.contains("arg count=5") && text.contains("at 400 260"));
}

/// The keys after a refused `Enter` belong to the field, not to the selected block.
#[test]
fn a_refused_text_keeps_the_focus() {
    for (field, text, reason) in [
        // The project refuses the first one, the field the second one.
        (
            "Name",
            "time",
            "[edit error]: Duplicate block time, used by block time",
        ),
        (
            "Argument count",
            "2.5",
            "[type error]: Expected int for count, found 2.5",
        ),
    ] {
        let place = place();
        let mut editor = open(&place);
        editor.select("const");
        editor.type_into(field, text);
        // Both keys can come before the next frame.
        editor.harness.key_press(Key::Enter);
        editor.harness.step();
        editor.harness.key_press(Key::Backspace);
        editor.steps(1);
        assert_eq!(editor.value(field), text[..text.len() - 1], "{field}");
        assert!(editor.has("const"));
        editor
            .harness
            .event(eframe::egui::Event::Text("x".to_owned()));
        editor.steps(2);
        editor.key(Modifiers::NONE, Key::Delete);
        assert_eq!(editor.value(field), format!("{}x", &text[..text.len() - 1]));
        assert!(!editor.has_part(reason));
        editor.write(text);
        editor.key(Modifiers::NONE, Key::Enter);
        editor.settle();
        // The reason names no command, since the user knows of none.
        assert!(editor.has(reason), "{field}");
        assert_eq!(editor.value(field), text);
        assert!(!editor.is_enabled("Undo"));

        // Another selection ends the entry, and the focus stays with the graph.
        editor.write("1 y");
        editor.select("view");
        assert!(editor.has_part("Not applied: "));
        editor.key(Modifiers::NONE, Key::Delete);
        editor.settle();
        assert!(editor.has("const") && !editor.has("view"));
    }
}

#[test]
fn a_text_after_a_refused_one_goes_to_its_own_item() {
    let place = place();
    let mut editor = open(&place);
    editor.select("const");
    editor.type_into("Name", "time");
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    editor
        .harness
        .event(eframe::egui::Event::Text("r".to_owned()));
    editor.steps(2);
    editor.select("view");
    assert!(editor.has("timer") && editor.has("view") && !editor.has("const"));
    assert_eq!(editor.value("Name"), "view");
}

#[test]
fn a_note_that_takes_the_place_of_another_keeps_its_text() {
    let place = place();
    let mut editor = open(&place);
    editor
        .apply(r#"[{"op": "add_note", "in": "top.nfgraph", "text": "Second", "at": [600, 100]}]"#);
    editor.settle();
    editor.select("Words");
    editor.type_into("Text of note", "Mine");
    editor.apply(r#"[{"op": "remove_note", "in": "top.nfgraph", "note": 0, "expect": "Words"}]"#);
    editor.settle();
    assert!(editor.has_part("Not applied: Edit note"));
    editor.save();
    let text = place.read(TOP);
    assert!(text.contains("note \"Second\"") && !text.contains("Mine"));
}

#[test]
fn a_list_and_a_button_belong_to_the_view_that_they_were_used_in() {
    let conflict = "[conflict error]: Changed file top.nfgraph";
    let begin = |editor: &mut Editor| {
        editor.select("scaled");
        editor.push("Input k");
    };
    let editor = interrupted(COUNT, begin, |editor| editor.press("param rate"));
    assert!(editor.has_part(conflict));
    let press = |editor: &mut Editor| {
        editor.reveal("Remove param number");
        let position = editor.center("Remove param number");
        editor.pointer(position);
        editor.button(position, true, Modifiers::NONE);
    };
    let release = |editor: &mut Editor| {
        let position = editor.center("Remove param number");
        editor.button(position, false, Modifiers::NONE);
    };
    let editor = interrupted(COUNT, press, release);
    assert!(editor.has_part(conflict));
}

/// The value of a param depends on the variables files, not on the drawing.
#[test]
fn a_value_is_refused_when_its_file_has_changed() {
    let place = place();
    let mut editor = open(&place);
    editor.push("Param level");
    editor.type_into("Value of level", "4.0");
    editor.apply(r#"[{"op": "set_value", "in": "b.nfvars", "name": "level", "value": 7.0}]"#);
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    assert!(editor.has_part("[conflict error]: Changed file b.nfvars"));
    editor.save();
    assert!(place.read(VALUES).contains("value level 7.0"));
}

/// Two tabs can show one graph with different selections.
#[test]
fn an_entry_ends_with_its_tab() {
    let place = place();
    let mut editor = open(&place);
    editor.select("part");
    editor.type_into("Description", "Mine.");
    open_part(&mut editor);
    assert_eq!(editor.value("Description"), "");
    editor.save();
    assert!(place.read(TOP).contains("doc \"Mine.\""));
    assert!(!place.read("part.nfgraph").contains("Mine."));
}

#[test]
fn a_read_only_graph_has_no_fields() {
    let place = Place::new();
    let mut editor = place.open();
    editor.double_click("lp");
    let roles = |editor: &Editor| {
        let nodes = editor.harness.query_all_by_label_contains(" ");
        nodes.count()
    };
    assert!(roles(&editor) > 0);
    editor.push("Param gain");
    assert_eq!(editor.value("Default of param gain"), "10.0");
    assert!(!editor.has("Add outport"));
    for button in ["Add param", "Remove param gain", "Add note"] {
        assert!(!editor.is_enabled(button), "{button}");
    }
    editor.reveal("Default of param gain");
    editor.click("Default of param gain");
    editor.write("5.0");
    editor.key(Modifiers::NONE, Key::Tab);
    editor.settle();
    assert!(!editor.is_enabled("Undo"));
    assert_eq!(editor.value("Default of param gain"), "10.0");
}

/// The press on the button that reloads a file ends the entry, so the reload is not
/// free of loss any more and asks.
#[test]
fn an_entry_comes_before_a_reload() {
    let place = place();
    let mut editor = open(&place);
    editor.select("const");
    editor.type_into("Argument count", "5");
    place.edit("part.nfgraph", "schedule loop", "schedule {loop");
    editor.signal();
    editor.click("Reload");
    editor.settle();
    assert!(editor.has("Decide later"));
    editor.press("Reload");
    editor.settle();
    // The new file has an error, and the graph shows the last state without one.
    assert!(editor.has_part("Read-only"));
    assert_eq!(editor.value("Argument count"), "5");
    editor.select("Words");
    assert_eq!(editor.value("Text of note"), "Words");
    editor.type_into("Text of note", "Other");
    editor.key(Modifiers::NONE, Key::Tab);
    assert_eq!(editor.value("Text of note"), "Words");
}

/// A change by others is not taken for seen because the user types on.
#[test]
fn typing_on_does_not_accept_a_change_by_others() {
    let place = place();
    let mut editor = open(&place);
    editor.select("const");
    editor.type_into("Argument count", "4");
    editor.apply(
        r#"[{"op": "set_arg", "in": "top.nfgraph", "block": "const", "arg": "count", "value": 7}]"#,
    );
    editor.key(Modifiers::NONE, Key::Backspace);
    let text = eframe::egui::Event::Text("5".to_owned());
    editor.harness.event(text);
    editor.steps(2);
    editor.key(Modifiers::NONE, Key::Tab);
    editor.settle();
    assert!(editor.has_part("[conflict error]: Changed file top.nfgraph"));
    editor.save();
    assert!(place.read(TOP).contains("arg count=7"));
}

/// Both parts of a click can arrive in the frame that ends an entry.
#[test]
fn an_entry_and_a_click_in_one_frame_both_apply() {
    let place = place();
    let mut editor = open(&place);
    editor.push("Param level");
    editor.type_into("Default of param level", "3.0");
    let pos = editor.center("Remove param number");
    editor.pointer(pos);
    for pressed in [true, false] {
        let event = eframe::egui::Event::PointerButton {
            pos,
            button: eframe::egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        editor.harness.input_mut().events.push(event);
    }
    editor.harness.step();
    editor.settle();
    assert!(!editor.has_part("[conflict error]"));
    editor.save();
    let text = place.read(TOP);
    assert!(text.contains("default=3.0") && !text.contains("param number"));
}

/// A press on a button ends the entry of a field, and the refusal moves no widget. The click
/// stays with the button that was pressed.
#[test]
fn a_press_on_a_button_never_reaches_another() {
    for (button, order) in [
        ("Move down param number", "level state number rate"),
        ("Move up param state", "level state number rate"),
        ("Move down param state", "level number rate state"),
        ("Remove param rate", "level number state"),
        ("Add param", "level number state rate param"),
    ] {
        let place = place();
        let mut editor = open(&place);
        editor.push("Param level");
        editor.type_into("Default of param level", "99");
        let position = editor.center(button);
        editor.pointer(position);
        editor.button(position, true, Modifiers::NONE);
        editor.steps(3);
        assert_eq!(editor.center(button), position);
        editor.button(position, false, Modifiers::NONE);
        editor.settle();
        assert!(editor.has_part("Not applied: Set default of level"));
        editor.save();
        let text = place.read(TOP);
        let params = text.lines().filter_map(|line| line.strip_prefix("param "));
        let params = params.filter_map(|line| line.split(' ').next());
        assert_eq!(params.collect::<Vec<_>>().join(" "), order, "{button}");
    }
}

/// The names of the widgets are unique, so that a program and a screen reader can
/// tell them apart.
#[test]
fn the_names_of_the_fields_are_unique() {
    use egui_kittest::kittest::NodeT;
    let place = place();
    let mut editor = open(&place);
    for header in [
        "Schedule fast",
        "Schedule slow",
        "Param level",
        "Param state",
    ] {
        editor.reveal(header);
        editor.push(header);
    }
    for item in ["", "const", "part", "scaled", "port", "Words"] {
        if !item.is_empty() {
            editor.select(item);
        }
        let mut names = BTreeSet::new();
        for role in [Role::TextInput, Role::MultilineTextInput, Role::ComboBox] {
            for node in editor.harness.query_all_by_role(role) {
                let name = node.accesskit_node().label().unwrap_or_default();
                assert!(!name.is_empty(), "{item}");
                assert!(names.insert(name.clone()), "{item}: {name}");
            }
        }
        assert!(!names.is_empty());
    }
}

/// The canvas shows no label at a wire without a unit.
#[test]
fn a_wire_tells_its_quantity_under_the_pointer_and_in_the_inspector() {
    let mut files = files();
    let text = GRAPH.to_owned()
        + r#"block pulse module=every { at 0 300; arg count=3; }
block chained module=every { at 200 300; arg count=3; input on from="pulse.high"; }
block ratio module=sum { at 0 400; arg s=slow; input a param=level; }
block last module=show { at 200 400; arg s=slow; input in from="ratio.out"; }
"#;
    files.insert(TOP.to_owned(), canonical(TOP, &text));
    // The compiler visits no graph without an instance.
    let project = String::from_utf8(files[flat::NAME].clone()).expect("file is UTF-8");
    let project = project.replace(
        "graph part \"part.nfgraph\"",
        "graph part \"part.nfgraph\"\ngraph spare \"spare.nfgraph\"",
    );
    files.insert(flat::NAME.to_owned(), project.into_bytes());
    files.insert("spare.nfgraph".to_owned(), canonical("spare.nfgraph", PART));
    let place = Place::with(&files);
    let mut editor = open(&place);
    let check = |editor: &mut Editor, [from, to]: [&str; 2], tooltip: &str, quantity: &str| {
        let (start, end) = (editor.center(from), editor.center(to));
        let middle = start + (end - start) * 0.5;
        editor.pointer(middle);
        editor.wait(1.0);
        assert!(editor.has(tooltip), "{tooltip}");
        editor.click_at(middle);
        assert_eq!(editor.value("Quantity"), quantity);
    };
    let ends = ["scaled: out", "view: in"];
    check(&mut editor, ends, "quantity time", "time (s)");
    check(&mut editor, ["ratio: out", "last: in"], "quantity 1", "1");
    let (ends, none) = (["pulse: high", "chained: on"], "none, bool");
    check(&mut editor, ends, "quantity none, bool", none);
    editor.click("Project");
    editor.click("Graph spare");
    editor.settle();
    let ends = ["in: in", "keep: in"];
    check(&mut editor, ends, "quantity unknown", "unknown");
}

#[test]
fn an_input_for_a_permit_offers_no_param() {
    let part = r#"schedule run
inport permit { at 0 0; }
block m module=motor { at 0 0; arg schedule=run; input armed from="permit"; }
"#;
    let top = r#"param go type=bool default=#true
block m module=motor { at 0 400; arg schedule=fast; input armed from="gate.out"; }
block inner graph=part { at 200 400; arg run=fast; input permit from="gate.out"; }
"#;
    let files = arming::project(&format!("{}{top}", arming::GATE), &[("part", part)]);
    let place = Place::with(&files);
    let mut editor = open(&place);
    for (block, input) in [("m", "Input armed"), ("inner", "Input permit")] {
        editor.select(block);
        editor.push(input);
        assert!(editor.has("wire gate.out") && editor.has("none"), "{block}");
        assert!(!editor.has("param go"), "{block}");
        editor.key(Modifiers::NONE, Key::Escape);
    }
    editor.select("gate");
    editor.push("Input arm");
    assert!(editor.has("param go"));
}

/// Returns the state of the box with a name; `None` without it.
fn ticked(editor: &Editor, value: &str) -> Option<Toggled> {
    use egui_kittest::kittest::NodeT;
    let name = format!("Show {value} in block");
    let node = editor.harness.query_by_label(&name)?;
    node.accesskit_node().toggled()
}

fn tick<'a>(item: &'a str, value: &'a str) -> impl FnOnce(&mut Editor) + 'a {
    move |editor| {
        editor.select(item);
        editor.push(&format!("Show {value} in block"));
    }
}

#[test]
fn a_box_shows_a_value_in_the_block() {
    check(tick("const", "real"), &["+show real"]);
    check(tick("scaled", "k"), &["+show k"]);
    check(tick("port", "port"), &["+show port"]);
    check(tick("part", "other"), &["+show other"]);
    let place = place();
    let mut editor = open(&place);
    editor.select("const");
    assert_eq!(ticked(&editor, "count"), Some(Toggled::False));
    // The order of the description, not the one of the clicks.
    for value in ["free", "count"] {
        editor.push(&format!("Show {value} in block"));
        assert_eq!(ticked(&editor, value), Some(Toggled::True));
    }
    editor.painted("count = 3");
    editor.painted("free = none");
    editor.save();
    assert!(place.read(TOP).contains("show count free"));
    editor.push("Show free in block");
    editor.push("Show count in block");
    editor.save();
    assert!(!place.read(TOP).contains("show count"));
}

/// A schedule has a mark of its own, and an input a value while it reads a param.
#[test]
fn values_that_a_block_cannot_show_have_no_box() {
    let place = place();
    let mut editor = open(&place);
    editor.select("scaled");
    assert_eq!(ticked(&editor, "k"), Some(Toggled::False));
    assert_eq!(ticked(&editor, "in"), None);
    assert_eq!(ticked(&editor, "s"), None);
    editor.pick("Input k", "none");
    assert_eq!(ticked(&editor, "k"), None);
    editor.select("const");
    assert_eq!(ticked(&editor, "on"), None);
    editor.select("part");
    assert_eq!(ticked(&editor, "loop"), None);
    assert_eq!(ticked(&editor, "in"), None);
}

/// The fields of a panel have one left edge, with a box and without.
#[test]
fn a_box_does_not_shift_a_field() {
    let place = place();
    let mut editor = open(&place);
    let left = |editor: &mut Editor, field: &str| {
        editor.reveal(field);
        editor.harness.get_by_label(field).rect().min.x
    };
    editor.select("scaled");
    let (with, without) = (left(&mut editor, "Input k"), left(&mut editor, "Input in"));
    assert_eq!(with, without);
    assert_eq!(left(&mut editor, "Argument s"), without);
    editor.push("Show k in block");
    assert_eq!(left(&mut editor, "Input k"), without);
}

#[test]
fn a_box_works_with_the_keyboard() {
    let place = place();
    let mut editor = open(&place);
    editor.select("const");
    editor.reveal("Show real in block");
    editor.harness.get_by_label("Show real in block").focus();
    editor.settle();
    editor.key(Modifiers::NONE, Key::Space);
    editor.settle();
    assert_eq!(ticked(&editor, "real"), Some(Toggled::True));
    editor.key(Modifiers::NONE, Key::Space);
    editor.settle();
    assert_eq!(ticked(&editor, "real"), Some(Toggled::False));
    // The next stop is the field of the argument.
    editor.key(Modifiers::NONE, Key::Tab);
    editor.settle();
    assert!(editor.harness.get_by_label("Argument real").is_focused());
}

#[test]
fn a_box_sets_all_selected_blocks_in_one_step() {
    let place = place();
    let mut editor = open(&place);
    editor.apply(
        r#"[{"op": "add_block", "in": "top.nfgraph", "name": "twin", "module": "every", "at": [0, 300], "arg": {"count": 4}},
            {"op": "set_shown", "in": "top.nfgraph", "block": "twin", "name": "count", "shown": true}]"#,
    );
    editor.settle();
    editor.save();
    let before = place.read(TOP);
    editor.select_all(&["const", "twin", "scaled"]);
    assert!(editor.has("3 blocks"));
    assert_eq!(ticked(&editor, "count"), Some(Toggled::Mixed));
    assert_eq!(ticked(&editor, "real"), Some(Toggled::False));
    // Only one of the blocks has it.
    assert_eq!(ticked(&editor, "k"), Some(Toggled::False));
    assert_eq!(ticked(&editor, "s"), None);
    editor.push("Show count in block");
    assert_eq!(ticked(&editor, "count"), Some(Toggled::True));
    editor.save();
    assert_eq!(changes(&before, &place.read(TOP)), ["+show count"]);
    editor.undo();
    editor.save();
    assert_eq!(place.read(TOP), before);
    editor.push("Show real in block");
    editor.save();
    let found = changes(&before, &place.read(TOP));
    assert_eq!(found, ["-show count", "+show real", "+show real count"]);
    editor.push("Show real in block");
    editor.push("Show k in block");
    editor.save();
    assert_eq!(changes(&before, &place.read(TOP)), ["+show k"]);
}

#[test]
fn a_box_belongs_to_the_view_that_it_was_pressed_in() {
    let press = |editor: &mut Editor| {
        editor.select("const");
        editor.reveal("Show real in block");
        let position = editor.center("Show real in block");
        editor.pointer(position);
        editor.button(position, true, Modifiers::NONE);
    };
    let release = |editor: &mut Editor| {
        let position = editor.center("Show real in block");
        editor.button(position, false, Modifiers::NONE);
    };
    let editor = interrupted(COUNT, press, release);
    assert!(editor.has_part("[conflict error]: Changed file top.nfgraph"));
    assert_eq!(ticked(&editor, "real"), Some(Toggled::False));
}

#[test]
fn an_unknown_shown_name_can_be_removed() {
    let mut files = files();
    let top = String::from_utf8(files[TOP].clone()).expect("file is UTF-8");
    assert!(top.contains("arg count=3"));
    let top = top.replace("arg count=3", "arg count=3\n    show count gone");
    files.insert(TOP.to_owned(), top.into_bytes());
    let place = Place::with(&files);
    let mut editor = open(&place);
    editor.select("const");
    assert_eq!(editor.value("Shown value gone"), "Not known");
    editor.push("Remove shown value gone");
    assert!(!editor.has("Shown value gone"));
    editor.save();
    assert!(place.read(TOP).contains("show count\n"));
}

/// A graph that the user entered from the top graph has the values of the instance, and
/// one from the list of graphs those that all instances have.
#[test]
fn a_graph_shows_the_values_of_its_instance() {
    let mut files = files();
    for (path, from, to) in [
        (
            "part.nfgraph",
            "    input k param=gain\n",
            "    show k\n    input k param=gain\n",
        ),
        (
            TOP,
            "block port module=send {",
            "block more graph=part {\n    at 400 300\n    arg loop=fast\n    input in from=\"time.t\"\n}\nblock port module=send {",
        ),
    ] {
        let text = String::from_utf8(files[path].clone()).expect("file is UTF-8");
        assert_eq!(text.matches(from).count(), 1, "{from}: {text}");
        files.insert(path.to_owned(), text.replace(from, to).into_bytes());
    }
    let place = Place::with(&files);
    let mut editor = open(&place);
    editor.apply(r#"[{"op": "set_value", "in": "b.nfvars", "name": "part/gain", "value": 7.0}]"#);
    editor.settle();
    editor.double_click("part");
    editor.painted("k = gain = 7");
    editor.push("Graph above");
    editor.double_click("more");
    editor.painted("k = gain = 1.5");
    open_part(&mut editor);
    editor.painted("k = gain = several values");
}

#[test]
fn a_vector_has_its_size_in_every_text() {
    let nodes = [
        filters::COEF,
        &filters::TIME.replace("at 0 0", "at 0 400"),
        &filters::notch("n", "fast", "nc.coef").replace("at 0 0", "at 300 200"),
        &filters::notch("m", "slow", "nc.coef").replace("at 0 0", "at 300 500"),
    ]
    .concat();
    let place = Place::with(&filters::project(&nodes, &[]));
    let mut editor = open(&place);
    let (from, to) = (editor.center("nc: coef"), editor.center("n: coef"));
    editor.click_at(from + (to - from) * 0.5);
    assert_eq!(editor.value("Source"), "nc.coef");
    assert_eq!(editor.value("Type"), "float size 4");
    assert!(editor.value("Quantity").starts_with("notch_coef"));
    editor.pointer(from + (to - from) * 0.5);
    editor.wait(1.0);
    assert!(editor.has_part("quantity notch_coef, float size 4"));
    // The panel Problems has the reason of the other filter.
    assert!(
        editor.has_part("Invalid vector between schedules, m.coef on slow reads nc.coef on fast")
    );

    editor.select("n");
    editor.push("Input coef");
    assert!(!editor.has("param speed"));
}

#[test]
fn the_top_graph_has_a_table_of_the_recorders() {
    let files = recorders::project(recorders::BLOCKS, "", &[]);
    let place = Place::with(&files);
    let editor = place.start(Some(&place.path(flat::NAME)));
    for cell in [
        "Recorders",
        "Bridges",
        "quick",
        "250 Hz",
        "3.0 kB/s",
        "slow_rec",
        "1.2 kB/s",
        "41 s",
        "All",
        "4.2 kB/s",
    ] {
        assert!(
            editor.harness.query_all_by_label(cell).next().is_some(),
            "{cell}"
        );
    }
    // Both the recorder and the sum.
    assert_eq!(editor.harness.query_all_by_label("16 s").count(), 2);

    // A value less, and a schedule without a rate.
    let blocks = recorders::BLOCKS.replace("recorder=slow_rec", "recorder=none");
    let more = "schedule ext priority=3
block e_rec module=recorder { at 0 0; arg schedule=ext; }
block c_t module=rec_f { at 0 0; arg recorder=e_rec; input value from=\"time.t\"; }
";
    let place = Place::with(&recorders::project(&format!("{blocks}{more}"), "", &[]));
    let editor = place.start(Some(&place.path(flat::NAME)));
    for cell in ["never records", "not known", "at least 3.0 kB/s"] {
        assert!(
            editor.harness.query_all_by_label(cell).next().is_some(),
            "{cell}"
        );
    }

    let place = Place::with(&recorders::project("", "", &[]));
    let editor = place.start(Some(&place.path(flat::NAME)));
    assert!(
        editor
            .harness
            .query_all_by_label("Recorders")
            .next()
            .is_none()
    );
}
