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

use common::{clock, float, microseconds, name};
use nf_core::compile::bench::ScheduleClock;
use nf_core::compile::scenario::{InputValues, SignalType, ValueSource};
use nf_core::model::simulation::Pauses;
use nf_core::model::{BoolLimit, FloatLimit, Limit, Scenario, SourceFile, Waveform};
use nf_record::{Channel, Channels, Header, Reader, Sample, Type, Value, Writer};
use nf_sim::{
    BoolLimitError, BoolOutcome, BoolSignal, Bounds, Change, ChangesOutcome, Clock, EmptyWindow,
    FloatSignal, HoldsOutcome, MissingChange, Outcome, Point, Recording, Signal, WaveformError,
    bounds, evaluate, evaluate_bool, signal,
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

fn limit(text: &str) -> FloatLimit {
    let check = scenario("constant 0", text).checks;
    match &check.get("y").expect("check is there").limits[0] {
        Limit::Float(limit) => limit.clone(),
        other => panic!("{other:?} is for bools"),
    }
}

fn bool_limit(text: &str) -> BoolLimit {
    let check = scenario("constant 0", text).checks;
    match &check.get("y").expect("check is there").limits[0] {
        Limit::Bool(limit) => limit.clone(),
        other => panic!("{other:?} is for floats"),
    }
}

/// Checks a limit on bools at the runs of a clock for 1 s, `1` for true.
fn on_bools(text: &str, clock: &Clock, values: &str) -> Result<BoolOutcome, BoolLimitError> {
    let runs = clock.runs(microseconds(1_000_000));
    let values = values.chars().map(|value| value == '1');
    evaluate_bool(&bool_limit(text), runs.zip(values))
}

/// Checks a limit on values at 10 Hz.
fn at_10_hertz(text: &str, values: &[f32]) -> Result<Outcome, EmptyWindow> {
    let clock = clock(10);
    let runs = clock.runs(microseconds(1_000_000));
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

fn change(time_ms: u64, value: bool) -> Change {
    Change {
        time_us: time_ms * 1000,
        value,
    }
}

#[test]
fn a_bool_holds_in_its_time() {
    let holds = |text: &str, values: &str| match on_bools(text, &clock(10), values) {
        Ok(BoolOutcome::Holds(outcome)) => outcome,
        other => panic!("{text}: {other:?}"),
    };
    let failed = |time_ms, value| HoldsOutcome::Failed {
        first: change(time_ms, value),
    };
    assert_eq!(holds("holds #true", "1111111111"), HoldsOutcome::Passed);
    assert_eq!(holds("holds #false", "0000000000"), HoldsOutcome::Passed);
    assert_eq!(holds("holds #true", "1110110111"), failed(300, false));
    // Both ends belong to the time, and a change before or after it is none.
    let values = "0001111100";
    let inside = "holds #true after=0.3 until=0.7";
    assert_eq!(holds(inside, values), HoldsOutcome::Passed);
    let early = "holds #true after=0.2 until=0.7";
    assert_eq!(holds(early, values), failed(200, false));
    let late = "holds #true after=0.3 until=0.8";
    assert_eq!(holds(late, values), failed(800, false));
    let open = "holds #true after=0.3";
    assert_eq!(holds(open, values), failed(800, false));
    for (text, values) in [
        ("holds #true after=0.31 until=0.39", values),
        ("holds #true after=0.95", values),
        ("holds #true", ""),
        // The record ends before the time.
        ("holds #true after=0.5", "00011"),
    ] {
        let expected = Err(BoolLimitError::EmptyWindow(EmptyWindow));
        assert_eq!(on_bools(text, &clock(10), values), expected, "{text}");
    }
}

/// Returns the outcome of `changes` with the rest of the node.
fn changes(node: &str, clock: &Clock, values: &str) -> ChangesOutcome {
    match on_bools(&format!("changes {node}"), clock, values) {
        Ok(BoolOutcome::Changes(outcome)) => outcome,
        other => panic!("{node}: {other:?}"),
    }
}

fn missing(value: bool, start_ms: u64, end_ms: u64) -> ChangesOutcome {
    ChangesOutcome::Missing(MissingChange {
        value,
        start_us: start_ms * 1000,
        end_us: end_ms * 1000,
    })
}

fn passed(changes: &[Change]) -> ChangesOutcome {
    ChangesOutcome::Passed {
        changes: changes.to_vec(),
    }
}

#[test]
fn a_bool_changes_at_the_times_and_at_no_other() {
    use ChangesOutcome::Unexpected;
    let at = |node: &str, values: &str| changes(node, &clock(10), values);
    let node = "0.3 0.7 from=#false within=0.0";
    let expected = [change(300, true), change(700, false)];
    assert_eq!(at(node, "0001111000"), passed(&expected));
    for (values, first) in [
        ("0011111000", Unexpected(change(200, true))),
        ("0000111000", missing(true, 300, 300)),
        ("0001111100", missing(false, 700, 700)),
        ("0001011000", Unexpected(change(400, false))),
        ("0001111011", Unexpected(change(800, true))),
        ("0000000000", missing(true, 300, 300)),
        ("1111111111", Unexpected(change(0, true))),
        ("1110000111", Unexpected(change(0, true))),
    ] {
        assert_eq!(at(node, values), first, "{values}");
    }
}

#[test]
fn a_change_can_be_at_time_0() {
    let at = |node: &str, values: &str| changes(node, &clock(10), values);
    let node = "0 from=#false within=0";
    assert_eq!(at(node, "1111111111"), passed(&[change(0, true)]));
    assert_eq!(at(node, "0111111111"), missing(true, 0, 0));
    let late = "0 from=#false within=0.1";
    assert_eq!(at(late, "0111111111"), passed(&[change(100, true)]));
}

#[test]
fn a_change_has_a_delay_from_the_first_sample_on() {
    let at = |node: &str, values: &str| changes(node, &clock(10), values);
    // The sum of 0.7 and 0.1 is below 0.8 as a binary64.
    let node = "0.7 from=#false within=0.1";
    assert_eq!(at(node, "0000000111"), passed(&[change(700, true)]));
    assert_eq!(at(node, "0000000011"), passed(&[change(800, true)]));
    assert_eq!(at(node, "0000000001"), missing(true, 700, 800));
    let short = "0.7 from=#false within=0.0999";
    assert_eq!(at(short, "0000000011"), missing(true, 700, 700));
    // The delay counts from the sample at 0.4 s.
    let between = "0.31 from=#true within=0.1";
    assert_eq!(at(between, "1111100000"), passed(&[change(500, false)]));
    assert_eq!(at(between, "1111110000"), missing(false, 400, 500));
    assert_eq!(
        at(between, "1110000000"),
        ChangesOutcome::Unexpected(change(300, false))
    );
    // Only one change belongs to a time.
    let wide = "0.2 from=#false within=0.5";
    assert_eq!(
        at(wide, "0001001000"),
        ChangesOutcome::Unexpected(change(400, false))
    );
    // The simulation ends before the delay.
    let last = "0.8 from=#false within=5";
    assert_eq!(at(last, "0000000001"), passed(&[change(900, true)]));
    assert_eq!(at(last, "0000000000"), missing(true, 800, 900));
}

#[test]
fn a_slow_schedule_has_the_next_sample_of_a_time() {
    // Runs at 0.3 s and 0.7 s.
    let slow = clock(10).decimated(4).expect("factor is valid");
    let slow = &slow;
    let node = "0.05 0.31 from=#false within=0.0";
    let expected = [change(300, true), change(700, false)];
    assert_eq!(changes(node, slow, "10"), passed(&expected));
    assert_eq!(changes(node, slow, "11"), missing(false, 700, 700));
    let error = |node: &str| match on_bools(&format!("changes {node}"), slow, "10") {
        Err(error) => error.to_string(),
        other => panic!("{node}: {other:?}"),
    };
    // Both times have the same sample.
    assert_eq!(
        error("0.1 0.2 from=#false within=0.0"),
        "[check error]: Overlapping samples of times 0.1 and 0.2"
    );
    // The delay of the first change reaches the sample of the second one.
    assert_eq!(
        error("0.1 0.5 from=#false within=0.4"),
        "[check error]: Overlapping samples of times 0.1 and 0.5"
    );
    assert_eq!(
        error("0.1 0.71 from=#false within=0.0"),
        "[check error]: Missing sample from time 0.71 on"
    );
}

#[test]
fn windows_of_changes_that_touch_do_not_overlap() {
    let node = "0.2 0.4 from=#false within=0.1";
    let expected = [change(300, true), change(400, false)];
    assert_eq!(changes(node, &clock(10), "0001000000"), passed(&expected));
    let found = on_bools(
        "changes 0.2 0.4 from=#false within=0.2",
        &clock(10),
        "0001000000",
    );
    assert!(
        matches!(found, Err(BoolLimitError::Overlap(..))),
        "{found:?}"
    );
}

#[test]
fn a_change_needs_a_sample_at_or_after_its_time() {
    let found = on_bools(
        "changes 0.95 from=#false within=0",
        &clock(10),
        "0000000000",
    );
    assert!(matches!(found, Err(BoolLimitError::MissingSample(_))));
    // The record ends before the time.
    let found = on_bools("changes 0.5 from=#false within=0", &clock(10), "00000");
    assert!(matches!(found, Err(BoolLimitError::MissingSample(_))));
}

#[test]
fn a_decimated_schedule_has_its_own_times() {
    // Runs at 0.3 s and 0.7 s.
    let schedule = ScheduleClock {
        rate: 10,
        pauses: Pauses::default(),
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

/// Returns the values of a waveform for a signal of a type.
fn input_values(waveform: &Waveform, signal_type: SignalType) -> InputValues<'_> {
    match (waveform, signal_type) {
        (Waveform::Float(waveform), SignalType::Float) => {
            InputValues::Float(ValueSource::Waveform(waveform))
        }
        (Waveform::Bool(waveform), SignalType::Bool) => {
            InputValues::Bool(ValueSource::Waveform(waveform))
        }
        (Waveform::Playback(channel), SignalType::Float) => {
            InputValues::Float(ValueSource::Playback(channel))
        }
        (Waveform::Playback(channel), SignalType::Bool) => {
            InputValues::Bool(ValueSource::Playback(channel))
        }
        (waveform, _) => panic!("{waveform:?} is no {signal_type}"),
    }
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
    let read_as = |samples: &[(u32, u32, f32)], channel: &str, signal_type| {
        let record = record(samples);
        let reader = Reader::new(&record[..]).expect("header is valid");
        let channels = [(channel, signal_type)];
        let recording = Recording::read(reader, &clock, microseconds(12_000), channels, |_| true);
        recording.map_err(|error| error.to_string())
    };
    let read = |samples: &[(u32, u32, f32)], channel: &str| {
        let recording = read_as(samples, channel, SignalType::Float);
        recording.map(|recording| recording.floats(channel).to_vec())
    };
    let good = [(0, 0, 1.0), (1, 4000, 2.0), (2, 4000, 3.0)];
    assert_eq!(read(&good, "a"), Ok(vec![1.0, 2.0, 3.0]));
    let error = |text: &str| Err(format!("[record error]: {text}"));
    assert_eq!(read(&good, "b"), error("Missing channel b"));
    assert_eq!(
        read(&good, "flag"),
        error("Invalid type of channel flag, expected float, found bool")
    );
    // The values of the other channel are not kept, and its type counts.
    let part = |flag| {
        let record = record(&good);
        let reader = Reader::new(&record[..]).expect("header is valid");
        let channels = [("a", SignalType::Float), ("flag", flag)];
        let is_kept = |name: &str| name == "a";
        Recording::read(reader, &clock, microseconds(12_000), channels, is_kept)
    };
    let recording = part(SignalType::Bool).expect("record is complete");
    assert_eq!(recording.floats("a"), [1.0, 2.0, 3.0]);
    assert!(recording.bools("flag").is_empty());
    assert!(part(SignalType::Float).is_err());
    let bools = read_as(&good, "flag", SignalType::Bool).expect("channel is a bool");
    assert_eq!(bools.bools("flag"), [true; 3]);
    assert!(bools.floats("flag").is_empty());
    assert_eq!(
        read_as(&good, "a", SignalType::Bool),
        Err("[record error]: Invalid type of channel a, expected bool, found float".to_owned())
    );
    assert_eq!(
        read_as(&good[..2], "flag", SignalType::Bool),
        Err("[record error]: Expected 3 samples, found 2".to_owned())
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
    let convert_as = |waveform: &Waveform, signal_type, record: &[u8]| {
        let record = record.to_vec();
        signal(
            &input_values(waveform, signal_type),
            duration,
            move |path| {
                assert_eq!(path.as_str(), "../r.nfrec");
                Ok(std::io::Cursor::new(record))
            },
        )
    };
    let convert =
        |waveform: &Waveform, record: &[u8]| convert_as(waveform, SignalType::Float, record);
    let samples = |text: &str, record: &[u8]| -> Vec<f32> {
        let signal = convert(&given(text), record).expect("signal is valid");
        let stimulus = common::stimulus("u", clock(4), signal);
        stimulus
            .samples(duration)
            .map(|(_, value)| float(value))
            .collect()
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
    let missing = signal(
        &input_values(&given(play), SignalType::Float),
        duration,
        |_| Err::<&[u8], _>(std::io::ErrorKind::NotFound.into()),
    );
    assert!(matches!(missing, Err(WaveformError::Open { .. })));
    assert!(matches!(
        convert(&given("constant 1"), &[]),
        Ok(Signal::Float(FloatSignal::Constant(_)))
    ));

    let bool_signal = |text: &str| {
        convert_as(&given(text), SignalType::Bool, &played).map_err(|error| error.to_string())
    };
    assert_eq!(
        bool_signal("constant #true"),
        Ok(BoolSignal::Constant(true).into())
    );
    assert_eq!(
        bool_signal("switch 0.25 0.5 from=#true"),
        Ok(BoolSignal::Switch {
            from: true,
            times: vec![common::time(0.25), common::time(0.5)],
        }
        .into())
    );
    assert!(matches!(
        bool_signal(&play.replace("=a", "=flag")),
        Ok(Signal::Bool(BoolSignal::Playback(_)))
    ));
    assert_eq!(
        bool_signal(play),
        Err(
            "[playback error]: Invalid type of channel a, expected bool, found float in ../r.nfrec"
                .to_owned()
        )
    );
}
