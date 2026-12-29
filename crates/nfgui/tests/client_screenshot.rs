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

//! Pictures of the window for AI clients. The harness renders the frames that the window
//! asks for, without a display.

mod support;

#[path = "support/ai.rs"]
mod ai;
#[path = "support/device.rs"]
mod device;

use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use eframe::egui::accesskit::Role;
use eframe::egui::{Key, Modifiers, Rect, ViewportId, vec2};
use egui_kittest::kittest::Queryable;
use image::RgbImage;
use serde_json::{Value, json};
use support::{Editor, PROJECT, Place, TOP};

use ai::client::Client;
use ai::items;
use device::{Bench, usb};

const HIDDEN: &str = "[view error]: Cannot take screenshot, window hidden";
const MOVE: &str =
    r#"[{"op": "move_block", "in": "system.nfgraph", "name": "gen", "at": [40, 300]}]"#;

fn open(level: &str) -> (Place, Editor, Client) {
    let place = ai::place();
    let mut editor = place.open();
    let client = ai::admit(&mut editor, level);
    // The message about the copied configuration fades, which makes pictures differ.
    editor.wait(10.0);
    (place, editor, client)
}

/// Calls the tool, and returns the text and the picture, or the error.
fn call(client: &Client) -> Result<(Value, RgbImage), String> {
    let result = client.result("get_screenshot", &json!({}));
    let result = result.expect("server answers");
    let text = result["content"][0]["text"].as_str();
    let text = text.expect("first block is a text");
    if result["isError"] == true {
        return Err(text.to_owned());
    }
    let block = &result["content"][1];
    assert_eq!(
        (&block["type"], &block["mimeType"]),
        (&json!("image"), &json!("image/png"))
    );
    let data = block["data"].as_str().expect("block has data");
    let data = BASE64_STANDARD.decode(data).expect("data is Base64");
    let picture = image::load_from_memory(&data).expect("data is a PNG");
    let head = serde_json::from_str(text).expect("text is JSON");
    Ok((head, picture.to_rgb8()))
}

#[track_caller]
fn shoot(editor: &mut Editor, client: &Client) -> RgbImage {
    let (_, picture) = ai::during(editor, || call(client)).expect("window has a picture");
    picture
}

/// Returns what is on the window now.
fn shown(editor: &mut Editor) -> RgbImage {
    let image = editor.harness.render().expect("harness can render");
    image::DynamicImage::ImageRgba8(image).to_rgb8()
}

fn set_hidden(editor: &mut Editor, is_hidden: bool) {
    let viewports = &mut editor.harness.input_mut().viewports;
    let viewport = viewports.get_mut(&ViewportId::ROOT);
    viewport.expect("window has a state").minimized = Some(is_hidden);
}

#[test]
fn a_picture_shows_the_window_after_the_last_answer() {
    let (_place, mut editor, client) = open("Edit");
    let answer = ai::during(&mut editor, || call(&client));
    let (head, before) = answer.expect("window has a picture");
    assert_eq!(
        head,
        json!({"size": [1200, 760], "window": [1200, 760], "scale": 1.0})
    );
    assert_eq!(before.dimensions(), (1200, 760));
    assert!(before == shown(&mut editor));

    // The calls follow each other without a pause.
    let edited = ai::during(&mut editor, || {
        client.json("apply_commands", &ai::batch(&client, &[TOP], MOVE));
        call(&client)
    });
    let (_, edited) = edited.expect("window has a picture");
    assert!(edited != before);
    editor.settle();
    let selected = ai::during(&mut editor, || {
        let revision = json!({TOP: ai::revision(&client, TOP)});
        let target = json!({"graph": TOP, "items": [{"block": "gen"}], "revision": revision});
        client.json("show", &target);
        call(&client)
    });
    let (_, selected) = selected.expect("window has a picture");
    assert!(selected != edited && selected == shown(&mut editor));
}

/// The user is not disturbed, whatever they are doing, and the picture has it.
#[test]
fn a_picture_shows_dialogs_menus_and_texts() {
    let place = items::place();
    let mut editor = place.start(Some(&place.path(items::PROJECT)));
    editor.harness.set_size(vec2(1500.0, 1300.0));
    editor.settle();
    let client = ai::admit(&mut editor, "Read");
    for state in items::busy() {
        println!("{}", state.name);
        editor.settle();
        let place = items::free(&editor);
        editor.click_at(place);
        let rest = shoot(&mut editor, &client);
        (state.begin)(&mut editor);
        let focus = |editor: &Editor| editor.harness.ctx.memory(|memory| memory.focused());
        let before = (focus(&editor), client.json("get_view", &json!({})));
        let picture = shoot(&mut editor, &client);
        assert!(picture != rest, "{}", state.name);
        let after = (focus(&editor), client.json("get_view", &json!({})));
        assert_eq!(after, before, "{}", state.name);
        (state.end)(&mut editor);
        editor.settle();
        assert!(!editor.is_enabled("Undo"), "{}", state.name);
    }
}

/// The part with the focus of the keyboard keeps it, and its frame is in the picture.
#[test]
fn a_picture_shows_the_part_with_the_focus() {
    let (_place, mut editor, client) = open("Read");
    let rest = shoot(&mut editor, &client);
    let mut holders = Vec::new();
    for _ in 0..5 {
        editor.key(Modifiers::NONE, Key::F6);
        let focused = |editor: &Editor| editor.harness.ctx.memory(|memory| memory.focused());
        let holder = focused(&editor);
        assert!(holder.is_some() && !holders.contains(&holder));
        let picture = shoot(&mut editor, &client);
        assert_eq!(focused(&editor), holder);
        let pixels = picture.pixels().zip(rest.pixels());
        // The frame of the smallest part has more pixels than that.
        assert!(pixels.filter(|(new, old)| new != old).count() > 1000);
        assert!(picture == shown(&mut editor));
        holders.push(holder);
    }
}

/// Returns the colour that a place has all over; `None` for one with several colours.
fn color_of(picture: &RgbImage, place: Rect) -> Option<[u8; 3]> {
    let place = place.shrink(2.0);
    let columns = place.left() as u32..place.right() as u32;
    let mut colors = columns.flat_map(|x| {
        let rows = place.top() as u32..place.bottom() as u32;
        rows.map(move |y| picture.get_pixel(x, y).0)
    });
    let first = colors.next().expect("place has pixels");
    colors.all(|color| color == first).then_some(first)
}

/// Clients learn nothing of the device. The panel, the text in the status bar and the dialog
/// with the ports are covered, and the rest of the window is not.
#[test]
fn a_picture_has_nothing_of_the_device() {
    const COVER: Option<[u8; 3]> = Some([160; 3]);
    let place = ai::place();
    let bench = Bench::running("gui_picture", &place);
    let mut editor = bench.open(&place);
    let client = ai::admit(&mut editor, "Read");
    editor.wait(10.0);
    let button = |editor: &Editor, name: &str| {
        let node = editor.harness.get_by_role_and_label(Role::Button, name);
        node.rect()
    };

    // Without a device, there is nothing to cover.
    editor.click("Device");
    let bar = button(&editor, "Not connected");
    let picture = shoot(&mut editor, &client);
    assert!(picture == shown(&mut editor));
    assert_eq!(color_of(&picture, bar), None);

    bench.set_ports(vec![usb("sim", "Probe", "77")]);
    device::ask(&mut editor);
    let radio = editor.harness.get_by_role(Role::RadioButton).rect();
    let picture = shoot(&mut editor, &client);
    assert_eq!(color_of(&picture, radio), COVER);
    assert_eq!(color_of(&shown(&mut editor), radio), None);
    editor.press("Cancel");

    bench.connect(&mut editor);
    let bar = button(&editor, "nodeflight-stm32f746xg: runs the project");
    let chip = editor.harness.get_by_label("a1b2").rect();
    let end = button(&editor, "Disconnect");
    let graph = editor.harness.get_by_label("gen").rect();
    let picture = shoot(&mut editor, &client);
    for private in [bar, chip, end] {
        assert_eq!(color_of(&picture, private), COVER, "{private}");
        assert_eq!(color_of(&shown(&mut editor), private), None);
    }
    assert_eq!(color_of(&picture, graph), None);

    // Behind another tab, only the status bar has something of it.
    editor.click("Inspector");
    let picture = shoot(&mut editor, &client);
    assert_eq!(color_of(&picture, bar), COVER);
    assert_eq!(
        color_of(&picture, editor.harness.get_by_label("gen").rect()),
        None
    );
    assert_ne!(color_of(&picture, chip), COVER);
}

#[test]
fn a_large_window_is_scaled_down() {
    let (_place, mut editor, client) = open("Read");
    editor.harness.set_size(vec2(1960.0, 700.0));
    editor.steps(3);
    let answer = ai::during(&mut editor, || call(&client));
    let (head, picture) = answer.expect("window has a picture");
    assert_eq!(
        head,
        json!({"size": [1568, 560], "window": [1960, 700], "scale": 0.8})
    );
    assert_eq!(picture.dimensions(), (1568, 560));
}

#[test]
fn a_hidden_window_refuses_at_once() {
    let (_place, mut editor, client) = open("Read");
    set_hidden(&mut editor, true);
    editor.steps(3);
    let begin = Instant::now();
    let answer = ai::during(&mut editor, || call(&client));
    assert_eq!(answer.expect_err("window has no frame"), HIDDEN);
    assert!(begin.elapsed() < Duration::from_secs(2));
    set_hidden(&mut editor, false);
    editor.steps(2);
    shoot(&mut editor, &client);

    // The window goes away while the call waits for its frames.
    let answer = with(&mut editor, &client, |editor| {
        editor.steps(3);
        set_hidden(editor, true);
        editor.steps(3);
    });
    assert_eq!(answer.expect_err("window has no frame"), HIDDEN);
}

/// Lets a call arrive in the first frame of `action`.
fn with(
    editor: &mut Editor,
    client: &Client,
    action: impl FnOnce(&mut Editor),
) -> Result<(Value, RgbImage), String> {
    editor.steps(5);
    let wakes = ai::wakes(editor);
    thread::scope(|scope| {
        let call = scope.spawn(|| call(client));
        let _ = wakes.recv_timeout(Duration::from_secs(2));
        action(editor);
        call.join().expect("call has a result")
    })
}

#[test]
fn several_calls_get_a_picture_each() {
    let (_place, mut editor, client) = open("Read");
    let mut other = Client::new(client.address, &client.token);
    ai::during(&mut editor, || other.open()).expect("server answers");
    assert_ne!(other.session, client.session);
    let pictures = ai::during(&mut editor, || {
        thread::scope(|scope| {
            let calls = [&client, &other, &client, &other];
            let calls = calls.map(|client| scope.spawn(move || call(client)));
            calls.map(|call| call.join().expect("call has a result"))
        })
    });
    let present = shown(&mut editor);
    for picture in pictures {
        let (_, picture) = picture.expect("window has a picture");
        assert!(picture == present);
    }
}

/// A window can stop its frames without a word. The next call gets its own picture.
#[test]
fn a_call_that_has_given_up_leaves_no_picture() {
    let (_place, mut editor, client) = open("Read");
    let silent = "[editor error]: Missing picture of window";
    // The window has not taken the call on, or it has and shows no further frame.
    for frames in [0, 2] {
        let answer = with(&mut editor, &client, |editor| editor.steps(frames));
        assert_eq!(answer.expect_err("window rests"), silent);
        editor.wait(0.5);
        editor.click("Variables");
        let picture = shoot(&mut editor, &client);
        assert!(picture == shown(&mut editor));
        editor.click("Problems");
    }
}

#[test]
fn no_picture_leaves_after_the_end_of_the_access() {
    let (_place, mut editor, client) = open("Read");
    ai::show(&mut editor);
    editor.steps(5);
    let wakes = ai::wakes(&editor);
    let result = thread::scope(|scope| {
        let call = scope.spawn(|| client.result("get_screenshot", &json!({})));
        let _ = wakes.recv_timeout(Duration::from_secs(2));
        editor.press_radio("Off");
        editor.steps(30);
        call.join().expect("call has a result")
    });
    // The connection can end before the answer.
    if let Ok(result) = result {
        let error = "[access error]: Cannot access project, access ended";
        assert_eq!(result["content"], json!([{"type": "text", "text": error}]));
    }
}

/// The dialog has the token for the clipboard only.
#[test]
fn no_dialog_shows_the_token() {
    let (place, mut editor, client) = open("Read");
    ai::show(&mut editor);
    let token = ai::token(&place);
    assert!(place.path(PROJECT).exists() && token.len() == 64);
    for button in ["Copy configuration", "New token"] {
        let place = editor.center(button);
        editor.pointer(place);
        editor.wait(1.0);
        assert!(!editor.has_part(&token[..8]), "{button}");
    }
    editor.press("Copy configuration");
    editor.wait(0.5);
    assert!(!editor.has_part(&token[..8]));
    shoot(&mut editor, &client);
}
