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

//! Question to the user about an edit of an AI client that adds blocks with a warning, in the
//! editor without a display.

mod support;

#[path = "support/ai.rs"]
mod ai;

use std::fs;

use eframe::egui::accesskit::Role;
use eframe::egui::{Event, Key, Modifiers, PointerButton, ViewportId, vec2};
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};
use support::common::arming;
use support::{Editor, PROJECT as OTHER, Place, TOP};

use ai::client::Client;
use ai::items::{PROJECT, busy, click_last, free, let_go, place};

const TITLE: &str = "Apply edit of AI client?";
const WARNING: &str = "Permit without an arming sequence";
const CHANGED: &str = "A file of this edit has changed";
const ASKED: &str = "[confirmation error]: Unconfirmed arming_always in block n of system.nfgraph, user asked in editor";
const OPEN: &str = "[conflict error]: Cannot ask user, another edit waits for answer in editor";
const MOVE: &str =
    r#"[{"op": "move_block", "in": "system.nfgraph", "name": "decim", "at": [60, 360]}]"#;

fn open() -> (Place, Editor, Client) {
    let place = place();
    fs::write(place.path(arming::PATH), arming::MODULES).expect("file is writable");
    let mut editor = place.start(Some(&place.path(PROJECT)));
    editor.harness.set_size(vec2(1500.0, 1300.0));
    editor.settle();
    let client = ai::admit(&mut editor, "Edit");
    (place, editor, client)
}

/// Returns an edit of the present state that adds a block with a warning.
fn dangerous(client: &Client, name: &str) -> Value {
    let commands = format!(
        r#"[{{"op": "add_block", "in": "{TOP}", "name": "{name}", "module": "arming_always", "at": [0, 900]}}]"#
    );
    ai::batch(client, &[TOP], &commands)
}

/// Sends an edit and returns its error.
#[track_caller]
fn send(editor: &mut Editor, client: &Client, edit: &Value) -> String {
    let answer = ai::during(editor, || client.call("apply_commands", edit));
    ai::error(answer)
}

/// Lets the client ask about the block `n`.
#[track_caller]
fn ask(editor: &mut Editor, client: &Client) {
    let edit = dangerous(client, "n");
    assert_eq!(send(editor, client, &edit), ASKED);
    // The question opens in a frame after that of the call.
    editor.steps(2);
}

/// Lets the client ask, and the user see the question.
#[track_caller]
fn ask_and_see(editor: &mut Editor, client: &Client) {
    ask(editor, client);
    ai::notice(editor);
    assert!(is_open(editor) && editor.is_enabled("Refuse"));
}

fn is_open(editor: &Editor) -> bool {
    editor.has_part(TITLE)
}

/// Returns the labels of the steps that the client can undo.
fn steps(client: &Client) -> Vec<String> {
    let steps = client.json("get_steps", &json!({}));
    let steps = steps["undo"].as_array().expect("answer has a list").iter();
    { steps }.map(|step| step["label"].to_string()).collect()
}

fn text(client: &Client) -> String {
    let answer = client.call("read_file", &json!({"path": TOP}));
    answer.expect("server answers").expect("file is readable")
}

#[track_caller]
fn assert_unchanged(editor: &mut Editor, client: &Client) {
    editor.settle();
    assert!(steps(client).is_empty());
    assert!(!text(client).contains("arming_always"));
    assert!(!editor.has_part("Unsaved changes"));
}

/// Sends an event of a key without the other one.
fn turn(editor: &mut Editor, key: Key, pressed: bool, repeat: bool) {
    let event = Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat,
        modifiers: Modifiers::NONE,
    };
    editor.harness.input_mut().events.push(event);
    editor.steps(1);
}

fn set_hidden(editor: &mut Editor, is_hidden: bool) {
    let viewports = &mut editor.harness.input_mut().viewports;
    let viewport = viewports.get_mut(&ViewportId::ROOT);
    viewport.expect("window has a state").minimized = Some(is_hidden);
}

#[test]
fn the_consent_applies_the_edit_as_a_step_of_the_client() {
    let (place, mut editor, client) = open();
    let before = place.read(TOP);
    ask_and_see(&mut editor, &client);
    assert!(editor.has_part(WARNING) && editor.has_part("- n in system.nfgraph"));
    assert!(editor.has("Label: Tidy") && editor.has("1 command"));
    let command = "- Add block n in system.nfgraph: module arming_always, at [0, 900]";
    assert!(editor.has(command));
    assert!(!text(&client).contains("arming_always"));

    editor.press("Apply");
    editor.settle();
    assert!(!is_open(&editor) && editor.has("Applied edit of AI client"));
    assert_eq!(steps(&client), ["\"Tidy\""]);
    assert!(text(&client).contains("arming_always"));
    assert!(editor.has_part("Unsaved changes"));
    assert_eq!(place.read(TOP), before);
    assert!(ai::is_named(&mut editor, "Undo"));
    editor.undo();
    assert_unchanged(&mut editor, &client);
}

#[test]
fn a_refusal_changes_nothing() {
    let (_place, mut editor, client) = open();
    let refusals: [fn(&mut Editor); 2] = [
        |editor| editor.press("Refuse"),
        |editor| editor.key(Modifiers::NONE, Key::Escape),
    ];
    // Each one leaves room for the next question.
    for refuse in refusals {
        ask_and_see(&mut editor, &client);
        refuse(&mut editor);
        assert!(!is_open(&editor));
        assert_unchanged(&mut editor, &client);
        assert!(!editor.is_enabled("Undo"));
    }
}

/// Keys and clicks that the user meant for the window before.
#[test]
fn an_early_key_or_click_is_no_answer() {
    let (_place, mut editor, client) = open();
    // The keyboard is on a button of a panel.
    editor
        .harness
        .get_by_role_and_label(Role::Button, "Build")
        .focus();
    editor.steps(2);
    let focus = |editor: &Editor| editor.harness.ctx.memory(|memory| memory.focused());
    assert!(focus(&editor).is_some());
    ask(&mut editor, &client);
    assert!(is_open(&editor));
    assert!(!editor.is_enabled("Refuse") && !editor.is_enabled("Apply"));
    assert_eq!(focus(&editor), None);
    for key in [Key::Enter, Key::Escape, Key::Space] {
        turn(&mut editor, key, true, false);
        turn(&mut editor, key, false, false);
    }
    for button in ["Apply", "Refuse"] {
        let place = editor.center(button);
        editor.pointer(place);
        editor.button(place, true, Modifiers::NONE);
        let_go(&mut editor);
    }
    ai::notice(&mut editor);
    assert!(is_open(&editor) && editor.is_enabled("Apply"));
    // No button has the focus, so Enter is no answer later either.
    assert_eq!(focus(&editor), None);
    editor.key(Modifiers::NONE, Key::Enter);
    let beside = editor.center("Apply") + vec2(0.0, 300.0);
    editor.click_at(beside);
    assert!(is_open(&editor));
    assert_unchanged(&mut editor, &client);
}

/// A key or a button that goes down in the first moment is no answer when it comes up, nor
/// while it repeats.
#[test]
fn a_held_key_or_button_is_no_answer() {
    let (_place, mut editor, client) = open();
    ask(&mut editor, &client);
    turn(&mut editor, Key::Escape, true, false);
    for _ in 0..60 {
        turn(&mut editor, Key::Escape, true, true);
    }
    assert!(is_open(&editor) && !editor.is_enabled("Refuse"));
    turn(&mut editor, Key::Escape, false, false);
    editor.steps(2);
    assert!(is_open(&editor) && editor.is_enabled("Refuse"));
    editor.key(Modifiers::NONE, Key::Escape);
    assert!(!is_open(&editor));

    ask(&mut editor, &client);
    let place = editor.center("Apply");
    editor.pointer(place);
    editor.steps(24);
    editor.button(place, true, Modifiers::NONE);
    editor.steps(20);
    let_go(&mut editor);
    editor.steps(2);
    assert!(is_open(&editor) && editor.is_enabled("Apply"));
    assert_unchanged(&mut editor, &client);
}

/// The question waits for the user, and opens without another event.
#[test]
fn the_question_waits_for_dialogs_fields_menus_and_drags() {
    let (_place, mut editor, client) = open();
    let mut wrong = Vec::new();
    for state in busy() {
        println!("{}", state.name);
        editor.settle();
        let place = free(&editor);
        editor.click_at(place);
        let edit = ai::during(&mut editor, || dangerous(&client, "n"));
        (state.begin)(&mut editor);
        let focus = |editor: &Editor| editor.harness.ctx.memory(|memory| memory.focused());
        let before = focus(&editor);
        assert_eq!(send(&mut editor, &client, &edit), ASKED, "{}", state.name);
        editor.wait(1.0);
        assert_eq!(focus(&editor), before, "{}", state.name);
        if is_open(&editor) {
            wrong.push(state.name);
            ai::notice(&mut editor);
            editor.press("Refuse");
            continue;
        }
        assert!(
            editor.has_part("AI client: Edit, question waits"),
            "{}",
            state.name
        );
        (state.end)(&mut editor);
        editor.wait(1.0);
        assert!(is_open(&editor), "{}", state.name);
        editor.key(Modifiers::NONE, Key::Escape);
        assert!(!is_open(&editor), "{}", state.name);
        assert_unchanged(&mut editor, &client);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A side window holds nothing up. The key Escape belongs to the question above it.
#[test]
fn the_question_opens_above_a_side_window() {
    let (_place, mut editor, client) = open();
    editor.click("Menu");
    click_last(&mut editor, "Settings");
    assert!(editor.has("Settings"));
    ask(&mut editor, &client);
    editor.key(Modifiers::NONE, Key::Escape);
    assert!(is_open(&editor) && editor.has("Settings"));
    ai::notice(&mut editor);
    editor.key(Modifiers::NONE, Key::Escape);
    assert!(!is_open(&editor) && editor.has("Settings"));
    editor.key(Modifiers::NONE, Key::Escape);
    assert!(!editor.has("Settings"));
    assert_unchanged(&mut editor, &client);
}

/// A key of the same frame belongs to the window before the question.
#[test]
fn a_key_with_the_question_goes_to_the_window() {
    let (_place, mut editor, client) = open();
    editor.select("servo_1");
    let edit = ai::during(&mut editor, || dangerous(&client, "n"));
    let answer = ai::call_with(&mut editor, &client, "apply_commands", &edit, |editor| {
        turn(editor, Key::Delete, true, false);
        assert!(!is_open(editor));
        turn(editor, Key::Delete, false, false);
    });
    assert_eq!(ai::error(answer), ASKED);
    editor.settle();
    assert!(!editor.has("servo_1"));
    assert!(is_open(&editor) && editor.has_part(CHANGED));
}

#[test]
fn a_file_that_has_changed_in_the_meantime() {
    let (_place, mut editor, client) = open();
    ask_and_see(&mut editor, &client);
    assert!(!editor.has_part(CHANGED));
    let answer = ai::edit(&mut editor, &client, &[TOP], MOVE);
    assert!(is_open(&editor) && editor.has_part(CHANGED));
    assert!(!editor.is_enabled("Apply") && editor.is_enabled("Refuse"));
    let place = editor.center("Apply");
    editor.click_at(place);
    assert!(is_open(&editor) && !text(&client).contains("arming_always"));
    // The edit fits again once the files are those that the client has read.
    let step = json!({"step": answer["step"]});
    ai::during(&mut editor, || client.json("undo", &step));
    editor.steps(2);
    assert!(!editor.has_part(CHANGED) && editor.is_enabled("Apply"));
    editor.press("Refuse");
    assert_unchanged(&mut editor, &client);
}

#[test]
fn one_question_at_a_time() {
    let (_place, mut editor, client) = open();
    ask_and_see(&mut editor, &client);
    let mut other = dangerous(&client, "m");
    other["label"] = "Other".into();
    assert_eq!(send(&mut editor, &client, &other), OPEN);
    assert!(editor.has("Label: Tidy") && !editor.has("Label: Other"));
    // The time for the first one does not begin again.
    assert!(editor.is_enabled("Apply"));
    editor.press("Apply");
    editor.settle();
    let text = text(&client);
    assert!(text.contains("block n ") && !text.contains("block m "));
}

/// The dialog for the access is open, so the question waits behind it.
#[test]
fn a_question_ends_with_the_access() {
    type End = fn(&mut Editor);
    let ends: [(&str, End); 3] = [
        ("Read", |editor| {
            ai::choose(editor, "Read");
            ai::choose(editor, "Edit");
        }),
        ("Off", |editor| ai::choose(editor, "Off")),
        ("New token", |editor| editor.press("New token")),
    ];
    for (name, end) in ends {
        let (_place, mut editor, client) = open();
        ai::show(&mut editor);
        ask(&mut editor, &client);
        end(&mut editor);
        click_last(&mut editor, "Close");
        editor.wait(1.0);
        assert!(!is_open(&editor), "{name}");
        assert!(!editor.is_enabled("Undo") && !editor.has("n"), "{name}");
    }
}

#[test]
fn a_question_ends_with_the_project() {
    let (_place, mut editor, client) = open();
    let other = ai::place();
    editor.click("Menu");
    ask(&mut editor, &client);
    *editor.choice.borrow_mut() = Some(other.path(OTHER));
    click_last(&mut editor, "Open project");
    editor.settle();
    editor.wait(1.0);
    assert!(!is_open(&editor) && !editor.has_part("AI client: "));
    assert!(!editor.is_enabled("Undo"));
}

/// The user could not allow these edits with an answer.
#[test]
fn an_edit_that_the_client_may_not_make_is_no_question() {
    let (place, mut editor, client) = open();
    let refused = |editor: &mut Editor, edit: &Value, code: &str| {
        let error = send(editor, &client, edit);
        assert!(error.starts_with(code), "{error}");
        editor.wait(1.0);
        assert!(!is_open(editor), "{error}");
    };
    let edit = ai::during(&mut editor, || dangerous(&client, "n"));
    ai::edit(&mut editor, &client, &[TOP], MOVE);
    refused(&mut editor, &edit, "[conflict error]");
    let edit = ai::during(&mut editor, || dangerous(&client, "n"));

    ai::show(&mut editor);
    ai::choose(&mut editor, "Read");
    ai::close(&mut editor);
    refused(&mut editor, &edit, "[access error]");
    ai::show(&mut editor);
    ai::choose(&mut editor, "Edit");
    ai::close(&mut editor);

    // The level of the file in the project counts as well.
    let level = "ai default=edit { level \"system.nfgraph\" read; }";
    editor.save();
    place.edit(PROJECT, "ai default=edit", level);
    editor.signal();
    editor.press("Reload");
    editor.settle();
    assert!(!editor.has_part("[project error]") && editor.is_enabled("Build"));
    let edit = ai::during(&mut editor, || dangerous(&client, "n"));
    refused(&mut editor, &edit, "[access error]");
}

#[test]
fn a_hidden_window_keeps_the_question_until_the_user_sees_it() {
    let (_place, mut editor, client) = open();
    set_hidden(&mut editor, true);
    editor.steps(3);
    ask(&mut editor, &client);
    editor.wait(2.0);
    assert!(!is_open(&editor));
    set_hidden(&mut editor, false);
    editor.steps(2);
    assert!(is_open(&editor) && !editor.is_enabled("Apply"));
    ai::notice(&mut editor);
    assert!(editor.is_enabled("Apply"));
    // The time begins again when the window comes back.
    set_hidden(&mut editor, true);
    editor.wait(2.0);
    set_hidden(&mut editor, false);
    editor.steps(2);
    assert!(is_open(&editor) && !editor.is_enabled("Apply"));
}

/// A click that brings the window to the front can land on a button.
#[test]
fn the_time_begins_again_when_the_user_comes_to_the_window() {
    let (_place, mut editor, client) = open();
    ask_and_see(&mut editor, &client);
    let turn = |editor: &mut Editor, focused: bool| {
        let input = editor.harness.input_mut();
        input.focused = focused;
        input.events.push(Event::WindowFocused(focused));
        let id = input.viewport_id;
        let viewport = input.viewports.get_mut(&id).expect("window has a state");
        viewport.focused = Some(focused);
    };
    turn(&mut editor, false);
    editor.wait(1.0);
    let pos = editor.center("Apply");
    turn(&mut editor, true);
    let events = &mut editor.harness.input_mut().events;
    events.push(Event::PointerMoved(pos));
    for pressed in [true, false] {
        events.push(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    editor.steps(3);
    assert!(is_open(&editor) && !editor.is_enabled("Apply"));
    assert_unchanged(&mut editor, &client);
}

/// The choice about files on the disk decides what the edit applies to.
#[test]
fn a_choice_about_changed_files_comes_first() {
    let (place, mut editor, client) = open();
    let edit = ai::during(&mut editor, || dangerous(&client, "n"));
    ask_and_see(&mut editor, &client);
    place.edit(TOP, "note \"First\"", "note \"Primus\"");
    editor.signal();
    editor.steps(3);
    assert!(!is_open(&editor));
    editor.press("Reload");
    editor.settle();
    assert!(is_open(&editor) && editor.has_part(CHANGED));
    ai::notice(&mut editor);
    editor.press("Refuse");

    place.edit(TOP, "note \"Primus\"", "note \"First\"");
    editor.signal();
    let error = send(&mut editor, &client, &edit);
    assert!(!error.starts_with("[confirmation error]"), "{error}");
    editor.wait(1.0);
    assert!(!is_open(&editor));
}
