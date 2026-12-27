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

//! Limits of a scenario on samples, and the values of a record.

mod common;

use common::{clock, microseconds, name};
use nf_core::compile::bench::ScheduleClock;
use nf_core::model::{Limit, Scenario, SourceFile, Waveform};
use nf_record::{Channel, Channels, Header, Reader, Sample, Type, Value, Writer};
use nf_sim::{
    Bounds, Clock, EmptyWindow, Outcome, Point, Recording, Signal, WaveformError, bounds, evaluate,
    signal,
};

/// Returns a scenario of 1 s with the content of a stimulus and a check.
fn scenario(stimulus: &str, check: &str) -> Scenario {
    let text = format!(
        "nodeflight-scenario version=1\nproject \"p.nfproj\"\ncatalog c\nduration 1\n\
         stimulus u {{ {stimulus}; }}\ncheck y {{ {check}; }}\n"
    );
    let file = SourceFile {
        name: "s.nfscen".to_owned(),
        bytes: text.into_bytes(),
    };
    Scenario::parse(&file).unwrap_or_else(|errors| panic!("{errors:?}"))
}

fn limit(text: &str) -> Limit {
    let check = scenario("constant 0", text).checks;
    check.get("y").expect("check is there").limits[0].clone()
}

/// Checks a limit on values at 10 Hz.
fn at_10_hertz(text: &str, values: &[f32]) -> Result<Outcome, EmptyWindow> {
    let runs = clock(10).runs(microseconds(1_000_000));
    evaluate(&limit(text), runs.zip(values.iter().copied()))
}

fn point(time_us: u64, value: f32) -> Point {
    Point { time_us, value }
}

#[test]
fn limits_give_bounds_as_binary32() {
    let both = |min, max| Bounds { min, max };
    for (text, expected) in [
        ("range min=0.1 max=0.7", both(0.1, 0.7)),
        ("range min=0.1", both(0.1, f32::INFINITY)),
        ("range max=0.1", both(f32::NEG_INFINITY, 0.1)),
        // Computed from the decimals of the file, and rounded once.
        ("settle to=0.8 tolerance=0.1 after=0", both(0.7, 0.9)),
        ("settle to=0.1 tolerance=0 after=0", both(0.1, 0.1)),
        (
            "overshoot from=0 to=1 max=0.1 after=0",
            both(f32::NEG_INFINITY, 1.1),
        ),
        (
            "overshoot from=1 to=-1 max=0.1 after=0",
            both(-1.2, f32::INFINITY),
        ),
    ] {
        assert_eq!(bounds(&limit(text)), expected, "{text}");
    }
}

#[test]
fn a_value_at_a_bound_passes() {
    for (text, value) in [
        ("range min=0.1 max=0.1", 0.1),
        ("settle to=0.8 tolerance=0.1 after=0", 0.7),
        ("overshoot from=0 to=1 max=0.1 after=0", 1.1),
    ] {
        let worst = point(0, value);
        assert_eq!(at_10_hertz(text, &[value]), Ok(Outcome::Passed { worst }));
        let past = if text.starts_with("settle") {
            value.next_down()
        } else {
            value.next_up()
        };
        let worst = point(0, past);
        let expected = Outcome::Failed {
            first: worst,
            worst,
        };
        assert_eq!(at_10_hertz(text, &[past]), Ok(expected), "{text}");
    }
}

#[test]
fn a_failure_has_the_first_and_the_worst_value() {
    let values = [0.0, 1.2, 0.5, 1.5, -0.1, 1.5];
    let found = at_10_hertz("range min=0 max=1", &values);
    let expected = Outcome::Failed {
        first: point(100_000, 1.2),
        worst: point(300_000, 1.5),
    };
    assert_eq!(found, Ok(expected));
    // A step down passes its end below, and a value on the way does not count.
    let found = at_10_hertz("overshoot from=1 to=0 max=0.1 after=0", &[5.0, -0.05, -0.2]);
    let worst = point(200_000, -0.2);
    assert_eq!(
        found,
        Ok(Outcome::Failed {
            first: worst,
            worst
        })
    );
}

#[test]
fn both_ends_belong_to_the_time_of_a_limit() {
    // The times 0.3 and 0.7 have no exact binary form.
    let mut values = [9.0; 10];
    values[3..=7].fill(0.0);
    let passed = at_10_hertz("range max=1 after=0.3 until=0.7", &values);
    let worst = point(300_000, 0.0);
    assert_eq!(passed, Ok(Outcome::Passed { worst }));
    let first = |text: &str| match at_10_hertz(text, &values) {
        Ok(Outcome::Failed { first, .. }) => first.time_us,
        other => panic!("{text}: {other:?}"),
    };
    assert_eq!(first("range max=1 after=0.2 until=0.7"), 200_000);
    assert_eq!(first("range max=1 after=0.3 until=0.8"), 800_000);
    assert_eq!(first("settle to=0 tolerance=1 after=0.3"), 800_000);
}

#[test]
fn a_time_without_a_sample_is_an_error() {
    let values = [f32::NAN; 10];
    for text in [
        "range max=1 after=0.31 until=0.39",
        "settle to=0 tolerance=1 after=0.95",
    ] {
        assert_eq!(at_10_hertz(text, &values), Err(EmptyWindow), "{text}");
    }
    assert_eq!(at_10_hertz("range max=1", &[]), Err(EmptyWindow));
}

#[test]
fn a_value_that_is_not_finite_fails() {
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        // The second limit has the value outside of its time.
        for text in ["range max=1", "range min=-1 after=0.5"] {
            let mut values = [2.0; 10];
            values[2] = value;
            match at_10_hertz(text, &values) {
                Ok(Outcome::NotFinite { first }) => {
                    assert_eq!(first.time_us, 200_000);
                    assert_eq!(first.value.to_bits(), value.to_bits());
                }
                other => panic!("{text}: {other:?}"),
            }
        }
    }
}

#[test]
fn a_decimated_schedule_has_its_own_times() {
    // Runs at 0.3 s and 0.7 s.
    let schedule = ScheduleClock {
        rate: 10,
        factors: vec![2, 2],
    };
    let clock = Clock::of_schedule(&schedule).expect("clock is valid");
    let runs = clock.runs(microseconds(1_000_000)).zip([1.0, 2.0]);
    let found = evaluate(&limit("range max=1.5 after=0.4"), runs);
    let worst = point(700_000, 2.0);
    assert_eq!(
        found,
        Ok(Outcome::Failed {
            first: worst,
            worst
        })
    );
}

/// Returns a record of the channels `a` and `flag`, from number, step and value.
fn record(samples: &[(u32, u32, f32)]) -> Vec<u8> {
    let channel = |text, value_type| Channel {
        name: name(text),
        value_type,
    };
    let channels = vec![channel("a", Type::Float), channel("flag", Type::Bool)];
    let header = Header::new(Channels::new(channels).expect("channels are valid"));
    let mut writer = Writer::new(Vec::new(), &header).expect("record is written");
    for &(number, time_us, value) in samples {
        let values = vec![Value::Float(value), Value::Bool(true)];
        let sample = Sample {
            number,
            time_us,
            values,
        };
        writer.write(&sample).expect("sample is written");
    }
    writer.finish().expect("record is written")
}

#[test]
fn a_record_has_one_sample_per_run() {
    // Runs at 3000, 7000 and 11000 us.
    let clock = clock(1000).decimated(4).expect("factor is valid");
    let read = |samples: &[(u32, u32, f32)], channel: &str| {
        let record = record(samples);
        let reader = Reader::new(&record[..]).expect("header is valid");
        let recording = Recording::read(reader, clock, microseconds(12_000), [channel]);
        recording
            .map(|recording| recording.values(channel).to_vec())
            .map_err(|error| error.to_string())
    };
    let good = [(0, 0, 1.0), (1, 4000, 2.0), (2, 4000, 3.0)];
    assert_eq!(read(&good, "a"), Ok(vec![1.0, 2.0, 3.0]));
    let error = |text: &str| Err(format!("[record error]: {text}"));
    assert_eq!(read(&good, "b"), error("Missing channel b"));
    assert_eq!(
        read(&good, "flag"),
        error("Invalid type of channel flag, expected float, found bool")
    );
    assert_eq!(read(&good[..2], "a"), error("Expected 3 samples, found 2"));
    let more = [good[0], good[1], good[2], (3, 4000, 4.0)];
    assert_eq!(read(&more, "a"), error("Expected 3 samples, found 4"));
    assert_eq!(
        read(&[good[0], (2, 8000, 3.0)], "a"),
        error("Expected sample 1, found 2")
    );
    assert_eq!(
        read(&[good[0], (1, 4001, 2.0)], "a"),
        error("Expected sample 1 at 4000 us, found 4001 us")
    );
}

#[test]
fn waveforms_are_signals() {
    let duration = microseconds(1_000_000);
    let given = |text: &str| {
        let stimuli = scenario(text, "range max=1").stimuli;
        stimuli
            .get("u")
            .expect("stimulus is there")
            .waveform
            .clone()
    };
    let convert = |waveform: &Waveform, record: &[u8]| {
        let record = record.to_vec();
        signal(waveform, duration, move |path| {
            assert_eq!(path.as_str(), "../r.nfrec");
            Ok(std::io::Cursor::new(record))
        })
    };
    let samples = |text: &str, record: &[u8]| -> Vec<f32> {
        let signal = convert(&given(text), record).expect("signal is valid");
        let stimulus = common::stimulus("u", clock(4), signal);
        stimulus.samples(duration).map(|(_, value)| value).collect()
    };
    assert_eq!(samples("constant 0.1", &[]), [0.1; 4]);
    assert_eq!(
        samples("step at=0.5 from=1 to=2", &[]),
        [1.0, 1.0, 2.0, 2.0]
    );
    assert_eq!(
        samples("ramp at=0.25 until=0.75 to=1", &[]),
        [0.0, 0.0, 0.5, 1.0]
    );
    assert_eq!(
        samples("sine frequency=1 amplitude=2 offset=1", &[]),
        [1.0, 3.0, 1.0, -1.0]
    );
    let chirp = samples("chirp from=1 to=1.5 amplitude=1 offset=3", &[]);
    assert_eq!(chirp[0], 3.0);
    let played = record(&[(0, 0, 5.0), (1, 250_000, 6.0)]);
    let play = "playback \"../r.nfrec\" channel=a start=0.25";
    assert_eq!(samples(play, &played), [5.0, 5.0, 6.0, 6.0]);

    let error = |text: &str, record: &[u8]| match convert(&given(text), record) {
        Err(error) => error.to_string(),
        Ok(signal) => panic!("{signal:?}"),
    };
    assert_eq!(
        error(&play.replace("=a", "=b"), &played),
        "[playback error]: Missing channel b in ../r.nfrec"
    );
    assert!(error(play, b"").starts_with("[format error]: "));
    let missing = signal(&given(play), duration, |_| {
        Err::<&[u8], _>(std::io::ErrorKind::NotFound.into())
    });
    assert!(matches!(missing, Err(WaveformError::Open { .. })));
    assert!(matches!(
        convert(&given("constant 1"), &[]),
        Ok(Signal::Constant(_))
    ));
}
