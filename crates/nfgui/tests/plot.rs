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

//! Panel with signals over time, on simulated samples.

use std::cell::Cell;
use std::num::{NonZeroU32, NonZeroUsize};
use std::rc::Rc;
use std::time::{Duration, Instant};

use eframe::egui::{
    CentralPanel, Event, FontDefinitions, Key, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2,
    Rect, Shape, Theme, TouchPhase, vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use nf_record::{Channel, Channels, Header, Name, Period, Type, Value};
use nf_trace::{Cause, File, Gap, Live, Sample, Trace};
use nfgui::plot::{Act, Clock, PlotPanel, Signal, Unit, Values};

/// Samples per second.
const RATE: u32 = 100;
const ROW: &str = "Row 1, rad/s";

struct State {
    panel: PlotPanel,
    acts: Vec<Act>,
}

type Window = Harness<'static, State>;

fn name(name: &str) -> Name {
    Name::new(name).expect("name is valid")
}

fn header(channels: &[(&str, Type)]) -> Header {
    let channels = channels.iter().map(|(own, value_type)| Channel {
        name: name(own),
        value_type: *value_type,
    });
    let channels = Channels::new(channels.collect()).expect("channels are valid");
    Header {
        period: Period::from_seconds(1.0 / 8000.0),
        decimation: NonZeroU32::new(8000 / RATE).expect("count is above 0"),
        ..Header::new(channels)
    }
}

/// Returns the header of the channels `rate`, `sum` and `on`.
fn usual() -> Header {
    header(&[
        ("rate", Type::Float),
        ("sum", Type::Float),
        ("on", Type::Bool),
    ])
}

/// Returns the sample of a number: `rate` is the number, `sum` half of it, and `on` is true
/// from 5 to 10 s.
fn sample(number: u32) -> Sample {
    let time = Duration::from_secs(1) * number / RATE;
    let number = number as f32;
    let is_on = (5..10).contains(&time.as_secs());
    Sample {
        time,
        values: vec![
            Value::Float(number),
            Value::Float(number / 2.0),
            Value::Bool(is_on),
        ],
        gap: None,
    }
}

fn signal(own: &str, values: Values) -> Signal {
    Signal {
        name: name(own),
        values,
    }
}

fn float(symbol: &str) -> Values {
    Values::Float(Unit::Stored(symbol.to_owned()))
}

/// Returns a panel on a stream without samples. No computation takes time.
fn empty() -> PlotPanel {
    let limit = NonZeroUsize::new(100_000).expect("limit is above 0");
    let clock = Clock::new(|| Duration::ZERO);
    PlotPanel::with_clock(Trace::Live(Live::new(limit)), clock)
}

/// Returns a panel with the usual signals and `count` samples.
fn panel(count: u32) -> PlotPanel {
    let mut panel = empty();
    for signal in [
        signal("rate", float("rad/s")),
        signal("sum", float("rad/s")),
        signal("on", Values::Bool),
    ] {
        panel.add(signal).expect("there is room");
    }
    panel.begin(usual(), Duration::ZERO);
    push(&mut panel, 0..count);
    panel
}

fn push(panel: &mut PlotPanel, numbers: std::ops::Range<u32>) {
    for number in numbers {
        panel.push(&sample(number)).expect("sample fits");
    }
}

fn show(panel: PlotPanel, theme: Theme) -> Window {
    let state = State {
        panel,
        acts: Vec::new(),
    };
    let mut is_new = true;
    let mut window = Harness::builder()
        .with_size(vec2(900.0, 500.0))
        .with_step_dt(1.0 / 60.0)
        .with_theme(theme)
        .build_ui_state(
            move |ui, state: &mut State| {
                if std::mem::take(&mut is_new) {
                    let mut fonts = FontDefinitions::default();
                    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
                    ui.ctx().set_fonts(fonts);
                    ui.ctx().request_repaint();
                    return;
                }
                CentralPanel::default().show(ui, |ui| {
                    let acts = state.panel.show(ui);
                    state.acts.extend(acts);
                });
            },
            state,
        );
    window.run_steps(3);
    window
}

fn open(count: u32) -> Window {
    show(panel(count), Theme::Light)
}

fn click(window: &mut Window, name: &str) {
    window.get_by_label(name).click();
    window.run_steps(3);
}

#[track_caller]
fn assert_shown(window: &Window, texts: &[&str]) {
    for text in texts {
        let found = window.query_all_by_label(text).next();
        assert!(found.is_some(), "the window does not show {text}");
    }
}

fn range(window: &Window) -> [f64; 2] {
    let range = window.state().panel.range();
    [range.start(), range.end()].map(Duration::as_secs_f64)
}

#[track_caller]
fn assert_range(window: &Window, expected: [f64; 2]) {
    let range = range(window);
    let is_near = range
        .iter()
        .zip(expected)
        .all(|(one, other)| (one - other).abs() < 0.03);
    assert!(is_near, "{range:?} in place of {expected:?}");
}

fn row(window: &Window) -> Rect {
    window.get_by_label(ROW).rect()
}

/// Returns the place at a part of the width of the first row.
fn at(window: &Window, part: f32) -> Pos2 {
    let row = row(window);
    row.left_center() + vec2(part * row.width(), 0.0)
}

fn hover(window: &mut Window, part: f32) {
    let place = at(window, part);
    window.hover_at(place);
    window.run_steps(2);
}

fn wheel(window: &mut Window, points: f32) {
    window.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, points),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    // egui spreads the wheel over some frames.
    window.run_steps(60);
}

#[test]
fn a_pause_holds_the_view_while_samples_arrive() {
    let mut window = open(2001);
    assert_range(&window, [10.0, 20.0]);
    assert_shown(
        &window,
        &[
            "rate: 2000 rad/s",
            "sum: 1000 rad/s",
            "on: false",
            "Values at 20.00 s, last in view",
            "100 of 8000 Hz",
        ],
    );
    click(&mut window, "Pause plot");
    push(&mut window.state_mut().panel, 2001..2501);
    window.run_steps(3);
    assert_range(&window, [10.0, 20.0]);
    assert_shown(&window, &["rate: 2000 rad/s"]);
    click(&mut window, "Resume plot");
    assert_range(&window, [15.0, 25.0]);
    assert_shown(&window, &["rate: 2500 rad/s", "Pause plot"]);
}

#[test]
fn a_wheel_zooms_around_the_pointer() {
    let mut window = open(2001);
    hover(&mut window, 0.25);
    wheel(&mut window, 150.0);
    // The plot follows: the right edge stays.
    let [start, end] = range(&window);
    assert!((end - 20.0).abs() < 0.01 && start > 13.0, "{start} {end}");
    assert_shown(&window, &["Pause plot"]);

    click(&mut window, "Show 10 s");
    click(&mut window, "Pause plot");
    hover(&mut window, 0.25);
    wheel(&mut window, 150.0);
    let [start, end] = range(&window);
    let width = end - start;
    assert!(width < 7.0, "{width}");
    assert!((start + 0.25 * width - 12.5).abs() < 0.05, "{start} {end}");
    wheel(&mut window, -3000.0);
    assert_range(&window, [0.0, 20.0]);
}

#[test]
fn a_drag_pauses_and_moves_in_time() {
    let mut window = open(2001);
    let (from, to) = (at(&window, 0.2), at(&window, 0.7));
    window.hover_at(from);
    window.step();
    window.drag_at(from);
    window.step();
    window.hover_at(to);
    window.step();
    window.drop_at(to);
    window.run_steps(3);
    assert_range(&window, [5.0, 15.0]);
    assert_shown(&window, &["Resume plot"]);
    click(&mut window, "Resume plot");
    assert_range(&window, [10.0, 20.0]);
}

#[test]
fn a_double_click_shows_the_whole_history() {
    let mut window = open(2001);
    let place = at(&window, 0.5);
    window.hover_at(place);
    window.step();
    for _ in 0..2 {
        window.drag_at(place);
        window.step();
        window.drop_at(place);
        window.step();
    }
    window.run_steps(2);
    assert_range(&window, [0.0, 20.0]);
    // Following goes on.
    push(&mut window.state_mut().panel, 2001..3001);
    window.run_steps(2);
    assert_range(&window, [0.0, 30.0]);
}

#[test]
fn the_list_has_the_values_at_the_pointer() {
    let mut window = open(2001);
    hover(&mut window, 0.5);
    assert_shown(
        &window,
        &["rate: 1500 rad/s", "sum: 750 rad/s", "Values at 15.00 s"],
    );
    // The pointer over another row counts too.
    let place = window.get_by_label("Row 2, bool").rect();
    window.hover_at(place.left_center() + vec2(place.width() * 0.25, 0.0));
    window.run_steps(2);
    assert_shown(&window, &["Values at 12.50 s"]);
    window.remove_cursor();
    window.run_steps(2);
    assert_shown(&window, &["rate: 2000 rad/s"]);
}

#[test]
fn a_gap_has_no_value() {
    let mut panel = panel(501);
    let missing = NonZeroU32::new(499).expect("count is above 0");
    let cause = Cause::Device;
    let gap = Some(Gap { missing, cause });
    let after = Sample {
        gap,
        ..sample(1000)
    };
    panel.push(&after).expect("sample fits");
    let mut window = show(panel, Theme::Light);
    hover(&mut window, 0.75);
    let text = "No values at 7.50 s: 499 samples missing, buffer of device full";
    assert_shown(&window, &["rate: –", "on: –", text]);
    hover(&mut window, 0.25);
    assert_shown(&window, &["rate: 250 rad/s"]);
}

#[test]
fn a_removed_signal_goes_from_the_list() {
    let mut window = open(2001);
    click(&mut window, "Remove rate");
    assert!(window.query_by_label_contains("rate:").is_none());
    assert_shown(&window, &["sum: 1000 rad/s"]);
    let acts = &window.state().acts;
    assert!(matches!(&acts[..], [Act::Removed(own)] if *own == name("rate")));
    // The other signal keeps its place, which is its colour.
    let rows = window.state().panel.signals().rows();
    let places: Vec<_> = rows[0].signals().map(|(place, _)| place).collect();
    assert_eq!(places, [1]);
    click(&mut window, "Remove sum");
    click(&mut window, "Remove on");
    assert_shown(&window, &["No signals to plot"]);
}

#[test]
fn a_long_name_loses_its_beginning() {
    const LONG: &str = "flight/attitude/controller/rate_loop/front_right.output";
    let mut panel = panel(100);
    for own in [LONG, "a.out"] {
        panel.add(signal(own, float("rad/s"))).expect("signal fits");
    }
    let mut window = show(panel, Theme::Light);
    window.run();
    let texts = |window: &Window| -> Vec<String> {
        let shapes = window.output().shapes.iter();
        let texts = shapes.filter_map(|own| match &own.shape {
            Shape::Text(text) => Some(text.galley.text().to_owned()),
            _ => None,
        });
        texts.collect()
    };
    let shown = texts(&window);
    let short = shown.iter().find(|text| text.starts_with('\u{2026}'));
    let short = short
        .expect("name is shortened")
        .trim_start_matches('\u{2026}');
    assert!(
        LONG.ends_with(short) && short.ends_with("right.output"),
        "{short}"
    );
    assert!(shown.iter().any(|text| text == "a.out"));
    assert!(!shown.iter().any(|text| text == LONG));
    // A screen reader and the tooltip have all of it.
    let place = window.get_by_label(LONG).rect().center();
    window.event(Event::PointerMoved(place));
    window.run_steps(60);
    assert!(texts(&window).iter().any(|text| text == LONG));
}

#[test]
fn an_empty_plot_says_why() {
    let mut window = show(empty(), Theme::Light);
    assert_shown(&window, &["No signals to plot"]);
    let signal = signal("rate", float("rad/s"));
    window.state_mut().panel.add(signal).expect("there is room");
    window.run_steps(2);
    assert_shown(&window, &["No samples yet", "rate: –"]);
    let pause = window.get_by_label("Pause plot");
    assert!(pause.accesskit_node().is_disabled());
    let save = window.get_by_label("Save visible samples");
    assert!(save.accesskit_node().is_disabled());
}

#[test]
fn a_record_has_no_pause() {
    let mut bytes = Vec::new();
    let stream = panel(501);
    let run = stream.history().runs().next().expect("run is there");
    run.write(stream.range(), &mut bytes)
        .expect("memory takes the record");
    let limit = NonZeroUsize::new(100_000).expect("limit is above 0");
    let file = File::read("log", &bytes[..], limit).expect("bytes are a record");
    let mut window = open(2001);
    window.state_mut().panel.open(Trace::File(file));
    window.run_steps(3);
    assert_range(&window, [0.0, 5.0]);
    assert!(window.query_by_label("Pause plot").is_none());
    assert_shown(&window, &["rate: 500.0 rad/s", "Fit whole history"]);
}

#[test]
fn a_save_tells_the_number_of_files() {
    let mut window = open(501);
    assert!(window.query_by_label_contains("files").is_none());
    let panel = &mut window.state_mut().panel;
    panel.begin(usual(), Duration::from_secs(7));
    push(panel, 0..101);
    window.run_steps(3);
    assert_shown(&window, &["2 runs in 2 files"]);
    click(&mut window, "Save visible samples");
    let acts = std::mem::take(&mut window.state_mut().acts);
    let [Act::Save(excerpt)] = &acts[..] else {
        panic!("{acts:?}");
    };
    let directory = tempfile::tempdir().expect("directory is new");
    let paths = excerpt.save(&directory.path().join("log.nfrec"));
    assert_eq!(paths.expect("directory is writable").len(), 2);
}

#[test]
fn the_controls_work_by_keyboard() {
    let mut window = open(2001);
    window.get_by_label("Show 5 s").focus();
    window.run_steps(2);
    window.key_press(Key::Space);
    window.run_steps(3);
    assert_range(&window, [15.0, 20.0]);
    window.get_by_label("Remove sum").focus();
    window.run_steps(2);
    window.key_press(Key::Enter);
    window.run_steps(3);
    assert!(window.query_by_label_contains("sum:").is_none());
}

#[test]
fn both_themes_show_the_panel() {
    for theme in [Theme::Light, Theme::Dark] {
        let window = show(panel(2001), theme);
        assert_shown(&window, &[ROW, "Row 2, bool", "rate: 2000 rad/s"]);
    }
}

/// The times say something in a release build on an idle computer:
/// `cargo test --release -p nfgui --test plot -- --ignored --nocapture`.
#[test]
#[ignore = "measures time"]
fn frames_with_16_signals_and_500000_samples() {
    const SAMPLES: u32 = 500_000;
    const NEW: u32 = 33;
    const FRAMES: u32 = 600;
    let names: Vec<String> = (0..16).map(|number| format!("signal {number}")).collect();
    let channels: Vec<_> = names
        .iter()
        .map(|own| (own.as_str(), Type::Float))
        .collect();
    let sample = |number: u32| {
        let time = Duration::from_micros(500) * number;
        let values = (0_u8..16).map(|channel| {
            let phase = time.as_secs_f32() * (1.0 + f32::from(channel));
            Value::Float(phase.sin() + (time.as_secs_f32() * 900.0).sin() * 0.2)
        });
        let missing = NonZeroU32::MIN;
        let cause = Cause::Device;
        let has_gap = number.is_multiple_of(100) && number > 0;
        Sample {
            time,
            values: values.collect(),
            gap: has_gap.then_some(Gap { missing, cause }),
        }
    };
    for span in [None, Some("Show 10 s")] {
        // Each computation looks at the clock twice, and a frame that waits once.
        let looks = Rc::new(Cell::new((0_u32, Duration::ZERO, Duration::ZERO)));
        let clock = Clock::new({
            let (looks, start) = (looks.clone(), Instant::now());
            move || {
                let now = start.elapsed();
                let (count, _, last) = looks.get();
                looks.set((count + 1, last, now));
                now
            }
        });
        let limit = NonZeroUsize::new(SAMPLES as usize).expect("limit is above 0");
        let mut panel = PlotPanel::with_clock(Trace::Live(Live::new(limit)), clock);
        for own in &names {
            panel.add(signal(own, float(""))).expect("there is room");
        }
        panel.begin(header(&channels), Duration::ZERO);
        for number in 0..SAMPLES {
            panel.push(&sample(number)).expect("sample fits");
        }
        let mut window = show(panel, Theme::Light);
        click(&mut window, span.unwrap_or("Fit whole history"));
        let (mut frames, mut computations) = (Vec::new(), Vec::new());
        let begin = Instant::now();
        for frame in 0..FRAMES {
            for number in 0..NEW {
                let number = SAMPLES + frame * NEW + number;
                let panel = &mut window.state_mut().panel;
                panel.push(&sample(number)).expect("sample fits");
            }
            looks.set((0, Duration::ZERO, Duration::ZERO));
            let start = Instant::now();
            window.step();
            let output = window.output();
            let shapes = output.shapes.clone();
            let triangles = window.ctx.tessellate(shapes, output.pixels_per_point);
            assert!(!triangles.is_empty());
            let time = start.elapsed();
            frames.push(time);
            if let (2, start, end) = looks.get() {
                computations.push(end - start);
            }
            // The rest of a frame on a display of 60 Hz.
            std::thread::sleep(Duration::from_micros(16_667).saturating_sub(time));
        }
        let rate = computations.len() as f64 / begin.elapsed().as_secs_f64();
        frames.sort();
        computations.sort();
        let of = |times: &[Duration]| (times[times.len() / 2], times[times.len() - 1]);
        println!("{}", span.unwrap_or("Whole history"));
        println!("  computation, median and longest: {:?}", of(&computations));
        println!("  frame, median and longest: {:?}", of(&frames));
        println!("  computations per second: {rate:.1}");
    }
}
