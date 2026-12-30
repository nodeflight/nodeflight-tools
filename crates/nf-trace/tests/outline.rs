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

//! Lines of a drawing.

mod common;

use std::ops::RangeInclusive;
use std::time::Duration;

use common::{ALL, after, columns, device, float, floats, header, limit, ms, points, push};
use nf_record::{Type, Value};
use nf_trace::{History, Live, Piece, Point, Sample};

#[test]
fn few_samples_stay() {
    let samples = (0..20_u16).map(|index| float(ms(index.into()), index.into()));
    let live = floats(100, &samples.collect::<Vec<_>>());
    let outline = |range, count| points(&live.history().outline("a", range, columns(count)));
    let expected = |from: u16, to: u16| {
        let points = (from..=to).map(|index| (index.into(), index.into()));
        vec![points.collect::<Vec<(u128, f64)>>()]
    };
    assert_eq!(outline(ALL, 10), expected(0, 19));
    // One more sample on both sides.
    assert_eq!(outline(ms(5)..=ms(8), 10), expected(4, 9));
    let between = Duration::from_micros(5100)..=Duration::from_micros(5200);
    assert_eq!(outline(between, 1), expected(5, 6));
    assert_eq!(outline(ms(5)..=ms(5), 10), expected(4, 6));
    assert!(outline(ms(20)..=ms(30), 10).is_empty());
    assert!(live.history().outline("b", ALL, columns(10)).is_empty());
}

#[test]
fn a_line_ends_at_gaps_and_values_that_are_not_finite() {
    let live = floats(
        100,
        &[
            float(ms(0), 0.0),
            float(ms(1), 1.0),
            after(device(1), float(ms(3), 3.0)),
            float(ms(4), f32::NAN),
            float(ms(5), 5.0),
            float(ms(6), 6.0),
            float(ms(7), f32::INFINITY),
            float(ms(8), f32::NEG_INFINITY),
        ],
    );
    let outline = |range| points(&live.history().outline("a", range, columns(10)));
    let all = [
        vec![(0, 0.0), (1, 1.0)],
        vec![(3, 3.0)],
        vec![(5, 5.0), (6, 6.0)],
    ];
    assert_eq!(outline(ALL), all);
    // The sample across a gap is no neighbor, and none has a line over it.
    assert_eq!(outline(ms(3)..=ms(4)), all[1..2]);
    assert!(outline(ms(2)..=ms(2)).is_empty());
}

#[test]
fn a_line_ends_at_the_border_of_runs() {
    let mut live = Live::new(limit(100));
    let runs = [
        header(&[("a", Type::Float), ("b", Type::Bool)]),
        header(&[("b", Type::Int), ("c", Type::Bool)]),
        header(&[("a", Type::Int)]),
    ];
    let values = [
        vec![Value::Float(0.5), Value::Bool(true)],
        vec![Value::Int(-3), Value::Bool(false)],
        vec![Value::Int(7)],
    ];
    for (index, (header, values)) in (0..).zip(runs.into_iter().zip(values)) {
        live.begin(header, ms(10 * index));
        for time in [ms(0), ms(1)] {
            let values = values.clone();
            let gap = None;
            push(&mut live, &[Sample { time, values, gap }]);
        }
    }
    let outline = |channel| points(&live.history().outline(channel, ALL, columns(10)));
    let line = |start, value| vec![(start, value), (start + 1, value)];
    assert_eq!(outline("a"), [line(0, 0.5), line(20, 7.0)]);
    assert_eq!(outline("b"), [line(0, 1.0), line(10, -3.0)]);
    assert_eq!(outline("c"), [line(10, 0.0)]);
}

#[test]
fn a_spike_survives() {
    let samples = (0..100_000_u32).map(|index| {
        let value = match index {
            50_021 => 100.0,
            70_000 => -100.0,
            _ => 0.0,
        };
        float(ms(index.into()), value)
    });
    let live = floats(100_000, &samples.collect::<Vec<_>>());
    let pieces = live.history().outline("a", ALL_SAMPLES, columns(100));
    let [piece] = &points(&pieces)[..] else {
        panic!("samples have no gap");
    };
    assert!(piece.contains(&(50_021, 100.0)));
    assert!(piece.contains(&(70_000, -100.0)));
    assert!(piece.len() <= 200);
}

const ALL_SAMPLES: RangeInclusive<Duration> = Duration::ZERO..=Duration::from_secs(100);

#[test]
fn a_column_of_many_gaps_keeps_its_extremes() {
    let samples = (0..100_000_u32).map(|index| {
        let value = if index == 777 { 9.0 } else { 1.0 };
        let gap = device(if index % 3 == 0 { 1 } else { 0 });
        after(gap, float(ms(index.into()), value))
    });
    let live = floats(100_000, &samples.collect::<Vec<_>>());
    let pieces = live.history().outline("a", ALL_SAMPLES, columns(10));
    assert!(pieces.len() <= 40);
    let pieces = points(&pieces);
    assert!(pieces.iter().flatten().any(|point| *point == (777, 9.0)));
}

#[test]
fn a_column_keeps_its_ends_and_the_extremes_between_gaps() {
    let gap = device(1);
    let samples = [
        float(ms(0), 0.0),
        float(ms(1), 1.0),
        after(gap, float(ms(2), 5.0)),
        float(ms(3), 2.0),
        after(gap, float(ms(4), -4.0)),
        after(gap, float(ms(5), 3.0)),
        float(ms(6), f32::NAN),
        float(ms(7), 9.0),
        float(ms(8), 8.0),
    ];
    let live = floats(100, &samples);
    let pieces = live.history().outline("a", ms(0)..=ms(8), columns(1));
    let expected = [
        vec![(0, 0.0), (1, 1.0)],
        vec![(2, 5.0), (3, 2.0)],
        vec![(4, -4.0)],
        vec![(7, 9.0), (8, 8.0)],
    ];
    assert_eq!(points(&pieces), expected);
}

/// Sample of the naive outline: time, value and whether a gap is before it.
type Plain = (Duration, f64, bool);

/// Lowest and highest value of adjacent samples, in their order.
fn extremes(samples: &[Plain]) -> Vec<Point> {
    let first_by = |is_better: fn(f64, f64) -> bool| {
        let mut best = 0;
        for (index, sample) in samples.iter().enumerate() {
            if is_better(sample.1, samples[best].1) {
                best = index;
            }
        }
        best
    };
    let mut indices = vec![first_by(|a, b| a < b), first_by(|a, b| a > b)];
    indices.sort_unstable();
    indices.dedup();
    let point = |index: usize| Point {
        time: samples[index].0,
        value: samples[index].1,
    };
    indices.into_iter().map(point).collect()
}

/// Returns the lines of one run by looking at every sample.
fn naive(samples: &[Plain], range: &RangeInclusive<Duration>, columns: u32) -> Vec<Piece> {
    let inside = samples.iter().filter(|sample| range.contains(&sample.0));
    let is_reduced = inside.count() > 2 * columns as usize;
    let first = samples.iter().position(|sample| sample.0 >= *range.start());
    let end = samples.iter().rposition(|sample| sample.0 <= *range.end());
    let first = first.unwrap_or(samples.len()).saturating_sub(1);
    let end = end.map_or(0, |last| last + 1) + 1;
    let width = (*range.end() - *range.start()).as_nanos();
    let group = |index: usize| -> i128 {
        let time = samples[index].0;
        if !is_reduced {
            return i128::try_from(index).expect("index is small");
        }
        if time < *range.start() {
            return -1;
        }
        if time > *range.end() {
            return i128::from(columns);
        }
        let column = ((time - *range.start()).as_nanos() * u128::from(columns))
            .checked_div(width)
            .unwrap_or(0);
        i128::try_from(column.min(u128::from(columns) - 1)).expect("column is small")
    };
    // Samples of each piece, and in it of each group.
    let mut pieces: Vec<Vec<(i128, Vec<Plain>)>> = vec![Vec::new()];
    for index in first..end.min(samples.len()) {
        let sample = samples[index];
        if sample.2 || !sample.1.is_finite() {
            pieces.push(Vec::new());
        }
        if !sample.1.is_finite() {
            continue;
        }
        let group = group(index);
        let piece = pieces.last_mut().expect("a piece is open");
        match piece.last_mut() {
            Some((last, samples)) if *last == group => samples.push(sample),
            _ => piece.push((group, vec![sample])),
        }
    }
    pieces.retain(|piece| !piece.is_empty());
    let lines = pieces.iter().map(|piece| {
        let groups = piece.iter();
        groups
            .flat_map(|(_, samples)| extremes(samples))
            .collect::<Piece>()
    });
    lines
        .filter(|piece| piece.len() > 1 || range.contains(&piece[0].time))
        .collect()
}

fn plain(history: &History, channel: &str) -> Vec<Plain> {
    let samples = history.runs().flat_map(|run| run.samples(ALL));
    let samples = samples.map(|sample| {
        let value = match sample.value(channel).expect("run has the channel") {
            Value::Float(value) => value.into(),
            Value::Bool(value) => value.into(),
            Value::Int(value) => value.into(),
        };
        (sample.time(), value, sample.gap().is_some())
    });
    samples.collect()
}

#[test]
fn the_outline_is_the_one_of_all_samples() {
    let mut random = fastrand::Rng::with_seed(5);
    let mut compared = 0;
    for round in 0..60 {
        let mut live = Live::new(limit(random.usize(1..8000)));
        let types = [("f", Type::Float), ("b", Type::Bool), ("i", Type::Int)];
        live.begin(header(&types), Duration::from_nanos(random.u64(..1000)));
        let mut time = Duration::ZERO;
        // Few cuts, so that no column has more than the visible pieces.
        let cuts = if round % 3 == 0 { 0.0 } else { 0.0005 };
        for _ in 0..random.usize(1..10_000) {
            let is_cut = |random: &mut fastrand::Rng| random.f64() < cuts;
            let float = if is_cut(&mut random) {
                f32::NAN
            } else {
                random.f32() - 0.5
            };
            let gap = device(if is_cut(&mut random) { 3 } else { 0 });
            // Several samples with the same time, too.
            let values = vec![
                Value::Float(float),
                Value::Bool(random.f32() < 0.01),
                Value::Int(random.i32(-5..5)),
            ];
            push(&mut live, &[Sample { time, values, gap }]);
            time += Duration::from_nanos(random.u64(..2_000));
        }
        let history = live.history();
        let last = u64::try_from(time.as_nanos()).expect("time is short");
        for _ in 0..20 {
            let start = random.u64(..=last);
            let end = random.u64(start..=last + 1000);
            let range = Duration::from_nanos(start)..=Duration::from_nanos(end);
            let count = random.u32(1..1500);
            for (channel, _) in types {
                let expected = naive(&plain(history, channel), &range, count);
                if may_hide(&expected, &range, count) {
                    continue;
                }
                compared += 1;
                let found = history.outline(channel, range.clone(), columns(count));
                assert_eq!(found, expected, "{channel} {range:?} {count}");
            }
        }
    }
    assert!(compared > 3000, "{compared} of 3600 compared");
}

/// Tells whether a column may have more pieces than the visible ones.
fn may_hide(pieces: &[Piece], range: &RangeInclusive<Duration>, columns: u32) -> bool {
    let width = (*range.end() - *range.start()) / columns;
    let start = |piece: &Piece| piece[0].time;
    pieces
        .windows(4)
        .any(|pieces| start(&pieces[3]) - start(&pieces[0]) <= width * 2)
}
