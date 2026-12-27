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

use std::time::{Duration, Instant};

use eframe::egui::vec2;
use support::{Editor, Place, TOP, common::large};

const FRAMES: usize = 300;
/// Longest time of a frame without a change.
const BUDGET: Duration = Duration::from_millis(4);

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
    for (round, offset) in [30.0, -30.0].into_iter().cycle().take(10).enumerate() {
        if round > 0 {
            editor.grab("gen0", vec2(offset, 0.0));
        }
        let position = editor.center("gen0");
        editor.harness.event(eframe::egui::Event::PointerButton {
            pos: position,
            button: eframe::egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        });
        // The frame that applies the edit, and the first one that shows it.
        released.push(frame(&mut editor) + frame(&mut editor));
        editor.settle();
    }
    report("two frames of a drop", released);
    assert!(still < BUDGET, "{still:?}");
}
