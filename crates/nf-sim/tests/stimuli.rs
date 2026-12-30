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

//! Signals sampled at the runs of a schedule.

mod common;

use std::f64::consts::TAU;

use common::{clock, float, level, microseconds, name, samples, stimulus, time};
use nf_record::{Channel, Channels, Header, Reader, Sample, Type, Value, Writer};
use nf_sim::{
    BoolSignal, Chirp, Clock, FloatSignal, Frequency, Level, Playback, PlaybackError,
    SimulatedTime, Stimulus, Swing, Time, ValueError, Window,
};

/// Returns the samples of the first `duration` microseconds.
fn sampled(clock: Clock, signal: FloatSignal, duration: u64) -> Vec<(u64, f32)> {
    let stimulus = stimulus("u", clock, signal);
    let samples = stimulus.samples(microseconds(duration));
    samples.map(|(time, value)| (time, float(value))).collect()
}

fn times(clock: Clock, duration: u64) -> Vec<u64> {
    let samples = sampled(clock, FloatSignal::Constant(level(1.0)), duration);
    samples.into_iter().map(|(time, _)| time).collect()
}

fn step(at: f64) -> FloatSignal {
    FloatSignal::Step {
        at: time(at),
        from: level(-1.0),
        to: level(2.0),
    }
}

/// Returns the first time at which a step to 2 is there.
fn step_time(clock: Clock, at: f64) -> Option<u64> {
    let samples = sampled(clock, step(at), 2_000_000);
    let (before, after): (Vec<_>, Vec<_>) = samples.iter().partition(|(_, value)| *value < 0.0);
    assert!(after.iter().all(|(_, value)| *value == 2.0));
    let first = after.first().map(|(time, _)| *time);
    assert!(
        before
            .iter()
            .all(|(time, _)| Some(*time) < first || first.is_none())
    );
    first
}

fn hertz(value: f64) -> Frequency {
    Frequency::from_hertz(value).expect("frequency is valid")
}

fn swing(amplitude: f64, offset: f64) -> Swing {
    Swing::new(amplitude, offset).expect("swing is valid")
}

#[test]
fn samples_are_at_the_runs_rounded_down() {
    assert_eq!(
        times(clock(3000), 2001),
        [0, 333, 666, 1000, 1333, 1666, 2000]
    );
    assert_eq!(times(clock(3000), 2000), [0, 333, 666, 1000, 1333, 1666]);
    assert_eq!(times(clock(1000), 1), [0]);
    assert_eq!(times(clock(1_000_000), 3), [0, 1, 2]);
}

#[test]
fn times_do_not_drift() {
    for rate in [3000, 7, 999_983] {
        let duration = 20_000_000;
        let times = times(clock(rate), duration);
        let rate = u64::from(rate);
        assert_eq!(times.len() as u64, (duration * rate).div_ceil(1_000_000));
        for (run, time) in (0_u64..).zip(&times) {
            assert_eq!(*time, run * 1_000_000 / rate);
        }
    }
}

#[test]
fn a_decimated_schedule_runs_with_the_last_run_of_each_group() {
    let slow = clock(1000).decimated(4).expect("factor is valid");
    // The sample at time 0 is not a run.
    assert_eq!(slow.hertz(), 250.0);
    assert_eq!(times(slow, 12_000), [0, 3000, 7000, 11_000]);
    let nested = clock(3000)
        .decimated(2)
        .and_then(|clock| clock.decimated(3));
    let nested = nested.expect("factors are valid");
    assert_eq!(times(nested, 6000), [0, 1666, 3666, 5666]);
    let same = clock(1000).decimated(1).expect("factor is valid");
    assert_eq!(same, clock(1000));
}

#[test]
fn a_step_is_at_the_first_run_from_its_time_on() {
    assert_eq!(step_time(clock(1000), 0.1), Some(100_000));
    assert_eq!(step_time(clock(1000), 0.1001), Some(101_000));
    assert_eq!(step_time(clock(1000), 0.0), Some(0));
    assert_eq!(step_time(clock(1000), 2.0), None);
    // Run 1 is due at 333.33 us, and shows 333.
    assert_eq!(step_time(clock(3000), 0.000_333), Some(333));
    assert_eq!(step_time(clock(3000), 0.000_334), Some(666));
    assert_eq!(step_time(clock(3000), 0.001), Some(1000));
    let slow = clock(1000).decimated(4).expect("factor is valid");
    assert_eq!(step_time(slow.clone(), 0.001), Some(3000));
    assert_eq!(step_time(slow, 0.003), Some(3000));
}

#[test]
fn a_step_at_a_run_is_at_that_run() {
    // The decimals of every time that a user can write down for a run.
    for rate in [1000, 3000, 8000, 6400] {
        for run in 0..2 * u64::from(rate) {
            let Some(microseconds) = (run * 1_000_000).checked_div(u64::from(rate)) else {
                continue;
            };
            if microseconds * u64::from(rate) == run * 1_000_000 {
                let at: f64 = format!(
                    "{}.{:06}",
                    microseconds / 1_000_000,
                    microseconds % 1_000_000
                )
                .parse()
                .expect("number");
                let signal = stimulus("u", clock(rate), step(at));
                let duration = common::microseconds(microseconds + 1);
                let mut last = signal
                    .samples(duration)
                    .skip(run.saturating_sub(1) as usize);
                if run > 0 {
                    assert_eq!(
                        last.next().map(|(_, value)| value),
                        Some(Value::Float(-1.0))
                    );
                }
                assert_eq!(last.next(), Some((microseconds, Value::Float(2.0))));
            }
            if run > 200 {
                break;
            }
        }
    }
}

#[test]
fn a_ramp_is_exact_at_its_ends() {
    let window = Window::new(time(0.002), time(0.006)).expect("window is valid");
    let signal = FloatSignal::Ramp {
        window,
        from: level(0.1),
        to: level(-0.7),
    };
    let values: Vec<_> = sampled(clock(1000), signal, 9000)
        .into_iter()
        .map(|(_, value)| value)
        .collect();
    assert_eq!(values, [0.1, 0.1, 0.1, -0.1, -0.3, -0.5, -0.7, -0.7, -0.7]);
}

#[test]
fn a_sine_has_its_values_at_the_exact_times() {
    let signal = FloatSignal::Sine {
        frequency: hertz(50.0),
        swing: swing(2.0, 1.0),
    };
    let samples = sampled(clock(3000), signal, 40_000);
    assert_eq!(samples[0], (0, 1.0));
    assert_eq!(samples[15], (5000, 3.0));
    assert_eq!(samples[45], (15_000, -1.0));
    // The value is the one at n / rate, not at the whole microseconds.
    for (run, (_, value)) in samples.iter().enumerate() {
        let expected = 1.0 + 2.0 * (TAU * run as f64 / 60.0).sin();
        assert!((f64::from(*value) - expected).abs() < 2e-7, "run {run}");
    }
}

/// The functions of the standard library can give other last bits on another machine.
#[test]
fn a_sine_and_a_chirp_have_the_same_bits_everywhere() {
    let digest = |signal| {
        let samples = sampled(clock(1000), signal, 1_000_000).into_iter();
        samples.fold(0_u64, |digest, (_, value)| {
            (digest ^ u64::from(value.to_bits())).wrapping_mul(0x0100_0000_01b3)
        })
    };
    let sine = FloatSignal::Sine {
        frequency: hertz(7.3),
        swing: swing(1.0, 0.0),
    };
    let chirp = FloatSignal::Chirp(Chirp {
        from: hertz(1.0),
        to: hertz(90.0),
        duration: microseconds(1_000_000),
        swing: swing(1.0, 0.0),
    });
    assert_eq!(
        [digest(sine), digest(chirp)],
        [0x7035_84cc_8fca_0a05, 0xe728_0209_0baa_0565]
    );
}

#[test]
fn a_chirp_has_a_logarithmic_frequency() {
    for (from, to) in [(1.0, 100.0), (100.0, 1.0), (10.0, 10.0), (10.0, 10.000_001)] {
        let duration = SimulatedTime::from_seconds(2.0).expect("time is valid");
        let chirp = Chirp {
            from: hertz(from),
            to: hertz(to),
            duration,
            swing: swing(1.0, 0.0),
        };
        let samples = sampled(clock(8000), FloatSignal::Chirp(chirp), 2_500_000);
        // Sum of the frequency over small steps, by the rule of Simpson.
        let frequency = |t: f64| from * (to / from).powf(t.min(2.0) / 2.0);
        let mut periods = 0.0;
        for (run, (_, value)) in samples.iter().enumerate() {
            let expected = (TAU * periods).sin();
            assert!((f64::from(*value) - expected).abs() < 1e-5, "run {run}");
            let (t, h) = (run as f64 / 8000.0, 1.0 / 8000.0);
            let sum = frequency(t) + 4.0 * frequency(t + h / 2.0) + frequency(t + h);
            periods += sum * h / 6.0;
        }
    }
}

/// Returns the bools at 10 Hz for 1 s, and those of the same stimulus read back
/// from its record.
fn bools(clock: Clock, signal: BoolSignal) -> Vec<bool> {
    let bool_of = |value| match value {
        Value::Bool(value) => value,
        other => panic!("{other:?} is no bool"),
    };
    let duration = microseconds(1_000_000);
    let first = stimulus("u", clock.clone(), signal);
    let samples: Vec<_> = first.samples(duration).collect();
    let mut record = Vec::new();
    first
        .write_record(duration, &mut record)
        .expect("vector is writable");
    let reader = Reader::new(&record[..]).expect("header is valid");
    assert_eq!(reader.header().channels[0].value_type, Type::Bool);
    let playback = Playback::<bool>::read(reader, &name("u"), Time::ZERO).expect("channel");
    let again = stimulus("u", clock, BoolSignal::Playback(playback));
    assert!(again.samples(duration).eq(samples.iter().copied()));
    samples
        .into_iter()
        .map(|(_, value)| bool_of(value))
        .collect()
}

#[test]
fn a_switch_changes_at_each_time() {
    let switch = |from, times: &[f64]| BoolSignal::Switch {
        from,
        times: times.iter().copied().map(time).collect(),
    };
    let (off, on) = (false, true);
    assert_eq!(bools(clock(10), BoolSignal::Constant(on)), [on; 10]);
    // The times 0.3 and 0.7 have no exact binary form.
    let found = bools(clock(10), switch(off, &[0.3, 0.7]));
    assert_eq!(found, [off, off, off, on, on, on, on, off, off, off]);
    let found = bools(clock(5), switch(on, &[0.0, 0.3, 0.8]));
    assert_eq!(found, [off, off, on, on, off]);
    // Between two runs, two changes leave no trace.
    assert_eq!(bools(clock(5), switch(on, &[0.3, 0.35])), [on; 5]);
}

/// Returns a record with the channels `a` (float), `b` (bool) and `c` (float).
/// The samples are at 0, 400 and 1000 us.
fn record(values: [f32; 3]) -> Vec<u8> {
    let channels = [("a", Type::Float), ("b", Type::Bool), ("c", Type::Float)];
    let channels = channels.map(|(text, value_type)| Channel {
        name: name(text),
        value_type,
    });
    let header = Header::new(Channels::new(channels.to_vec()).expect("channels are valid"));
    let mut writer = Writer::new(Vec::new(), &header).expect("vector is writable");
    for ((number, time_us), value) in [(0, 0), (1, 400), (5, 600)].into_iter().zip(values) {
        let sample = Sample {
            number,
            time_us,
            values: vec![Value::Float(-value), Value::Bool(true), Value::Float(value)],
        };
        writer.write(&sample).expect("sample is valid");
    }
    writer.finish().expect("vector is writable")
}

fn playback(record: &[u8], channel: &str, offset: f64) -> Result<Playback<f32>, PlaybackError> {
    let reader = Reader::new(record).expect("header is valid");
    Playback::<f32>::read(reader, &name(channel), time(offset))
}

#[test]
fn a_recording_holds_its_values() {
    let record = record([1.0, 2.0, 3.0]);
    let values = |channel, offset| -> Vec<f32> {
        let signal = FloatSignal::Playback(playback(&record, channel, offset).expect("channel"));
        let samples = sampled(clock(5000), signal, 1800);
        samples.into_iter().map(|(_, value)| value).collect()
    };
    // Runs every 200 us.
    assert_eq!(
        values("c", 0.0),
        [1.0, 1.0, 2.0, 2.0, 2.0, 3.0, 3.0, 3.0, 3.0]
    );
    assert_eq!(values("a", 0.0)[2], -2.0);
    assert_eq!(
        values("c", 0.0004),
        [1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 3.0, 3.0]
    );
    assert_eq!(values("c", 0.000_401)[4..6], [1.0, 2.0]);
    assert_eq!(values("c", 1.0), [1.0; 9]);
}

#[test]
fn a_recording_at_the_rate_of_the_schedule_is_repeated_exactly() {
    let ramp = FloatSignal::Ramp {
        window: Window::new(Time::ZERO, time(0.01)).expect("window is valid"),
        from: level(0.0),
        to: level(1.0),
    };
    let original = stimulus("u", clock(3000), ramp);
    let duration = microseconds(20_000);
    let mut record = Vec::new();
    original
        .write_record(duration, &mut record)
        .expect("vector is writable");
    let signal = FloatSignal::Playback(playback(&record, "u", 0.0).expect("channel"));
    let repeated = stimulus("u", clock(3000), signal);
    assert!(original.samples(duration).eq(repeated.samples(duration)));
}

#[test]
fn channels_that_cannot_be_played_are_errors() {
    let message = |record: &[u8], channel| {
        let error = playback(record, channel, 0.0).expect_err("channel is refused");
        error.to_string()
    };
    let good = record([1.0, 2.0, 3.0]);
    assert_eq!(message(&good, "d"), "[playback error]: Missing channel d");
    assert_eq!(
        message(&good, "b"),
        "[playback error]: Invalid type of channel b, expected float, found bool"
    );
    assert_eq!(
        message(&record([1.0, 2.0, f32::NAN]), "c"),
        "[playback error]: Invalid value NaN of channel c at 1000 us, expected finite float"
    );
    let bools = |channel| {
        let reader = Reader::new(&good[..]).expect("header is valid");
        Playback::<bool>::read(reader, &name(channel), Time::ZERO)
    };
    assert!(bools("b").is_ok());
    assert_eq!(
        bools("c").expect_err("channel is refused").to_string(),
        "[playback error]: Invalid type of channel c, expected bool, found float"
    );
    let samples = 3 * (8 + 3 * 4);
    let empty = &good[..good.len() - samples];
    assert_eq!(message(empty, "a"), "[playback error]: Missing samples");
}

#[test]
fn a_record_has_the_samples() {
    let slow = clock(3000).decimated(3).expect("factor is valid");
    let stimulus = stimulus("rc/throttle", slow, step(0.002));
    let mut record = Vec::new();
    stimulus
        .write_record(microseconds(4000), &mut record)
        .expect("vector is writable");
    let reader = Reader::new(&record[..]).expect("header is valid");
    let header = reader.header();
    assert_eq!(header.channels[0].name, *stimulus.input());
    assert_eq!(header.channels[0].value_type, Type::Float);
    assert_eq!(header.period.map(|period| period.seconds()), Some(0.001));
    let numbers: Vec<_> = reader
        .map(|sample| sample.expect("sample").number)
        .collect();
    assert_eq!(numbers, [0, 1, 2, 3, 4]);
    let expected = [
        (0, -1.0),
        (666, -1.0),
        (1666, -1.0),
        (2666, 2.0),
        (3666, 2.0),
    ];
    assert_eq!(
        samples(&record),
        expected.map(|(time, value)| (time, vec![value]))
    );
}

#[test]
fn a_period_beyond_the_format_is_an_error() {
    // The largest step between two samples is 2^32 - 1 us.
    let clock = clock(1);
    assert!(clock.clone().decimated(4294).is_ok());
    let error = clock
        .clone()
        .decimated(4295)
        .expect_err("period is too long");
    assert_eq!(
        error.to_string(),
        "[value error]: Schedule period >2^32 us: 1 Hz, decimation 4295"
    );
    let nested = clock
        .decimated(4294)
        .and_then(|clock| clock.decimated(u32::MAX));
    assert!(nested.is_err());
}

#[test]
fn values_without_sense_are_errors() {
    for value in [-1e-9, f64::NAN, f64::INFINITY] {
        assert!(matches!(
            Time::from_seconds(value),
            Err(ValueError::Time(_))
        ));
        assert!(SimulatedTime::from_seconds(value).is_err());
        assert!(Frequency::from_hertz(value).is_err());
    }
    for value in [0.0, 1e-7, 1.9e13] {
        assert!(SimulatedTime::from_seconds(value).is_err());
    }
    assert_eq!(
        SimulatedTime::from_seconds(0.3).map(SimulatedTime::microseconds),
        Ok(300_000)
    );
    for value in [f64::NAN, f64::INFINITY, 1e39, -1e39] {
        assert!(Level::new(value).is_err());
        assert!(Swing::new(value, 0.0).is_err());
        assert!(Swing::new(0.0, value).is_err());
    }
    assert!(Swing::new(2e38, -2e38).is_err());
    assert!(Frequency::from_hertz(0.0).is_err());
    assert!(Clock::new(0).is_err());
    assert!(Clock::new(1_000_001).is_err());
    assert!(clock(1).decimated(0).is_err());
    assert!(Window::new(time(1.0), time(1.0)).is_err());
}

#[test]
fn a_sine_beyond_half_of_the_rate_is_an_error() {
    let sine = |frequency| FloatSignal::Sine {
        frequency: hertz(frequency),
        swing: swing(1.0, 0.0),
    };
    let chirp = |from, to| {
        FloatSignal::Chirp(Chirp {
            from: hertz(from),
            to: hertz(to),
            duration: microseconds(1),
            swing: swing(1.0, 0.0),
        })
    };
    let slow = clock(1000).decimated(4).expect("factor is valid");
    let new = |signal| Stimulus::new(name("u"), slow.clone(), signal);
    assert!(new(sine(124.9)).is_ok());
    assert!(new(chirp(124.9, 1.0)).is_ok());
    for signal in [sine(125.0), chirp(125.0, 1.0), chirp(1.0, 125.0)] {
        let error = new(signal).expect_err("frequency is too high");
        assert_eq!(
            error.to_string(),
            "[value error]: Invalid frequency 125 Hz, expected below half of schedule rate 250 Hz"
        );
    }
}
