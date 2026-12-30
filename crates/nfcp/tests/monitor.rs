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

//! Streams of monitors: the receiver of the client and the simulated device.
//!
//! The schedules `idle` and `quiet` send no frames during a test. Frames made by
//! hand take their place, for numbers and times that the device does not
//! produce.

mod common;

use std::num::NonZeroU16;
use std::time::Duration;

use common::{TestClient, client, exchange, name};
use nfcp::Clock as _;
use nfcp::client::{Channel, Gap, Session, Stream, StreamSample, StreamSetup};
use nfcp::error::{Error, Failure, StreamStep};
use nfcp::frame::{self, Decoder, Received};
use nfcp::mgmt::{LogMessage, SessionId};
use nfcp::monitor::{Monitor, MonitorState, Source};
use nfcp::operation::Operation;
use nfcp::param::{Value, ValueType};
use nfcp::simulator::{
    Fault, MonitorSetup, Setup, Signal, SignalOutput, SimulatedClock, SimulatedTransport,
    Simulator, Trigger,
};
use nfcp::state::{Schedule, Spans, Timing};
use nfcp::transport::Transport as _;

type TestSession<'a> = Session<'a, SimulatedTransport, SimulatedClock>;

const MILLI: Duration = Duration::from_millis(1);
const SECOND: Duration = Duration::from_secs(1);

const OPEN: u8 = 1;
const SET_CHANNEL: u8 = 2;
const START: u8 = 3;
const STOP: u8 = 4;

fn setup() -> Setup {
    let schedule = |name: &str, period: Option<Duration>| Schedule {
        name: name.to_owned(),
        timing: period.map_or(Timing::NotRun, |period| {
            let period = Spans {
                last: period,
                max: period,
            };
            Timing::Running {
                runs: 2,
                period,
                execution: period,
            }
        }),
    };
    let monitor = |name: &str, buffer| MonitorSetup {
        name: name.to_owned(),
        channels: 4,
        buffer,
    };
    let signal = |source: &str, output| Signal {
        source: source.to_owned(),
        output,
    };
    Setup {
        schedules: vec![
            schedule("fast", Some(MILLI)),
            schedule("slow", Some(10 * MILLI)),
            schedule("idle", None),
            schedule("quiet", Some(1000 * SECOND)),
        ],
        // The second one holds 19 samples of a channel.
        monitors: vec![monitor("first", 4096), monitor("second", 240)],
        signals: vec![
            signal("gyro.x", SignalOutput::Float(|run| run.number as f32 / 2.0)),
            signal("a/b.c.even", SignalOutput::Bool(|run| run.number % 2 == 0)),
            signal("run.ms", SignalOutput::Int(|run| run.at.as_millis() as i32)),
            signal("arm.permit", SignalOutput::NoValue),
        ],
        ..common::setup()
    }
}

fn source(text: &str) -> Source {
    Source::new(text).unwrap()
}

/// Stream of the time in ms.
fn stream_of(monitor: u8, schedule: &str) -> StreamSetup {
    StreamSetup {
        monitor,
        schedule: schedule.to_owned(),
        decimation: NonZeroU16::MIN,
        sources: vec![source("run.ms")],
    }
}

/// Returns a frame of a stream of one int channel, whose value is the number.
fn frame(monitor: u8, number: u32, times_us: &[u32]) -> Vec<u8> {
    let mut packet = vec![0x0c, 5, monitor];
    packet.extend(number.to_be_bytes());
    for (offset, time) in (0..).zip(times_us) {
        packet.extend(time.to_be_bytes());
        packet.extend(number.wrapping_add(offset).to_be_bytes());
    }
    frame::encode(&packet)
}

/// Receives for 1 ms and takes the samples.
fn arrived(session: &mut TestSession<'_>, stream: &mut Stream) -> Vec<StreamSample> {
    session.pause(MILLI).unwrap();
    session.take_samples(stream)
}

fn receive_for(
    session: &mut TestSession<'_>,
    stream: &mut Stream,
    duration: Duration,
) -> Vec<StreamSample> {
    session.pause(duration).unwrap();
    session.take_samples(stream)
}

fn numbers(samples: &[StreamSample]) -> Vec<u32> {
    samples.iter().map(|sample| sample.number).collect()
}

fn gaps(samples: &[StreamSample]) -> Vec<(u32, Gap)> {
    let gap = |sample: &StreamSample| Some((sample.number, sample.gap?));
    samples.iter().filter_map(gap).collect()
}

fn int(sample: &StreamSample) -> i32 {
    let [Value::Int(value)] = sample.values[..] else {
        panic!("{sample:?}");
    };
    value
}

/// Checks that `at` follows the values of `run.ms`.
fn assert_times(samples: &[StreamSample]) {
    let first = int(&samples[0]);
    for sample in samples {
        let expected = MILLI * (int(sample) - first) as u32;
        assert!(sample.at.abs_diff(expected) < MILLI / 100, "{sample:?}");
    }
}

/// Returns how often an operation of the class arrived.
fn count(simulator: &Simulator, op: u8) -> usize {
    let requests = simulator.requests();
    let matches = requests
        .iter()
        .filter(|request| request.packet.starts_with(&[0x0e, op]));
    matches.count()
}

fn states(session: &mut TestSession<'_>) -> Vec<MonitorState> {
    let monitors = session.monitors().unwrap();
    monitors.iter().map(|monitor| monitor.state).collect()
}

fn start() -> (Simulator, TestClient) {
    let simulator = Simulator::new(setup());
    let client = client(&simulator);
    (simulator, client)
}

#[test]
fn monitors_are_listed() {
    let (_, mut client) = start();
    let mut session = client.open().unwrap();
    let monitor = |index, name: &str, buffer| Monitor {
        index,
        name: name.to_owned(),
        channels: 4,
        buffer,
        state: MonitorState::Free,
    };
    let expected = [monitor(0, "first", 4096), monitor(1, "second", 240)];
    assert_eq!(session.monitors().unwrap(), expected);

    let mut client = common::client(&Simulator::new(common::setup()));
    assert_eq!(client.open().unwrap().monitors().unwrap(), []);
}

#[test]
fn values_of_every_type() {
    let (_, mut client) = start();
    let mut session = client.open().unwrap();
    let setup = StreamSetup {
        decimation: NonZeroU16::new(3).unwrap(),
        sources: ["gyro.x", "a/b.c.even", "run.ms", "@count"]
            .map(source)
            .to_vec(),
        ..stream_of(0, "fast")
    };
    let mut stream = session.start_stream(&setup).unwrap();
    assert_eq!((stream.monitor(), stream.schedule()), (0, "fast"));
    assert_eq!(stream.decimation().get(), 3);
    assert_eq!(stream.period(), Some(MILLI));
    let types = [
        ValueType::Float,
        ValueType::Bool,
        ValueType::Int,
        ValueType::Int,
    ];
    let channels = setup.sources.iter().cloned().zip(types);
    let channels: Vec<Channel> = channels
        .map(|(source, value_type)| Channel { source, value_type })
        .collect();
    assert_eq!(stream.channels(), channels);
    assert_eq!(stream.start(), None);
    session.pause(100 * MILLI).unwrap();
    let value = Value::Int(7);
    session.set_parameter(&name("count"), value).unwrap();
    session.pause(100 * MILLI).unwrap();
    let mut samples = session.take_samples(&mut stream);
    samples.extend(session.stop_stream(stream).unwrap());
    assert!(samples.len() > 50, "{}", samples.len());
    let run_of = |sample: &StreamSample| {
        let Value::Int(run) = sample.values[2] else {
            panic!("{sample:?}");
        };
        run
    };
    let first = run_of(&samples[0]);
    for (number, sample) in (0..).zip(&samples) {
        let run = first + 3 * number;
        assert_eq!(sample.number, number as u32);
        assert_eq!(sample.at, MILLI * 3 * number as u32);
        assert_eq!(sample.gap, None);
        let values = [
            Value::Float(run as f32 / 2.0),
            Value::Bool(run % 2 == 0),
            Value::Int(run),
        ];
        assert_eq!(sample.values[..3], values);
    }
    assert_eq!(samples[0].values[3], Value::Int(3));
    assert_eq!(samples.last().unwrap().values[3], value);
    assert_eq!(states(&mut session), [MonitorState::Free; 2]);
}

#[test]
fn frames_before_the_reply_to_the_start_count() {
    let (simulator, mut client) = start();
    let mut session = client.open().unwrap();
    let delay = Fault::DelayReply(100 * MILLI);
    simulator.inject(delay, Trigger::on(3, START));
    let mut stream = session.start_stream(&stream_of(0, "fast")).unwrap();
    let samples = session.take_samples(&mut stream);
    assert!(samples.len() >= 75, "{}", samples.len());
    assert_eq!(samples[0].number, 0);
    assert_eq!(gaps(&samples), []);
}

#[test]
fn repeated_start_keeps_the_stream() {
    let (simulator, mut client) = start();
    let mut session = client.open().unwrap();
    simulator.inject(Fault::LoseReply, Trigger::on(3, START).times(2));
    let mut stream = session.start_stream(&stream_of(0, "fast")).unwrap();
    let samples = session.take_samples(&mut stream);
    assert!(samples.len() > 1900, "{}", samples.len());
    assert_eq!(samples[0].number, 0);
    assert_eq!(gaps(&samples), []);
}

#[test]
fn frames_of_an_earlier_stream_are_dropped() {
    let (simulator, mut client) = start();
    let mut session = client.open().unwrap();
    let mut old = session.start_stream(&stream_of(0, "fast")).unwrap();
    let before = receive_for(&mut session, &mut old, 100 * MILLI);
    assert!(!before.is_empty());
    // Arrives before the reply to OPEN.
    simulator.send_raw(&frame(0, 5000, &[1000]));
    let mut new = session.start_stream(&stream_of(0, "fast")).unwrap();
    let samples = receive_for(&mut session, &mut new, 100 * MILLI);
    assert_eq!(numbers(&samples)[..2], [0, 1]);
    assert_eq!(gaps(&samples), []);
    // The old stream has what preceded the reply, and nothing of the new one.
    let rest = session.wait_samples(&mut old, SECOND).unwrap();
    assert_eq!(rest.last().unwrap().number, 5000);
    let error = session.wait_samples(&mut old, SECOND).unwrap_err();
    assert!(matches!(error, Error::StreamEnded), "{error}");
    // The end of the old value leaves the new stream alone.
    assert_eq!(session.stop_stream(old).unwrap(), []);
    assert_eq!(count(&simulator, STOP), 0);
    let more = receive_for(&mut session, &mut new, 100 * MILLI);
    assert_eq!(more[0].number, samples.last().unwrap().number + 1);

    // Also after a stop.
    session.stop_stream(new).unwrap();
    simulator.send_raw(&frame(0, 5000, &[1000]));
    let mut newest = session.start_stream(&stream_of(0, "idle")).unwrap();
    assert_eq!(arrived(&mut session, &mut newest), []);
}

#[test]
fn unusable_frames_are_dropped() {
    let (simulator, mut client) = start();
    let mut session = client.open().unwrap();
    let mut setup = stream_of(0, "idle");
    setup.sources = vec![source("a/b.c.even")];
    let mut stream = session.start_stream(&setup).unwrap();
    // The value of a sample is its number, so only 0 and 1 are bools.
    let mut short = vec![0x0c, 5, 0, 0, 0, 0, 2];
    simulator.send_raw(&frame(0, 0, &[0, 1000]));
    simulator.send_raw(&frame::encode(&short));
    short.extend([0; 12]);
    simulator.send_raw(&frame::encode(&short));
    simulator.send_raw(&frame::encode(&[0x0c, 5, 0, 0]));
    simulator.send_raw(&frame(0, 2, &[1000]));
    simulator.send_raw(&frame(1, 0, &[1000]));
    simulator.send_raw(&frame(9, 1, &[1000]));
    let mut last = vec![0x0c, 5, 0, 0, 0, 0, 3];
    last.extend(1000_u32.to_be_bytes());
    last.extend([0; 4]);
    simulator.send_raw(&frame::encode(&last));
    let samples = arrived(&mut session, &mut stream);
    assert_eq!(numbers(&samples), [0, 1, 3]);
    let link = Gap::Link {
        missing: 1,
        estimated: MILLI,
    };
    assert_eq!(gaps(&samples), [(3, link)]);
    assert_eq!(samples[2].at, 3 * MILLI);
}

#[test]
fn numbers_wrap_and_never_step_back() {
    let (simulator, mut client) = start();
    let mut session = client.open().unwrap();
    let mut stream = session.start_stream(&stream_of(0, "idle")).unwrap();
    let last = u32::MAX;
    simulator.send_raw(&frame(0, last - 2, &[0, 1000]));
    // Wraps within the frame.
    simulator.send_raw(&frame(0, last, &[1000, 1000]));
    for back in [0, last, 1 << 31, (1 << 31) + 1] {
        simulator.send_raw(&frame(0, back, &[1000]));
    }
    simulator.send_raw(&frame(0, 1, &[1000]));
    let samples = arrived(&mut session, &mut stream);
    assert_eq!(numbers(&samples), [last - 2, last - 1, last, 0, 1]);
    let first = Gap::Link {
        missing: last - 2,
        estimated: Duration::ZERO,
    };
    assert_eq!(gaps(&samples), [(last - 2, first)]);
    assert_eq!(samples[4].at, 4 * MILLI);
}

#[test]
fn causes_of_gaps() {
    let (simulator, mut client) = start();
    let mut session = client.open().unwrap();
    let mut check = |schedule: &str, before: &[u32], missing: u32, time: u32, estimated| {
        let mut setup = stream_of(0, schedule);
        setup.decimation = NonZeroU16::new(2).unwrap();
        let mut stream = session.start_stream(&setup).unwrap();
        simulator.send_raw(&frame(0, 0, before));
        let next = before.len() as u32 + missing;
        simulator.send_raw(&frame(0, next, &[time]));
        let samples = arrived(&mut session, &mut stream);
        let expected = match estimated {
            None => Gap::Device { missing },
            Some(micros) => Gap::Link {
                missing,
                estimated: Duration::from_micros(micros),
            },
        };
        let case = format!("{schedule} {before:?} {missing} {time}");
        assert_eq!(gaps(&samples), [(next, expected)], "{case}");
        let measured: u32 = before.iter().sum::<u32>() + time;
        let at = u64::from(measured) + estimated.unwrap_or(0);
        assert_eq!(samples.last().unwrap().at, Duration::from_micros(at));
    };
    // The measured interval is 1 ms, whatever the nominal one is.
    for schedule in ["idle", "quiet"] {
        let before = &[0, 900, 1100];
        check(schedule, before, 4, 5000, None);
        check(schedule, before, 4, 4500, None);
        check(schedule, before, 4, 5500, None);
        check(schedule, before, 4, 4499, Some(1000));
        check(schedule, before, 4, 1000, Some(4000));
        check(schedule, before, 1, 1000, Some(1000));
        check(schedule, before, 9, 4000, Some(6000));
        check(schedule, before, 1, 9000, None);
        check(schedule, before, 4, 0, Some(5000));
    }
    // Nominal: 1000 s times the decimation.
    let interval = 2_000_000_000;
    check("quiet", &[0], 1, 2 * interval, None);
    check("quiet", &[0], 2, interval, Some(4_000_000_000));
    check("idle", &[0], 2, 1000, None);
    // Without a rate, as all times are zero.
    check("idle", &[0, 0], 2, 0, None);
}

#[test]
fn loss_of_the_first_frame() {
    let (simulator, mut client) = start();
    let mut session = client.open().unwrap();
    simulator.inject(Fault::LoseFrame, Trigger::any());
    let mut stream = session.start_stream(&stream_of(0, "fast")).unwrap();
    let samples = receive_for(&mut session, &mut stream, 100 * MILLI);
    let first = Gap::Link {
        missing: 15,
        estimated: Duration::ZERO,
    };
    assert_eq!(gaps(&samples), [(15, first)]);
    assert_eq!(samples[0].at, Duration::ZERO);
    assert_eq!(samples[1].at, MILLI);
}

#[test]
fn lost_and_damaged_frames_leave_link_gaps() {
    for fault in [Fault::LoseFrame, Fault::CorruptFrame] {
        let (simulator, mut client) = start();
        let mut session = client.open().unwrap();
        simulator.inject(fault.clone(), Trigger::on(3, 5).after(2).times(2));
        simulator.inject(fault, Trigger::on(3, 5).after(5));
        let mut stream = session.start_stream(&stream_of(0, "fast")).unwrap();
        let samples = receive_for(&mut session, &mut stream, 200 * MILLI);
        let link = |missing| Gap::Link {
            missing,
            estimated: MILLI * missing,
        };
        assert_eq!(gaps(&samples), [(60, link(30)), (90, link(15))]);
        assert_times(&samples);
    }
}

#[test]
fn full_buffer_leaves_a_device_gap() {
    let (simulator, mut client) = start();
    let mut session = client.open().unwrap();
    let mut stream = session.start_stream(&stream_of(1, "fast")).unwrap();
    let mut samples = receive_for(&mut session, &mut stream, 100 * MILLI);
    simulator.stall_frames(300 * MILLI);
    samples.extend(receive_for(&mut session, &mut stream, 500 * MILLI));
    let gaps = gaps(&samples);
    let [(number, Gap::Device { missing })] = gaps[..] else {
        panic!("{gaps:?}");
    };
    // Whole frames of 15 samples precede the stall, and the buffer keeps 19 samples
    // of it and of the frame that was not full.
    assert_eq!((number - missing - 19) % 15, 0);
    assert!((281..=295).contains(&missing), "{missing}");
    assert_times(&samples);
}

#[test]
fn restarted_session_ends_the_streams() {
    let reopen: [fn(&Simulator, &mut TestClient, &mut Stream); 4] = [
        // Restart of the device.
        |simulator, client, stream| {
            let mut session = client.open().unwrap();
            *stream = session.start_stream(&stream_of(0, "fast")).unwrap();
            session.pause(100 * MILLI).unwrap();
            simulator.restart();
            let error = session.pause(3 * SECOND).unwrap_err();
            assert!(matches!(error, Error::SessionRestarted), "{error}");
            check_ended(&mut session, stream);
        },
        // Timeout of the session.
        |simulator, client, stream| {
            let mut session = client.open().unwrap();
            *stream = session.start_stream(&stream_of(0, "fast")).unwrap();
            simulator.advance(6 * SECOND);
            let error = session.wait_samples(stream, SECOND).unwrap_err();
            assert!(matches!(error, Error::SessionRestarted), "{error}");
            check_ended(&mut session, stream);
        },
        |_, client, stream| {
            let mut session = client.open().unwrap();
            *stream = session.start_stream(&stream_of(0, "fast")).unwrap();
            session.pause(100 * MILLI).unwrap();
            check_ended(&mut client.open().unwrap(), stream);
        },
        |_, client, stream| {
            let mut session = client.open().unwrap();
            *stream = session.start_stream(&stream_of(0, "fast")).unwrap();
            session.pause(100 * MILLI).unwrap();
            check_ended(&mut client.reconnect(SECOND).unwrap(), stream);
        },
    ];
    for scenario in reopen {
        let (simulator, mut client) = start();
        let mut session = client.open().unwrap();
        let mut stream = session.start_stream(&stream_of(1, "idle")).unwrap();
        scenario(&simulator, &mut client, &mut stream);
    }
}

/// Checks an ended stream with samples beside a new one on the same monitor.
fn check_ended(session: &mut TestSession<'_>, old: &mut Stream) {
    let error = session.wait_frames(Duration::MAX).unwrap_err();
    assert!(matches!(error, Error::StreamEnded), "{error}");
    session.wait_loaded(SECOND).unwrap();
    let mut new = session.start_stream(&stream_of(0, "fast")).unwrap();
    let samples = receive_for(session, &mut new, 100 * MILLI);
    assert_eq!(samples[0].number, 0);
    assert_eq!(gaps(&samples), []);
    let rest = session.take_samples(old);
    assert!(rest.len() >= 75, "{}", rest.len());
    assert_eq!(gaps(&rest), []);
    let error = session.wait_samples(old, Duration::MAX).unwrap_err();
    assert!(matches!(error, Error::StreamEnded), "{error}");
}

#[test]
fn frames_during_other_calls_are_kept() {
    let (simulator, mut client) = start();
    let mut session = client.open().unwrap();
    let mut stream = session.start_stream(&stream_of(0, "fast")).unwrap();
    simulator.log_every(100 * MILLI);
    for number in 0..10 {
        let expected = LogMessage::Task {
            task: "timer".to_owned(),
            text: format!("tick {number}"),
        };
        assert_eq!(session.wait_log(SECOND).unwrap(), Some(expected));
        session.identity().unwrap();
    }
    let samples = session.take_samples(&mut stream);
    assert!(samples.len() > 950, "{}", samples.len());
    assert_eq!(gaps(&samples), []);
}

#[test]
fn streams_of_two_schedules() {
    let (simulator, mut client) = start();
    let mut session = client.open().unwrap();
    let mut fast = session.start_stream(&stream_of(0, "fast")).unwrap();
    session.pause(333 * MILLI).unwrap();
    let mut slow = session.start_stream(&stream_of(1, "slow")).unwrap();
    assert_eq!(states(&mut session), [MonitorState::Streaming; 2]);
    let (mut fast_samples, mut slow_samples) = (Vec::new(), Vec::new());
    while slow_samples.len() < 200 {
        assert!(session.wait_frames(SECOND).unwrap());
        fast_samples.extend(session.take_samples(&mut fast));
        slow_samples.extend(session.take_samples(&mut slow));
    }
    // One clock serves both, within the latency and a period.
    for (stream, samples, period) in [
        (&fast, &fast_samples, MILLI),
        (&slow, &slow_samples, 10 * MILLI),
    ] {
        assert_eq!(gaps(samples), []);
        assert_times(samples);
        let start = stream.start().unwrap();
        let expected = MILLI * int(&samples[0]) as u32;
        assert!(start.abs_diff(expected) <= MILLI + period, "{start:?}");
    }
    session.stop_stream(slow).unwrap();
    assert_eq!(count(&simulator, STOP), 1);
    let more = session.wait_samples(&mut fast, SECOND).unwrap();
    assert!(!more.is_empty());
}

#[test]
fn the_start_is_the_earliest_estimate() {
    let (simulator, mut client) = start();
    let mut session = client.open().unwrap();
    let mut stream = session.start_stream(&stream_of(0, "idle")).unwrap();
    simulator.advance(100 * MILLI);
    simulator.send_raw(&frame(0, 0, &[0]));
    arrived(&mut session, &mut stream);
    let first = stream.start().unwrap();
    // 1 ms after the first frame, with a sample 5 ms after the first one.
    simulator.send_raw(&frame(0, 1, &[5000]));
    arrived(&mut session, &mut stream);
    assert_eq!(stream.start().unwrap(), first - 4 * MILLI);
    simulator.advance(100 * MILLI);
    simulator.send_raw(&frame(0, 2, &[5000]));
    arrived(&mut session, &mut stream);
    assert_eq!(stream.start().unwrap(), first - 4 * MILLI);
}

#[test]
fn stream_of_five_seconds_keeps_the_session() {
    let (simulator, mut client) = start();
    let mut session = client.open().unwrap();
    let mut stream = session.start_stream(&stream_of(0, "fast")).unwrap();
    let mut samples = Vec::new();
    while samples.len() < 5000 {
        samples.extend(session.wait_samples(&mut stream, SECOND).unwrap());
    }
    let expected: Vec<u32> = (0..samples.len() as u32).collect();
    assert_eq!(numbers(&samples), expected);
    assert_eq!(gaps(&samples), []);
    assert_times(&samples);
    let refreshes: Vec<Duration> = simulator
        .requests()
        .into_iter()
        .filter(|request| request.packet.starts_with(&[0x02, 0x00]))
        .map(|request| request.at)
        .collect();
    assert!(refreshes.len() > 5);
    for pair in refreshes.windows(2) {
        assert!(pair[1] - pair[0] <= SECOND, "{pair:?}");
    }
}

#[test]
fn waiting_without_samples() {
    let (simulator, mut client) = start();
    let mut session = client.open().unwrap();
    let mut stream = session.start_stream(&stream_of(0, "idle")).unwrap();
    assert_eq!(session.wait_samples(&mut stream, 7 * SECOND).unwrap(), []);
    assert!(!session.wait_frames(7 * SECOND).unwrap());
    simulator.send_raw(&frame(0, 0, &[0]));
    assert_eq!(session.wait_samples(&mut stream, SECOND).unwrap().len(), 1);
    simulator.send_raw(&frame(0, 1, &[0]));
    assert_eq!(session.stop_stream(stream).unwrap().len(), 1);
    let error = session.wait_frames(SECOND).unwrap_err();
    assert!(matches!(error, Error::StreamEnded), "{error}");
    assert_eq!(error.to_string(), "[stream error]: Stream ended");
}

#[test]
fn dropped_stream_takes_no_frames() {
    let (_, mut client) = start();
    let mut session = client.open().unwrap();
    drop(session.start_stream(&stream_of(0, "fast")).unwrap());
    session.pause(100 * MILLI).unwrap();
    let error = session.wait_frames(SECOND).unwrap_err();
    assert!(matches!(error, Error::StreamEnded), "{error}");
    let mut stream = session.start_stream(&stream_of(0, "fast")).unwrap();
    let samples = receive_for(&mut session, &mut stream, 100 * MILLI);
    assert_eq!(samples[0].number, 0);
}

#[test]
fn failed_starts_tell_the_step_and_free_the_monitor() {
    let (simulator, mut client) = start();
    let mut session = client.open().unwrap();
    let with = |sources: &[&str]| StreamSetup {
        sources: sources.iter().copied().map(source).collect(),
        ..stream_of(0, "fast")
    };
    let of = |text: &str| StreamStep::SetChannel {
        source: source(text),
    };
    let open = |schedule: &str| StreamStep::Open {
        schedule: schedule.to_owned(),
    };
    let cases = [
        (
            stream_of(0, "none"),
            open("none"),
            Failure::NotFound,
            "[device error]: MONITOR OPEN: Not found, schedule none",
        ),
        (
            stream_of(2, "fast"),
            open("fast"),
            Failure::NotFound,
            "[device error]: MONITOR OPEN: Not found, schedule fast",
        ),
        (
            with(&["run.ms", "gyro.y"]),
            of("gyro.y"),
            Failure::NotFound,
            "[device error]: MONITOR SET_CHANNEL: Not found, source gyro.y",
        ),
        (
            with(&["run.ms", "arm.permit"]),
            of("arm.permit"),
            Failure::Type,
            "[device error]: MONITOR SET_CHANNEL: \
             Value type differs from parameter or without monitor, source arm.permit",
        ),
        (
            with(&["gyro.x", "gyro.x", "gyro.x", "gyro.x", "run.ms"]),
            of("run.ms"),
            Failure::Range,
            "[device error]: MONITOR SET_CHANNEL: Offset or value outside range, source run.ms",
        ),
        (
            with(&[]),
            StreamStep::Start,
            Failure::Range,
            "[device error]: MONITOR START: Offset or value outside range",
        ),
    ];
    for (setup, step, failure, text) in cases {
        let error = session.start_stream(&setup).unwrap_err();
        assert_eq!(error.cause.failure(), Some(failure), "{text}");
        assert_eq!(error.step, step);
        assert_eq!(error.to_string(), text);
        assert_eq!(states(&mut session), [MonitorState::Free; 2], "{text}");
        let error = session.wait_frames(SECOND).unwrap_err();
        assert!(matches!(error, Error::StreamEnded), "{error}");
    }
    let not_open = 7;
    simulator.inject(Fault::Fail(not_open), Trigger::on(3, SET_CHANNEL));
    let error = session.start_stream(&with(&["run.ms"])).unwrap_err();
    let text = "[device error]: MONITOR SET_CHANNEL: Not open, source run.ms";
    assert_eq!(error.to_string(), text);
}

#[test]
fn refused_schedule_keeps_the_earlier_stream() {
    let (_, mut client) = start();
    let mut session = client.open().unwrap();
    let mut stream = session.start_stream(&stream_of(0, "fast")).unwrap();
    session.start_stream(&stream_of(0, "none")).unwrap_err();
    session.pause(100 * MILLI).unwrap();
    let samples = session.wait_samples(&mut stream, SECOND).unwrap();
    assert!(samples.len() >= 75);
    assert_eq!(gaps(&samples), []);
}

#[test]
fn starts_without_a_reply_stop_the_monitor() {
    for op in [OPEN, SET_CHANNEL, START] {
        let (simulator, mut client) = start();
        let mut session = client.open().unwrap();
        simulator.inject(Fault::LoseReply, Trigger::on(3, op).times(3));
        let error = session.start_stream(&stream_of(0, "fast")).unwrap_err();
        assert!(matches!(error.cause, Error::NoReply { .. }), "{error}");
        assert_eq!(count(&simulator, STOP), 1);
        assert_eq!(states(&mut session), [MonitorState::Free; 2]);
        let error = session.wait_frames(SECOND).unwrap_err();
        assert!(matches!(error, Error::StreamEnded), "{error}");
    }
}

#[test]
fn session_lost_during_the_start() {
    for op in [SET_CHANNEL, START] {
        let (simulator, mut client) = start();
        let mut session = client.open().unwrap();
        simulator.inject(Fault::RestartBefore, Trigger::on(3, op));
        let error = session.start_stream(&stream_of(0, "fast")).unwrap_err();
        // The repeated request reaches the restarted device without a session.
        assert!(matches!(error.cause, Error::SessionRestarted), "{error}");
        assert_eq!(count(&simulator, STOP), 0);
        session.wait_loaded(SECOND).unwrap();
        session.start_stream(&stream_of(0, "fast")).unwrap();
    }
}

#[test]
fn random_frames_keep_the_order() {
    let mut random = fastrand::Rng::with_seed(4);
    let (simulator, mut client) = start();
    let mut session = client.open().unwrap();
    for _ in 0..50 {
        let mut stream = session.start_stream(&stream_of(0, "idle")).unwrap();
        let mut number = random.u32(..);
        let mut samples = Vec::new();
        for _ in 0..100 {
            let step = match random.u8(..4) {
                0 => random.u32(..),
                _ => random.u32(..40),
            };
            number = number.wrapping_add(step);
            let time = match random.u8(..4) {
                0 => u32::MAX,
                _ => 5000,
            };
            let count = random.usize(..4);
            let times: Vec<u32> = (0..count).map(|_| random.u32(..=time)).collect();
            simulator.send_raw(&frame(0, number, &times));
            samples.extend(arrived(&mut session, &mut stream));
        }
        for pair in samples.windows(2) {
            let step = pair[1].number.wrapping_sub(pair[0].number);
            assert!((1..1 << 31).contains(&step), "{pair:?}");
            assert!(pair[0].at <= pair[1].at, "{pair:?}");
            let missing = pair[1].gap.map_or(0, |gap| match gap {
                Gap::Device { missing } | Gap::Link { missing, .. } => missing,
            });
            assert_eq!(missing, step - 1);
        }
    }
}

/// Requests past the client, each with a new sequence number.
struct Raw {
    simulator: Simulator,
    transport: SimulatedTransport,
    sequence: u8,
}

impl Raw {
    fn new(simulator: &Simulator) -> Self {
        Self {
            simulator: simulator.clone(),
            transport: simulator.transport(),
            sequence: 0,
        }
    }

    fn open(&mut self) {
        let packet = SessionId(1).encode(0);
        exchange(&self.simulator, &mut self.transport, &packet);
    }

    /// Returns the status and the payload after it.
    fn request(&mut self, op: u8, payload: &[u8]) -> (u8, Vec<u8>) {
        self.sequence += 1;
        let packet = [&[0x0e, op, self.sequence], payload].concat();
        let reply = exchange(&self.simulator, &mut self.transport, &packet);
        assert_eq!(reply.len(), 1, "{reply:02x?}");
        assert_eq!(reply[0][..3], [0x0f, op, self.sequence]);
        (reply[0][3], reply[0][4..].to_vec())
    }

    fn status(&mut self, op: u8, payload: &[u8]) -> u8 {
        self.request(op, payload).0
    }
}

#[test]
fn statuses_in_their_order() {
    let [
        ok,
        invalid,
        not_found,
        busy,
        not_open,
        range,
        wrong_type,
        no_session,
    ] = [0, 1, 2, 6, 7, 8, 9, 13];
    let simulator = Simulator::new(setup());
    let mut raw = Raw::new(&simulator);
    // Without a session. The length precedes it, the index follows it.
    for (op, payload) in [
        (0, &[][..]),
        (0, &[0, 0]),
        (OPEN, &[0, 0]),
        (SET_CHANNEL, &[0]),
        (START, &[0]),
        (START, &[0, 1, 1]),
        (STOP, &[]),
        (STOP, &[0, 0]),
    ] {
        assert_eq!(raw.status(op, payload), invalid, "{op} {payload:?}");
    }
    assert_eq!(raw.status(0, &[0]), ok);
    assert_eq!(raw.status(0, &[2]), not_found);
    for (op, payload) in [
        (OPEN, &b"\x09\0\x01idle"[..]),
        (SET_CHANNEL, b"\x09\0gyro.x"),
        (START, &[9, 1]),
        (STOP, &[9]),
    ] {
        assert_eq!(raw.status(op, payload), no_session, "{op}");
    }
    raw.open();
    for (op, payload, expected) in [
        (OPEN, &b"\x02\0\x01idle"[..], not_found),
        (SET_CHANNEL, b"\x02\0gyro.x", not_found),
        (START, &[2, 1], not_found),
        (STOP, &[2], not_found),
        // The names precede the state and the range.
        (OPEN, b"\0\0\0none", not_found),
        (OPEN, b"\0\0\0", not_found),
        (OPEN, b"\0\0\0idle", range),
        (SET_CHANNEL, b"\0\x09none.x", not_found),
        (SET_CHANNEL, b"\0\0@none", not_found),
        (SET_CHANNEL, b"\0\x09gyro.x", not_open),
        (START, &[0, 0], not_open),
        (STOP, &[0], ok),
        (OPEN, b"\0\0\x01idle", ok),
        // The range precedes the type.
        (SET_CHANNEL, b"\0\x04arm.permit", range),
        (SET_CHANNEL, b"\0\x03arm.permit", wrong_type),
        (START, &[0, 0], range),
        (START, &[0, 1], range),
        (SET_CHANNEL, b"\0\x01@kp", ok),
        (START, &[0, 1], range),
        (START, &[0, 2], range),
        (SET_CHANNEL, b"\0\0gyro.x", ok),
    ] {
        assert_eq!(raw.status(op, payload), expected, "{op} {payload:?}");
    }
    raw.open();
    for (op, payload, expected) in [
        (START, &[0, 5][..], range),
        (START, &[0, 2], ok),
        (START, &[0, 2], ok),
        (START, &[0, 1], busy),
        (START, &[0, 0], busy),
        (SET_CHANNEL, b"\0\x09gyro.x", busy),
    ] {
        assert_eq!(raw.status(op, payload), expected, "{op} {payload:?}");
    }
    assert_eq!(raw.request(0, &[0]).1[6], 2);
    // Opens again, without channels.
    assert_eq!(raw.status(OPEN, b"\0\0\x01idle"), ok);
    assert_eq!(raw.request(0, &[0]).1[6], 1);
    assert_eq!(raw.status(START, &[0, 2]), range);
    // The end of the session frees the monitor.
    simulator.advance(6 * SECOND);
    assert_eq!(raw.request(0, &[0]).1[6], 0);

    simulator.restart();
    simulator.advance(400 * MILLI);
    assert_eq!(raw.status(0, &[]), busy);
    assert_eq!(raw.status(STOP, &[0]), busy);
}

#[test]
fn sizes_and_times_of_the_frames() {
    // Samples per frame of 1, 2 and 4 channels.
    for (channels, capacity) in [(1, 15), (2, 10), (4, 6)] {
        let received = frames_of("fast", channels, 200 * MILLI);
        for (_, packet) in &received {
            assert_eq!(packet.len(), 7 + capacity * (4 + 4 * channels));
        }
        assert_eq!(received.len(), 200 / capacity);
    }
    // 5 samples of the slow schedule in 50 ms.
    let received = frames_of("slow", 1, SECOND);
    assert!((19..=20).contains(&received.len()), "{}", received.len());
    for pair in received.windows(2) {
        assert_eq!(pair[1].0 - pair[0].0, 50 * MILLI);
        assert_eq!(pair[1].1.len(), 7 + 5 * 8);
    }
}

/// Streams `channels` channels past the client. Returns the packets with the
/// times of their arrival.
fn frames_of(schedule: &str, channels: usize, duration: Duration) -> Vec<(Duration, Vec<u8>)> {
    let simulator = Simulator::new(setup());
    let mut raw = Raw::new(&simulator);
    raw.open();
    let open = [&[0, 0, 1], schedule.as_bytes()].concat();
    assert_eq!(raw.status(OPEN, &open), 0);
    for channel in 0..channels as u8 {
        let set = [&[0, channel], &b"run.ms"[..]].concat();
        assert_eq!(raw.status(SET_CHANNEL, &set), 0);
    }
    let start = frame::encode(&[0x0e, START, 99, 0, channels as u8]);
    raw.transport.write(&start).unwrap();
    let clock = simulator.clock();
    // The reply and the frames arrive 1 ms after they were sent.
    let end = clock.now() + duration + MILLI;
    let mut decoder = Decoder::new();
    decoder.push(0x7e);
    let mut packets = Vec::new();
    let mut buffer = [0; 256];
    while clock.now() < end {
        let timeout = end - clock.now();
        let count = raw.transport.read(&mut buffer, timeout).unwrap();
        for &byte in &buffer[..count] {
            if let Some(Received::Packet(packet)) = decoder.push(byte) {
                packets.push((clock.now(), packet));
            }
        }
    }
    let reply = packets.remove(0).1;
    assert_eq!(reply, [0x0f, START, 99, 0]);
    packets
}
