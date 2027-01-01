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

//! Time per frame with a large graph.
//!
//! The times say something in a release build on an idle computer:
//! `cargo test --release -p nfgui --test timing -- --ignored --nocapture`.

mod support;

#[path = "support/ai.rs"]
mod ai;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{Key, Modifiers, Vec2, vec2};
use serde_json::json;
use support::common::large::{self, GridSize};
use support::common::projects::complete;
use support::{Editor, PROJECT, Place, TOP};

const FRAMES: usize = 300;
/// Ways of a block at the left edge of the graph. To the right, wires would cover it, and the
/// next press would be one on a wire.
const AWAY_AND_BACK: [f32; 2] = [-30.0, 30.0];
/// Longest time of a frame without a change.
const BUDGET: Duration = Duration::from_millis(4);
/// Longest time of a frame without a change of a graph with 1000 blocks: a display with
/// 60 Hz shows every one.
const LARGE_BUDGET: Duration = Duration::from_millis(16);

/// Draws a frame up to the triangles for the graphics card.
fn frame(editor: &mut Editor) -> Duration {
    let start = Instant::now();
    editor.harness.step();
    let output = editor.harness.output();
    let shapes = output.shapes.clone();
    let triangles = editor
        .harness
        .ctx
        .tessellate(shapes, output.pixels_per_point);
    let time = start.elapsed();
    assert!(!triangles.is_empty());
    time
}

/// Draws a frame as [`frame`] does, but without the tree for screen readers, which the
/// program builds only while one is active. The harness has no frame of this kind.
fn bare_frame(editor: &mut Editor, event: Option<eframe::egui::Event>) -> Duration {
    let ctx = editor.harness.ctx.clone();
    let mut input = editor.harness.input_mut().take();
    input.events.extend(event);
    let mut window = eframe::Frame::_new_kittest();
    ctx.disable_accesskit();
    let start = Instant::now();
    let app = editor.harness.state_mut();
    let output = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut window));
    let triangles = ctx.tessellate(output.shapes, output.pixels_per_point);
    let time = start.elapsed();
    assert!(!triangles.is_empty());
    ctx.enable_accesskit();
    time
}

/// Drags a block by `offset` and drops it. Returns the time of the frame that applies the edit
/// together with the first one that shows it.
fn drop_block(editor: &mut Editor, name: &str, offset: Vec2) -> Duration {
    let before = editor.center(name);
    let end = editor.grab(name, offset);
    editor.harness.event(eframe::egui::Event::PointerButton {
        pos: end,
        button: eframe::egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    let time = frame(editor) + frame(editor);
    editor.settle();
    // A drop without an edit takes less time. The grid changes the length of the way.
    let way = editor.center(name) - before;
    assert!(
        way.dot(offset) > offset.length_sq() / 2.0,
        "{name} moved by {way:?} in place of {offset:?}"
    );
    time
}

fn report(name: &str, mut times: Vec<Duration>) -> Duration {
    times.sort();
    let median = times[times.len() / 2];
    let last = times[times.len() - 1];
    println!("{name}: median {median:?}, longest {last:?}");
    median
}

#[test]
#[ignore = "measures time"]
fn frames_with_150_blocks() {
    let place = Place::with(&large::files());
    let mut editor = place.open();
    let blocks = place.read(TOP).matches("\nblock ").count();
    assert_eq!(blocks, 150);
    let times = (0..FRAMES).map(|_| frame(&mut editor)).collect();
    let still = report("frame without a change", times);

    // The graph shows its lists, with the fields of a param and of a schedule.
    editor.push("Add param");
    editor.push("Schedule fast");
    assert!(editor.has("Default of param param") && editor.has("Priority of schedule fast"));
    let times = (0..FRAMES).map(|_| frame(&mut editor)).collect();
    let graph = report("frame with the fields of the graph", times);
    editor.select("sum3_3");
    assert_eq!(editor.value("Name"), "sum3_3");
    let times = (0..FRAMES).map(|_| frame(&mut editor)).collect();
    let block = report("frame with the fields of a block", times);
    let mut typed = Vec::new();
    editor.type_into("Name", "a");
    for _ in 0..50 {
        editor
            .harness
            .event(eframe::egui::Event::Text("b".to_owned()));
        typed.push(frame(&mut editor));
    }
    let typed = report("frame of a key in a field", typed);
    editor.key(Modifiers::NONE, Key::Escape);
    let mut entries = Vec::new();
    for round in 0..10 {
        editor.type_into("Description", &format!("Text {round}"));
        editor.harness.key_press(Key::Tab);
        entries.push(frame(&mut editor) + frame(&mut editor));
        editor.settle();
    }
    report("two frames of the end of an entry", entries);
    for _ in 0..11 {
        editor.press("Undo");
        editor.settle();
    }
    assert!(!editor.is_enabled("Undo"));

    let start = editor.grab("gen0", vec2(-20.0, 0.0));
    let mut dragged = Vec::new();
    let mut released = Vec::new();
    for round in 0..20 {
        for step in 0..10 {
            let offset = vec2(step as f32 * 3.0, round as f32);
            let event = eframe::egui::Event::PointerMoved(start + offset);
            editor.harness.event(event);
            dragged.push(frame(&mut editor));
        }
    }
    report("frame of a drag", dragged);
    // Back at its place, the block does not cover another one in the rounds below.
    let origin = start + vec2(20.0, 0.0);
    editor.pointer(origin);
    editor.release(origin);
    assert!(!editor.is_enabled("Undo"));
    for offset in AWAY_AND_BACK.into_iter().cycle().take(10) {
        released.push(drop_block(&mut editor, "gen0", vec2(offset, 0.0)));
    }
    report("two frames of a drop", released);
    for time in [still, graph, block, typed] {
        assert!(time < BUDGET, "{time:?}");
    }
    drag_of_a_wire(&mut editor);
    edits(&mut editor);
}

#[test]
#[ignore = "measures time"]
fn frames_with_1000_blocks() {
    let place = Place::with(&large::files_of(GridSize::BLOCKS_1000));
    let start = Instant::now();
    let mut editor = place.open();
    println!("open and first check: {:?}", start.elapsed());
    let blocks = place.read(TOP).matches("\nblock ").count();
    assert_eq!(blocks, 1000);
    let measure = |name: &str, editor: &mut Editor| {
        let times = (0..FRAMES).map(|_| frame(editor)).collect();
        report(name, times)
    };
    let whole = measure("frame with the whole graph", &mut editor);

    // The names appear at a larger zoom, and most blocks are outside of the window.
    let center = editor.center("sum20_10");
    editor.pointer(center);
    for _ in 0..12 {
        editor.harness.event(eframe::egui::Event::Zoom(1.2));
        editor.steps(1);
    }
    let part = measure("frame with a part of the graph", &mut editor);

    let mut panned = Vec::new();
    for round in 0..200 {
        let delta = if round % 100 < 50 { 6.0 } else { -6.0 };
        editor.harness.event(eframe::egui::Event::MouseWheel {
            unit: eframe::egui::MouseWheelUnit::Point,
            source: eframe::egui::MouseWheelSource::Unknown,
            delta: vec2(delta, delta),
            phase: eframe::egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
        });
        panned.push(frame(&mut editor));
    }
    let panned = report("frame of a move of the view", panned);

    let times = (0..FRAMES).map(|_| bare_frame(&mut editor, None)).collect();
    let bare_part = report("bare frame with a part of the graph", times);
    let mut panned_bare = Vec::new();
    for round in 0..200 {
        let delta = if round % 100 < 50 { 6.0 } else { -6.0 };
        let event = eframe::egui::Event::MouseWheel {
            unit: eframe::egui::MouseWheelUnit::Point,
            source: eframe::egui::MouseWheelSource::Unknown,
            delta: vec2(delta, delta),
            phase: eframe::egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
        };
        panned_bare.push(bare_frame(&mut editor, Some(event)));
    }
    let bare_panned = report("bare frame of a move of the view", panned_bare);

    // A block in the middle of the graph, with wires on both sides.
    let block = "sum20_10";
    editor.select(block);
    let selected = measure("frame with a selected block", &mut editor);
    // The list has a line for each output that fits, and all of them are built in each frame.
    editor.push("Input a");
    let bare = |editor: &mut Editor| (0..FRAMES).map(|_| bare_frame(editor, None)).collect();
    let mut listed = Vec::new();
    for (name, text) in [("sources", None), ("filtered sources", Some("sum20"))] {
        if let Some(text) = text {
            editor.write(text);
        }
        let is_there = |source: &str| editor.has(&format!("wire {source}.out"));
        assert!(is_there("sum20_9") && is_there("gen0") == text.is_none());
        listed.push(measure(
            &format!("frame with {name} of an input"),
            &mut editor,
        ));
        let times = bare(&mut editor);
        listed.push(report(
            &format!("bare frame with {name} of an input"),
            times,
        ));
    }
    editor.key(Modifiers::NONE, Key::Escape);
    editor.steps(3);
    let start = editor.grab(block, vec2(20.0, 0.0));
    let mut dragged = Vec::new();
    for round in 0..10 {
        for step in 0..10 {
            let offset = vec2(step as f32 * 3.0, round as f32 * 2.0);
            let event = eframe::egui::Event::PointerMoved(start + offset);
            editor.harness.event(event);
            dragged.push(frame(&mut editor));
        }
    }
    let dragged = report("frame of a drag", dragged);
    editor.release(start + vec2(40.0, 20.0));
    editor.settle();
    assert!(editor.is_enabled("Undo"));
    let mut undone = Vec::new();
    for round in 0..10 {
        editor.press_later(if round % 2 == 0 { "Undo" } else { "Redo" });
        undone.push(frame(&mut editor) + frame(&mut editor));
        editor.settle();
    }
    report("two frames of an undo of a move", undone);
    let mut rotated = Vec::new();
    for _ in 0..5 {
        editor.click_at(editor.center(block));
        editor.harness.key_press(Key::R);
        rotated.push(frame(&mut editor) + frame(&mut editor));
        editor.settle();
    }
    report("Rotate", rotated);
    for time in [
        whole,
        part,
        panned,
        bare_part,
        bare_panned,
        selected,
        dragged,
    ]
    .into_iter()
    .chain(listed)
    {
        assert!(time < LARGE_BUDGET, "{time:?}");
    }
}

#[test]
#[ignore = "measures time"]
fn frames_with_the_catalog() {
    let place = Place::with(&large::files());
    let mut editor = place.open();
    let large = catalog(&mut editor, "150 blocks, 40 modules");
    // The largest catalog of the fixtures.
    let place = Place::with(&complete("sim"));
    let mut editor = place.start(Some(&place.path("sim.nfproj")));
    let sim = catalog(&mut editor, "42 modules");
    for time in large.into_iter().chain(sim) {
        assert!(time < BUDGET, "{time:?}");
    }
}

/// Measures frames without a change with each view, and the first one with the blocks,
/// which computes their drawings.
fn catalog(editor: &mut Editor, name: &str) -> [Duration; 2] {
    editor.click("Catalog");
    let mut first = Vec::new();
    let times = ["List", "Blocks"].map(|view| {
        for _ in 0..10 {
            editor.click("List");
            editor.press_radio(view);
            // The click takes one frame, and the next one has the other view.
            frame(editor);
            first.push(frame(editor));
        }
        let times = (0..FRAMES).map(|_| frame(editor)).collect();
        report(&format!("{name}: frame with {view}"), times)
    });
    report(
        &format!("{name}: first frame with Blocks"),
        first.split_off(10),
    );
    times
}

/// Measures the lines of the panel Problems and the marks of their blocks.
#[test]
#[ignore = "measures time"]
fn frames_with_100_problems() {
    for count in [0, 100] {
        let mut files = large::files();
        let text = String::from_utf8(files[TOP].clone()).expect("file is UTF-8");
        let argument = "arg schedule=fast\n";
        let faulty = text.replacen(argument, "arg schedule=fast zz=1\n", count);
        files.insert(TOP.to_owned(), faulty.into_bytes());
        let place = Place::with(&files);
        let mut editor = place.open();
        assert!(editor.has_part(&format!("{count} errors, ")));
        // The panel Inspector has the same content in both.
        editor.select("gen0");
        let times = (0..FRAMES).map(|_| frame(&mut editor)).collect();
        let still = report(&format!("frame with {count} problems"), times);
        let mut dropped = Vec::new();
        for offset in AWAY_AND_BACK.into_iter().cycle().take(10) {
            dropped.push(drop_block(&mut editor, "gen0", vec2(offset, 0.0)));
        }
        let name = format!("two frames of a drop with {count} problems");
        report(&name, dropped);
        assert!(editor.is_enabled("Undo"));
        assert!(still < BUDGET, "{still:?}");
    }
}

/// Measures the panel Variables with 2000 params, whose rows are laid out in view only.
#[test]
#[ignore = "measures time"]
fn frames_with_2000_variables() {
    let mut files = large::files();
    let mut graph = String::from_utf8(files[TOP].clone()).expect("file is UTF-8");
    let mut values = "nodeflight-vars version=1\n".to_owned();
    for index in 0..2000 {
        graph += &format!(
            "param p{index} type=float quantity=\"angle/time\" unit=\"Hz\" default={index}.0 \
             min=0 max=10000 {{ doc \"Rate {index}.\"; }}\n"
        );
        if index % 2 == 0 {
            values += &format!("value p{index} {index}.5\n");
        }
    }
    files.insert(TOP.to_owned(), graph.into_bytes());
    files.insert("variables.nfvars".to_owned(), values.into_bytes());
    let place = Place::with(&files);
    let mut editor = place.open();
    // The panel Inspector would list all params as well.
    editor.select("sum3_3");
    let measure = |name: &str, editor: &mut Editor| {
        let times = (0..FRAMES).map(|_| frame(editor)).collect();
        report(name, times)
    };
    let without = measure("frame without the panel", &mut editor);
    editor.click("Variables");
    assert!(editor.has("Variable p0"));
    let still = measure("frame with 2000 variables", &mut editor);
    let mut sorted = Vec::new();
    for _ in 0..10 {
        for column in ["name", "value"] {
            editor.press_later(&format!("Sort by {column}"));
            sorted.push(frame(&mut editor) + frame(&mut editor));
        }
    }
    report("two frames of a click on a title", sorted);
    editor.click("Search variables");
    let mut typed = Vec::new();
    for _ in 0..20 {
        for event in ["1", "9"] {
            let event = eframe::egui::Event::Text(event.to_owned());
            editor.harness.event(event);
            typed.push(frame(&mut editor));
        }
        editor.write(" ");
    }
    report("frame of a key in the search", typed);
    editor.write("rate 0.");
    let mut entries = Vec::new();
    for round in 0..10 {
        editor.type_into("Variable p0", &format!("{}", round + 1));
        editor.harness.key_press(Key::Tab);
        entries.push(frame(&mut editor) + frame(&mut editor));
        editor.settle();
    }
    report("two frames of the end of an entry", entries);
    assert!(still < without + BUDGET, "{still:?}");
}

/// Measures the window while an AI client asks without a pause, and then while it edits.
#[test]
#[ignore = "measures time"]
fn frames_with_a_client() {
    let place = Place::with(&large::files());
    ai::allow(&place, PROJECT);
    let mut editor = place.open();
    editor.select("sum3_3");
    let measure = |name: &str, editor: &mut Editor| {
        let times = (0..FRAMES).map(|_| frame(editor)).collect();
        report(name, times)
    };
    let drops = |name: &str, editor: &mut Editor| {
        let mut times = Vec::new();
        for offset in AWAY_AND_BACK.into_iter().cycle().take(20) {
            times.push(drop_block(editor, "gen0", vec2(offset, 0.0)));
        }
        report(name, times)
    };
    let without = measure("frame without access", &mut editor);
    let alone = drops("two frames of a drop without access", &mut editor);

    let client = ai::admit(&mut editor, "Edit");
    let (is_over, calls) = (AtomicBool::new(false), AtomicUsize::new(0));
    let (busy, dropped) = thread::scope(|scope| {
        scope.spawn(|| {
            while !is_over.load(Ordering::Relaxed) {
                for (tool, arguments) in [
                    ("get_graph", json!({"fields": ["block"]})),
                    ("get_diagnostics", json!({"severity": "error"})),
                    ("check_build", json!({})),
                    ("get_view", json!({})),
                ] {
                    let answer = client.call(tool, &arguments).expect("server answers");
                    answer.expect("call has an answer");
                    calls.fetch_add(1, Ordering::Relaxed);
                }
            }
        });
        let busy = measure("frame beside a busy client", &mut editor);
        let dropped = drops("two frames of a drop beside a busy client", &mut editor);
        is_over.store(true, Ordering::Relaxed);
        (busy, dropped)
    });
    let calls = calls.into_inner();
    println!("{calls} calls");
    assert!(calls > 10);

    // The frame that takes an edit and the one that shows it.
    let text = place.read(TOP);
    let after = text
        .split_once("block gen0 ")
        .expect("graph has the block")
        .1;
    let at = after.split_once("at ").expect("block has a place").1;
    let mut at = at.split_whitespace().map(|word| word.parse::<i32>());
    let mut next = || at.next().and_then(Result::ok).expect("place has numbers");
    let (x, y) = (next(), next());
    let mut taken = Vec::new();
    for round in 1..=20 {
        let commands = format!(
            r#"[{{"op": "move_block", "in": "{TOP}", "name": "gen0", "at": [{}, {y}]}}]"#,
            x + 30 * (round % 2)
        );
        let arguments = ai::batch(&client, &[TOP], &commands);
        ai::edit_with(&mut editor, &client, &arguments, |editor| {
            taken.push(frame(editor) + frame(editor));
        });
        editor.settle();
    }
    let taken = report("two frames of an edit of the client", taken);
    for time in [without, busy] {
        assert!(time < BUDGET, "{time:?}");
    }
    assert!(dropped < alone + BUDGET, "{dropped:?}");
    // One frame of a display with 60 Hz.
    assert!(taken < Duration::from_millis(16), "{taken:?}");
}

fn drag_of_a_wire(editor: &mut Editor) {
    // The other end feeds most of the graph, so that many ports are no targets.
    let start = editor.center("gen0: out");
    let targets = ["sum6_4: a", "sum12_9: b", "lp17: in", "lp3: in"];
    let targets = targets.map(|name| editor.center(name));
    editor.pointer(start);
    editor.button(start, true, Default::default());
    let mut times = Vec::new();
    for round in 0..50 {
        let target = targets[round % targets.len()];
        for step in 1..=4 {
            let position = target + vec2(4.0 - step as f32, 0.0);
            editor
                .harness
                .event(eframe::egui::Event::PointerMoved(position));
            times.push(frame(editor));
        }
    }
    let end = targets[2];
    editor.pointer(end);
    editor.release(end);
    assert!(editor.is_enabled("Undo"));
    editor.undo();
    let median = report("frame of the drag of a wire", times);
    assert!(median < 2 * BUDGET, "{median:?}");
}

/// Measures the frame that applies an edit together with the one that shows it.
fn edits(editor: &mut Editor) {
    editor.click("Catalog");
    let keys = [
        ("Rotate", Key::R),
        ("Flip", Key::F),
        ("Delete", Key::Delete),
    ];
    for (name, key) in keys {
        let mut times = Vec::new();
        for column in 1..10 {
            editor.click_at(editor.center(&format!("sum{column}_3")));
            editor.harness.key_press(key);
            times.push(frame(editor) + frame(editor));
            assert!(editor.is_enabled("Undo"), "{name}");
            editor.undo();
            editor.settle();
        }
        report(name, times);
    }
    let mut times = Vec::new();
    for column in 1..10 {
        editor.click_at(editor.center(&format!("sum{column}_3")));
        editor.key(Modifiers::NONE, Key::F2);
        editor.write("other");
        editor.harness.key_press(Key::Enter);
        times.push(frame(editor) + frame(editor));
        assert!(editor.has("other"));
        editor.undo();
        editor.settle();
    }
    report("Rename", times);
    let mut times = Vec::new();
    // The list of modules is longer than the panel, and a click below the window has no effect.
    editor.reveal("Block mul_f");
    for _ in 0..10 {
        let position = editor.center("Block mul_f");
        editor.pointer(position);
        editor.steps(30);
        for pressed in [true, false, true] {
            editor.button(position, pressed, Modifiers::NONE);
        }
        editor.harness.event(eframe::egui::Event::PointerButton {
            pos: position,
            button: eframe::egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        });
        times.push(frame(editor) + frame(editor));
        assert!(editor.has("mul_f"));
        editor.undo();
        editor.settle();
    }
    report("Add", times);
}
