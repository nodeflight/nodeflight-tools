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

use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use eframe::egui::accesskit::Role;
use eframe::egui::{Event, Key, Modifiers, Order, Rect, Shape, ViewportId, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use image::RgbImage;
use nfcp::simulator::SignalOutput;
use nfgui::ViewCommand;
use serde_json::{Value, json};
use support::{Editor, PROJECT, Place, TOP};

use ai::client::Client;
use ai::items;
use device::{Bench, usb};

const HIDDEN: &str = "[view error]: Cannot take screenshot, window hidden";
const MOVE: &str =
    r#"[{"op": "move_block", "in": "system.nfgraph", "name": "gen", "at": [40, 300]}]"#;

/// Lets a client in. The harness starts its renderer with the first picture, which can take
/// seconds. A window has its renderer before a client can call, so the time limit of a call
/// does not include the start.
fn admit(editor: &mut Editor, level: &str) -> Client {
    shown(editor);
    ai::admit(editor, level)
}

fn open(level: &str) -> (Place, Editor, Client) {
    let place = ai::place();
    let mut editor = place.open();
    let client = admit(&mut editor, level);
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

/// Returns the same while the device goes on. A picture can take longer than a value is fresh.
fn shoot_live(editor: &mut Editor, client: &Client, bench: &Bench) -> RgbImage {
    const TICK: Duration = Duration::from_millis(50);
    let (picture_ends, end) = mpsc::channel::<()>();
    thread::scope(|scope| {
        scope.spawn(move || {
            while end.recv_timeout(TICK) == Err(RecvTimeoutError::Timeout) {
                bench.pass(TICK);
            }
        });
        // It ends the thread also when the picture fails.
        let _picture_ends = picture_ends;
        shoot(editor, client)
    })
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
    ai::during(&mut editor, || {
        let revision = json!({TOP: ai::revision(&client, TOP)});
        let target = json!({"graph": TOP, "items": [{"block": "gen"}], "revision": revision});
        client.json("show", &target)
    });
    // The buttons of the inspector are dimmed at first.
    editor.wait(0.6);
    let selected = shoot(&mut editor, &client);
    assert!(selected != edited && selected == shown(&mut editor));
}

/// The user is not disturbed, whatever they are doing, and the picture has it.
#[test]
fn a_picture_shows_dialogs_menus_and_texts() {
    let place = items::place();
    let mut editor = place.start(Some(&place.path(items::PROJECT)));
    editor.harness.set_size(vec2(1500.0, 1300.0));
    editor.settle();
    let client = admit(&mut editor, "Read");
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

/// A picture has nothing of the device. The panel, the text in the status bar and the dialog
/// with the ports are covered, and the rest of the window is not.
#[test]
fn a_picture_has_nothing_of_the_device() {
    const COVER: Option<[u8; 3]> = Some([160; 3]);
    let place = ai::place();
    let bench = Bench::running("gui_picture", &place);
    let mut editor = bench.open(&place);
    let client = admit(&mut editor, "Read");
    // The switch for the reads of the device uncovers nothing.
    ai::switch_device(&mut editor);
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
    let chip = editor.harness.get_by_label("B2A1").rect();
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
fn a_picture_has_no_value_of_a_wire() {
    const COVER: Option<[u8; 3]> = Some([160; 3]);
    let place = ai::place();
    let bench = Bench::running("gui_picture_live", &place);
    bench.monitor(&[16], &[("gen/add.out", SignalOutput::Float(|_| 12.34))]);
    let mut editor = bench.open(&place);
    let client = admit(&mut editor, "Read");
    editor.wait(10.0);
    bench.connect(&mut editor);
    let app = editor.harness.state_mut();
    app.view(ViewCommand::ShowLiveValues(true))
        .expect("switch is there");
    let value = |editor: &Editor| {
        let shapes = editor.harness.output().shapes.iter();
        let mut places = shapes.filter_map(|clipped| match &clipped.shape {
            Shape::Text(text) if text.galley.text() == "12.34" => Some(text.visual_bounding_rect()),
            _ => None,
        });
        places.next()
    };
    bench.pass_until(&mut editor, |editor| value(editor).is_some());
    let own = value(&editor).expect("value is there");
    let name = editor.harness.get_by_label("gen").rect();
    assert!(!name.contains_rect(own));
    let picture = shoot_live(&mut editor, &client, &bench);
    assert_eq!(color_of(&picture, own), COVER);
    assert_eq!(color_of(&shown(&mut editor), own), None);
    assert_eq!(color_of(&picture, name), None);

    editor.press("Disconnect");
    editor.settle();
    let picture = shoot(&mut editor, &client);
    assert_ne!(color_of(&picture, own), COVER);
}

/// The tooltip of a wire has its value also at a zoom at which the wire has none.
#[test]
fn a_picture_has_no_value_in_the_tooltip_of_a_wire() {
    const COVER: Option<[u8; 3]> = Some([160; 3]);
    let place = ai::place();
    let bench = Bench::running("gui_picture_wire_tooltip", &place);
    bench.monitor(&[16], &[("gen/add.out", SignalOutput::Float(|_| 12.34))]);
    let mut editor = bench.open(&place);
    let client = admit(&mut editor, "Read");
    editor.wait(10.0);
    bench.connect(&mut editor);
    let app = editor.harness.state_mut();
    app.view(ViewCommand::ShowLiveValues(true))
        .expect("switch is there");
    let tooltip = |editor: &Editor| {
        let shapes = editor.harness.output().shapes.iter();
        let mut places = shapes.filter_map(|clipped| match &clipped.shape {
            Shape::Text(text) if text.galley.text().contains("\nvalue 12.34") => {
                Some(text.visual_bounding_rect())
            }
            _ => None,
        });
        places.next()
    };
    let has_value = |editor: &Editor| {
        let mut shapes = editor.harness.output().shapes.iter();
        shapes.any(
            |clipped| matches!(&clipped.shape, Shape::Text(text) if text.galley.text() == "12.34"),
        )
    };
    bench.pass_until(&mut editor, has_value);
    let port = editor.harness.get_by_label("gen: out").rect().center();
    // At a small zoom, the pointer still has to be off both ports of the wire.
    editor.pointer(port + vec2(40.0, 0.0));
    for zoom in [1.0, 0.5] {
        // The point under the pointer stays there.
        editor.harness.event(Event::Zoom(zoom));
        editor.steps(3);
        bench.pass_until(&mut editor, |editor| tooltip(editor).is_some());
        assert_eq!(has_value(&editor), zoom == 1.0);
        let own = tooltip(&editor).expect("tooltip is there");
        let picture = shoot_live(&mut editor, &client, &bench);
        assert_eq!(tooltip(&editor), Some(own), "{zoom}");
        assert_eq!(color_of(&picture, own), COVER, "{zoom}");
        assert_eq!(color_of(&shown(&mut editor), own), None, "{zoom}");
    }

    // The quantity alone tells nothing of the device.
    let app = editor.harness.state_mut();
    app.view(ViewCommand::ShowLiveValues(false))
        .expect("switch is there");
    editor.wait(1.0);
    let own = editor.painted("quantity ").place;
    let picture = shoot(&mut editor, &client);
    assert_ne!(color_of(&picture, own), COVER);
}

/// The lines of a device stay in the window without a connection, and so does a file of it.
#[test]
fn a_picture_has_neither_the_log_nor_a_file_of_the_device() {
    const COVER: Option<[u8; 3]> = Some([160; 3]);
    let place = ai::place();
    let bench = Bench::running("gui_picture_log", &place);
    let simulator = bench.device().simulator();
    simulator.put("/ext/log/a.txt", b"secret\nsecond line\n");
    let mut editor = bench.open(&place);
    let client = admit(&mut editor, "Read");
    editor.wait(10.0);
    let covers = |editor: &mut Editor, texts: &[&str]| {
        editor.pointer(eframe::egui::Pos2::ZERO);
        editor.settle();
        let places: Vec<Rect> = texts.iter().map(|text| place_of(editor, text)).collect();
        let picture = shoot(editor, &client);
        for (text, place) in texts.iter().zip(places) {
            assert_eq!(color_of(&picture, place), COVER, "{text}");
            assert_eq!(color_of(&shown(editor), place), None, "{text}");
        }
    };

    bench.connect(&mut editor);
    editor.click("Log");
    simulator.log("main", "secret of the log");
    bench.pass_until(&mut editor, |editor| editor.has_part("secret of the log"));
    covers(&mut editor, &["secret of the log", "-- Connected --"]);

    bench.pass_comparison(&mut editor);
    for (button, next) in [
        ("Open files", "Open /ext"),
        ("Open /ext", "Open /ext/log"),
        ("Open /ext/log", "Show /ext/log/a.txt"),
        ("Show /ext/log/a.txt", "second line"),
    ] {
        editor.click("Device");
        bench.act(&mut editor, button, next);
    }
    covers(&mut editor, &["second line", "/ext/log/a.txt", "19 bytes"]);
    editor.key(Modifiers::NONE, Key::Escape);

    editor.press("Disconnect");
    covers(&mut editor, &["secret of the log"]);
}

/// A tooltip can lie outside of the place that it belongs to.
#[test]
fn a_picture_has_no_tooltip_of_the_device() {
    const COVER: Option<[u8; 3]> = Some([160; 3]);
    const NAME: &str = "a-name-too-long-for-a-row-of-the-tree-in-panel";
    let place = ai::place();
    let bench = Bench::running("gui_picture_tooltip", &place);
    let simulator = bench.device().simulator();
    simulator.put(&format!("/ext/{NAME}"), b"");
    let mut editor = bench.open(&place);
    let client = admit(&mut editor, "Read");
    editor.wait(10.0);
    bench.connect(&mut editor);
    let covers = |editor: &mut Editor, button: &str, text: &str| {
        // The line about the age of the state moves the rows below it.
        editor.wait(4.0);
        let own = button_place(editor, button).expect("button is there");
        editor.pointer(own.center());
        editor.wait(2.0);
        let tooltip = place_of(editor, text);
        assert!(!own.intersects(tooltip), "{text}");
        let picture = shoot(editor, &client);
        assert_eq!(color_of(&picture, tooltip), COVER, "{text}");
        assert_eq!(color_of(&shown(editor), tooltip), None, "{text}");
    };
    let status = "nodeflight-stm32f746xg: runs the project";
    covers(&mut editor, status, status);

    bench.pass_comparison(&mut editor);
    for (button, next) in [
        ("Open files", "Open /ext".to_owned()),
        ("Open /ext", format!("Show /ext/{NAME}")),
    ] {
        editor.click("Device");
        bench.act(&mut editor, button, &next);
    }
    let file = format!("Show /ext/{NAME}");
    editor.reveal(&file);
    covers(&mut editor, &file, NAME);
}

/// The panels with the params show values of the device beside those of the project. Only the
/// former are covered, with their lists, reasons and tooltips.
#[test]
fn a_picture_has_no_value_of_the_device() {
    const COVER: Option<[u8; 3]> = Some([160; 3]);
    let place = ai::place();
    let param = "param on type=bool default=#true";
    place.edit(
        TOP,
        "\nblock fast_src",
        &format!("\n{param}\nblock fast_src"),
    );
    let bench = Bench::running("gui_picture_params", &place);
    let mut editor = bench.open(&place);
    let client = admit(&mut editor, "Read");
    editor.harness.set_size(vec2(1560.0, 900.0));
    editor.wait(10.0);
    bench.connect(&mut editor);
    let set = ["vars", "set", "lp/gain=12.5"];
    bench.device().run(&set).expect(0);
    let covered = |editor: &mut Editor, name: &str, place: Rect| {
        let picture = shoot(editor, &client);
        assert_eq!(color_of(&picture, place), COVER, "{name}");
        assert_eq!(color_of(&shown(editor), place), None, "{name}");
        picture
    };
    let covers = |editor: &mut Editor, name: &str| {
        editor.pointer(eframe::egui::Pos2::ZERO);
        editor.settle();
        editor.reveal(name);
        let own = editor.harness.get_by_label(name).rect();
        covered(editor, name, own);
        // The tooltip can lie over the rest of the window.
        editor.pointer(own.center());
        editor.wait(2.0);
        let context = editor.harness.ctx.clone();
        let tooltips = context.memory(|memory| {
            let layers = memory.areas().visible_layer_ids().into_iter();
            let layers = layers.filter(|layer| layer.order == Order::Tooltip);
            let places = layers.filter_map(|layer| memory.area_rect(layer.id));
            places.collect::<Vec<Rect>>()
        });
        assert!(!tooltips.is_empty(), "{name}");
        for tooltip in tooltips {
            covered(editor, name, tooltip);
        }
    };

    editor.click("Variables");
    let keep = "Keep variable lp/gain in project";
    bench.pass_until(&mut editor, |editor| editor.has(keep));
    let revert = "Revert variable lp/gain on device";
    for name in [
        "Device variable lp/gain",
        keep,
        revert,
        "Device variable gen/amp",
    ] {
        covers(&mut editor, name);
    }
    let own = editor.harness.get_by_label("Variable lp/gain").rect();
    let picture = shoot(&mut editor, &client);
    assert_ne!(color_of(&picture, own), COVER, "value of the project");
    // The mark of a block tells of the device as well.
    let block = editor.harness.get_by_label("lp").rect();
    editor.pointer(block.right_top() + vec2(5.0, -2.0));
    editor.wait(1.0);
    let note = place_of(&editor, "Other value on device, lp/gain");
    covered(&mut editor, "text of the mark", note);
    editor.type_into("Device variable lp/gain", "600");
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    let reason = place_of(&editor, "[range error]");
    covered(&mut editor, "reason in the table", reason);
    editor.key(Modifiers::NONE, Key::Escape);
    editor.settle();
    editor.reveal("Device variable on");
    editor.click("Device variable on");
    let line = button_place(&editor, "false").expect("list is open");
    covered(&mut editor, "list", line);
    editor.key(Modifiers::NONE, Key::Escape);

    editor.click("Inspector");
    editor.select("lp");
    editor.settle();
    for name in [
        "Device value of lp/gain",
        "Keep value of lp/gain in project",
        "Revert value of lp/gain on device",
    ] {
        covers(&mut editor, name);
    }
    editor.type_into("Device value of lp/gain", "600");
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    let reason = place_of(&editor, "[range error]");
    covered(&mut editor, "reason in the inspector", reason);
}

/// The file can come from a device. The list of its signals reaches out of the panel.
#[test]
fn a_picture_has_nothing_of_a_record() {
    let (place, mut editor, client) = open("Read");
    let path = place.state.path().join("secret.nfrec");
    std::fs::write(&path, b"NFREC").expect("file is written");
    editor.click("Plot");
    editor.choice.replace(Some(path.clone()));
    editor.press("Open record...");
    editor.until(|editor| editor.has_part("file secret.nfrec"));
    let covered = |editor: &mut Editor, part: &str| {
        let place = place_of(editor, part);
        let picture = shoot(editor, &client);
        assert!(color_of(&picture, place).is_some(), "{part} is covered");
    };
    covered(&mut editor, "file secret.nfrec");

    let channels = (0..40).map(|index| nf_record::Channel {
        name: nf_record::Name::new(format!("secret_{index}")).expect("name is valid"),
        value_type: nf_record::Type::Float,
    });
    let channels = nf_record::Channels::new(channels.collect()).expect("channels are valid");
    let header = nf_record::Header::new(channels);
    let record = nf_record::Writer::new(Vec::new(), &header).expect("header is written");
    let bytes = record.finish().expect("record is flushed");
    std::fs::write(&path, bytes).expect("file is written");
    editor.choice.replace(Some(path));
    editor.press("Open record...");
    editor.until(|editor| editor.has_part("Record secret.nfrec"));
    covered(&mut editor, "Record secret.nfrec");
    editor.click("Signals");
    editor.steps(3);
    let role = eframe::egui::accesskit::Role::CheckBox;
    let entry = editor.harness.get_by_role_and_label(role, "secret_2");
    let entry = entry.rect();
    let picture = shoot(&mut editor, &client);
    assert!(color_of(&picture, entry).is_some(), "the list is covered");
}

/// The path of the native firmware belongs to the computer, and errors of a run can name it.
#[test]
fn a_picture_has_nothing_of_the_native_firmware() {
    let (place, mut editor, client) = open("Read");
    let program = place.state.path().join("secret");
    editor.click("Menu");
    editor.press("Settings");
    editor.choice.replace(Some(program.clone()));
    editor.press("Choose native firmware...");
    editor.settle();
    let path = place_of(&editor, &program.display().to_string());
    let picture = shoot(&mut editor, &client);
    assert!(color_of(&picture, path).is_some(), "the path is covered");
    editor.key(Modifiers::NONE, Key::Escape);

    editor.click("Simulation");
    editor.wait_for("No scenarios in the directory of the project");
    let text = place_of(&editor, "No scenarios");
    let picture = shoot(&mut editor, &client);
    assert!(color_of(&picture, text).is_some(), "the panel is covered");
}

/// The paths of the firmware builds belong to the computer.
#[test]
fn a_picture_has_nothing_of_the_firmware_builds() {
    let place = ai::place();
    let (catalog, builds) = (place.path("catalog"), place.state.path().join("secret"));
    let index = place.read("catalog/catalog.nfcat");
    let (_, rest) = index
        .split_once("\ndeployment ")
        .expect("index has a deployment");
    let deployment = rest.lines().next().expect("line has an end");
    let build = builds.join(deployment).join("catalog");
    for directory in ["", "hw", "int", "modules"] {
        std::fs::create_dir_all(build.join(directory)).expect("directory is writable");
        for entry in std::fs::read_dir(catalog.join(directory)).expect("directory is readable") {
            let path = entry.expect("entry is readable").path();
            if path.is_file() {
                let name = path.file_name().expect("file has a name");
                let copied = std::fs::copy(&path, build.join(directory).join(name));
                copied.expect("file is writable");
            }
        }
    }
    let (start, _) = index
        .split_once("firmware commit")
        .expect("index has a commit");
    let (commit, id) = ("2".repeat(40), "3".repeat(40));
    let firmware =
        format!("firmware commit=\"{commit}\" date=\"2030-01-01T00:00:00Z\" build-id=\"{id}\"\n");
    std::fs::write(build.join("catalog.nfcat"), format!("{start}{firmware}"))
        .expect("index is writable");
    std::fs::write(build.join("units.nfunits"), "// other\n").expect("file is writable");

    let mut editor = place.open();
    let client = admit(&mut editor, "Read");
    editor.wait(10.0);
    editor.click("Menu");
    editor.press("Settings");
    editor.choice.replace(Some(builds.clone()));
    editor.press("Choose firmware builds...");
    editor.settle();
    let path = place_of(&editor, &builds.display().to_string());
    let command = place_of(&editor, "nfutil catalog import");
    let headline = place_of(&editor, "Newer descriptions");
    // The line goes on behind the edge of the panel.
    let command = command.with_max_x(command.left() + 200.0);
    let picture = shoot(&mut editor, &client);
    assert!(color_of(&picture, path).is_some(), "the setting is covered");
    assert!(
        color_of(&picture, command).is_some(),
        "the command is covered"
    );
    assert!(
        color_of(&picture, headline).is_none(),
        "the finding is shown"
    );
}

fn button_place(editor: &Editor, name: &str) -> Option<Rect> {
    let mut found = editor
        .harness
        .query_all_by_role_and_label(Role::Button, name);
    found.next().map(|node| node.rect())
}

/// Returns the place of the last text that contains a part.
fn place_of(editor: &Editor, part: &str) -> Rect {
    let labels = editor.harness.query_all_by_role(Role::Label);
    let mut labels = labels.filter(|node| {
        let node = node.accesskit_node();
        let text = node.value().or_else(|| node.label());
        text.is_some_and(|text| text.contains(part))
    });
    let last = labels.next_back();
    last.unwrap_or_else(|| panic!("no {part}:\n{}", editor.texts()))
        .rect()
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
        // The buttons of the rows are dimmed at first.
        editor.wait(0.6);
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
