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

//! Window for updates in the editor, with a simulated board.

mod support;

#[path = "support/ai.rs"]
mod ai;
#[allow(clippy::duplicate_mod)]
#[path = "../../nfdevice/tests/common/mod.rs"]
mod common;
#[path = "support/board.rs"]
mod paced;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use eframe::egui::accesskit::Role;
use eframe::egui::{Key, Modifiers, Rect, Shape, ViewportCommand, vec2};
use egui_kittest::kittest::Queryable;
use image::RgbImage;
use nf_dfu::simulator::Fault;
use nfgui::{DirectoryUse, Start};
use serde_json::json;

use common::board::{Board, Build, CHIP, SPLIT, directories};
use paced::{Paced, Step};
use support::{Editor, PROJECT, Place};

const PATIENCE: Duration = Duration::from_secs(60);
const OPEN: &str = "Update firmware...";
const START: &str = "Update NUCLEO-F746ZG test bed";
const UPDATED: &str = "Firmware updated";

/// Editor beside a board with the build `a`, and a deployment with the build `b`.
struct Bench {
    old: Build,
    new: Build,
    paced: Paced,
    deployment: PathBuf,
    place: Place,
    editor: Editor,
}

impl Bench {
    fn new(name: &str) -> Self {
        let [old, new] = [(b'a', 70_000), (b'b', 18_000)].map(|(digit, size)| {
            let mut build = Build::new(digit);
            build.shrink();
            build.program_size = size;
            build
        });
        let [deployment] = directories(&format!("gui_firmware_{name}"), ["deployment"]);
        new.write(&deployment);
        let board = Board::new(&old);
        board.know(&new);
        let paced = Paced::new(board);
        let place = ai::place();
        let start = Some(Start::of(place.path(PROJECT)));
        let editor = Place::start_with(place.state.path(), start, Arc::new(paced.clone()));
        Self {
            old,
            new,
            paced,
            deployment,
            place,
            editor,
        }
    }

    fn connected(name: &str) -> Self {
        let mut bench = Self::new(name);
        bench.connect();
        bench
    }

    fn connect(&mut self) {
        self.editor.open_device_menu();
        self.editor.press("Connect device");
        self.until("ports", |editor| {
            editor
                .harness
                .query_all_by_role(Role::RadioButton)
                .next()
                .is_some()
        });
        let port = self.editor.harness.get_by_role(Role::RadioButton);
        port.click_accesskit();
        self.editor.steps(2);
        self.editor.press("Connect");
        self.until("state", |editor| editor.has("Target"));
    }

    #[track_caller]
    fn until(&mut self, what: &str, is_shown: impl Fn(&Editor) -> bool) {
        let start = Instant::now();
        while !is_shown(&self.editor) {
            assert!(start.elapsed() < PATIENCE, "missing: {what}");
            std::thread::sleep(Duration::from_millis(1));
            self.editor.steps(1);
        }
    }

    /// Opens the window, and waits for the board of the connection.
    fn open(&mut self) {
        self.editor.reveal(OPEN);
        self.editor.press(OPEN);
        self.until("board", |editor| has_button(editor, START));
        // The window grows with the facts of the board, which moves its buttons.
        self.editor.steps(10);
    }

    /// Chooses the deployment with the dialog of the system.
    fn choose(&mut self) {
        *self.editor.choice.borrow_mut() = Some(self.deployment.clone());
        self.editor
            .press("Choose: Output directory of firmware build");
        self.until("start", |editor| editor.is_enabled(START));
        // A click just after a change of the button has no effect.
        self.editor.wait(1.0);
    }

    /// Returns whether the board has the program of a build, and `/int` as before.
    fn has_program(&self, build: &Build) -> bool {
        let flash = self.paced.board.flash();
        let (program, internal) = flash.split_at(SPLIT);
        program == &build.flash()[..SPLIT] && internal == &self.old.flash()[SPLIT..]
    }

    /// Returns the button `Close` of the window. Those of the tabs are smaller.
    fn close_button(&self) -> Rect {
        let nodes = self
            .editor
            .harness
            .query_all_by_role_and_label(Role::Button, "Close");
        let places = nodes.map(|node| node.rect());
        let largest = places.max_by(|a, b| a.height().total_cmp(&b.height()));
        largest.expect("window has the button")
    }
}

fn has_button(editor: &Editor, name: &str) -> bool {
    let mut nodes = editor
        .harness
        .query_all_by_role_and_label(Role::Button, name);
    nodes.next().is_some()
}

/// Asks the window to close. Returns whether it does.
fn closes(editor: &mut Editor) -> bool {
    let input = editor.harness.input_mut();
    let viewport = input.viewports.get_mut(&input.viewport_id);
    let events = &mut viewport.expect("window has a state").events;
    events.push(eframe::egui::ViewportEvent::Close);
    editor.harness.step();
    let output = editor.harness.output().viewport_output.values();
    let mut commands = output.flat_map(|viewport| &viewport.commands);
    let is_closed = commands.any(|command| *command == ViewportCommand::Close);
    for viewport in editor.harness.input_mut().viewports.values_mut() {
        viewport.events.clear();
    }
    editor.steps(2);
    is_closed
}

/// The window at its default size shows the warning and the start button without a scroll.
#[test]
fn the_question_warns_that_the_board_stops() {
    const WARNING: &str = "Everything on the board stops, then it starts again with the new \
                           firmware. Vehicle has to be safe to approach: no propellers, or no \
                           motor power";
    let mut bench = Bench::connected("warning");
    assert!(!bench.editor.has(WARNING));
    bench.open();
    bench.choose();
    bench.editor.click("Write backup of present firmware");
    let shapes = bench.editor.harness.output().shapes.iter();
    let mut shown = shapes.filter_map(|clipped| match &clipped.shape {
        Shape::Text(text) if text.galley.text() == WARNING => {
            Some((clipped.clip_rect, text.visual_bounding_rect()))
        }
        _ => None,
    });
    let (clip, place) = shown.next().expect("warning is painted");
    assert!(clip.contains_rect(place), "{place} in {clip}");
    let start = bench
        .editor
        .harness
        .get_by_role_and_label(Role::Button, START);
    assert!(place.bottom() < start.rect().top());
    assert!(clip.contains_rect(start.rect()));
}

#[test]
fn a_board_gets_a_firmware_build() {
    let mut bench = Bench::connected("whole");
    assert!(!bench.editor.has(CHIP));
    bench.open();
    assert!(!bench.editor.is_enabled(START));
    bench.choose();
    let used = bench.editor.directory_use.get();
    assert_eq!(used, Some(DirectoryUse::Firmware));

    // No key starts it.
    let button = bench
        .editor
        .harness
        .get_by_role_and_label(Role::Button, START);
    button.focus();
    bench.editor.steps(2);
    for key in [Key::Enter, Key::Space] {
        bench.editor.key(Modifiers::NONE, key);
    }
    bench.editor.wait(1.0);
    assert!(has_button(&bench.editor, START));
    assert_eq!(bench.paced.board.boot_loader_requests(), 0);

    bench.editor.press(START);
    bench.until("end", |editor| editor.has(UPDATED));
    assert!(bench.has_program(&bench.new));
    let backups = bench.place.state.path().join("backups");
    assert_eq!(std::fs::read_dir(backups).unwrap().count(), 1);
    // The default directory is no choice of the user.
    let settings = std::fs::read_to_string(bench.place.state.path().join("settings.json"));
    assert!(!settings.unwrap_or_default().contains("backups"));
    let id = bench.new.id();
    bench.until("connection", |editor| editor.has(&id));
    let close = bench.close_button().center();
    bench.editor.click_at(close);
    assert!(!bench.editor.has(UPDATED));
}

#[test]
fn the_directory_for_backups_is_kept() {
    let mut bench = Bench::connected("directory");
    bench.open();
    let directory = bench.place.state.path().join("other");
    *bench.editor.choice.borrow_mut() = Some(directory.clone());
    bench.editor.press("Choose: Directory for backups");
    bench.editor.steps(3);
    let used = bench.editor.directory_use.get();
    assert_eq!(used, Some(DirectoryUse::Backups));
    // The key Escape closes the window like its button.
    bench.editor.key(Modifiers::NONE, Key::Escape);
    assert!(!has_button(&bench.editor, START));
    let settings = std::fs::read_to_string(bench.place.state.path().join("settings.json"));
    let settings: serde_json::Value = serde_json::from_str(&settings.unwrap()).unwrap();
    assert_eq!(settings["backups"], json!(directory));
}

/// The refusal comes before the question about unsaved changes, whose answers end the program.
#[test]
fn the_program_does_not_end_during_an_update() {
    let mut bench = Bench::connected("end");
    bench.open();
    bench.choose();
    bench
        .editor
        .apply(r#"[{"op": "move_block", "in": "system.nfgraph", "name": "gen", "at": [40, 300]}]"#);
    bench.paced.hold(Step::Request);
    bench.editor.press(START);
    bench.until("update", |editor| {
        editor.has_part("Firmware update in place of connection")
    });
    assert!(bench.editor.is_enabled("Disconnect"));
    assert!(!closes(&mut bench.editor));
    assert!(bench.editor.has("Firmware update runs"));
    assert!(!bench.editor.has("Save changes of bench-lib?"));
    bench.editor.press("Back");

    bench.paced.hold(Step::Write);
    bench.until("write", |editor| !editor.is_enabled("Disconnect"));
    assert!(!closes(&mut bench.editor));
    assert!(bench.editor.has("Firmware is being written"));
    assert!(!has_button(&bench.editor, "End program"));
    bench.editor.key(Modifiers::NONE, Key::Escape);
    assert!(!bench.editor.has("Firmware is being written"));

    // The window hides, and the panel goes on with the progress.
    bench.editor.key(Modifiers::NONE, Key::Escape);
    let texts = bench.editor.harness.query_all_by_label("Keep USB cable in");
    assert_eq!(texts.count(), 1);
    bench.paced.release();
    bench.until("end", |editor| editor.has(UPDATED));
    assert!(bench.has_program(&bench.new));
    assert!(!closes(&mut bench.editor));
    assert!(bench.editor.has("Save changes of bench-lib?"));
}

/// The height of the window follows its content, and its top stays.
#[test]
fn an_answer_moves_no_field_of_the_window() {
    const BACKUP: &str = "Write backup of present firmware";
    let mut bench = Bench::connected("fields");
    bench.open();
    bench.choose();
    let places = |editor: &Editor| {
        ["Firmware build", "Keep", BACKUP].map(|name| editor.harness.get_by_label(name).rect())
    };
    let start = |editor: &Editor| {
        let button = editor.harness.get_by_role_and_label(Role::Button, START);
        button.rect()
    };
    let (before, start_before) = (places(&bench.editor), start(&bench.editor));
    bench.editor.click(BACKUP);
    bench.editor.steps(10);
    assert_ne!(start(&bench.editor), start_before);
    assert_eq!(places(&bench.editor), before);
}

/// The panel has shown the end of an update whose window was closed.
#[test]
fn a_window_opens_with_a_new_question_after_an_update() {
    let mut bench = Bench::connected("again");
    bench.open();
    bench.choose();
    bench.paced.hold(Step::Write);
    bench.editor.press(START);
    bench.until("write", |editor| !editor.is_enabled("Disconnect"));
    bench.editor.key(Modifiers::NONE, Key::Escape);
    bench.paced.release();
    bench.until("end", |editor| editor.has(UPDATED));
    let id = bench.new.id();
    bench.until("connection", |editor| editor.has(&id));
    bench.open();
    assert!(!bench.editor.has(UPDATED));
    assert!(!bench.editor.is_enabled(START));
}

#[test]
fn an_update_moves_no_button_of_the_panel() {
    let mut bench = Bench::connected("steady");
    let head = |editor: &Editor| {
        let names = [
            "Disconnect",
            OPEN,
            "Live values",
            "Deploy...",
            "Restart device...",
        ];
        names.map(|name| editor.harness.get_by_label(name).rect())
    };
    let before = head(&bench.editor);
    bench.open();
    bench.choose();
    bench.paced.hold(Step::Write);
    bench.editor.press(START);
    bench.until("write", |editor| !editor.is_enabled("Disconnect"));
    assert_eq!(head(&bench.editor), before);

    // The panel has the notice below its buttons once the window is closed.
    bench.editor.key(Modifiers::NONE, Key::Escape);
    let notice = bench
        .editor
        .harness
        .get_by_label("Keep USB cable in")
        .rect();
    assert!(notice.top() > before[4].bottom());
    assert_eq!(head(&bench.editor), before);
    bench.paced.release();
    bench.until("end", |editor| editor.has(UPDATED));
    let id = bench.new.id();
    bench.until("connection", |editor| editor.has(&id));
    assert_eq!(head(&bench.editor), before);
}

#[test]
fn the_end_of_the_program_asks_about_a_repair() {
    let mut bench = Bench::connected("repair");
    bench.open();
    bench.choose();
    bench.paced.board.dfu().inject(350, Fault::Unplug);
    bench.editor.press(START);
    bench.until("end", |editor| {
        editor.has("Interrupted update, board needs repair")
    });
    assert!(!bench.has_program(&bench.old) && !bench.has_program(&bench.new));
    bench.until("connection", |editor| {
        editor.has("[update error]: Connection ended, no firmware after update")
    });
    assert!(!closes(&mut bench.editor));
    bench.editor.press("Back");
    assert!(!closes(&mut bench.editor));
    let button = bench
        .editor
        .harness
        .get_by_role_and_label(Role::Button, "End program");
    button.click();
    let mut is_closed = false;
    for _ in 0..5 {
        bench.editor.harness.step();
        let output = bench.editor.harness.output().viewport_output.values();
        let mut commands = output.flat_map(|viewport| &viewport.commands);
        is_closed |= commands.any(|command| *command == ViewportCommand::Close);
    }
    assert!(is_closed);
}

/// Returns the picture for a client.
fn shoot(editor: &mut Editor, client: &ai::client::Client) -> RgbImage {
    let result = ai::during(editor, || client.result("get_screenshot", &json!({})));
    let result = result.expect("server answers");
    let data = result["content"][1]["data"].as_str().expect("picture");
    let data = BASE64_STANDARD.decode(data).expect("picture is Base64");
    let picture = image::load_from_memory(&data).expect("data is a PNG");
    picture.to_rgb8()
}

/// Returns whether a place of the picture is covered. A tooltip or a frame can be at its edge.
fn is_covered(picture: &RgbImage, place: Rect) -> bool {
    let place = place.shrink(2.0);
    let (left, right) = (place.left() as u32, place.right() as u32);
    let (top, bottom) = (place.top() as u32, place.bottom() as u32);
    (top..bottom).all(|y| (left..right).all(|x| picture.get_pixel(x, y).0 == [160; 3]))
}

/// Clients do not see an update in a picture.
#[test]
fn a_client_learns_nothing_of_an_update() {
    let mut bench = Bench::new("client");
    // The harness starts its renderer with the first picture, which can take seconds.
    bench.editor.harness.render().expect("window has a picture");
    let client = ai::admit(&mut bench.editor, "Edit");
    ai::switch_device(&mut bench.editor);
    bench.connect();
    bench.open();
    bench.choose();
    bench.editor.wait(10.0);
    let button = |editor: &Editor, name: &str| {
        let node = editor.harness.get_by_role_and_label(Role::Button, name);
        node.rect()
    };
    let start = button(&bench.editor, START);
    assert!(is_covered(&shoot(&mut bench.editor, &client), start));

    // The tooltip of the button can lie beside the window.
    bench.editor.pointer(start.center());
    bench.editor.wait(2.0);
    let tooltip = bench
        .editor
        .harness
        .get_by_label_contains("No key starts the update");
    let tooltip = tooltip.rect();
    assert!(is_covered(&shoot(&mut bench.editor, &client), tooltip));
    bench
        .editor
        .pointer(eframe::egui::Pos2::ZERO + vec2(5.0, 5.0));

    bench.paced.hold(Step::Write);
    bench.editor.press(START);
    bench.until("write", |editor| !editor.is_enabled("Disconnect"));
    let bar = button(&bench.editor, "nodeflight-stm32f746xg: firmware update");
    let panel = button(&bench.editor, "Disconnect");
    let texts = bench.editor.harness.get_all_by_label("Keep USB cable in");
    let texts: Vec<Rect> = texts.map(|node| node.rect()).collect();
    assert_eq!(texts.len(), 2);
    let picture = shoot(&mut bench.editor, &client);
    for place in texts.into_iter().chain([bar, panel]) {
        assert!(is_covered(&picture, place), "{place}");
    }
    assert!(!closes(&mut bench.editor));
    let text = "Firmware is being written";
    let title = bench.editor.harness.get_all_by_label(text);
    let title = title.last().expect("dialog has a title").rect();
    assert!(is_covered(&shoot(&mut bench.editor, &client), title));
    bench.editor.press("Back");
    let link = ai::during(&mut bench.editor, || {
        client.json("get_device", &serde_json::json!({}))
    });
    assert_eq!(link, serde_json::json!({"link": "update"}));

    bench.paced.release();
    bench.until("end", |editor| editor.has(UPDATED));
    let end = bench.close_button();
    let picture = shoot(&mut bench.editor, &client);
    assert!(is_covered(&picture, end));
    let graph = bench.editor.harness.get_by_label("fast_src").rect();
    assert!(!is_covered(&picture, graph));
}
