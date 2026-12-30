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

//! Streams of chosen signals over the simulator.

use std::collections::BTreeSet;
use std::num::{NonZeroU16, NonZeroU32};
use std::time::Duration;

use nf_device::live::{self, LiveValues};
use nf_device::monitor::{MonitorError, choose_beside};
use nf_device::signals::{
    DEFAULT_RATE, Event, Obstacle, RETRY_INTERVAL, Selection, SignalStream, Started, decimation,
};
use nfcp::client::StreamSample;
use nfcp::monitor::{Monitor, MonitorState, Source};
use nfcp::param::Value;
use nfcp::simulator::{
    Fault, MonitorSetup, Setup, Signal, SignalOutput, SimulatedClock, SimulatedTransport,
    Simulator, Trigger,
};
use nfcp::state::{Schedule, Spans, Timing};
use nfcp::{Client, Clock, Error, Failure};

const MILLI: Duration = Duration::from_millis(1);
const SECOND: Duration = Duration::from_secs(1);
/// Timeout of a call, as the thread of a window has.
const SLICE: Duration = Duration::from_millis(50);

const OPEN: u8 = 1;
const STOP: u8 = 4;
/// Class of the monitor requests.
const MONITOR: u8 = 3;
const BUSY: u8 = 6;

type Session<'a> = nfcp::Session<'a, SimulatedTransport, SimulatedClock>;
type Signals = SignalStream<SimulatedClock>;

fn schedule(name: &str, period: Duration) -> Schedule {
    let spans = |last| Spans { last, max: last };
    Schedule {
        name: name.to_owned(),
        timing: Timing::Running {
            runs: 2,
            period: spans(period),
            execution: spans(MILLI / 100),
        },
    }
}

fn monitor(channels: u8, buffer: u32) -> MonitorSetup {
    MonitorSetup {
        name: format!("m{channels}"),
        channels,
        buffer,
    }
}

/// Device whose outputs `gen.v0` to `gen.v19` have the time in milliseconds, and
/// `bad.vector`, which has no value.
fn device(monitors: Vec<MonitorSetup>) -> (Simulator, Client<SimulatedTransport, SimulatedClock>) {
    let signal = |source: String, output| Signal { source, output };
    let time = SignalOutput::Int(|run| run.at.as_millis() as i32);
    let mut signals: Vec<Signal> = (0..20)
        .map(|number| signal(format!("gen.v{number}"), time))
        .collect();
    signals.push(signal("bad.vector".to_owned(), SignalOutput::NoValue));
    let device = Simulator::new(Setup {
        schedules: vec![schedule("fast", MILLI), schedule("ctrl", 5 * MILLI)],
        monitors,
        signals,
        ..Setup::default()
    });
    let client = Client::new(device.transport(), device.clock());
    (device, client)
}

fn source(name: &str) -> Source {
    Source::new(name).unwrap()
}

fn outputs(count: usize) -> Vec<Source> {
    let name = |number| source(&format!("gen.v{number}"));
    (0..count).map(name).collect()
}

fn select(schedule: &str, sources: Vec<Source>) -> Option<Selection> {
    Some(Selection {
        schedules: vec![schedule.to_owned()],
        sources,
        rate: DEFAULT_RATE,
    })
}

/// Returns the events of a time.
fn run(
    device: &Simulator,
    session: &mut Session<'_>,
    signals: &mut Signals,
    duration: Duration,
) -> Vec<Event> {
    let clock = device.clock();
    let end = clock.now() + duration;
    let mut events = Vec::new();
    while clock.now() < end {
        let timeout = SLICE.min(end - clock.now());
        events.extend(signals.advance(session, None, timeout).unwrap());
    }
    events
}

/// Runs both users of the session in turn, as the thread of a window does.
fn run_both(
    device: &Simulator,
    session: &mut Session<'_>,
    signals: &mut Signals,
    live: &mut LiveValues<SimulatedClock>,
    duration: Duration,
) -> (Vec<Event>, Vec<live::Event>) {
    let clock = device.clock();
    let end = clock.now() + duration;
    let (mut plotted, mut shown) = (Vec::new(), Vec::new());
    while clock.now() < end {
        let own = signals.advance(session, live.monitor(), Duration::ZERO);
        plotted.extend(own.unwrap());
        let claimed: BTreeSet<u8> = signals.monitor().into_iter().collect();
        shown.extend(live.advance(session, &claimed, SLICE).unwrap());
    }
    (plotted, shown)
}

/// Returns the first error of a running stream.
fn fail(device: &Simulator, session: &mut Session<'_>, signals: &mut Signals) -> Error {
    let end = device.clock().now() + 10 * SECOND;
    while device.clock().now() < end {
        if let Err(error) = signals.advance(session, None, SLICE) {
            return error;
        }
    }
    panic!("No error");
}

fn samples(events: &[Event]) -> Vec<StreamSample> {
    let samples = events.iter().filter_map(|event| match event {
        Event::Samples(samples) => Some(samples.clone()),
        _ => None,
    });
    samples.flatten().collect()
}

fn starts(events: &[Event]) -> Vec<Started> {
    let starts = events.iter().filter_map(|event| match event {
        Event::Started(started) => Some(started.clone()),
        _ => None,
    });
    starts.collect()
}

/// Returns the events that are neither samples nor starts.
fn others(events: &[Event]) -> Vec<Event> {
    let is_other = |event: &&Event| !matches!(event, Event::Samples(_) | Event::Started(_));
    events.iter().filter(is_other).cloned().collect()
}

/// Returns the number of monitor requests of a command from `skip` on.
fn count(device: &Simulator, skip: usize, command: u8) -> usize {
    let requests = device.requests().into_iter().skip(skip);
    let own = requests.filter(|own| (own.packet[0] >> 2, own.packet[1]) == (MONITOR, command));
    own.count()
}

fn rate(samples: u32) -> NonZeroU32 {
    NonZeroU32::new(samples).unwrap()
}

fn every(count: u16) -> NonZeroU16 {
    NonZeroU16::new(count).unwrap()
}

#[test]
fn a_selection_gives_its_samples() {
    let (device, mut client) = device(vec![monitor(4, 4096)]);
    let mut session = client.open().unwrap();
    let mut signals = SignalStream::new(device.clock());
    // Without a selection, nothing is sent and the call returns at once.
    let (skip, now) = (device.requests().len(), device.clock().now());
    assert_eq!(signals.advance(&mut session, None, SECOND).unwrap(), []);
    assert_eq!(device.clock().now(), now);
    assert_eq!(device.requests().len(), skip);

    signals
        .select(&mut session, select("fast", outputs(3)))
        .unwrap();
    let events = run(&device, &mut session, &mut signals, 2 * SECOND);
    assert!(matches!(
        events[..2],
        [Event::Started(_), Event::Samples(_)]
    ));
    assert_eq!(others(&events), []);
    let [started] = &starts(&events)[..] else {
        panic!("{:?}", starts(&events));
    };
    let names: Vec<Source> = started
        .channels
        .iter()
        .map(|own| own.source.clone())
        .collect();
    assert_eq!(names, outputs(3));
    assert_eq!(started.period, Some(MILLI));
    assert_eq!(started.decimation, every(2));
    assert_eq!(signals.monitor(), Some(0));
    let samples = samples(&events);
    assert!((900..=1000).contains(&samples.len()), "{}", samples.len());
    for pair in samples.windows(2) {
        assert_eq!(pair[1].at - pair[0].at, 2 * MILLI);
        let [Value::Int(first), Value::Int(second)] = [&pair[0].values[0], &pair[1].values[0]]
        else {
            panic!("{pair:?}");
        };
        assert_eq!(second - first, 2);
    }
    assert!(
        samples
            .iter()
            .all(|own| own.values.len() == 3 && own.gap.is_none())
    );

    // An equal selection changes nothing. Another one begins again.
    let skip = device.requests().len();
    signals
        .select(&mut session, select("fast", outputs(3)))
        .unwrap();
    assert_eq!(
        starts(&run(&device, &mut session, &mut signals, SECOND)),
        []
    );
    assert_eq!(count(&device, skip, OPEN) + count(&device, skip, STOP), 0);
    let mut other = select("ctrl", outputs(1)).unwrap();
    other.rate = rate(67);
    signals.select(&mut session, Some(other)).unwrap();
    assert_eq!(signals.monitor(), None);
    let events = run(&device, &mut session, &mut signals, SECOND);
    let started = &starts(&events)[0];
    assert_eq!(started.period, Some(5 * MILLI));
    assert_eq!(started.decimation, every(3));
    assert_eq!(started.channels.len(), 1);

    // A stop starts another stream for the same signals; no selection does not.
    signals.stop(&mut session).unwrap();
    let events = run(&device, &mut session, &mut signals, SECOND);
    assert_eq!(starts(&events).len(), 1);
    let skip = device.requests().len();
    signals.select(&mut session, None).unwrap();
    assert_eq!(count(&device, skip, STOP), 1);
    assert_eq!(signals.monitor(), None);
    assert_eq!(signals.advance(&mut session, None, SLICE).unwrap(), []);
}

#[test]
fn the_nominal_period_decides_on_the_rate() {
    let (device, mut client) = device(vec![monitor(4, 4096)]);
    // The last period was long.
    device.configure(|setup| {
        setup.schedules = vec![schedule("fast", 3 * MILLI)];
        setup.nominal_period = Some(MILLI);
    });
    let mut session = client.open().unwrap();
    let mut signals = SignalStream::new(device.clock());
    let skip = device.requests().len();
    signals
        .select(&mut session, select("fast", outputs(1)))
        .unwrap();
    let events = run(&device, &mut session, &mut signals, SECOND);
    let [started] = &starts(&events)[..] else {
        panic!("{events:?}");
    };
    assert_eq!(started.period, Some(MILLI));
    assert_eq!(started.decimation, every(2));
    assert_eq!(count(&device, skip, OPEN), 2);
}

#[test]
fn the_fastest_running_schedule_takes_the_samples() {
    let (device, mut client) = device(vec![monitor(4, 4096)]);
    let mut idle = schedule("idle", MILLI / 2);
    idle.timing = Timing::NotRun;
    device.configure(|setup| setup.schedules.push(idle));
    let mut session = client.open().unwrap();
    let mut signals = SignalStream::new(device.clock());
    for (schedules, expected) in [
        (vec!["ctrl", "fast"], "fast"),
        (vec!["idle", "ctrl"], "ctrl"),
        (vec![], "fast"),
    ] {
        let mut selection = select("ctrl", outputs(1)).unwrap();
        selection.schedules = schedules.into_iter().map(str::to_owned).collect();
        signals.select(&mut session, Some(selection)).unwrap();
        let events = run(&device, &mut session, &mut signals, SECOND);
        assert_eq!(starts(&events)[0].schedule, expected);
    }
}

#[test]
fn a_plot_runs_beside_the_live_values() {
    // The first set has a monitor for each, the second has one with enough channels.
    for (monitors, plotted_on, shown_on) in [
        (vec![monitor(16, 4096), monitor(8, 8192)], Some(1), Some(0)),
        (vec![monitor(16, 8192), monitor(2, 4096)], Some(0), Some(1)),
        (vec![monitor(16, 8192)], Some(0), None),
    ] {
        let (device, mut client) = device(monitors);
        let mut session = client.open().unwrap();
        let mut live = LiveValues::new(&mut session, device.clock()).unwrap();
        let mut signals = SignalStream::new(device.clock());
        live.show(outputs(2));
        let (_, shown) = run_both(&device, &mut session, &mut signals, &mut live, SECOND);
        assert!(!shown.is_empty());
        assert_eq!(live.monitor(), Some(0));

        signals
            .select(&mut session, select("fast", outputs(4)))
            .unwrap();
        run_both(&device, &mut session, &mut signals, &mut live, SECOND);
        let (plotted, shown) = run_both(&device, &mut session, &mut signals, &mut live, SECOND);
        assert_eq!((signals.monitor(), live.monitor()), (plotted_on, shown_on));
        assert_eq!(others(&plotted), []);
        let samples = samples(&plotted);
        assert!(samples.len() > 400, "{}", samples.len());
        assert!(samples.iter().all(|own| own.gap.is_none()));
        let readings = shown.iter();
        let readings = readings.filter(|own| matches!(own, live::Event::Reading { .. }));
        assert_eq!(readings.count() > 0, shown_on.is_some());

        // The live values take the monitor again.
        signals.select(&mut session, None).unwrap();
        run_both(&device, &mut session, &mut signals, &mut live, 2 * SECOND);
        assert!(live.monitor().is_some());
    }
}

#[test]
fn a_refused_source_is_told_once() {
    let (device, mut client) = device(vec![monitor(4, 4096)]);
    let mut session = client.open().unwrap();
    let mut signals = SignalStream::new(device.clock());
    let (vector, missing) = (source("bad.vector"), source("no.such"));
    let refused = |source: &Source, failure| Event::Refused {
        source: source.clone(),
        failure,
    };
    let told = [
        refused(&vector, Failure::Type),
        refused(&missing, Failure::NotFound),
    ];
    let mut mixed = vec![vector.clone(), source("gen.v0"), missing.clone()];
    signals
        .select(&mut session, select("fast", mixed.clone()))
        .unwrap();
    let events = run(&device, &mut session, &mut signals, SECOND);
    assert_eq!(others(&events), told);
    let started = &starts(&events)[0];
    assert_eq!(started.channels.len(), 1);
    assert_eq!(started.channels[0].source, source("gen.v0"));

    // Another selection tells it again.
    mixed.retain(|own| *own != source("gen.v0"));
    signals.select(&mut session, select("fast", mixed)).unwrap();
    let events = run(&device, &mut session, &mut signals, 3 * SECOND);
    let [first, second] = told;
    assert_eq!(events, [first, second, Event::Blocked(Obstacle::NoSource)]);
    assert_eq!(signals.monitor(), None);
}

#[test]
fn an_obstacle_is_told_once_and_tried_again() {
    let (device, mut client) = device(Vec::new());
    let mut session = client.open().unwrap();
    let mut signals = SignalStream::new(device.clock());
    let name = || "late".to_owned();
    signals
        .select(&mut session, select("late", outputs(2)))
        .unwrap();
    let blocked = |obstacle| [Event::Blocked(obstacle)];
    let mut late = schedule("late", MILLI);
    late.timing = Timing::NotRun;
    device.configure(|setup| setup.schedules.push(late));
    let events = run(&device, &mut session, &mut signals, 3 * SECOND);
    assert_eq!(events, blocked(Obstacle::Idle(vec![name()])));

    device.configure(|setup| setup.schedules = vec![schedule("late", MILLI)]);
    let skip = device.requests().len();
    let events = run(&device, &mut session, &mut signals, 3 * SECOND);
    assert_eq!(events, blocked(Obstacle::Monitor(MonitorError::Missing)));
    assert_eq!(count(&device, skip, OPEN), 0);

    let texts = [
        Obstacle::Idle(Vec::new()),
        Obstacle::Idle(vec![name()]),
        Obstacle::Idle(vec![name(), "ctrl".to_owned()]),
        Obstacle::NoSource,
    ];
    assert_eq!(
        texts.map(|own| own.to_string()),
        [
            "[schedule error]: No running schedule",
            "[schedule error]: Schedule late not running",
            "[schedule error]: Schedules late, ctrl not running",
            "[stream error]: Missing source with a value",
        ]
    );
}

#[test]
fn a_busy_monitor_is_passed_over() {
    let (device, mut client) = device(vec![monitor(4, 8192), monitor(8, 4096)]);
    let mut session = client.open().unwrap();
    let mut signals = SignalStream::new(device.clock());
    device.inject(Fault::Fail(BUSY), Trigger::on(MONITOR, OPEN));
    signals
        .select(&mut session, select("fast", outputs(2)))
        .unwrap();
    let events = run(&device, &mut session, &mut signals, SECOND);
    assert_eq!(others(&events), []);
    assert_eq!(signals.monitor(), Some(1));

    signals.stop(&mut session).unwrap();
    device.inject(Fault::Fail(BUSY), Trigger::on(MONITOR, OPEN).times(4));
    let skip = device.requests().len();
    let events = run(&device, &mut session, &mut signals, RETRY_INTERVAL * 3 / 2);
    assert!(matches!(events[..], [Event::Blocked(Obstacle::Monitor(_))]));
    assert_eq!(count(&device, skip, OPEN), 4);
    let events = run(&device, &mut session, &mut signals, 2 * SECOND);
    assert_eq!(starts(&events).len(), 1);
}

#[test]
fn a_silent_schedule_is_told_once() {
    let (device, mut client) = device(vec![monitor(4, 4096)]);
    let mut session = client.open().unwrap();
    let mut signals = SignalStream::new(device.clock());
    signals
        .select(&mut session, select("fast", outputs(2)))
        .unwrap();
    run(&device, &mut session, &mut signals, SECOND);
    let skip = device.requests().len();
    device.stall_frames(3 * SECOND);
    let events = run(&device, &mut session, &mut signals, 3 * SECOND - SLICE);
    assert_eq!(others(&events), [Event::Silent]);
    // The same stream goes on.
    let events = run(&device, &mut session, &mut signals, SECOND);
    assert!(!samples(&events).is_empty());
    assert_eq!(starts(&events), []);
    assert_eq!(others(&events), []);
    assert_eq!(count(&device, skip, OPEN), 0);

    // Without a first sample, the start follows the silence.
    signals.stop(&mut session).unwrap();
    device.stall_frames(3 * SECOND);
    let events = run(&device, &mut session, &mut signals, 4 * SECOND);
    assert!(matches!(
        events[..3],
        [Event::Silent, Event::Started(_), Event::Samples(_)]
    ));
}

#[test]
fn a_restart_and_a_lost_link_end_the_value() {
    let (device, mut client) = device(vec![monitor(4, 4096)]);
    let mut session = client.open().unwrap();
    let mut signals = SignalStream::new(device.clock());
    let selection = select("fast", outputs(2));
    signals.select(&mut session, selection.clone()).unwrap();
    run(&device, &mut session, &mut signals, SECOND);
    device.restart();
    let error = fail(&device, &mut session, &mut signals);
    assert!(matches!(error, Error::SessionRestarted), "{error:?}");

    session.wait_loaded(10 * SECOND).unwrap();
    let mut signals = SignalStream::new(device.clock());
    signals.select(&mut session, selection).unwrap();
    let events = run(&device, &mut session, &mut signals, SECOND);
    assert_eq!(starts(&events).len(), 1);

    device.inject(Fault::LoseRequest, Trigger::any().times(100));
    let error = fail(&device, &mut session, &mut signals);
    assert!(
        matches!(error, Error::LinkLost | Error::NoReply { .. }),
        "{error:?}"
    );
}

#[test]
fn the_monitor_beside_the_live_values_is_chosen() {
    use MonitorState::{Free, Streaming};
    let listed = |index, channels, buffer, state| Monitor {
        index,
        name: format!("m{index}"),
        channels,
        buffer,
        state,
    };
    let monitors = [
        listed(0, 16, 900, Streaming),
        listed(1, 4, 100, Free),
        listed(2, 4, 500, Free),
        listed(3, 32, 900, Streaming),
    ];
    let index = |channels, live| choose_beside(&monitors, channels, live).map(|own| own.index);
    assert_eq!(index(4, Some(0)), Ok(2));
    assert_eq!(index(8, Some(0)), Ok(0));
    // The other streaming one belongs to another link.
    for (channels, live) in [(8, None), (17, Some(0))] {
        assert!(index(channels, live).is_err());
    }
}

#[test]
fn the_decimation_limits_the_rate() {
    for (micros, limit, expected) in [
        (125, 500, 16),
        (124, 500, 16),
        (126, 500, 16),
        (1000, 500, 2),
        (1999, 500, 1),
        (2000, 500, 1),
        (10_000, 500, 1),
        (125, 2000, 4),
        (125, 8000, 1),
        (125, u32::MAX, 1),
        (0, 500, u16::MAX),
    ] {
        let period = Duration::from_micros(micros);
        let found = decimation(period, rate(limit));
        assert_eq!(found, every(expected), "{micros} us, {limit}");
    }
    let shortest = Duration::from_nanos(1);
    assert_eq!(decimation(shortest, DEFAULT_RATE), NonZeroU16::MAX);
}
