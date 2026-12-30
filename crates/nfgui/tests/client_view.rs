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

//! View of the window that AI clients see and change, in the editor without a display.

mod support;

#[path = "support/ai.rs"]
mod ai;

use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use eframe::egui::{Event, Key, Modifiers, ViewportCommand, ViewportId, vec2};
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};
use support::{Editor, Place, TOP};

use ai::client::Client;
use ai::items::{PROJECT, busy, free, place};

const LIBRARY: &str = "lib/nf-wave/sine_gen.nfgraph";

fn open(level: &str) -> (Place, Editor, Client) {
    let place = place();
    let mut editor = place.start(Some(&place.path(PROJECT)));
    editor.harness.set_size(vec2(1500.0, 1300.0));
    editor.settle();
    let client = ai::admit(&mut editor, level);
    (place, editor, client)
}

/// Returns the arguments that show items of the present graph at `path`.
fn target(client: &Client, path: &str, items: Value) -> Value {
    json!({"graph": path, "items": items, "revision": {path: ai::revision(client, path)}})
}

/// Shows items, and returns the view afterwards or the error.
fn show(editor: &mut Editor, client: &Client, path: &str, items: Value) -> Result<Value, String> {
    let calls = || client.call("show", &target(client, path, items));
    let answer = ai::during(editor, calls).expect("server answers");
    editor.steps(3);
    answer.map(|text| serde_json::from_str(&text).expect("answer is JSON"))
}

/// Returns what the window shows, without the revisions. The call needs no frame.
fn view(client: &Client) -> Value {
    let mut view = client.json("get_view", &json!({}));
    let fields = view.as_object_mut().expect("answer is a map");
    fields.remove("revision").expect("project has no errors");
    view
}

fn selection(client: &Client) -> Value {
    view(client)["active"]["selection"].clone()
}

#[test]
fn a_client_sees_what_the_user_sees() {
    let (_place, mut editor, client) = open("Read");
    let all = [
        "project",
        "catalog",
        "stages",
        "pins",
        "inspector",
        "problems",
        "variables",
        "changes",
    ];
    let mut first = json!({
        "open": [{"in": TOP}],
        "active": {"open": 0, "selection": []},
        "panel": all,
    });
    assert_eq!(view(&client), first);
    editor.select_all(&["servo_1", "Words"]);
    // The first note of the file is another one.
    assert_eq!(
        selection(&client),
        json!([{"note": 1}, {"block": "servo_1"}])
    );
    editor.select("gen");
    editor.double_click("gen");
    let (open, active) = (&mut first["open"], json!({"open": 0, "selection": []}));
    *open = json!([{"in": LIBRARY, "root": TOP, "instance": "gen"}]);
    first["active"] = active;
    assert_eq!(view(&client), first);
    let revisions = client.json("get_view", &json!({}))["revision"].clone();
    assert_eq!(revisions, json!({LIBRARY: ai::revision(&client, LIBRARY)}));
}

#[test]
fn a_client_shows_items() {
    // The right to edit is not needed.
    let (place, mut editor, client) = open("Read");
    let show = |editor: &mut Editor, path: &str, items: Value| show(editor, &client, path, items);
    for items in [
        json!([{"block": "servo_1"}]),
        json!([{"label": "speed"}]),
        json!([{"tag": {"label": "speed", "tag": "t1"}}]),
        json!([{"note": 2}]),
        json!([{"input": {"block": "servo_2", "input": "value"}}]),
        json!([{"note": 1}, {"block": "servo_1"}, {"block": "servo_2"}]),
    ] {
        let answer = show(&mut editor, TOP, items.clone()).expect("items are there");
        assert_eq!(answer["active"]["selection"], items);
        assert_eq!(selection(&client), items);
    }
    show(&mut editor, TOP, json!([{"block": "servo_1"}])).expect("block is there");
    assert_eq!(editor.value("Name"), "servo_1");

    // A param is part of the inspector, which opens again.
    let closed = json!({"panel": "inspector", "open": false});
    let answer = ai::during(&mut editor, || client.json("set_panel", &closed));
    assert!(!answer["panel"].to_string().contains("inspector"));
    editor.settle();
    assert!(!editor.has("Name"));
    let answer = show(&mut editor, TOP, json!([{"param": "level"}])).expect("param is there");
    assert_eq!(answer["active"]["selection"], json!([]));
    assert!(answer["panel"].to_string().contains("inspector"));
    editor.settle();
    assert!(editor.has("Default of param level"));

    // Another graph opens beside the first one, which keeps its selection.
    show(&mut editor, TOP, json!([{"block": "servo_1"}])).expect("block is there");
    let answer = show(&mut editor, LIBRARY, json!([])).expect("graph is there");
    assert_eq!(answer["open"], json!([{"in": TOP}, {"in": LIBRARY}]));
    assert_eq!(answer["active"], json!({"open": 1, "selection": []}));

    // Errors leave the view as it is.
    let before = view(&client);
    for (path, items, error) in [
        (
            TOP,
            json!([{"block": "none"}]),
            "[view error]: Unknown block none in system.nfgraph",
        ),
        (TOP, json!([{"note": 9}]), "[view error]: Unknown note 9"),
        (
            TOP,
            json!([{"block": "a b"}]),
            "[argument error]: Invalid name a b",
        ),
        (
            TOP,
            json!([{"block": "servo_1"}, {"param": "level"}]),
            "[view error]: Cannot select param level beside other items",
        ),
    ] {
        assert_eq!(show(&mut editor, path, items), Err(error.to_owned()));
        assert_eq!(view(&client), before);
    }
    assert!(!editor.is_enabled("Undo") && !editor.has_part("Unsaved changes"));
    assert!(place.recovery().is_empty());
}

/// The view goes where the items are, and shows the whole graph for those that are far apart.
#[test]
fn shown_items_are_in_view() {
    let (_place, mut editor, client) = open("Read");
    let is_in_view = |editor: &Editor, item: &str| {
        let canvas = editor.harness.get_by_role(Role::Canvas).rect();
        canvas.contains_rect(editor.harness.get_by_label(item).rect())
    };
    let leave = |editor: &mut Editor| {
        let canvas = editor.harness.get_by_role(Role::Canvas).rect();
        editor.pointer(canvas.min + vec2(5.0, 5.0));
        editor.harness.event(Event::Zoom(6.0));
        editor.steps(5);
        assert!(!is_in_view(editor, "servo_1") && !is_in_view(editor, "gen"));
    };
    leave(&mut editor);
    show(&mut editor, &client, TOP, json!([{"block": "servo_1"}])).expect("block is there");
    assert!(is_in_view(&editor, "servo_1") && !is_in_view(&editor, "gen"));
    let both = json!([{"block": "gen"}, {"block": "servo_1"}]);
    show(&mut editor, &client, TOP, both).expect("blocks are there");
    assert!(is_in_view(&editor, "servo_1") && is_in_view(&editor, "gen"));
}

#[test]
fn a_panel_opens_and_closes() {
    let (_place, mut editor, client) = open("Read");
    let mut set = |panel: &str, open: bool| {
        let arguments = json!({"panel": panel, "open": open});
        let answer = ai::during(&mut editor, || client.json("set_panel", &arguments));
        editor.steps(3);
        let is_open = answer["panel"].to_string().contains(panel);
        (is_open, editor.has("Search variables"))
    };
    assert_eq!(set("variables", true), (true, true));
    assert_eq!(set("variables", true), (true, true));
    assert_eq!(set("problems", true), (true, false));
    assert_eq!(set("variables", false), (false, false));
    assert_eq!(set("variables", false), (false, false));
    assert_eq!(set("variables", true), (true, true));
}

/// The panels are there, and clients neither learn of them nor open or close them.
#[test]
fn the_panels_of_the_device_are_unknown_to_a_client() {
    let (_place, mut editor, client) = open("Read");
    for (panel, tab) in [
        ("device", "Device"),
        ("log", "Log"),
        ("plot", "Plot"),
        ("simulation", "Simulation"),
    ] {
        assert!(editor.has(tab));
        let mut set = |open: bool| {
            let arguments = json!({"panel": panel, "open": open});
            let answer = ai::during(&mut editor, || client.call("set_panel", &arguments));
            ai::error(answer)
        };
        for is_open in [true, false] {
            let error = set(is_open);
            assert!(error.starts_with("[argument error]: "), "{error}");
        }
        assert!(editor.has(tab));
        let before = view(&client);
        assert!(
            !before.to_string().contains(&format!("\"{panel}\"")),
            "{before}"
        );
        editor.click(tab);
        assert_eq!(view(&client), before, "{panel}");
    }
}

/// The client shows and hides nothing under the hands of the user, whose action goes on.
#[test]
fn the_view_stays_while_the_user_is_in_an_action() {
    let (_place, mut editor, client) = open("Edit");
    let mut wrong = Vec::new();
    for state in busy() {
        println!("{}", state.name);
        editor.settle();
        let place = free(&editor);
        editor.click_at(place);
        let arguments = ai::during(&mut editor, || {
            target(&client, TOP, json!([{"block": "servo_2"}]))
        });
        (state.begin)(&mut editor);
        let before = ai::during(&mut editor, || view(&client));
        let error = format!("[view error]: Cannot change view, {}", state.reason);
        let calls = [
            ("show", arguments),
            ("set_panel", json!({"panel": "changes", "open": true})),
            ("set_panel", json!({"panel": "inspector", "open": false})),
        ];
        for (tool, arguments) in &calls {
            let focus = editor.harness.ctx.memory(|memory| memory.focused());
            let answer = ai::during(&mut editor, || client.call(tool, arguments));
            let answer = answer.expect("server answers");
            if answer != Err(error.clone()) {
                wrong.push(format!("{}, {tool}: {answer:?}", state.name));
            }
            let after = editor.harness.ctx.memory(|memory| memory.focused());
            assert_eq!(focus, after, "{}", state.name);
        }
        assert_eq!(view(&client), before, "{}", state.name);
        (state.end)(&mut editor);
        editor.settle();
        assert!(!editor.is_enabled("Undo"), "{}", state.name);
        // The same call works afterwards.
        let answer = ai::during(&mut editor, || client.call("show", &calls[0].1));
        if let Err(error) = answer.expect("server answers") {
            wrong.push(format!("{}, afterwards: {error}", state.name));
        }
        ai::notice(&mut editor);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Sends a call that arrives in the first frame of `action`, and returns its error.
fn show_with(
    editor: &mut Editor,
    client: &Client,
    arguments: &Value,
    action: impl FnOnce(&mut Editor),
) -> Result<String, String> {
    let answer = ai::call_with(editor, client, "show", arguments, action);
    answer.expect("server answers")
}

/// Lets a call arrive before the next frame, whatever the window waits for.
fn show_before_a_frame(editor: &mut Editor, client: &Client, arguments: &Value) -> String {
    let answer = thread::scope(|scope| {
        let call = scope.spawn(|| client.call("show", arguments));
        thread::sleep(Duration::from_millis(500));
        editor.steps(1);
        call.join().expect("call has a result")
    });
    ai::error(answer)
}

#[test]
fn a_key_that_is_down_and_a_paste_that_waits() {
    let (_place, mut editor, client) = open("Edit");
    let arguments = target(&client, TOP, json!([{"block": "servo_2"}]));
    let error = "[view error]: Cannot change view, action of user in progress";
    for is_down in [true, false] {
        let key = Event::Key {
            key: Key::Delete,
            physical_key: None,
            pressed: is_down,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        editor.harness.event(key);
        editor.steps(1);
        if is_down {
            assert_eq!(show_before_a_frame(&mut editor, &client, &arguments), error);
        }
    }
    editor.click("Menu");
    ai::items::click_last(&mut editor, "Paste");
    assert_eq!(show_before_a_frame(&mut editor, &client, &arguments), error);
    editor.wait(1.0);
    let answer = ai::during(&mut editor, || client.call("show", &arguments));
    assert!(answer.expect("server answers").is_ok());
}

/// The question about changed files is no dialog that the user has opened.
#[test]
fn a_question_about_files_keeps_the_view() {
    let (place, mut editor, client) = open("Edit");
    let arguments = target(&client, TOP, json!([{"block": "servo_2"}]));
    editor.drag("servo_1", vec2(40.0, 40.0));
    place.edit(TOP, "\"First\"", "\"Other\"");
    editor.signal();
    assert!(editor.has("The project has unsaved changes."));
    let error = "[view error]: Cannot change view, dialog open in editor";
    let panel = json!({"panel": "changes", "open": true});
    for (tool, arguments) in [("show", &arguments), ("set_panel", &panel)] {
        // The names are old as well, which the client learns first.
        let answer = ai::during(&mut editor, || client.call(tool, arguments));
        let expected = if tool == "show" {
            "[conflict error]: Changed file system.nfgraph, read it again"
        } else {
            error
        };
        assert_eq!(ai::error(answer), expected);
    }
    let present = target(&client, TOP, json!([{"block": "servo_2"}]));
    let answer = ai::during(&mut editor, || client.call("show", &present));
    assert_eq!(ai::error(answer), error);
    // Without the dialog, the choice that the user has put off holds nothing up.
    editor.press("Decide later");
    ai::during(&mut editor, || client.json("show", &present));
}

/// A key belongs to the selection that the user saw.
#[test]
fn a_key_and_a_call_in_one_frame() {
    let (_place, mut editor, client) = open("Edit");
    let arguments = target(&client, TOP, json!([{"block": "servo_2"}]));
    editor.select("servo_1");
    let answer = show_with(&mut editor, &client, &arguments, |editor| {
        let key = |pressed| Event::Key {
            key: Key::Delete,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let events = &mut editor.harness.input_mut().events;
        events.extend([key(true), key(false)]);
        editor.steps(1);
    });
    let error = "[view error]: Cannot change view, action of user in progress";
    assert_eq!(answer, Err(error.to_owned()));
    editor.settle();
    assert!(!editor.has("servo_1") && editor.has("servo_2"));
}

/// The names of a client are those of the files that it has read.
#[test]
fn a_changed_graph_is_read_again() {
    let (_place, mut editor, client) = open("Edit");
    let old = target(&client, TOP, json!([{"note": 1}]));
    let meet = |editor: &mut Editor, commands: &str| {
        show_with(editor, &client, &old, |editor| {
            // The change comes before the frame that would show the item.
            editor.apply(commands);
            editor.steps(3);
        })
    };
    // Another file does not matter.
    let answer = meet(
        &mut editor,
        r#"[{"op": "set_value", "name": "gen/amp", "value": 0.125}]"#,
    );
    assert!(answer.is_ok(), "{answer:?}");
    assert_eq!(selection(&client), json!([{"note": 1}]));
    let place = free(&editor);
    editor.click_at(place);
    let remove = r#"[{"op": "remove_note", "in": "system.nfgraph", "note": 0, "expect": "First"}]"#;
    let error = "[conflict error]: Changed file system.nfgraph, read it again".to_owned();
    assert_eq!(meet(&mut editor, remove), Err(error.clone()));
    let answer = ai::during(&mut editor, || client.call("show", &old));
    assert_eq!(ai::error(answer), error);
    assert_eq!(selection(&client), json!([]));
}

/// The answer to an edit and the next view fit together, also without a frame in between.
#[test]
fn the_view_follows_an_edit() {
    let (_place, mut editor, client) = open("Edit");
    editor.select_all(&["servo_1", "Words"]);
    let commands = r#"[
        {"op": "remove_block", "in": "system.nfgraph", "name": "servo_1"},
        {"op": "remove_note", "in": "system.nfgraph", "note": 0, "expect": "First"}
    ]"#;
    let arguments = ai::batch(&client, &[TOP], commands);
    let view = ai::during(&mut editor, || {
        client.json("apply_commands", &arguments);
        client.json("get_view", &json!({}))
    });
    assert_eq!(view["active"]["selection"], json!([]));
    assert_eq!(view["revision"], json!({TOP: ai::revision(&client, TOP)}));
}

/// The window shows an earlier state, whose names mean nothing in the files.
#[test]
fn a_project_with_errors_has_a_view_without_revisions() {
    let (place, mut editor, client) = open("Read");
    let arguments = target(&client, TOP, json!([{"block": "servo_1"}]));
    place.edit(TOP, "block gen ", "block gen gen ");
    editor.signal();
    editor.press("Reload");
    editor.settle();
    let view = client.json("get_view", &json!({}));
    assert_eq!(view["open"], json!([{"in": TOP}]));
    assert!(view.get("revision").is_none(), "{view}");
    let answer = ai::during(&mut editor, || client.call("show", &arguments));
    let error = "[view error]: Cannot show items, project has errors";
    assert_eq!(ai::error(answer), error);
}

/// The user finds the graph and the selection when the window comes back.
#[test]
fn a_hidden_window_shows_items_and_stays_hidden() {
    let (_place, mut editor, client) = open("Edit");
    let set_hidden = |editor: &mut Editor, is_hidden: bool| {
        let viewports = &mut editor.harness.input_mut().viewports;
        let viewport = viewports.get_mut(&ViewportId::ROOT);
        viewport.expect("window has a state").minimized = Some(is_hidden);
    };
    set_hidden(&mut editor, true);
    editor.steps(3);
    let before = view(&client);
    let (edit, items) = (
        r#"[{"op": "remove_note", "in": "system.nfgraph", "note": 0, "expect": "First"}]"#,
        json!([{"note": 0}, {"block": "servo_2"}]),
    );
    ai::edit(&mut editor, &client, &[TOP], edit);
    assert_eq!(view(&client), before);
    let calls = || client.json("show", &target(&client, TOP, items.clone()));
    let answer = ai::during(&mut editor, calls);
    assert_eq!(answer["active"]["selection"], items);
    let commands = &editor.harness.output().viewport_output[&ViewportId::ROOT].commands;
    let is_loud = |command: &ViewportCommand| {
        matches!(
            command,
            ViewportCommand::Focus
                | ViewportCommand::Minimized(_)
                | ViewportCommand::Visible(_)
                | ViewportCommand::RequestUserAttention(_)
                | ViewportCommand::WindowLevel(_)
        )
    };
    assert!(!commands.iter().any(is_loud), "{commands:?}");
    set_hidden(&mut editor, false);
    editor.settle();
    assert_eq!(selection(&client), items);
}

/// A window without frames does nothing later either.
#[test]
fn a_call_without_an_answer_of_the_window_is_dropped() {
    let (_place, mut editor, client) = open("Read");
    let before = view(&client);
    let start = Instant::now();
    let answer = client.call("show", &target(&client, TOP, json!([{"block": "servo_1"}])));
    let error = "[editor error]: Missing answer of window, view unchanged";
    assert_eq!(ai::error(answer), error);
    assert!(start.elapsed() > Duration::from_secs(4));
    editor.settle();
    assert_eq!(view(&client), before);
}
