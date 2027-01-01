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

//! AI client of an editor without a display. Its calls run beside the window, which goes on
//! with its frames.

// Every test program compiles the module and uses a part of it.
#![allow(dead_code)]

#[path = "../../../nf-mcp/tests/client/mod.rs"]
pub mod client;

#[path = "items.rs"]
pub mod items;

use std::net::{Ipv4Addr, TcpListener};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use std::{fs, io, thread};

use eframe::egui::accesskit::{Role, Toggled};
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::{Value, json};

use crate::support::{Editor, PROJECT, Place};
pub use client::Client;

/// Longest time for anything that a test waits for.
const PATIENCE: Duration = Duration::from_secs(30);

/// Lets clients edit every file that a user can edit.
pub fn allow(place: &Place, project: &str) {
    let text = place.read(project);
    let end = text.find("\nai ").unwrap_or(text.len());
    let text = format!("{}\nai default=edit\n", &text[..end]);
    fs::write(place.path(project), text).expect("file is writable");
}

/// Creates the project with two library instances, which lets clients edit.
pub fn place() -> Place {
    let place = Place::new();
    allow(&place, PROJECT);
    place
}

/// Returns the token in the file of the editor.
pub fn token(place: &Place) -> String {
    let path = place.state.path().join("client-token");
    let text = fs::read_to_string(path).expect("token is readable");
    text.trim().to_owned()
}

/// Shows the dialog for the access.
pub fn show(editor: &mut Editor) {
    editor.click("Menu");
    editor.press("AI client");
    assert!(editor.has("Copy configuration"));
}

/// Shows frames until `is_done`.
#[track_caller]
pub fn wait_until(editor: &mut Editor, is_done: impl Fn(&Editor) -> bool) {
    let end = Instant::now() + PATIENCE;
    while !is_done(editor) {
        assert!(Instant::now() < end, "nothing happens");
        editor.steps(1);
        thread::sleep(Duration::from_millis(1));
    }
    // A dialog that has grown needs frames to find its place.
    editor.steps(3);
}

/// Switches the access on in the open dialog. A port of the system is the only one that is
/// free for sure, and the dialog offers it when the chosen one is in use.
pub fn switch_on(editor: &mut Editor, level: &str) {
    let used = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("system has a port");
    let port = used.local_addr().expect("listener has an address").port();
    editor.enter("Port", &port.to_string());
    choose(editor, level);
    wait_until(editor, |editor| editor.has("Use free port"));
    editor.press("Use free port");
    wait_until(editor, |editor| editor.has_part("no call yet"));
}

/// Chooses a level in the open dialog.
pub fn choose(editor: &mut Editor, level: &str) {
    editor.press_radio(level);
    editor.steps(3);
}

/// Name of the switch for the device in the dialog.
pub const DEVICE: &str = "Read connected device";

/// Returns whether the switch for the device is on in the open dialog.
pub fn reads_device(editor: &Editor) -> bool {
    let harness = &editor.harness;
    let switch = harness.get_by_role_and_label(Role::CheckBox, DEVICE);
    switch.accesskit_node().toggled() == Some(Toggled::True)
}

/// Presses the switch for the device through the dialog.
pub fn switch_device(editor: &mut Editor) {
    show(editor);
    let before = reads_device(editor);
    editor.click(DEVICE);
    assert_ne!(reads_device(editor), before);
    close(editor);
}

/// Closes the dialog with its button, which each panel has as well.
pub fn close(editor: &mut Editor) {
    let buttons = editor
        .harness
        .query_all_by_role_and_label(Role::Button, "Close");
    // The dialog is above the panels.
    buttons.last().expect("dialog has the button").click();
    editor.steps(3);
    assert!(!editor.has("Copy configuration"));
}

/// Copies the configuration of the open dialog, and returns a client with it.
pub fn configured(editor: &mut Editor) -> Client {
    let copied = editor.clipboard(|harness| {
        harness.get_by_label("Copy configuration").click();
    });
    let copied: Value = serde_json::from_str(&copied.expect("text is copied")).expect("JSON");
    let server = &copied["mcpServers"]["nodeflight-editor"];
    assert_eq!(server["type"], "http");
    let url = server["url"].as_str().expect("server has an address");
    let address = url
        .strip_prefix("http://")
        .and_then(|url| url.strip_suffix("/mcp"));
    let address = address.expect("address has the form").parse();
    let secret = server["headers"]["Authorization"].as_str();
    let secret = secret.and_then(|text| text.strip_prefix("Bearer "));
    Client::new(
        address.expect("address is one of a socket"),
        secret.expect("header has the token"),
    )
}

/// Lets a client in through the dialog, which closes again.
pub fn admit(editor: &mut Editor, level: &str) -> Client {
    show(editor);
    switch_on(editor, level);
    let mut client = configured(editor);
    close(editor);
    client.open().expect("server answers");
    assert!(client.session.is_some());
    // The first call lets the window show the time.
    during(editor, || client.json("get_steps", &json!({})));
    editor.settle();
    client
}

/// Runs calls while the window shows frames.
#[track_caller]
pub fn during<T: Send>(editor: &mut Editor, calls: impl FnOnce() -> T + Send) -> T {
    during_with(editor, calls, |_| {})
}

/// Runs calls while the window shows frames, and does a step after each of them.
#[track_caller]
pub fn during_with<T: Send>(
    editor: &mut Editor,
    calls: impl FnOnce() -> T + Send,
    mut step: impl FnMut(&mut Editor),
) -> T {
    thread::scope(|scope| {
        let calls = scope.spawn(calls);
        let end = Instant::now() + PATIENCE;
        while !calls.is_finished() {
            assert!(Instant::now() < end, "call has no end");
            editor.steps(1);
            step(editor);
            thread::sleep(Duration::from_millis(1));
        }
        calls.join().expect("calls have a result")
    })
}

/// Returns the present revision of a file.
pub fn revision(client: &Client, path: &str) -> Value {
    let answer = client.call("read_file", &json!({"path": path}));
    let text = answer.expect("server answers").expect("file is readable");
    let place = serde_json::Deserializer::from_str(&text).into_iter::<Value>();
    let place = place
        .map_while(Result::ok)
        .next()
        .expect("answer has a head");
    place["revision"].clone()
}

/// Returns the arguments of an edit of the present state of files.
pub fn batch(client: &Client, paths: &[&str], commands: &str) -> Value {
    let revisions = paths
        .iter()
        .map(|path| ((*path).to_owned(), revision(client, path)));
    let revisions: serde_json::Map<_, _> = revisions.collect();
    let commands: Value = serde_json::from_str(commands).expect("commands are JSON");
    json!({"label": "Tidy", "commands": commands, "revision": revisions})
}

/// Edits files, and shows the result.
#[track_caller]
pub fn edit(editor: &mut Editor, client: &Client, paths: &[&str], commands: &str) -> Value {
    let calls = || client.json("apply_commands", &batch(client, paths, commands));
    let answer = during(editor, calls);
    editor.steps(2);
    answer
}

/// Lets the time pass in which the actions of the user are refused after a change of a client.
pub fn notice(editor: &mut Editor) {
    editor.wait(0.6);
}

/// Returns whether the tooltip of a button names the step of [`batch`].
pub fn is_named(editor: &mut Editor, button: &str) -> bool {
    let position = editor.center(button);
    editor.pointer(position + eframe::egui::vec2(0.0, 80.0));
    editor.wait(1.0);
    editor.pointer(position);
    editor.wait(1.0);
    editor.has_part("Tidy (AI client)")
}

/// Returns the error of a call.
#[track_caller]
pub fn error(answer: io::Result<Result<String, String>>) -> String {
    answer.expect("server answers").expect_err("call fails")
}

/// Returns a signal for each time that something wakes the resting window.
pub fn wakes(editor: &Editor) -> Receiver<()> {
    let (sender, wakes) = channel();
    editor
        .harness
        .ctx
        .set_request_repaint_callback(move |info| {
            if info.delay.is_zero() {
                let _ = sender.send(());
            }
        });
    wakes
}

/// Lets a call arrive in the first frame of `action`. A window that has a
/// frame due already tells of no other wake, and the call waits for it long enough.
#[track_caller]
pub fn call_with(
    editor: &mut Editor,
    client: &Client,
    tool: &str,
    arguments: &Value,
    action: impl FnOnce(&mut Editor),
) -> io::Result<Result<String, String>> {
    editor.steps(5);
    let wakes = wakes(editor);
    thread::scope(|scope| {
        let call = scope.spawn(|| client.call(tool, arguments));
        let _ = wakes.recv_timeout(Duration::from_secs(2));
        action(editor);
        call.join().expect("call has a result")
    })
}

/// Lets an edit arrive in the first frame of `action`.
#[track_caller]
pub fn edit_with(
    editor: &mut Editor,
    client: &Client,
    arguments: &Value,
    action: impl FnOnce(&mut Editor),
) {
    let answer = call_with(editor, client, "apply_commands", arguments, action);
    answer.expect("server answers").expect("edit is taken");
}
