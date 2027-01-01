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

//! Project with more than one item of each kind, and the actions of a user on it.

use eframe::egui::accesskit::Role;
use eframe::egui::{Event, Key, Modifiers, Pos2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};

use crate::support::common::projects;
use crate::support::{Editor, Place, TOP};

pub const PROJECT: &str = "servo-wave.nfproj";
const HARDWARE: &str = "servo-wave.nfhw";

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

/// Returns a project with more than one item of each kind.
pub fn place() -> Place {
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
    super::allow(&place, PROJECT);
    place
}

/// Presses the key Enter.
pub fn enter(editor: &mut Editor) {
    editor.key(Modifiers::NONE, Key::Enter);
}

/// Presses the button of the pointer on a widget.
pub fn hold(editor: &mut Editor, name: &str) {
    editor.reveal(name);
    let position = editor.center(name);
    editor.pointer(position);
    editor.button(position, true, Modifiers::NONE);
}

/// Presses the button of the pointer on an entry of the menu of the window.
pub fn hold_entry(editor: &mut Editor, name: &str) {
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
pub fn strike(editor: &mut Editor, key: Key) {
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
pub fn let_go(editor: &mut Editor) {
    let position = editor.harness.ctx.input(|input| input.pointer.latest_pos());
    let position = position.expect("pointer is in the window");
    editor.button(position, false, Modifiers::NONE);
}

/// Returns the place of a label, without its tags.
pub fn flag(editor: &Editor, name: &str) -> Pos2 {
    let found = editor.harness.query_all_by_label(name);
    let places = found.map(|node| node.rect().center());
    // The tag is above it.
    let label = places.max_by(|a, b| a.y.total_cmp(&b.y));
    label.expect("label is in the graph")
}

/// Returns a place of the graph without an item.
pub fn free(editor: &Editor) -> Pos2 {
    editor.center("servo_1") + vec2(0.0, 70.0)
}

/// Clicks a button of an open menu or dialog, which is above the panels.
pub fn click_last(editor: &mut Editor, name: &str) {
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

/// State of the window in which the user is in the middle of something.
pub struct Busy {
    pub name: &'static str,
    /// End of the error that a client gets.
    pub reason: &'static str,
    pub begin: fn(&mut Editor),
    /// Ends the state without a change of the project.
    pub end: fn(&mut Editor),
}

fn escape(editor: &mut Editor) {
    editor.key(Modifiers::NONE, Key::Escape);
    editor.key(Modifiers::NONE, Key::Escape);
}

/// Releases the button at the place of `item`, where the drag began.
fn take_back(editor: &mut Editor) {
    editor.key(Modifiers::NONE, Key::Escape);
    let_go(editor);
    if editor.is_enabled("Undo") {
        editor.undo();
    }
}

fn cancel(editor: &mut Editor) {
    click_last(editor, "Cancel");
}

/// Lists the dialogs, fields, menus and drags of the window.
pub fn busy() -> Vec<Busy> {
    const DIALOG: &str = "dialog open in editor";
    const TEXT: &str = "text entry of user open";
    const MENU: &str = "menu open in editor";
    const ACTION: &str = "action of user in progress";
    let state = |name, reason, begin, end| Busy {
        name,
        reason,
        begin,
        end,
    };
    vec![
        state(
            "dialog: new graph",
            DIALOG,
            |e| e.press("New graph"),
            cancel,
        ),
        state(
            "dialog: subsystem",
            DIALOG,
            |e| e.choose(e.center("accel_map"), "Create subsystem"),
            cancel,
        ),
        state(
            "dialog: label",
            DIALOG,
            |e| e.choose(e.center("motion: accel_x"), "Add label"),
            cancel,
        ),
        state(
            "dialog: deletion of a label",
            DIALOG,
            |e| e.choose(flag(e, "speed"), "Delete label speed"),
            cancel,
        ),
        state(
            "dialog: stage",
            DIALOG,
            |e| {
                e.click("Stages");
                e.wait(0.6);
                e.press("Rename stage wave");
            },
            |e| {
                cancel(e);
                e.click("Project");
            },
        ),
        state(
            "dialog: removal of a stage",
            DIALOG,
            |e| {
                e.click("Stages");
                e.wait(0.6);
                e.press("Remove stage wave");
            },
            |e| {
                cancel(e);
                e.click("Project");
            },
        ),
        state("dialog: build", DIALOG, |e| e.press("Build"), cancel),
        state("dialog: AI client", DIALOG, super::show, super::close),
        state(
            "field of the inspector",
            TEXT,
            |e| {
                e.select("servo_1");
                e.type_into("Name", "tail");
            },
            escape,
        ),
        state(
            "field without a change",
            TEXT,
            |e| {
                e.select("servo_1");
                e.reveal("Name");
                e.click("Name");
            },
            escape,
        ),
        state(
            "refused text",
            TEXT,
            |e| {
                e.select("servo_1");
                e.type_into("Name", "servo_2");
                enter(e);
            },
            escape,
        ),
        state(
            "value of a variable",
            TEXT,
            |e| {
                e.click("Variables");
                e.type_into("Variable gen/omega", "7");
            },
            |e| {
                escape(e);
                e.click("Problems");
            },
        ),
        state(
            "search in the catalog",
            TEXT,
            |e| {
                e.click("Catalog");
                e.click("Search catalog");
            },
            |e| {
                escape(e);
                e.click("Project");
            },
        ),
        state(
            "name in the graph",
            TEXT,
            |e| {
                e.choose(e.center("servo_1"), "Rename");
                e.write("tail");
            },
            escape,
        ),
        state(
            "text of a note in the graph",
            TEXT,
            |e| {
                e.double_click("Words");
                e.write("Mine");
            },
            escape,
        ),
        state("menu of the window", MENU, |e| e.click("Menu"), escape),
        state(
            "list of the inspector",
            MENU,
            |e| {
                e.select("servo_1");
                e.push("Slot pin of pwm_out");
            },
            escape,
        ),
        state(
            "menu of the graph",
            ACTION,
            |e| e.menu(e.center("servo_1")),
            escape,
        ),
        state(
            "drag of a block",
            ACTION,
            |e| {
                let start = e.center("servo_1");
                e.grab_at(start, start + vec2(50.0, 40.0));
            },
            take_back,
        ),
        state(
            "drag of a wire",
            ACTION,
            |e| e.grab_at(e.center("gen: out"), free(e)),
            take_back,
        ),
        state(
            "drag of a frame",
            ACTION,
            |e| e.grab_at(free(e), free(e) + vec2(40.0, 20.0)),
            take_back,
        ),
        state(
            "button of a panel",
            ACTION,
            |e| {
                let place = free(e);
                e.click_at(place);
                hold(e, "Remove param level");
            },
            |e| {
                let place = free(e);
                e.pointer(place);
                let_go(e);
            },
        ),
    ]
}
