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

//! Edits of an AI client while the user is in the middle of an action, in the editor
//! without a display.
//!
//! An action that began before the edit either ends without an effect or says so. It never
//! reaches another item than the one that the user saw.

mod support;

#[path = "support/ai.rs"]
mod ai;

use eframe::egui::accesskit::Role;
use eframe::egui::{Event, Key, Modifiers, Pos2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use support::common::{arming, flat, projects};
use support::{Editor, Place, TOP};

use ai::client::Client;

const PROJECT: &str = "servo-wave.nfproj";
const HARDWARE: &str = "servo-wave.nfhw";
const VALUES: &str = "variables.nfvars";

/// Items before those that the user works on, so that an edit moves all of them.
const FIRST: &str = "param aa type=int quantity=\"1\" default=1
param level type=float quantity=\"1\" default=2.0
param limit type=float quantity=\"1\" default=3.0
label aa { at 40 420; }
label speed from=\"gen.out\" { at 200 500; tag t1 { at 300 240; }; }
note \"First\" { at 40 500; }
note \"Words\" { at 340 420; }
note \"Third\" { at 200 420; }
";

/// Edit of each file, which takes the first item of each list away.
const EDIT: &str = r#"[
    {"op": "move_block", "in": "system.nfgraph", "name": "decim", "at": [40, 360]},
    {"op": "remove_param", "in": "system.nfgraph", "name": "aa"},
    {"op": "remove_label", "in": "system.nfgraph", "name": "aa"},
    {"op": "remove_note", "in": "system.nfgraph", "note": 0, "expect": "First"},
    {"op": "remove_peripheral", "name": "aa"},
    {"op": "set_value", "name": "gen/amp", "value": 0.125},
    {"op": "set_block_stage", "blocks": ["servo_2"], "stage": "wave"}
]"#;
/// Files of the edit. The value depends on the graph of the library.
const FILES: [&str; 5] = [
    TOP,
    HARDWARE,
    VALUES,
    PROJECT,
    "lib/nf-wave/sine_gen.nfgraph",
];

/// What the window tells about an action that it does not carry out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    /// The error, at the place of the action or as a message.
    Conflict,
    /// The dialog says that the project has changed, and its choices are off.
    Question,
    /// A drag ends, which the user sees.
    Nothing,
}

/// Action of the user in two parts.
struct Case<'a> {
    name: &'a str,
    told: Told,
    begin: &'a dyn Fn(&mut Editor),
    end: &'a dyn Fn(&mut Editor),
}

/// Returns a project with more than one item of each kind.
fn place() -> Place {
    let mut files = projects::servo_wave();
    let schedule = "schedule pid priority=3\n";
    let more = format!("{schedule}\n{FIRST}");
    projects::edit(&mut files, TOP, schedule, &more);
    projects::edit(
        &mut files,
        TOP,
        "input value from=\"gen.out\"",
        "input value from=\"speed.t1\"",
    );
    let peripheral = "peripheral motion_cs";
    let more =
        format!("peripheral aa instance=tim4_ch1\nperipheral ab instance=tim4_ch2\n{peripheral}");
    projects::edit(&mut files, HARDWARE, peripheral, &more);
    let place = Place::with(&files);
    ai::allow(&place, PROJECT);
    place
}

/// Lets the client edit between the two parts of each action, and then together with the
/// second one. The edit is the only one that stays.
fn check(cases: &[Case<'_>]) {
    let place = place();
    let mut editor = place.start(Some(&place.path(PROJECT)));
    editor.harness.set_size(vec2(1500.0, 1300.0));
    editor.settle();
    assert!(!editor.is_enabled("Undo") && !editor.has_part("error]"));
    let client = ai::admit(&mut editor, "Edit");
    let mut wrong = Vec::new();
    for case in cases {
        for is_late in [false, true] {
            let found = meet(&mut editor, &client, case, is_late);
            if found != Ok(case.told) {
                wrong.push(format!("{}, late {is_late}: {found:?}", case.name));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn meet(
    editor: &mut Editor,
    client: &Client,
    case: &Case<'_>,
    is_late: bool,
) -> Result<Told, String> {
    println!("{}, late {is_late}", case.name);
    let arguments = ai::during(editor, || ai::batch(client, &FILES, EDIT));
    (case.begin)(editor);
    if is_late {
        ai::edit_with(editor, client, &arguments, |editor| (case.end)(editor));
    } else {
        ai::during(editor, || client.json("apply_commands", &arguments));
        editor.steps(2);
        (case.end)(editor);
    }
    editor.settle();
    let told = if editor.has_part("[conflict error]") {
        Told::Conflict
    } else if editor.has_part("The project has changed since this question.") {
        Told::Question
    } else {
        Told::Nothing
    };
    // Back to the state before.
    for _ in 0..2 {
        editor.key(Modifiers::NONE, Key::Escape);
    }
    while editor
        .harness
        .query_all_by_label("Dismiss")
        .next()
        .is_some()
    {
        let buttons = editor.harness.query_all_by_label("Dismiss");
        buttons.last().expect("message is there").click();
        editor.steps(3);
    }
    editor.settle();
    let mut steps = 0;
    while editor.is_enabled("Undo") {
        editor.press("Undo");
        editor.settle();
        steps += 1;
    }
    assert!(!editor.has_part("Unsaved changes"));
    // Nothing is selected, and the inspector shows the graph.
    let place = free(editor);
    editor.click_at(place);
    if steps == 1 {
        Ok(told)
    } else {
        Err(format!("{steps} steps, {told:?}"))
    }
}

fn enter(editor: &mut Editor) {
    editor.key(Modifiers::NONE, Key::Enter);
}

/// Presses the button of the pointer on a widget.
fn hold(editor: &mut Editor, name: &str) {
    editor.reveal(name);
    let position = editor.center(name);
    editor.pointer(position);
    editor.button(position, true, Modifiers::NONE);
}

/// Presses the button of the pointer on an entry of the menu of the window.
fn hold_entry(editor: &mut Editor, name: &str) {
    editor.click("Menu");
    let entries = editor.harness.query_all_by_label(name);
    // The button bar has a button with the same name, which the menu can cover.
    let places = entries.map(|entry| entry.rect());
    let entry = places.max_by(|a, b| a.width().total_cmp(&b.width()));
    let position = entry.expect("menu has the entry").center();
    editor.pointer(position);
    editor.button(position, true, Modifiers::NONE);
}

/// Presses a key with Ctrl in a single frame.
fn strike(editor: &mut Editor, key: Key) {
    let key = Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    editor.harness.input_mut().events.push(key);
    editor.steps(1);
}

/// Releases the button of the pointer where it is.
fn let_go(editor: &mut Editor) {
    let position = editor.harness.ctx.input(|input| input.pointer.latest_pos());
    let position = position.expect("pointer is in the window");
    editor.button(position, false, Modifiers::NONE);
}

fn flag(editor: &Editor, name: &str) -> Pos2 {
    let found = editor.harness.query_all_by_label(name);
    let places = found.map(|node| node.rect().center());
    // The tag is above it.
    let label = places.max_by(|a, b| a.y.total_cmp(&b.y));
    label.expect("label is in the graph")
}

fn free(editor: &Editor) -> Pos2 {
    editor.center("servo_1") + vec2(0.0, 70.0)
}

/// Clicks a button of an open menu or dialog, which is above the panels.
fn click_last(editor: &mut Editor, name: &str) {
    let buttons = editor
        .harness
        .query_all_by_role_and_label(Role::Button, name);
    let Some(button) = buttons.last() else {
        let buttons = editor.harness.query_all_by_role(Role::Button);
        let names: Vec<_> = buttons
            .filter_map(|button| button.accesskit_node().label())
            .collect();
        panic!("no button {name} among {names:?}");
    };
    button.click();
    editor.steps(3);
}

/// Clicks a button that an edit can have taken away or switched off.
fn click_if_there(editor: &mut Editor, name: &str) {
    let button = editor
        .harness
        .query_all_by_role_and_label(Role::Button, name)
        .last();
    if let Some(button) = button {
        button.click_accesskit();
    }
    editor.steps(3);
}

#[test]
fn drags() {
    let grab = |editor: &mut Editor, name: &str| {
        let start = editor.center(name);
        editor.grab_at(start, start + vec2(50.0, 40.0));
    };
    let case = |name, begin| Case {
        name,
        told: Told::Nothing,
        begin,
        end: &|editor: &mut Editor| {
            let_go(editor);
        },
    };
    check(&[
        case("block", &|editor| grab(editor, "servo_1")),
        case("note", &|editor| grab(editor, "Words")),
        case("label", &|editor| {
            let start = flag(editor, "speed");
            editor.grab_at(start, start + vec2(30.0, -40.0));
        }),
        case("several items", &|editor| {
            editor.select_all(&["servo_1", "Words"]);
            grab(editor, "servo_1");
        }),
        case("size", &|editor| {
            editor.select("servo_1");
            let corner = editor.harness.get_by_label("servo_1").rect().max;
            editor.grab_at(corner, corner + vec2(40.0, 30.0));
        }),
        case("wire", &|editor| {
            editor.grab_at(editor.center("gen: out"), editor.center("servo_2: value"));
        }),
        case("end of a wire", &|editor| {
            editor.grab_at(editor.center("servo_2: value"), free(editor));
        }),
    ]);
}

#[test]
fn additions_of_the_catalog() {
    let search = |editor: &mut Editor| {
        editor.choose(free(editor), "Add block from catalog");
        editor.steps(5);
        editor.click("Search catalog");
        editor.write("mul_f");
    };
    check(&[Case {
        name: "drag from the catalog",
        told: Told::Conflict,
        begin: &|editor| {
            search(editor);
            editor.grab_at(editor.center("Block mul_f"), free(editor));
        },
        end: &|editor| let_go(editor),
    }]);
}

#[test]
fn menus_and_names_in_the_graph() {
    let menu = |name: &'static str, item: &'static str, entry: &'static str| {
        let begin = move |editor: &mut Editor| {
            let place = if item == "speed" {
                flag(editor, item)
            } else {
                editor.center(item)
            };
            editor.menu(place);
        };
        (name, begin, move |editor: &mut Editor| {
            click_last(editor, entry);
            // These lead to a field or a dialog, and the edit is over then.
            if ["Rename", "Create subsystem", "Add label"].contains(&entry) {
                editor.write("mine");
                enter(editor);
            }
        })
    };
    let menus = [
        menu("menu: delete", "servo_1", "Delete servo_1"),
        menu("menu: delete note", "Words", "Delete note"),
        menu("menu: duplicate", "servo_1", "Duplicate"),
        menu("menu: rename", "servo_1", "Rename"),
        menu("menu: subsystem", "accel_map", "Create subsystem"),
        menu("menu: delete label", "speed", "Delete label speed"),
        menu("menu: add label", "gen: out", "Add label"),
    ];
    let mut cases: Vec<Case<'_>> = menus
        .iter()
        .map(|(name, begin, end)| Case {
            name,
            told: if name.ends_with("delete label") {
                Told::Question
            } else {
                Told::Conflict
            },
            begin,
            end,
        })
        .collect();
    cases.push(Case {
        name: "name of a block in place",
        told: Told::Conflict,
        begin: &|editor| {
            editor.choose(editor.center("servo_1"), "Rename");
            editor.write("tail");
        },
        end: &enter,
    });
    cases.push(Case {
        name: "text of a note in place",
        told: Told::Conflict,
        begin: &|editor| {
            editor.double_click("Words");
            editor.write("Mine");
        },
        end: &|editor| {
            let place = free(editor);
            editor.click_at(place);
        },
    });
    check(&cases);
}

#[test]
fn dialogs() {
    let case = |name, begin, end| Case {
        name,
        told: Told::Conflict,
        begin,
        end,
    };
    let question = |name, begin, end| Case {
        name,
        told: Told::Question,
        begin,
        end,
    };
    check(&[
        case(
            "new graph",
            &|editor| {
                editor.press("New graph");
                editor.write("mine");
            },
            &enter,
        ),
        case(
            "new subsystem",
            &|editor| editor.choose(editor.center("accel_map"), "Create subsystem"),
            &enter,
        ),
        case(
            "new label",
            &|editor| {
                editor.choose(editor.center("motion: accel_x"), "Add label");
                editor.write("mine");
            },
            &enter,
        ),
        question(
            "deletion of a label",
            &|editor| editor.choose(flag(editor, "speed"), "Delete label speed"),
            &|editor| click_if_there(editor, "Delete"),
        ),
        case(
            "new stage",
            &|editor| {
                editor.select("gen");
                editor.click("Stages");
                editor.press("Add stage");
            },
            &enter,
        ),
        case(
            "name of a stage",
            &|editor| {
                editor.click("Stages");
                editor.press("Rename stage wave");
                editor.write("mine");
            },
            &enter,
        ),
        question(
            "removal of a stage",
            &|editor| {
                editor.click("Stages");
                editor.press("Remove stage wave");
            },
            &|editor| click_if_there(editor, "Merge into previous stage sensors"),
        ),
    ]);
}

#[test]
fn fields() {
    let case = |name, begin| Case {
        name,
        told: Told::Conflict,
        begin,
        end: &enter,
    };
    let away = |editor: &mut Editor| {
        let place = free(editor);
        editor.click_at(place);
    };
    check(&[
        case("name of a block", &|editor| {
            editor.select("servo_1");
            editor.type_into("Name", "tail");
        }),
        case("argument of a block", &|editor| {
            editor.select("accel_map");
            editor.type_into("Argument in_max", "5");
        }),
        case("default of a param", &|editor| {
            // The fields stay open.
            if !editor.has("Default of param level") {
                editor.push("Param level");
            }
            editor.type_into("Default of param level", "7");
        }),
        Case {
            name: "text of a note",
            told: Told::Conflict,
            begin: &|editor| {
                editor.select("Words");
                editor.type_into("Text of note", "Mine");
            },
            end: &away,
        },
        case("name of a label", &|editor| {
            let place = flag(editor, "speed");
            editor.click_at(place);
            editor.type_into("Name of label", "mine");
        }),
        case("value of a variable", &|editor| {
            editor.click("Variables");
            editor.type_into("Variable gen/omega", "7");
        }),
    ]);
}

#[test]
fn lists_and_buttons() {
    let list = |name, begin, end| Case {
        name,
        told: Told::Conflict,
        begin,
        end,
    };
    let button = |name: &'static str, panel: Option<&'static str>, button: &'static str| {
        let begin = move |editor: &mut Editor| {
            if let Some(panel) = panel {
                editor.click(panel);
            }
            hold(editor, button);
        };
        (name, begin)
    };
    let buttons = [
        button("remove a param", None, "Remove param level"),
        button("move a param", None, "Move down param level"),
        button("add a param", None, "Add param"),
        button("move a stage", Some("Stages"), "Move stage wave up"),
        button("remove a peripheral", Some("Pins"), "Remove peripheral ab"),
    ];
    let mut cases = vec![
        list(
            "list of the pins",
            &|editor| {
                editor.select("servo_1");
                editor.push("Slot pin of pwm_out");
            },
            &|editor| click_last(editor, "pin_a05"),
        ),
        list(
            "list of the stages",
            &|editor| {
                editor.select("gen");
                editor.reveal("Stage");
                editor.click("Stage");
            },
            &|editor| click_last(editor, "sensors"),
        ),
    ];
    cases.extend(buttons.iter().map(|(name, begin)| Case {
        name,
        told: Told::Conflict,
        begin,
        end: &let_go,
    }));
    check(&cases);
}

#[test]
fn the_menu_of_the_window() {
    let case = |name, begin, end| Case {
        name,
        told: Told::Conflict,
        begin,
        end,
    };
    check(&[
        case(
            "duplicate",
            &|editor| {
                editor.select("servo_1");
                editor.click("Menu");
            },
            &|editor| click_last(editor, "Duplicate"),
        ),
        case(
            "align",
            &|editor| {
                editor.select_all(&["servo_1", "servo_2"]);
                editor.click("Menu");
                editor.harness.get_by_label_contains("Arrange").click();
                editor.steps(3);
            },
            &|editor| click_last(editor, "Align left"),
        ),
        case(
            "create subsystem",
            &|editor| {
                editor.select("accel_map");
                editor.click("Menu");
            },
            &|editor| click_last(editor, "Create subsystem"),
        ),
    ]);
}

/// The step that the user saw is no longer the last one.
#[test]
fn an_undo_does_not_reach_the_step_of_the_client() {
    let place = place();
    let mut editor = place.start(Some(&place.path(PROJECT)));
    let client = ai::admit(&mut editor, "Edit");
    let last = |editor: &mut Editor| ai::is_named(editor, "Undo");
    editor.drag("servo_1", vec2(40.0, 40.0));
    for is_late in [false, true] {
        for way in ["bar", "menu", "key"] {
            println!("{way}, late {is_late}");
            let arguments = ai::during(&mut editor, || ai::batch(&client, &FILES, EDIT));
            let end: &dyn Fn(&mut Editor) = match way {
                "bar" => {
                    hold(&mut editor, "Undo");
                    &|editor| let_go(editor)
                }
                "menu" => {
                    hold_entry(&mut editor, "Undo");
                    &|editor| let_go(editor)
                }
                // A key takes the last step that the window has shown.
                _ if is_late => &|editor| strike(editor, Key::Z),
                _ => continue,
            };
            if is_late {
                ai::edit_with(&mut editor, &client, &arguments, end);
            } else {
                ai::during(&mut editor, || client.json("apply_commands", &arguments));
                editor.steps(2);
                end(&mut editor);
            }
            editor.settle();
            editor.key(Modifiers::NONE, Key::Escape);
            assert!(last(&mut editor), "{way}, late {is_late}");
            editor.undo();
            editor.settle();
            assert!(!last(&mut editor) && editor.is_enabled("Undo"));
        }
    }
}

/// The user has not seen the edit that the save would write.
#[test]
fn a_save_does_not_write_the_step_of_the_client() {
    let place = place();
    let texts = || FILES.map(|path| place.read(path));
    let before = texts();
    let mut editor = place.start(Some(&place.path(PROJECT)));
    let client = ai::admit(&mut editor, "Edit");
    editor.drag("servo_1", vec2(40.0, 40.0));
    for is_late in [false, true] {
        for way in ["bar", "menu", "key"] {
            println!("{way}, late {is_late}");
            let arguments = ai::during(&mut editor, || ai::batch(&client, &FILES, EDIT));
            let end: &dyn Fn(&mut Editor) = match way {
                "bar" => {
                    hold(&mut editor, "Save");
                    &|editor| let_go(editor)
                }
                "menu" => {
                    hold_entry(&mut editor, "Save");
                    &|editor| let_go(editor)
                }
                // A key is for the state that the window has shown.
                _ if is_late => &|editor| strike(editor, Key::S),
                _ => continue,
            };
            if is_late {
                ai::edit_with(&mut editor, &client, &arguments, end);
            } else {
                ai::during(&mut editor, || client.json("apply_commands", &arguments));
                editor.steps(2);
                end(&mut editor);
            }
            editor.settle();
            assert!(
                editor.has("[conflict error]: Changed project, not applied: Save"),
                "{way}, late {is_late}"
            );
            assert_eq!(texts(), before, "{way}, late {is_late}");
            editor.key(Modifiers::NONE, Key::Escape);
            assert!(ai::is_named(&mut editor, "Undo"));
            editor.undo();
            editor.settle();
            click_last(&mut editor, "Dismiss");
        }
    }
    // The next save is for the state that the user sees.
    editor.save();
    editor.settle();
    assert!(!editor.has_part("Unsaved changes"));
    assert_ne!(texts(), before);
}

/// The text of the clipboard arrives some frames after the choice in the menu.
#[test]
fn a_paste_that_waits_for_the_clipboard() {
    let place = place();
    let mut editor = place.start(Some(&place.path(PROJECT)));
    let client = ai::admit(&mut editor, "Edit");
    editor.select("servo_1");
    let text = editor.copy().expect("block is copied");
    let arguments = ai::during(&mut editor, || ai::batch(&client, &FILES, EDIT));
    editor.click("Menu");
    click_last(&mut editor, "Paste");
    ai::edit_with(&mut editor, &client, &arguments, |editor| {
        editor.paste(&text)
    });
    editor.settle();
    assert!(editor.has_part("[conflict error]") && !editor.has("servo_3"));
    // A paste for the present graph.
    let place = free(&editor);
    editor.pointer(place);
    editor.paste(&text);
    assert!(editor.has("servo_3"));
}

#[test]
fn a_question_about_a_dangerous_block() {
    let graph = "block own module=arming_always { at 0 400; arg schedule=fast; }\n";
    let files = arming::project(&format!("{}{graph}", arming::GATE), &[]);
    let place = Place::with(&files);
    ai::allow(&place, flat::NAME);
    let mut editor = place.start(Some(&place.path(flat::NAME)));
    let client = ai::admit(&mut editor, "Edit");
    editor.select("own");
    editor.key(Modifiers::COMMAND, Key::D);
    editor.settle();
    assert!(editor.has_part("Permit without an arming sequence"));
    let edit = r#"[{"op": "move_block", "in": "top.nfgraph", "name": "gate", "at": [210, 210]}]"#;
    ai::edit(&mut editor, &client, &["top.nfgraph"], edit);
    editor.click("Add");
    editor.settle();
    assert!(editor.has_part("[conflict error]: Changed file top.nfgraph"));
    assert!(!editor.has("own_2"));

    // Nobody answers a question for the client.
    let edit = r#"[{"op": "add_block", "in": "top.nfgraph", "name": "n", "module": "arming_always", "at": [0, 0]}]"#;
    let answer = ai::during(&mut editor, || {
        client.call(
            "apply_commands",
            &ai::batch(&client, &["top.nfgraph"], edit),
        )
    });
    let error = ai::error(answer);
    assert!(error.starts_with("[confirmation error]"), "{error}");
    editor.settle();
    assert!(!editor.has("Add") && !editor.has("n"));
}

/// The dialog is about a directory. The edit is one more change that the user has to save
/// first, or not.
#[test]
fn a_build_asks_about_the_edit() {
    let place = place();
    let mut editor = place.start(Some(&place.path(PROJECT)));
    let client = ai::admit(&mut editor, "Edit");
    editor.press("Build");
    assert!(editor.has("Build here"));
    ai::edit(&mut editor, &client, &FILES, EDIT);
    editor.press("Build here");
    assert!(editor.has("Save changes of servo-wave to build?"));
    editor.press("Cancel");
    assert!(!place.path("build").exists());
    assert!(editor.has_part("Unsaved changes"));
}
