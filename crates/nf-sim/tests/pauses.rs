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

//! Pauses of a schedule: due times, samples of inputs and records, limits.

mod common;

use common::{clock, float, level, microseconds, name, paused, stimulus, time};
use nf_core::compile::scenario::SignalType;
use nf_core::model::simulation::{MAX_PAUSE_TIME, Pause, Pauses, whole_microseconds};
use nf_core::model::{BoolLimit, FloatLimit, Limit, Scenario, SourceFile};
use nf_record::{Channel, Channels, Header, Reader, Sample, Type, Value, Writer};
use nf_sim::{
    BoolLimitError, BoolSignal, Clock, EmptyWindow, FloatSignal, Outcome, Recording,
    RecordingError, Run, Signal, evaluate, evaluate_bool,
};

/// Start and end of a pause in microseconds.
type Times = (u32, u32);

fn times(clock: &Clock, duration: u64) -> Vec<u64> {
    clock.run_times(microseconds(duration)).collect()
}

/// Returns the due times by counting every due time, as the firmware does.
fn counted(rate: u32, pauses: &[Times], factors: &[u32], duration: u64) -> Vec<Run> {
    let rate = u64::from(rate);
    let mut counters = factors.to_vec();
    let mut runs = Vec::new();
    for due in 0.. {
        let time = due * 1_000_000;
        if time >= duration * rate {
            return runs;
        }
        let mut limits = pauses.iter();
        let is_paused = |&(after, until): &Times| {
            (u64::from(after) * rate..u64::from(until) * rate).contains(&time)
        };
        if limits.any(is_paused) {
            continue;
        }
        // Each `sch_decim` runs with its source, the one next to the `sch_sim` last.
        let levels = counters.iter_mut().zip(factors).rev();
        let mut levels = levels.map(|(counter, factor)| {
            *counter -= 1;
            let is_last = *counter == 0;
            if is_last {
                *counter = *factor;
            }
            is_last
        });
        if levels.all(|is_last| is_last) {
            runs.push(Run {
                time_us: time / rate,
                seconds: due as f64 / rate as f64,
            });
        }
    }
    runs
}

#[test]
fn a_pause_skips_the_due_times_from_its_start_to_its_end() {
    let clock = paused(1000, &[(2000, 5000)]);
    assert_eq!(times(&clock, 8000), [0, 1000, 5000, 6000, 7000]);
    // The limits are exact, also between two due times.
    let clock = paused(1000, &[(2001, 5001)]);
    assert_eq!(times(&clock, 8000), [0, 1000, 2000, 6000, 7000]);
    // One that no run is due in.
    let clock = paused(1000, &[(2001, 3000)]);
    assert_eq!(times(&clock, 5000), [0, 1000, 2000, 3000, 4000]);
    let clock = paused(1000, &[(1000, 2000), (3000, 5000), (5000, 6000)]);
    assert_eq!(times(&clock, 8000), [0, 2000, 6000, 7000]);
}

#[test]
fn a_pause_from_0_moves_the_first_run() {
    let clock = paused(1000, &[(0, 2500)]);
    assert_eq!(times(&clock, 5000), [3000, 4000]);
    assert_eq!(times(&clock, 3000), [0; 0]);
    let whole = paused(1000, &[(0, 5000)]);
    assert_eq!(times(&whole, 5000), [0; 0]);
    assert_eq!(times(&whole, 5001), [5000]);
}

#[test]
fn due_times_between_two_microseconds_are_exact() {
    // Due at 0, 333.3, 666.7, 1000, 1333.3 and 1666.7 us.
    let at = |pause| times(&paused(3000, &[pause]), 1700);
    assert_eq!(at((333, 667)), [0, 1000, 1333, 1666]);
    assert_eq!(at((334, 666)), [0, 333, 666, 1000, 1333, 1666]);
    assert_eq!(at((333, 334)), [0, 666, 1000, 1333, 1666]);
    assert_eq!(at((0, 334)), [666, 1000, 1333, 1666]);
    let runs = paused(3000, &[(300, 1400)]);
    let runs: Vec<_> = runs.runs(microseconds(1700)).collect();
    assert_eq!(runs[1].seconds, 5.0 / 3000.0);
}

#[test]
fn a_decimated_schedule_counts_the_runs_that_take_place() {
    // The source runs at 0, 1, 5, 6, 7, 8 ms and so on, four per run.
    let slow = paused(1000, &[(2000, 5000)]).decimated(4);
    let slow = slow.expect("factor is valid");
    assert_eq!(times(&slow, 15_000), [6000, 10_000, 14_000]);
    // The pause of a whole group moves no phase.
    let slow = paused(1000, &[(4000, 8000)]).decimated(4);
    let slow = slow.expect("factor is valid");
    assert_eq!(times(&slow, 16_000), [3000, 11_000, 15_000]);
}

#[test]
fn due_times_are_those_of_the_firmware() {
    let cases: [(&[Times], &[u32]); 7] = [
        (&[(0, 1)], &[]),
        (&[(0, 7000), (7000, 7001), (20_000, 21_234)], &[]),
        (&[(333, 334), (667, 1000)], &[]),
        (&[(10_000, 40_000)], &[3]),
        (&[(0, 12_345), (30_001, 30_002), (50_000, 51_000)], &[2, 5]),
        (&[(1, 60_000)], &[7]),
        (&[(0, 60_000)], &[2]),
    ];
    for rate in [1, 7, 1000, 3000, 6400, 8000, 999_983, 1_000_000] {
        for (pauses, factors) in cases {
            let clock = paused(rate, pauses);
            let clock = factors
                .iter()
                .try_fold(clock, |c, factor| c.decimated(*factor));
            let clock = clock.expect("factors are valid");
            let runs: Vec<_> = clock.runs(microseconds(60_000)).collect();
            let expected = counted(rate, pauses, factors, 60_000);
            assert_eq!(runs, expected, "{rate} {pauses:?} {factors:?}");
        }
    }
}

#[test]
fn pauses_have_an_order_and_no_overlap() {
    assert_eq!(Pause::new(5, 5), None);
    assert_eq!(Pause::new(6, 5), None);
    let last = i32::MAX.unsigned_abs();
    assert!(Pause::new(0, last).is_some());
    assert_eq!(Pause::new(0, last + 1), None);
    let pause = |after, until| Pause::new(after, until).expect("pause is valid");
    let mut pauses = Pauses::default();
    for (after, until) in [(500_000, 800_000), (100, 200), (200, 500_000)] {
        assert_eq!(pauses.insert(pause(after, until)), Ok(()));
    }
    let sorted: Vec<_> = pauses.iter().map(|pause| pause.to_string()).collect();
    assert_eq!(sorted, ["0.0001 to 0.0002", "0.0002 to 0.5", "0.5 to 0.8"]);
    let before = pauses.clone();
    for (after, until) in [(0, 101), (150, 160), (0, 1_000_000), (100, 200)] {
        assert_eq!(pauses.insert(pause(after, until)), Err(pause(100, 200)));
    }
    assert_eq!(pauses, before);
}

#[test]
fn seconds_are_whole_microseconds_or_none() {
    for (text, expected) in [
        ("0", Some(0)),
        ("0.000001", Some(1)),
        ("0.1", Some(100_000)),
        ("0.3", Some(300_000)),
        ("1.000001", Some(1_000_001)),
        ("2147.483647", Some(2_147_483_647)),
        ("0.0000005", None),
        ("0.1000001", None),
        ("2147.4836465", None),
        ("-0.1", None),
        ("1e30", None),
    ] {
        let seconds: f64 = text.parse().expect("text is a number");
        assert_eq!(whole_microseconds(seconds), expected, "{text}");
    }
    // Every one that a file can have is found again.
    for step in 0..20_000 {
        let microseconds = step * 107_374;
        let text = format!(
            "{}.{:06}",
            microseconds / 1_000_000,
            microseconds % 1_000_000
        );
        let seconds: f64 = text.parse().expect("text is a number");
        assert_eq!(whole_microseconds(seconds), Some(microseconds), "{text}");
    }
    assert_eq!(
        whole_microseconds(MAX_PAUSE_TIME),
        Some(i32::MAX.unsigned_abs())
    );
}

#[test]
fn inputs_have_a_sample_per_run_and_one_at_0() {
    let ramp = |clock: Clock| {
        let signal = FloatSignal::Ramp {
            window: nf_sim::Window::new(time(0.0), time(0.01)).expect("window is valid"),
            from: level(0.0),
            to: level(10.0),
        };
        let stimulus = stimulus("u", clock, signal);
        let samples = stimulus.samples(microseconds(8000));
        samples
            .map(|(time, value)| (time, float(value)))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ramp(paused(1000, &[(2000, 6000)])),
        [(0, 0.0), (1000, 1.0), (6000, 6.0), (7000, 7.0)]
    );
    assert_eq!(
        ramp(paused(1000, &[(0, 6000)])),
        [(0, 0.0), (6000, 6.0), (7000, 7.0)]
    );
    assert_eq!(ramp(paused(1000, &[(0, 8000)])), [(0, 0.0)]);
    // Two changes in one pause leave no trace.
    let signal = BoolSignal::Switch {
        from: false,
        times: vec![time(0.003), time(0.004)],
    };
    let stimulus = stimulus("u", paused(1000, &[(2000, 6000)]), Signal::from(signal));
    let mut samples = stimulus.samples(microseconds(8000));
    assert!(samples.all(|(_, value)| value == Value::Bool(false)));
}

/// Returns a record with a sample per step in microseconds.
fn record(steps: &[u32]) -> Vec<u8> {
    let channel = Channel {
        name: name("y"),
        value_type: Type::Float,
    };
    let channels = Channels::new(vec![channel]).expect("one channel is valid");
    let mut writer = Writer::new(Vec::new(), &Header::new(channels)).expect("record is written");
    for (number, &time_us) in (0_u8..).zip(steps) {
        let sample = Sample {
            number: number.into(),
            time_us,
            values: vec![Value::Float(number.into())],
        };
        writer.write(&sample).expect("sample is written");
    }
    writer.finish().expect("record is written")
}

#[test]
fn a_record_has_the_samples_of_the_runs_that_take_place() {
    let read = |clock: &Clock, steps: &[u32]| {
        let record = record(steps);
        let reader = Reader::new(&record[..]).expect("header is valid");
        let channels = [("y", SignalType::Float)];
        let recording = Recording::read(reader, clock, microseconds(6000), channels, |_| true);
        recording.map(|recording| recording.floats("y").to_vec())
    };
    let middle = paused(1000, &[(1000, 3000)]);
    let found = read(&middle, &[0, 3000, 1000, 1000]).expect("record is complete");
    assert_eq!(found, [0.0, 1.0, 2.0, 3.0]);
    // The time of the first sample is 0 whatever its run is.
    let start = paused(1000, &[(0, 3000)]);
    assert_eq!(
        read(&start, &[0, 1000, 1000]).map(|v| v.len()).ok(),
        Some(3)
    );
    let whole = paused(1000, &[(0, 6000)]);
    assert_eq!(read(&whole, &[]).map(|v| v.len()).ok(), Some(0));

    // Records of a firmware that does not pause, or pauses at another time.
    let error = read(&middle, &[0, 1000, 1000, 1000]).expect_err("time is wrong");
    assert!(
        matches!(
            error,
            RecordingError::Time {
                number: 1,
                expected_us: 3000,
                found_us: 1000
            }
        ),
        "{error}"
    );
    for (clock, steps, expected, found) in [
        (&middle, &[0, 3000, 1000][..], 4, 3),
        (&start, &[0, 1000, 1000, 1000][..], 3, 4),
        (&whole, &[0][..], 0, 1),
    ] {
        let error = read(clock, steps).expect_err("count is wrong");
        let text = format!("[record error]: Expected {expected} samples, found {found}");
        assert_eq!(error.to_string(), text);
    }
}

fn limit(text: &str) -> Limit {
    let text = format!(
        "nodeflight-scenario version=1\nproject \"p.nfproj\"\ncatalog c\nduration 1\ncheck y {{ {text}; }}\n"
    );
    let file = SourceFile {
        name: "s.nfscen".to_owned(),
        bytes: text.into_bytes(),
    };
    let scenario = Scenario::parse(&file).unwrap_or_else(|errors| panic!("{errors:?}"));
    scenario.checks.get("y").expect("check is there").limits[0].clone()
}

fn float_limit(text: &str) -> FloatLimit {
    match limit(text) {
        Limit::Float(limit) => limit,
        limit @ Limit::Bool(_) => panic!("{limit:?} is for bools"),
    }
}

fn bool_limit(text: &str) -> BoolLimit {
    match limit(text) {
        Limit::Bool(limit) => limit,
        limit @ Limit::Float(_) => panic!("{limit:?} is for floats"),
    }
}

#[test]
fn limits_count_the_times_of_the_runs() {
    // Runs at 0, 0.1, 0.5, 0.6 s and so on, whose value is the time.
    let clock = paused(10, &[(200_000, 500_000)]);
    let check = |text: &str| {
        let runs = clock.runs(microseconds(1_000_000));
        evaluate(
            &float_limit(text),
            runs.map(|run| (run, run.seconds as f32)),
        )
    };
    let passed = |text: &str| check(text).map(|outcome| outcome.is_passed());
    assert_eq!(passed("range min=0.5 after=0.15"), Ok(true));
    assert_eq!(passed("range max=0.1 until=0.49"), Ok(true));
    assert_eq!(passed("range max=0.1 until=0.5"), Ok(false));
    assert_eq!(passed("range min=0 after=0.2 until=0.49"), Err(EmptyWindow));
    let Ok(Outcome::Failed { first, .. }) = check("range max=0.4") else {
        panic!("0.5 is beyond 0.4");
    };
    assert_eq!(first.time_us, 500_000);
}

#[test]
fn a_limit_of_a_bool_without_a_run_is_an_error() {
    let evaluate = |clock: &Clock, text: &str| {
        let runs = clock.runs(microseconds(1_000_000));
        let limit = bool_limit(text);
        evaluate_bool(&limit, runs.map(|run| (run, run.time_us >= 500_000)))
    };
    let middle = paused(10, &[(200_000, 500_000)]);
    let is_passed = |text| evaluate(&middle, text).map(|outcome| outcome.is_passed());
    assert_eq!(is_passed("holds #false until=0.45"), Ok(true));
    // The delay counts from the first sample after the pause.
    assert_eq!(is_passed("changes 0.2 from=#false within=0"), Ok(true));
    assert_eq!(is_passed("changes 0.1 from=#false within=0.2"), Ok(false));
    let error = is_passed("holds #false after=0.2 until=0.45");
    assert_eq!(error, Err(BoolLimitError::EmptyWindow(EmptyWindow)));
    let error = is_passed("changes 0.2 0.4 from=#false within=0");
    assert!(
        matches!(error, Err(BoolLimitError::Overlap(..))),
        "{error:?}"
    );
    let end = paused(10, &[(500_000, 1_000_000)]);
    let error = evaluate(&end, "changes 0.5 from=#false within=0");
    assert!(
        matches!(error, Err(BoolLimitError::MissingSample(_))),
        "{error:?}"
    );
}

#[test]
fn a_step_between_samples_with_pauses_fits_the_format() {
    let with = |seconds: u32| paused(1, &[(0, seconds * 1_000_000)]).decimated(4000);
    assert!(with(294).is_ok());
    let error = with(295).expect_err("step is too long");
    assert_eq!(
        error.to_string(),
        "[value error]: Schedule period >2^32 us: 1 Hz, decimation 4000, 295 runs in pauses"
    );
    assert_eq!(paused(1000, &[(0, 5)]).hertz(), clock(1000).hertz());
}
