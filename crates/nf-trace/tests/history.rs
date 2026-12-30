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

//! Storage of samples, and what a history tells about them.

mod common;

use std::num::NonZeroU16;
use std::time::Duration;

use common::{ALL, after, columns, device, float, floats, header, limit, ms, numbers, push};
use nf_record::{Type, Value};
use nf_trace::{Blank, Live, PushError, Reason, Sample, Trace, default_decimation};

const BLOCK: usize = 1024;

#[test]
fn an_empty_history_has_nothing() {
    let mut live = Live::new(limit(10));
    for _ in 0..2 {
        let history = live.history();
        assert!(history.is_empty());
        assert_eq!((history.len(), history.range()), (0, None));
        assert!(history.at(Duration::ZERO).is_none());
        assert_eq!(history.gaps(ALL).count(), 0);
        assert!(history.outline("a", ALL, columns(10)).is_empty());
        // The same for a run without samples.
        live.begin(header(&[("a", Type::Float)]), ms(5));
    }
    let trace = Trace::Live(live);
    assert_eq!(trace.history().runs().count(), 1);
}

#[test]
fn a_wrong_sample_changes_nothing() {
    let sample = |time, values: &[Value]| Sample {
        time,
        values: values.to_vec(),
        gap: device(3),
    };
    let mut live = Live::new(limit(10));
    let good = sample(ms(2), &[Value::Float(1.0), Value::Int(1)]);
    assert_eq!(live.push(&good), Err(PushError::Run));
    live.begin(
        header(&[("a", Type::Float), ("b", Type::Int)]),
        Duration::ZERO,
    );
    push(&mut live, &[good]);
    for values in [
        &[Value::Float(1.0)][..],
        &[Value::Int(1), Value::Float(1.0)],
        &[Value::Float(1.0), Value::Int(1), Value::Int(1)],
    ] {
        assert_eq!(live.push(&sample(ms(3), values)), Err(PushError::Values));
    }
    let early = sample(ms(1), &[Value::Float(1.0), Value::Int(1)]);
    let error = live.push(&early).expect_err("time is early");
    assert_eq!(
        error.to_string(),
        "[sample error]: Invalid time 1ms after 2ms"
    );
    assert_eq!(numbers(live.history()), [3]);
    // The same time again is no step back.
    push(
        &mut live,
        &[sample(ms(2), &[Value::Float(1.0), Value::Int(1)])],
    );
    assert_eq!(numbers(live.history()), [3, 7]);
}

#[test]
fn the_oldest_blocks_go_at_the_limit() {
    for most in [1, 5, BLOCK, BLOCK + 1, 3000] {
        let mut live = floats(most, &[]);
        for index in 0..10_000_u16 {
            let sample = float(ms(index.into()), index.into());
            push(&mut live, &[sample]);
            let len = live.history().len();
            assert!(len >= most.min(usize::from(index) + 1));
            assert!(len <= most + BLOCK);
        }
        let found = numbers(live.history());
        let first = 10_000 - u32::try_from(found.len()).expect("number is small");
        assert_eq!(found, (first..10_000).collect::<Vec<_>>());
        let range = live.history().range().expect("history has samples");
        assert_eq!(range, ms(first.into())..=ms(9999));
        assert_eq!(first % 1024, 0);
    }
}

#[test]
fn runs_without_samples_go() {
    let mut live = floats(5, &[float(ms(0), 0.0), float(ms(1), 0.0)]);
    let header = header(&[("a", Type::Float)]);
    live.begin(header.clone(), ms(10));
    live.begin(header.clone(), ms(20));
    let starts = |live: &Live| -> Vec<_> { live.history().runs().map(|run| run.start()).collect() };
    assert_eq!(starts(&live), [ms(0), ms(20)]);
    push(&mut live, &vec![float(ms(0), 0.0); 4]);
    assert_eq!((live.history().len(), starts(&live).len()), (6, 2));
    push(&mut live, &[float(ms(0), 0.0)]);
    assert_eq!((live.history().len(), starts(&live)), (5, vec![ms(20)]));
}

#[test]
fn a_gap_whose_samples_before_it_went_has_no_width() {
    let samples = (0..1024).map(|index| float(ms(index), 0.0));
    let mut live = floats(1, &samples.collect::<Vec<_>>());
    push(&mut live, &[after(device(6), float(ms(2000), 0.0))]);
    assert_eq!(numbers(live.history()), [1030]);
    let gaps: Vec<_> = live.history().gaps(ALL).collect();
    let gap = device(6).expect("number is not 0");
    let range = ms(2000)..=ms(2000);
    let reason = Reason::Gap(gap);
    assert_eq!(gaps, [Blank { range, reason }]);
}

#[test]
fn receiving_goes_on_in_a_pause() {
    let mut live = floats(2000, &[float(ms(0), 1.0)]);
    live.pause();
    for index in 1..5000 {
        push(&mut live, &[float(ms(index), 2.0)]);
    }
    live.pause();
    live.begin(header(&[("b", Type::Bool)]), ms(6000));
    assert!(live.is_paused());
    assert_eq!(numbers(live.history()), [0]);
    live.resume();
    assert!(!live.is_paused());
    let history = live.history();
    assert_eq!(history.runs().count(), 2);
    assert_eq!(history.range().map(|range| *range.end()), Some(ms(4999)));
    assert!(history.len() >= 2000);
}

#[test]
fn numbers_count_what_is_missing_and_wrap() {
    let samples = [
        after(device(u32::MAX - 1), float(ms(0), 0.0)),
        float(ms(1), 0.0),
        after(device(2), float(ms(2), 0.0)),
        float(ms(3), 0.0),
    ];
    let mut live = floats(5000, &samples);
    assert_eq!(numbers(live.history()), [u32::MAX - 1, u32::MAX, 2, 3]);
    // Into the next blocks, with a gap at the start of one.
    for index in 4..3000_u32 {
        let gap = device(if index == 1024 { 10 } else { 0 });
        push(&mut live, &[after(gap, float(ms(index.into()), 0.0))]);
    }
    let found = numbers(live.history());
    assert_eq!(found[1022..1026], [1022, 1023, 1034, 1035]);
    assert_eq!(found[2999], 3009);
}

#[test]
fn a_run_starts_after_the_one_before_it() {
    let mut live = floats(100, &[float(ms(0), 1.0), float(ms(50), 2.0)]);
    live.begin(header(&[("b", Type::Bool)]), ms(30));
    let sample = Sample {
        time: ms(0),
        values: vec![Value::Bool(true)],
        gap: None,
    };
    push(&mut live, &[sample]);
    let history = live.history();
    let starts: Vec<_> = history.runs().map(|run| run.start()).collect();
    assert_eq!(starts, [ms(0), ms(50)]);
    // The later run has the time of both.
    let sample = history.at(ms(50)).expect("a sample has the time");
    assert_eq!(sample.value("b"), Some(Value::Bool(true)));
    assert_eq!(sample.value("a"), None);
}

#[test]
fn gaps_and_borders_of_runs_are_times_without_samples() {
    let gap = device(4);
    let mut live = floats(
        100,
        &[
            float(ms(0), 0.0),
            after(gap, float(ms(5), 0.0)),
            float(ms(6), 0.0),
        ],
    );
    live.begin(header(&[("a", Type::Float)]), ms(10));
    push(&mut live, &[after(gap, float(ms(0), 0.0))]);
    let gap = Reason::Gap(gap.expect("number is not 0"));
    let blank = |start, end, reason| Blank {
        range: ms(start)..=ms(end),
        reason,
    };
    let all = [
        blank(0, 5, gap),
        blank(6, 10, Reason::BetweenRuns),
        blank(10, 10, gap),
    ];
    let gaps = |range| live.history().gaps(range).collect::<Vec<_>>();
    assert_eq!(gaps(ALL), all);
    assert_eq!(gaps(ms(2)..=ms(3)), all[..1]);
    assert_eq!(gaps(ms(5)..=ms(6)), all[..2]);
    assert_eq!(gaps(ms(7)..=ms(8)), all[1..2]);
    assert_eq!(gaps(ms(11)..=ms(12)), []);
    #[allow(clippy::reversed_empty_ranges)]
    let reversed = ms(8)..=ms(2);
    assert_eq!(gaps(reversed), []);
}

#[test]
fn the_nearest_sample_is_found() {
    let mut live = floats(
        5000,
        &[
            float(ms(10), 0.0),
            float(ms(20), 1.0),
            after(device(1), float(ms(40), 2.0)),
            float(ms(50), 3.0),
        ],
    );
    live.begin(header(&[("a", Type::Float)]), ms(70));
    push(&mut live, &[float(ms(0), 4.0), float(ms(10), 5.0)]);
    let at = |time| {
        let sample = live.history().at(ms(time))?;
        Some((sample.time(), sample.number()))
    };
    assert_eq!(at(9), None);
    assert_eq!(at(10), Some((ms(10), 0)));
    assert_eq!(at(15), Some((ms(10), 0)));
    assert_eq!(at(16), Some((ms(20), 1)));
    assert_eq!(at(20), Some((ms(20), 1)));
    assert_eq!(at(21), None);
    assert_eq!(at(39), None);
    assert_eq!(at(40), Some((ms(40), 3)));
    assert_eq!(at(46), Some((ms(50), 4)));
    assert_eq!(at(60), None);
    assert_eq!(at(70), Some((ms(70), 0)));
    assert_eq!(at(80), Some((ms(80), 1)));
    assert_eq!(at(81), None);
    let sample = live.history().at(ms(46)).expect("time has a sample");
    assert_eq!(sample.value("a"), Some(Value::Float(3.0)));
    assert_eq!(sample.values().collect::<Vec<_>>(), [Value::Float(3.0)]);
    assert_eq!(sample.run().start(), Duration::ZERO);
}

#[test]
fn the_default_decimation_limits_the_rate() {
    let decimation = |period| default_decimation(period).get();
    let nanos = Duration::from_nanos;
    assert_eq!(decimation(Duration::from_secs_f32(1.0 / 2000.0)), 4);
    assert_eq!(decimation(Duration::from_secs_f32(1.0 / 8000.0)), 16);
    assert_eq!(decimation(nanos(125_000)), 16);
    assert_eq!(decimation(ms(10)), 1);
    assert_eq!(decimation(ms(2)), 1);
    assert_eq!(decimation(Duration::MAX), 1);
    assert_eq!(decimation(nanos(1_999_000)), 2);
    // Rates whose period is no whole number of nanoseconds, rounded both ways.
    for rate in 1..=64_u16 {
        let period = Duration::from_secs(1) / (u32::from(rate) * 500);
        assert_eq!(decimation(period), rate);
        assert_eq!(decimation(period + nanos(1)), rate);
        let period = Duration::from_secs_f32(1.0 / (f32::from(rate) * 500.0));
        assert_eq!(decimation(period), rate);
    }
    assert_eq!(decimation(Duration::from_micros(300)), 7);
    assert_eq!(decimation(nanos(1000)), 2000);
    assert_eq!(default_decimation(nanos(1)), NonZeroU16::MAX);
    assert_eq!(default_decimation(Duration::ZERO), NonZeroU16::MAX);
}
