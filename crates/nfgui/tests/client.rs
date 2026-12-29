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

//! AI clients of the open project, in the editor without a display.

mod support;

#[path = "support/ai.rs"]
mod ai;

use std::net::{Ipv4Addr, TcpListener};
use std::os::unix::fs::PermissionsExt;
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::{Role, Toggled};
use eframe::egui::{Key, Modifiers, ViewportId, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::{Value, json};
use support::{Editor, PROJECT, Place, TOP, changes};

use ai::client::Client;

const VALUES: &str = "variables.nfvars";
const MOVE: &str =
    r#"[{"op": "move_block", "in": "system.nfgraph", "name": "sine", "at": [240, 300]}]"#;

fn is_chosen(editor: &Editor, level: &str) -> bool {
    let harness = &editor.harness;
    let node = harness.get_by_role_and_label(Role::RadioButton, level);
    node.accesskit_node().toggled() == Some(Toggled::True)
}

fn edit(editor: &mut Editor, client: &Client) -> Value {
    ai::edit(editor, client, &[TOP], MOVE)
}

/// Checks that the client gets nothing any more.
#[track_caller]
fn assert_ended(editor: &mut Editor, client: &Client) {
    ai::during(editor, || {
        // The server ends a moment after the access.
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            match client.call("get_project", &json!({})) {
                Ok(Err(error)) => {
                    assert_eq!(error, "[access error]: Cannot access project, access ended")
                }
                Ok(Ok(answer)) => panic!("the client reads {answer}"),
                Err(_) => return,
            }
            assert!(Instant::now() < end, "the server goes on");
        }
    });
}

#[test]
fn the_access_is_off_until_the_user_gives_it() {
    let (place, other) = (ai::place(), ai::place());
    let mut editor = place.open();
    assert!(!editor.has_part("AI client:"));
    assert!(!place.state.path().join("client-token").exists());
    ai::show(&mut editor);
    assert!(is_chosen(&editor, "Off"));
    assert_eq!(editor.value("Port"), "17613");
    ai::close(&mut editor);

    let client = ai::admit(&mut editor, "Edit");
    assert!(editor.has_part("AI client: Edit, call just now"));
    let project = ai::during(&mut editor, || client.json("get_project", &json!({})));
    assert_eq!(project["name"], "bench_lib");

    // Another project has a consent of its own.
    *editor.choice.borrow_mut() = Some(other.path(PROJECT));
    editor.key(Modifiers::COMMAND, Key::O);
    editor.settle();
    assert!(!editor.has_part("AI client:"));
    assert_ended(&mut editor, &client);
    ai::show(&mut editor);
    assert!(is_chosen(&editor, "Off"));

    // So has the next run with the same project.
    drop(editor);
    let mut editor = place.open();
    assert!(!editor.has_part("AI client:"));
    ai::show(&mut editor);
    assert!(is_chosen(&editor, "Off"));
}

#[test]
fn an_edit_of_a_client_is_a_marked_step_that_stays_unsaved() {
    let place = ai::place();
    let before = place.read(TOP);
    let mut editor = place.open();
    let client = ai::admit(&mut editor, "Edit");
    let place_before = editor.center("sine");
    let answer = edit(&mut editor, &client);
    assert_eq!(answer["changed"], json!([TOP]), "{answer}");
    assert_ne!(editor.center("sine"), place_before);
    assert!(
        editor.has_part("Unsaved changes") && editor.has_part("AI client: Edit, call just now")
    );
    assert_eq!(place.read(TOP), before);
    assert!(ai::is_named(&mut editor, "Undo"));

    ai::notice(&mut editor);
    // The user can take it back and apply it again.
    editor.undo();
    editor.settle();
    assert_eq!(editor.center("sine"), place_before);
    assert!(!editor.has_part("Unsaved changes"));
    assert!(!ai::is_named(&mut editor, "Undo"));
    assert!(ai::is_named(&mut editor, "Redo"));
    editor.redo();
    editor.save();
    assert_eq!(
        changes(&before, &place.read(TOP)),
        ["-at 240 120", "+at 240 300"]
    );
}

#[test]
fn a_client_undoes_its_own_steps_only() {
    let place = ai::place();
    let mut editor = place.open();
    let client = ai::admit(&mut editor, "Edit");
    let own = edit(&mut editor, &client)["step"].clone();
    editor.drag("gen", vec2(-60.0, 40.0));
    let step = json!({"step": own});
    let undo = |editor: &mut Editor| ai::during(editor, || client.call("undo", &step));
    let error = ai::error(undo(&mut editor));
    assert!(error.starts_with("[history error]"), "{error}");
    assert!(editor.has_part("Unsaved changes"));
    ai::notice(&mut editor);
    // The step is the last one again.
    editor.undo();
    undo(&mut editor)
        .expect("server answers")
        .expect("step is undone");
    editor.settle();
    assert!(!editor.has_part("Unsaved changes") && !editor.is_enabled("Undo"));
    let redo = ai::during(&mut editor, || client.call("redo", &step));
    redo.expect("server answers").expect("step is there again");
    editor.settle();
    assert!(editor.is_enabled("Undo"));
}

/// Checks that an edit fails with an error, and that the project stays as it is.
#[track_caller]
fn assert_refused(editor: &mut Editor, client: &Client, error: &str) {
    let position = editor.center("sine");
    // An edit without effect is no edit, so this one goes to a place of its own.
    let edit = MOVE.replace("300", "360");
    let answer = ai::during(editor, || {
        client.call("apply_commands", &ai::batch(client, &[TOP], &edit))
    });
    assert_eq!(ai::error(answer), error);
    editor.steps(2);
    assert_eq!(editor.center("sine"), position);
}

#[test]
fn an_edit_waits_for_the_user_to_choose_between_files() {
    let refused = "[conflict error]: Cannot edit, files changed on disk, choice of user in editor \
                   first";
    let place = ai::place();
    let mut editor = place.open();
    let client = ai::admit(&mut editor, "Edit");
    // Without unsaved changes, the window offers the files.
    let text = place.read(TOP);
    place.edit(TOP, "at 40 50", "at 40 90");
    editor.signal();
    assert!(editor.has_part("Files changed on disk"));
    assert_refused(&mut editor, &client, refused);
    editor.press("Later");
    assert_refused(&mut editor, &client, refused);
    std::fs::write(place.path(TOP), &text).expect("file is writable");
    editor.signal();
    editor.settle();
    edit(&mut editor, &client);

    // With unsaved changes, it asks.
    place.edit(TOP, "at 40 50", "at 40 90");
    editor.signal();
    assert!(editor.has("The project has unsaved changes."));
    assert_refused(&mut editor, &client, refused);
    editor.press("Decide later");
    assert_refused(&mut editor, &client, refused);
    // Clients still read.
    ai::during(&mut editor, || client.json("get_project", &json!({})));
}

/// A change of the files that no signal has told yet counts as well.
#[test]
fn an_edit_and_a_signal_in_one_frame() {
    let place = ai::place();
    let mut editor = place.open();
    let client = ai::admit(&mut editor, "Edit");
    let arguments = ai::batch(&client, &[TOP], MOVE);
    place.edit(TOP, "at 40 50", "at 40 90");
    let wakes = ai::wakes(&editor);
    let error = thread::scope(|scope| {
        let call = scope.spawn(|| client.call("apply_commands", &arguments));
        wakes.recv().expect("edit arrives");
        editor.signal();
        call.join().expect("call has a result")
    });
    let error = ai::error(error);
    assert!(error.contains("files changed on disk"), "{error}");
    assert!(!editor.is_enabled("Undo"));
}

/// The user answers for the changes that the question lists.
#[test]
fn an_edit_waits_for_the_answer_to_a_question_about_the_changes() {
    let refused = "[conflict error]: Cannot edit, answer of user to question in editor first";
    let (place, other) = (ai::place(), Place::new());
    let mut editor = place.open();
    let client = ai::admit(&mut editor, "Edit");
    editor.drag("gen", vec2(-60.0, 40.0));
    editor.press("Build");
    assert!(editor.has("Save changes of bench-lib to build?"));
    assert_refused(&mut editor, &client, refused);
    editor.press("Cancel");
    *editor.choice.borrow_mut() = Some(other.path(PROJECT));
    editor.key(Modifiers::COMMAND, Key::O);
    assert!(editor.has("Save changes of bench-lib?"));
    assert_refused(&mut editor, &client, refused);
    editor.press("Cancel");
    edit(&mut editor, &client);
}

#[test]
fn the_level_and_the_project_limit_an_edit() {
    let place = ai::place();
    let mut editor = place.open();
    let client = ai::admit(&mut editor, "Read");
    assert!(editor.has_part("AI client: Read"));
    let call = |editor: &mut Editor| {
        ai::during(editor, || {
            client.call("apply_commands", &ai::batch(&client, &[TOP], MOVE))
        })
    };
    let error = ai::error(call(&mut editor));
    assert!(error.starts_with("[access error]"), "{error}");
    // Another level counts for the sessions that are there.
    ai::show(&mut editor);
    ai::choose(&mut editor, "Edit");
    ai::close(&mut editor);
    call(&mut editor)
        .expect("server answers")
        .expect("edit applies");
    ai::show(&mut editor);
    ai::choose(&mut editor, "Read");
    assert!(is_chosen(&editor, "Read"));
    ai::close(&mut editor);
    let error = ai::error(call(&mut editor));
    assert!(error.starts_with("[access error]"), "{error}");
}

#[test]
fn a_project_that_does_not_load_is_no_place_for_edits() {
    let place = ai::place();
    let mut editor = place.open();
    let client = ai::admit(&mut editor, "Edit");
    let arguments = ai::batch(&client, &[TOP], MOVE);
    place.edit(TOP, "block gen ", "block gen gen ");
    editor.signal();
    editor.press("Reload");
    editor.settle();
    let text = place.read(TOP);
    let answer = ai::during(&mut editor, || client.call("apply_commands", &arguments));
    let error = ai::error(answer);
    assert!(error.starts_with('['), "{error}");
    editor.settle();
    assert!(!editor.has_part("Unsaved changes"));
    assert_eq!(place.read(TOP), text);
}

#[test]
fn the_user_ends_the_sessions() {
    let place = ai::place();
    let mut editor = place.open();
    let client = ai::admit(&mut editor, "Edit");
    let first = ai::token(&place);
    ai::show(&mut editor);
    editor.press("New token");
    assert!(editor.has("New token, all sessions ended"));
    assert_ne!(ai::token(&place), first);
    ai::wait_until(&mut editor, |editor| editor.has_part("no call yet"));
    let old = ai::during(&mut editor, || client.call("get_project", &json!({})));
    let error = old.expect_err("token is not valid").to_string();
    assert!(error.starts_with("status 401"), "{error}");
    // The new configuration leads to the same port.
    let mut next = ai::configured(&mut editor);
    assert_eq!(next.address, client.address);
    assert_eq!(next.token, ai::token(&place));
    // A session does not outlive the token either.
    next.session.clone_from(&client.session);
    let stale = ai::during(&mut editor, || next.call("get_project", &json!({})));
    let error = stale.expect_err("session has ended").to_string();
    assert!(error.starts_with("status 404"), "{error}");
    next.session = None;
    ai::during(&mut editor, || next.open()).expect("server answers");
    ai::during(&mut editor, || next.json("get_project", &json!({})));

    ai::choose(&mut editor, "Off");
    assert!(is_chosen(&editor, "Off") && !editor.has_part("AI client:"));
    assert_ended(&mut editor, &next);
}

/// The window decides about an edit; once the access has ended there is nothing to decide.
#[test]
fn an_edit_that_waits_ends_with_the_access() {
    let place = ai::place();
    let mut editor = place.open();
    let client = ai::admit(&mut editor, "Edit");
    let arguments = ai::batch(&client, &[TOP], MOVE);
    let other = ai::place();
    *editor.choice.borrow_mut() = Some(other.path(PROJECT));
    let wakes = ai::wakes(&editor);
    let start = Instant::now();
    let answer = thread::scope(|scope| {
        let call = scope.spawn(|| client.call("apply_commands", &arguments));
        wakes.recv().expect("edit arrives");
        // The window goes without another frame.
        drop(editor);
        call.join().expect("call has a result")
    });
    // Without an answer, the server has ended before.
    if let Ok(answer) = answer {
        let error = answer.expect_err("edit is lost");
        assert!(error.starts_with("[access error]"), "{error}");
    }
    assert!(start.elapsed() < Duration::from_secs(4), "nothing waits");
}

/// A window without frames, as one of a suspended session.
#[test]
fn an_edit_without_an_answer_of_the_window_is_dropped() {
    let place = ai::place();
    let mut editor = place.open();
    let client = ai::admit(&mut editor, "Edit");
    let position = editor.center("sine");
    let start = Instant::now();
    let answer = client.call("apply_commands", &ai::batch(&client, &[TOP], MOVE));
    let passed = start.elapsed();
    assert_eq!(
        ai::error(answer),
        "[editor error]: Missing answer of window, edit dropped"
    );
    assert!((4..15).contains(&passed.as_secs()), "{passed:?}");
    // The window does not catch up on it.
    editor.settle();
    assert_eq!(editor.center("sine"), position);
    assert!(!editor.is_enabled("Undo"));
    edit(&mut editor, &client);
    assert!(editor.is_enabled("Undo"));
}

/// Lets the user edit while an edit of the client waits for the window.
fn meet(user: &str) -> (Place, Editor, Result<String, String>) {
    let place = ai::place();
    let mut editor = place.open();
    let client = ai::admit(&mut editor, "Edit");
    let arguments = ai::batch(&client, &[TOP], MOVE);
    let wakes = ai::wakes(&editor);
    let answer = thread::scope(|scope| {
        let call = scope.spawn(|| client.call("apply_commands", &arguments));
        wakes.recv().expect("edit arrives");
        // The change comes before the frame that would take the edit.
        editor.apply(user);
        while !call.is_finished() {
            editor.steps(1);
            thread::sleep(Duration::from_millis(1));
        }
        call.join().expect("call has a result")
    });
    editor.settle();
    ai::notice(&mut editor);
    (place, editor, answer.expect("server answers"))
}

#[test]
fn an_edit_that_meets_one_of_the_user_starts_again() {
    let (place, mut editor, answer) =
        meet(r#"[{"op": "set_value", "name": "gen/amp", "value": 0.125}]"#);
    answer.expect("the other file does not matter");
    editor.save();
    assert!(place.read(TOP).contains("at 240 300"));
    assert!(place.read(VALUES).contains("0.125"));

    // The file of the edit is another one by now.
    let (place, mut editor, answer) =
        meet(r#"[{"op": "move_block", "in": "system.nfgraph", "name": "sine", "at": [240, 180]}]"#);
    let error = answer.expect_err("the graph has changed");
    assert!(error.starts_with("[conflict error]"), "{error}");
    editor.save();
    assert!(place.read(TOP).contains("at 240 180"));
}

#[test]
fn a_port_in_use_has_a_way_out() {
    let place = ai::place();
    let mut editor = place.open();
    let used = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("system has a port");
    let port = used.local_addr().expect("listener has an address").port();
    ai::show(&mut editor);
    editor.enter("Port", &port.to_string());
    assert!(editor.has(&format!("http://127.0.0.1:{port}/mcp")));
    ai::choose(&mut editor, "Edit");
    assert!(!editor.is_enabled_field("Port"));
    ai::wait_until(&mut editor, |editor| editor.has("Use free port"));
    let error = format!("[io error]: Cannot listen, port {port} in use");
    assert!(editor.has(&error));
    // Nobody has access, and the sign tells why.
    assert!(is_chosen(&editor, "Off") && editor.has_part("AI client: failed"));
    ai::close(&mut editor);
    let sign = editor.harness.get_by_label_contains("AI client: failed");
    let place_of_sign = sign.rect().center();
    editor.pointer(place_of_sign);
    editor.wait(1.0);
    assert!(editor.has(&error));
    editor.click_at(place_of_sign);
    editor.press("Use free port");
    ai::wait_until(&mut editor, |editor| editor.has_part("AI client: Edit"));
    let client = ai::configured(&mut editor);
    assert_ne!(client.address.port(), port);
    // The choice of the user stays for the next run.
    drop(editor);
    let mut editor = place.open();
    ai::show(&mut editor);
    assert_eq!(editor.value("Port"), port.to_string());
}

#[test]
fn a_port_has_a_range() {
    let mut editor = Place::new().open();
    ai::show(&mut editor);
    for port in ["", "0", "80", "65536", "x"] {
        editor.type_into("Port", port);
        assert!(editor.has("[port error]: Invalid port, range 1024 to 65535"));
        assert!(!editor.is_enabled("Copy configuration"));
        let harness = &editor.harness;
        let edit = harness.get_by_role_and_label(Role::RadioButton, "Edit");
        assert!(edit.accesskit_node().is_disabled());
    }
}

#[test]
fn the_token_is_in_the_configuration_only() {
    let place = ai::place();
    let mut editor = place.open();
    ai::show(&mut editor);
    ai::switch_on(&mut editor, "Edit");
    let client = ai::configured(&mut editor);
    let token = ai::token(&place);
    assert_eq!(client.token, token);
    assert!(editor.has("Copied configuration"));
    let path = place.state.path().join("client-token");
    let mode = |path| {
        std::fs::metadata(path)
            .expect("file exists")
            .permissions()
            .mode()
    };
    assert_eq!(mode(&path) & 0o777, 0o600);
    let is_shown = |editor: &Editor| {
        let shapes = format!("{:?}", editor.harness.output().shapes);
        // The title is one of the commands.
        let viewports = editor.harness.output().viewport_output.values();
        let commands: Vec<_> = viewports.flat_map(|viewport| &viewport.commands).collect();
        assert!(!editor.has_part(&token));
        shapes.contains(&token) || format!("{commands:?}").contains(&token)
    };
    assert!(!is_shown(&editor));
    editor.press("New token");
    assert!(!is_shown(&editor));

    // The same for a token that cannot be used.
    ai::choose(&mut editor, "Off");
    std::fs::remove_file(&path).expect("file is removable");
    std::fs::create_dir(&path).expect("directory is writable");
    editor.press("Copy configuration");
    editor.steps(3);
    assert!(editor.has_part("[state error]") && !is_shown(&editor));
    ai::choose(&mut editor, "Edit");
    editor.steps(3);
    assert!(editor.has_part("AI client: failed") && is_chosen(&editor, "Off"));
}

/// Clients without a pause must not keep the window busy.
#[test]
fn reads_need_no_frames() {
    let place = ai::place();
    let mut editor = place.open();
    let client = ai::admit(&mut editor, "Edit");
    let wakes = ai::wakes(&editor);
    for _ in 0..20 {
        client.json("get_graph", &json!({"graph": "system.nfgraph"}));
        client.json("get_diagnostics", &json!({}));
    }
    assert!(wakes.try_recv().is_err(), "nothing wakes the window");
    editor.steps(2);
    let outputs = &editor.harness.output().viewport_output;
    let delay = outputs[&ViewportId::ROOT].repaint_delay;
    assert!(delay > Duration::from_secs(1), "{delay:?}");
}

/// Its time stands still, so nothing that waits for time happens.
#[test]
fn an_edit_in_a_hidden_window_is_not_lost() {
    let place = ai::place();
    let mut editor = place.open();
    let client = ai::admit(&mut editor, "Edit");
    let input = editor.harness.input_mut();
    let viewport = input.viewports.get_mut(&ViewportId::ROOT);
    viewport.expect("window has a state").minimized = Some(true);
    assert!(place.recovery().is_empty());
    let arguments = ai::batch(&client, &[TOP], MOVE);
    ai::edit_with(&mut editor, &client, &arguments, |editor| editor.steps(1));
    assert_eq!(place.recovery().len(), 1);
}

#[test]
fn a_project_without_levels_says_so() {
    let place = ai::place();
    let text = place.read(PROJECT).replace("ai default=edit\n", "");
    std::fs::write(place.path(PROJECT), text).expect("file is writable");
    let mut editor = place.open();
    ai::show(&mut editor);
    assert!(editor.has_part("read everything and change nothing"));
    assert!(editor.has_part("[access error]: Cannot change "));
    let place = ai::place();
    let mut editor = place.open();
    ai::show(&mut editor);
    assert!(!editor.has_part("change nothing"));
}
