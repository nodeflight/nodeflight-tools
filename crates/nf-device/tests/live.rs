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

//! Live values of many sources over the simulator.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::rc::Rc;
use std::time::Duration;

use nf_device::live::{
    Event, LOOK_INTERVAL, LiveError, LiveValues, MAX_SAMPLE_RATE, ROUND_INTERVAL,
};
use nf_device::monitor::{MonitorError, choose, choose_live};
use nfcp::client::{Stream, StreamSetup};
use nfcp::monitor::{Monitor, MonitorState, Source};
use nfcp::param::{Parameter, ParameterName, Setting, Value};
use nfcp::simulator::{
    Fault, MonitorSetup, Run, Setup, Signal, SignalOutput, SimulatedClock, SimulatedTransport,
    Simulator, Trigger,
};
use nfcp::state::{Schedule, Spans, Timing};
use nfcp::{Client, Clock, Error, Failure, Transport};

const MILLI: Duration = Duration::from_millis(1);
const SECOND: Duration = Duration::from_secs(1);
/// Timeout of a call, as the thread of a window has.
const SLICE: Duration = Duration::from_millis(50);

const LIST: u8 = 0;
const OPEN: u8 = 1;
const SET_CHANNEL: u8 = 2;
const START: u8 = 3;
const STOP: u8 = 4;
/// Class of the monitor requests.
const MONITOR: u8 = 3;
const BUSY: u8 = 6;

type Session<'a> = nfcp::Session<'a, Counting, SimulatedClock>;
type Live = LiveValues<SimulatedClock>;

thread_local! {
    /// Runs that the device has sampled. Each test has its own thread.
    static SAMPLED: RefCell<HashSet<u64>> = RefCell::default();
}

fn count_run(run: Run) -> i32 {
    // SET_CHANNEL asks for the type with run 0.
    if run.number > 0 {
        SAMPLED.with_borrow_mut(|sampled| sampled.insert(run.number));
    }
    run.at.as_millis() as i32
}

fn samples() -> usize {
    SAMPLED.with_borrow(HashSet::len)
}

/// Transport that counts the monitor frames.
struct Counting {
    port: SimulatedTransport,
    /// First bytes of the frame that arrives.
    head: Vec<u8>,
    frames: Rc<RefCell<usize>>,
}

impl Transport for Counting {
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let count = self.port.read(buffer, timeout)?;
        for &byte in &buffer[..count] {
            if byte == 0x7e {
                *self.frames.borrow_mut() += usize::from(self.head == [0x0c, 0x05]);
                self.head.clear();
            } else if self.head.len() < 2 {
                self.head.push(byte);
            }
        }
        Ok(count)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.port.write(bytes)
    }

    fn reopen(&mut self) -> io::Result<()> {
        self.port.reopen()
    }
}

struct Bench {
    device: Simulator,
    client: Client<Counting, SimulatedClock>,
    frames: Rc<RefCell<usize>>,
}

impl Bench {
    fn new(setup: Setup) -> Self {
        SAMPLED.take();
        let device = Simulator::new(setup);
        let frames = Rc::default();
        let port = Counting {
            port: device.transport(),
            head: Vec::new(),
            frames: Rc::clone(&frames),
        };
        let client = Client::new(port, device.clock());
        Self {
            device,
            client,
            frames,
        }
    }
}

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

fn monitor(name: &str, channels: u8, buffer: u32) -> MonitorSetup {
    MonitorSetup {
        name: name.to_owned(),
        channels,
        buffer,
    }
}

/// Device with the sources of [`sources`], and `bad.vector`, which has no value.
fn setup(monitors: Vec<MonitorSetup>) -> Setup {
    let signal = |source: String, output| Signal { source, output };
    let mut signals: Vec<Signal> = (0..320)
        .map(|number| signal(format!("gen.v{number}"), SignalOutput::Int(count_run)))
        .collect();
    signals.push(signal("bad.vector".to_owned(), SignalOutput::NoValue));
    Setup {
        schedules: vec![
            schedule("fast", MILLI),
            schedule("ctrl", 5 * MILLI),
            schedule("slow", 100 * MILLI),
        ],
        parameters: (0..160)
            .map(|number| Parameter {
                name: ParameterName::new(format!("p{number}")).unwrap(),
                setting: Setting::Float {
                    value: number as f32,
                    min: 0.0,
                    max: 1000.0,
                },
            })
            .collect(),
        monitors,
        signals,
        ..Setup::default()
    }
}

fn source(name: &str) -> Source {
    Source::new(name).unwrap()
}

/// Returns outputs in turn with parameters, whose values are their numbers.
fn sources(count: usize) -> Vec<Source> {
    let name = |number: usize| match number % 2 {
        0 => format!("gen.v{number}"),
        _ => format!("@p{}", number / 2),
    };
    (0..count).map(|number| source(&name(number))).collect()
}

/// Returns outputs only, each of which counts the samples.
fn outputs(count: usize) -> Vec<Source> {
    let name = |number| format!("gen.v{number}");
    (0..count).map(|number| source(&name(number))).collect()
}

/// Calls of [`LiveValues::advance`] for some time.
#[derive(Default)]
struct Log {
    events: Vec<(Duration, Event)>,
    /// Longest time of a call beyond its timeout.
    excess: Duration,
}

impl Log {
    fn run(
        device: &Simulator,
        session: &mut Session<'_>,
        live: &mut Live,
        claimed: &[u8],
        duration: Duration,
    ) -> Self {
        let clock = device.clock();
        let claimed: BTreeSet<u8> = claimed.iter().copied().collect();
        let end = clock.now() + duration;
        let mut log = Self::default();
        while clock.now() < end {
            let start = clock.now();
            let events = live.advance(session, &claimed, SLICE).unwrap();
            let now = clock.now();
            log.excess = log.excess.max((now - start).saturating_sub(SLICE));
            log.events.extend(events.into_iter().map(|own| (now, own)));
        }
        log
    }

    /// Returns the times of the readings by source. Checks the values.
    fn readings(&self) -> HashMap<Source, Vec<Duration>> {
        let mut readings: HashMap<Source, Vec<Duration>> = HashMap::new();
        for (at, event) in &self.events {
            let Event::Reading { source, value } = event else {
                continue;
            };
            match (source.as_str().strip_prefix("@p"), value) {
                (Some(number), Value::Float(value)) => {
                    assert_eq!(number.parse(), Ok(*value), "{source}");
                }
                (None, Value::Int(ms)) => {
                    let age = at.as_millis() as i32 - ms;
                    assert!((0..100).contains(&age), "{source} {age} ms old");
                }
                other => panic!("{other:?}"),
            }
            readings.entry(source.clone()).or_default().push(*at);
        }
        readings
    }

    fn others(&self) -> Vec<Event> {
        let events = self.events.iter().map(|(_, event)| event.clone());
        events
            .filter(|event| !matches!(event, Event::Reading { .. }))
            .collect()
    }

    /// Checks that every source has readings, at most 5 in any second. Returns the
    /// longest time between two of a source.
    #[track_caller]
    fn assert_pace(&self, sources: &[Source]) -> Duration {
        let readings = self.readings();
        assert_eq!(readings.len(), sources.len());
        let mut longest = Duration::ZERO;
        for source in sources {
            let times = &readings[source];
            for window in times.windows(6) {
                // A frame can wait for up to 50 ms more than the one before.
                assert!(window[5] - window[0] >= SECOND - SLICE, "{source}");
            }
            let gaps = times.windows(2).map(|pair| pair[1] - pair[0]);
            longest = longest.max(gaps.max().unwrap_or_default());
        }
        longest
    }
}

/// Returns the operations of the monitor requests from number `skip` on, with the
/// monitor of each.
fn requests(device: &Simulator, skip: usize) -> Vec<(u8, u8)> {
    let requests = device.requests().into_iter().skip(skip);
    let requests = requests.filter(|request| request.packet[0] >> 2 == MONITOR);
    requests
        .map(|request| (request.packet[1], request.packet[3]))
        .collect()
}

fn count(requests: &[(u8, u8)], op: u8) -> usize {
    requests.iter().filter(|(own, _)| *own == op).count()
}

fn plot(session: &mut Session<'_>, monitor: u8) -> Stream {
    let setup = StreamSetup {
        monitor,
        schedule: "slow".to_owned(),
        decimation: 1.try_into().unwrap(),
        sources: vec![source("@p0")],
    };
    session.start_stream(&setup).unwrap()
}

#[test]
fn one_group_keeps_its_stream() {
    let Bench {
        device,
        mut client,
        frames,
    } = Bench::new(setup(vec![monitor("m", 16, 4096)]));
    let mut session = client.open().unwrap();
    let mut live = LiveValues::new(&mut session, device.clock()).unwrap();
    assert_eq!(live.schedule(), "ctrl");
    let shown = sources(16);
    live.show(shown.clone());
    let first = Log::run(&device, &mut session, &mut live, &[], SECOND / 5);
    assert_eq!(first.readings().len(), 16);
    assert_eq!(live.monitor(), Some(0));

    let (skip, sampled, received) = (device.requests().len(), samples(), *frames.borrow());
    let log = Log::run(&device, &mut session, &mut live, &[], 10 * SECOND);
    let longest = log.assert_pace(&shown);
    assert!(longest <= ROUND_INTERVAL + 5 * MILLI, "{longest:?}");
    // The same set in another order, and twice the same source.
    live.show(shown.iter().rev().chain(&shown).cloned());
    Log::run(&device, &mut session, &mut live, &[], SECOND);
    assert_eq!(requests(&device, skip), []);
    assert!((54..=56).contains(&(samples() - sampled)));
    assert!((54..=56).contains(&(*frames.borrow() - received)));

    // A part of the sources needs no request either.
    live.show(shown[4..].to_vec());
    let log = Log::run(&device, &mut session, &mut live, &[], SECOND);
    assert_eq!(log.readings().len(), 12);
    assert_eq!(requests(&device, skip), []);

    live.show([]);
    let log = Log::run(&device, &mut session, &mut live, &[], 10 * SECOND);
    assert_eq!(log.events, []);
    assert_eq!(requests(&device, skip), [(STOP, 0)]);
    assert_eq!(live.monitor(), None);
}

/// Shows sources on one monitor. Returns the longest time between two
/// readings of a source.
#[track_caller]
fn assert_turns(channels: u8, shown: Vec<Source>, latency: Duration) -> Duration {
    let count = shown.len();
    let mut setup = setup(vec![monitor("m", channels, 4096)]);
    setup.latency = latency;
    let Bench {
        device,
        mut client,
        frames,
    } = Bench::new(setup);
    let mut session = client.open().unwrap();
    let mut live = LiveValues::new(&mut session, device.clock()).unwrap();
    live.show(shown.clone());
    let start = device.clock().now();
    let (sampled, skip) = (samples(), device.requests().len());
    let log = Log::run(&device, &mut session, &mut live, &[], 10 * SECOND);
    let time = (device.clock().now() - start).as_secs_f64();
    let rate = |count: usize| count as f64 / time;
    let round = log.assert_pace(&shown);
    let first = log.readings().values().map(|times| times[0]).max().unwrap() - start;
    let (sampled, frames) = (rate(samples() - sampled), rate(*frames.borrow()));
    let requests = rate(requests(&device, skip).len());
    let excess = log.excess;
    println!(
        "{count} sources, {channels} channels, latency {latency:?}: all after {first:?}, \
         round {round:?}, {sampled:.1} samples/s, {frames:.1} frames/s, \
         {requests:.0} requests/s, excess {excess:?}"
    );
    assert!(sampled <= f64::from(MAX_SAMPLE_RATE), "{sampled}");
    assert!(frames <= f64::from(MAX_SAMPLE_RATE), "{frames}");
    assert_eq!(log.others(), []);
    // One start: OPEN, the channels, START, and a refresh of the session.
    let most = 2 * latency * (u32::from(channels) + 3) + MILLI;
    assert!(excess <= most, "{excess:?}");
    round
}

#[test]
fn more_sources_take_turns() {
    let round = assert_turns(16, sources(40), MILLI);
    assert!(round < 300 * MILLI, "{round:?}");
    let round = assert_turns(4, sources(40), MILLI);
    assert!(round < 700 * MILLI, "{round:?}");
}

#[test]
fn the_device_has_little_work_on_a_fast_link() {
    for latency in [Duration::ZERO, MILLI / 10] {
        assert_turns(16, outputs(40), latency);
        assert_turns(16, outputs(320), latency);
        assert_turns(1, outputs(40), latency);
        assert_turns(29, outputs(40), latency);
    }
}

#[test]
fn the_schedule_fits_the_rate() {
    let periods = |periods: &[u64]| {
        let mut setup = setup(vec![monitor("m", 4, 4096)]);
        let schedules = periods.iter().map(|&us| {
            let name = format!("s{us}");
            schedule(&name, Duration::from_micros(us))
        });
        setup.schedules = schedules.collect();
        let bench = Bench::new(setup);
        (bench.device, bench.client)
    };
    for (list, name) in [
        (&[125, 1000, 10_000, 20_000][..], "s10000"),
        // Jitter of the measured period.
        (&[125, 10_020], "s10020"),
        (&[500_000, 20_000, 100_000], "s20000"),
    ] {
        let (device, mut client) = periods(list);
        let mut session = client.open().unwrap();
        let live = LiveValues::new(&mut session, device.clock()).unwrap();
        assert_eq!(live.schedule(), name);
    }

    for (us, decimations) in [
        (125, [1600, 160]),
        (3000, [67, 7]),
        (100_000, [2, 1]),
        (800_000, [1, 1]),
    ] {
        let (device, mut client) = periods(&[us]);
        let mut session = client.open().unwrap();
        let mut live = LiveValues::new(&mut session, device.clock()).unwrap();
        for (count, decimation) in [4, 8].into_iter().zip(decimations) {
            let skip = device.requests().len();
            live.show(sources(count));
            let log = Log::run(&device, &mut session, &mut live, &[], 5 * SECOND);
            assert_eq!(log.readings().len(), count, "{us} us");
            assert_eq!(log.others(), [], "{us} us");
            log.assert_pace(&sources(count));
            let requests = device.requests().into_iter().skip(skip);
            for request in requests {
                if request.packet[..2] == [0x0e, OPEN] {
                    let sent = u16::from_be_bytes([request.packet[4], request.packet[5]]);
                    assert_eq!(sent, decimation, "{us} us");
                }
            }
        }
    }
}

#[test]
fn a_device_without_monitor_or_schedule_is_refused() {
    let new = |setup| {
        let Bench {
            device, mut client, ..
        } = Bench::new(setup);
        let mut session = client.open().unwrap();
        LiveValues::new(&mut session, device.clock()).unwrap_err()
    };
    let error = new(setup(Vec::new()));
    assert!(matches!(error, LiveError::MissingMonitor));
    let text = "[monitor error]: Missing monitor in configuration";
    assert_eq!(error.to_string(), text);

    let mut idle = setup(vec![monitor("m", 4, 4096)]);
    idle.schedules = vec![Schedule {
        name: "idle".to_owned(),
        timing: Timing::NotRun,
    }];
    let error = new(idle);
    assert!(matches!(error, LiveError::MissingSchedule));
    assert_eq!(
        error.to_string(),
        "[schedule error]: Missing running schedule"
    );
}

#[test]
fn a_refused_source_is_told_once() {
    let Bench {
        device, mut client, ..
    } = Bench::new(setup(vec![monitor("m", 4, 4096)]));
    let mut session = client.open().unwrap();
    let mut live = LiveValues::new(&mut session, device.clock()).unwrap();
    let good = sources(6);
    let bad = [source("bad.vector"), source("gone.output")];
    let mut shown = good.clone();
    shown.insert(2, bad[0].clone());
    shown.insert(3, bad[1].clone());
    live.show(shown.clone());
    let start = device.clock().now();
    let log = Log::run(&device, &mut session, &mut live, &[], 2 * SECOND);
    let refused = |source: &Source, failure| Event::Refused {
        source: source.clone(),
        failure,
    };
    let expected = [
        refused(&bad[0], Failure::Type),
        refused(&bad[1], Failure::NotFound),
    ];
    assert_eq!(log.others(), expected);
    log.assert_pace(&good);
    // The others of the group have no further wait.
    let first = log.readings()[&good[0]][0] - start;
    assert!(first < 100 * MILLI, "{first:?}");

    // Also after a time without the source, and with other ones.
    let skip = device.requests().len();
    live.show([]);
    Log::run(&device, &mut session, &mut live, &[], SECOND);
    live.show(shown);
    let log = Log::run(&device, &mut session, &mut live, &[], SECOND);
    assert_eq!(log.others(), []);
    assert_eq!(log.readings().len(), 6);
    let names = device.requests().into_iter().skip(skip);
    let mut names = names.filter(|request| request.packet[..2] == [0x0e, SET_CHANNEL]);
    assert!(names.all(|request| {
        let name = &request.packet[5..];
        bad.iter().all(|bad| bad.as_str().as_bytes() != name)
    }));

    // Nothing is left to show.
    live.show(bad);
    let log = Log::run(&device, &mut session, &mut live, &[], SECOND);
    assert_eq!(log.events, []);
    assert_eq!(live.monitor(), None);
}

#[test]
fn many_refused_sources_cost_few_requests() {
    let Bench {
        device, mut client, ..
    } = Bench::new(setup(vec![monitor("m", 16, 4096)]));
    let mut session = client.open().unwrap();
    let mut live = LiveValues::new(&mut session, device.clock()).unwrap();
    let good = sources(40);
    let bad = (0..40).map(|number| source(&format!("gone.v{number}")));
    live.show(good.iter().cloned().zip(bad).flat_map(<[Source; 2]>::from));
    let skip = device.requests().len();
    let log = Log::run(&device, &mut session, &mut live, &[], SECOND);
    assert_eq!(log.others().len(), 40);
    assert_eq!(log.readings().len(), 40);
    let first = log.readings().values().map(|times| times[0]).max().unwrap();
    println!("40 of 80 refused: all after {first:?}");
    let requests = requests(&device, skip);
    // One STOP per refusal.
    assert_eq!(count(&requests, STOP), 40);
}

#[test]
fn a_changed_set_keeps_the_turns() {
    let Bench {
        device, mut client, ..
    } = Bench::new(setup(vec![monitor("m", 4, 4096)]));
    let mut session = client.open().unwrap();
    let mut live = LiveValues::new(&mut session, device.clock()).unwrap();
    let all = sources(48);
    let mut log = Log::default();
    let start = device.clock().now();
    // The view moves by one source every 50 ms, and has 40 of them.
    for step in 0..60 {
        let first = step % 8;
        live.show(all[first..first + 40].iter().cloned());
        let part = Log::run(&device, &mut session, &mut live, &[], SLICE);
        for (_, event) in &part.events {
            if let Event::Reading { source, .. } = event {
                assert!(all[first..first + 40].contains(source));
            }
        }
        log.events.extend(part.events);
    }
    // Sources that are always in view.
    let readings = log.readings();
    for source in &all[8..40] {
        let times = &readings[source];
        let mut last = start;
        for &at in times {
            assert!(at - last < SECOND, "{source} {:?}", at - last);
            last = at;
        }
        assert!(times.len() >= 3, "{source}");
    }
    for times in readings.values() {
        for window in times.windows(6) {
            assert!(window[5] - window[0] >= SECOND - SLICE);
        }
    }
}

#[test]
fn a_set_that_changes_at_each_call_has_readings() {
    let Bench {
        device, mut client, ..
    } = Bench::new(setup(vec![monitor("m", 16, 4096)]));
    let mut session = client.open().unwrap();
    let mut live = LiveValues::new(&mut session, device.clock()).unwrap();
    let all = sources(12);
    let mut log = Log::default();
    let skip = device.requests().len();
    let mut random = fastrand::Rng::with_seed(1);
    for _ in 0..200 {
        live.show(all[..random.usize(8..=12)].iter().cloned());
        let part = Log::run(&device, &mut session, &mut live, &[], 15 * MILLI);
        log.events.extend(part.events);
    }
    let longest = log.assert_pace(&all[..12]);
    println!("changing view: longest gap {longest:?}");
    for source in &all[..8] {
        let times = &log.readings()[source];
        assert!(
            times
                .windows(2)
                .all(|pair| pair[1] - pair[0] < 2 * ROUND_INTERVAL)
        );
    }
    // The first stream with all sources serves each part of them. The views before it
    // are random.
    let starts = count(&requests(&device, skip), OPEN);
    assert!(starts <= 15, "{starts}");

    // From turns to one stream, and an entirely other set.
    live.show(sources(40));
    Log::run(&device, &mut session, &mut live, &[], SECOND);
    let other = sources(60).split_off(50);
    live.show(other.clone());
    let start = device.clock().now();
    let log = Log::run(&device, &mut session, &mut live, &[], SECOND);
    log.assert_pace(&other);
    let first = log.events[0].0 - start;
    assert!(first < 300 * MILLI, "{first:?}");
}

#[test]
fn a_claimed_monitor_is_left() {
    let monitors = vec![monitor("small", 4, 4096), monitor("large", 16, 4096)];
    let Bench {
        device, mut client, ..
    } = Bench::new(setup(monitors));
    let mut session = client.open().unwrap();
    let mut live = LiveValues::new(&mut session, device.clock()).unwrap();
    for shown in [sources(40), sources(3)] {
        live.show(shown.clone());
        let log = Log::run(&device, &mut session, &mut live, &[], SECOND);
        log.assert_pace(&shown);
        assert_eq!(live.monitor(), Some(1));

        let skip = device.requests().len();
        let log = Log::run(&device, &mut session, &mut live, &[1], SECOND);
        log.assert_pace(&shown);
        assert_eq!(log.others(), []);
        assert_eq!(live.monitor(), Some(0));
        let sent = requests(&device, skip);
        assert_eq!(sent[..2], [(STOP, 1), (OPEN, 0)]);
        assert!(sent[1..].iter().all(|&(_, monitor)| monitor == 0));

        // Without a monitor, no request goes out.
        let skip = device.requests().len();
        let log = Log::run(&device, &mut session, &mut live, &[0, 1], 5 * SECOND);
        assert_eq!(log.events, [(log.events[0].0, Event::NoMonitor)]);
        assert_eq!(requests(&device, skip), [(STOP, 0)]);
        assert_eq!(live.monitor(), None);

        let log = Log::run(&device, &mut session, &mut live, &[], SECOND);
        log.assert_pace(&shown);
        assert_eq!(live.monitor(), Some(1));
    }
}

#[test]
fn turns_return_to_the_larger_monitor() {
    let monitors = vec![monitor("small", 4, 4096), monitor("large", 16, 4096)];
    let Bench {
        device, mut client, ..
    } = Bench::new(setup(monitors));
    let mut session = client.open().unwrap();
    // The plot has the monitor already at the first list.
    let stream = plot(&mut session, 1);
    let mut live = LiveValues::new(&mut session, device.clock()).unwrap();
    live.show(sources(40));
    Log::run(&device, &mut session, &mut live, &[1], 2 * SECOND);
    assert_eq!(live.monitor(), Some(0));
    session.stop_stream(stream).unwrap();
    Log::run(&device, &mut session, &mut live, &[], LOOK_INTERVAL);
    assert_eq!(live.monitor(), Some(1));
}

#[test]
fn a_plot_that_opens_the_monitor_goes_on() {
    let Bench {
        device, mut client, ..
    } = Bench::new(setup(vec![monitor("m", 16, 4096)]));
    let mut session = client.open().unwrap();
    let mut live = LiveValues::new(&mut session, device.clock()).unwrap();
    for (count, claimed) in [(3, &[0][..]), (40, &[0]), (3, &[])] {
        live.show(sources(count));
        Log::run(&device, &mut session, &mut live, &[], SECOND);
        assert_eq!(live.monitor(), Some(0));
        let mut stream = plot(&mut session, 0);
        let skip = device.requests().len();
        // Without the claim, the monitor counts as the one of another link.
        let log = Log::run(&device, &mut session, &mut live, claimed, 3 * SECOND);
        assert_eq!(log.others(), [Event::NoMonitor]);
        assert!(session.take_samples(&mut stream).len() >= 29);
        let requests = requests(&device, skip);
        assert!(requests.iter().all(|&(op, _)| op == LIST));
        // Two for each list of one monitor, the first of which can come at once.
        assert!(requests.len() <= 2 * 4, "{requests:?}");
        session.stop_stream(stream).unwrap();
        Log::run(&device, &mut session, &mut live, &[], LOOK_INTERVAL);
        assert_eq!(live.monitor(), Some(0));
    }
}

#[test]
fn a_busy_monitor_is_tried_once_per_second() {
    let monitors = vec![monitor("small", 4, 4096), monitor("large", 16, 4096)];
    let Bench {
        device, mut client, ..
    } = Bench::new(setup(monitors));
    let mut session = client.open().unwrap();
    let mut live = LiveValues::new(&mut session, device.clock()).unwrap();
    // The other monitor follows at once.
    device.inject(Fault::Fail(BUSY), Trigger::on(MONITOR, OPEN));
    live.show(sources(8));
    let log = Log::run(&device, &mut session, &mut live, &[], SECOND / 2);
    assert_eq!(log.others(), []);
    assert_eq!(log.readings().len(), 8);
    assert_eq!(live.monitor(), Some(0));
    // A later list shows the larger one as free.
    Log::run(&device, &mut session, &mut live, &[], SECOND);
    assert_eq!(live.monitor(), Some(1));

    live.stop(&mut session).unwrap();
    assert_eq!(live.monitor(), None);
    device.inject(Fault::Fail(BUSY), Trigger::on(MONITOR, OPEN).times(8));
    let skip = device.requests().len();
    let log = Log::run(&device, &mut session, &mut live, &[], 2 * SECOND);
    assert_eq!(log.events, [(log.events[0].0, Event::NoMonitor)]);
    let sent = requests(&device, skip);
    assert!(count(&sent, LIST) <= 3 * 3, "{sent:?}");
    assert!(count(&sent, OPEN) <= 3 * 2, "{sent:?}");
    let log = Log::run(&device, &mut session, &mut live, &[], 3 * SECOND);
    assert_eq!(log.readings().len(), 8);

    // Also at the other requests of a start.
    live.stop(&mut session).unwrap();
    device.inject(Fault::Fail(BUSY), Trigger::on(MONITOR, START));
    let log = Log::run(&device, &mut session, &mut live, &[], SECOND / 2);
    assert_eq!(log.readings().len(), 8);
}

#[test]
fn a_restart_and_a_lost_link_end_the_value() {
    for count in [4, 40] {
        let Bench {
            device, mut client, ..
        } = Bench::new(setup(vec![monitor("m", 16, 4096)]));
        let mut session = client.open().unwrap();
        let mut live = LiveValues::new(&mut session, device.clock()).unwrap();
        live.show(sources(count));
        Log::run(&device, &mut session, &mut live, &[], SECOND);
        let fail = |session: &mut Session<'_>, live: &mut Live| {
            let start = device.clock().now();
            loop {
                if let Err(error) = live.advance(session, &BTreeSet::new(), SLICE) {
                    return error;
                }
                assert!(device.clock().now() < start + 10 * SECOND);
            }
        };
        device.restart();
        let error = fail(&mut session, &mut live);
        assert!(matches!(error, Error::SessionRestarted), "{error:?}");

        session.wait_loaded(10 * SECOND).unwrap();
        let mut live = LiveValues::new(&mut session, device.clock()).unwrap();
        live.show(sources(count));
        let log = Log::run(&device, &mut session, &mut live, &[], SECOND);
        log.assert_pace(&sources(count));

        device.inject(Fault::LoseRequest, Trigger::any().times(100));
        let start = device.clock().now();
        let error = fail(&mut session, &mut live);
        let time = device.clock().now() - start;
        assert!(
            matches!(error, Error::LinkLost | Error::NoReply { .. }),
            "{error:?}"
        );
        // Three attempts of 1 s for one request. The client sends STOP as well after a
        // start without a reply.
        assert!(time < 7 * SECOND, "{time:?}");
        println!("{count} sources, lost link: error after {time:?}");
    }
}

#[test]
fn a_schedule_that_stops_is_told_once() {
    let Bench {
        device, mut client, ..
    } = Bench::new(setup(vec![monitor("m", 4, 4096)]));
    let mut session = client.open().unwrap();
    let mut live = LiveValues::new(&mut session, device.clock()).unwrap();

    // A steady stream needs no request to go on.
    live.show(sources(4));
    Log::run(&device, &mut session, &mut live, &[], SECOND);
    let skip = device.requests().len();
    device.stall_frames(5 * SECOND);
    let log = Log::run(&device, &mut session, &mut live, &[], 5 * SECOND - SLICE);
    assert_eq!(log.events, [(log.events[0].0, Event::NoSamples)]);
    // The samples of the device's buffer are old.
    let log = Log::run(&device, &mut session, &mut live, &[], SECOND);
    assert!(matches!(log.events[0].1, Event::Reading { .. }));
    assert_eq!(log.others(), []);
    assert_eq!(requests(&device, skip), []);
    device.stall_frames(2 * SECOND);
    let log = Log::run(&device, &mut session, &mut live, &[], 2 * SECOND - SLICE);
    assert_eq!(log.others(), [Event::NoSamples]);

    // In turns, a whole round has no sample.
    live.show(sources(12));
    let log = Log::run(&device, &mut session, &mut live, &[], 2 * SECOND);
    assert_eq!(log.readings().len(), 12);
    device.configure(|setup| {
        for schedule in &mut setup.schedules {
            schedule.timing = Timing::NotRun;
        }
    });
    let start = device.clock().now();
    let skip = device.requests().len();
    let log = Log::run(&device, &mut session, &mut live, &[], 10 * SECOND);
    assert_eq!(log.others(), [Event::NoSamples]);
    let told = log.events.last().unwrap().0 - start;
    assert!((3 * SECOND..7 * SECOND).contains(&told), "{told:?}");
    assert!(count(&requests(&device, skip), OPEN) <= 11);
    // A change of the set does not wait for a sample.
    live.show(sources(3));
    let log = Log::run(&device, &mut session, &mut live, &[], 3 * SECOND);
    assert_eq!(log.events, []);

    device.configure(|setup| setup.schedules = vec![schedule("ctrl", 5 * MILLI)]);
    live.show(sources(12));
    let log = Log::run(&device, &mut session, &mut live, &[], 3 * SECOND);
    assert_eq!(log.readings().len(), 12);
    assert_eq!(log.others(), []);
}

#[test]
fn a_call_returns_soon() {
    let mut setup = setup(vec![monitor("a", 4, 4096), monitor("b", 16, 4096)]);
    setup.latency = 2 * MILLI;
    let Bench {
        device, mut client, ..
    } = Bench::new(setup);
    let mut session = client.open().unwrap();
    let mut live = LiveValues::new(&mut session, device.clock()).unwrap();
    let mut excess = Duration::ZERO;
    for step in 0..40 {
        live.show(sources(40).split_off(step % 7));
        let claimed: &[u8] = match step % 4 {
            0 => &[],
            1 => &[1],
            2 => &[0],
            _ => &[0, 1],
        };
        let log = Log::run(&device, &mut session, &mut live, claimed, SECOND / 4);
        excess = excess.max(log.excess);
    }
    println!("latency 2 ms, claims: excess {excess:?}");
    // STOP, OPEN, 16 channels, START, and a refresh of the session.
    assert!(excess <= 20 * 2 * MILLI + MILLI, "{excess:?}");

    // A timeout of zero does one piece of work.
    live.show(sources(40));
    let (mut longest, mut readings) = (Duration::ZERO, 0);
    for step in 0..400 {
        let claimed = BTreeSet::from_iter((step % 40 < 20).then_some(1));
        let start = device.clock().now();
        let events = live.advance(&mut session, &claimed, Duration::ZERO);
        readings += events.unwrap().len();
        longest = longest.max(device.clock().now() - start);
        session.pause(5 * MILLI).unwrap();
    }
    println!("latency 2 ms, timeout zero: longest call {longest:?}, {readings} readings");
    assert!(readings > 300, "{readings}");
    assert!((36 * MILLI..=41 * MILLI).contains(&longest), "{longest:?}");
}

fn listed(index: u8, channels: u8, buffer: u32, state: MonitorState) -> Monitor {
    Monitor {
        index,
        name: format!("m{index}"),
        channels,
        buffer,
        state,
    }
}

#[test]
fn the_monitor_of_a_stream_is_chosen() {
    use MonitorState::{Free, Open, Streaming};
    let monitors = [
        listed(0, 4, 100, Free),
        listed(1, 2, 900, Free),
        listed(2, 4, 100, Free),
        listed(3, 16, 900, Streaming),
        listed(4, 16, 900, Open),
    ];
    let index = |name, channels| choose(&monitors, name, channels).map(|own| own.index);
    assert_eq!(index(None, 1), Ok(1));
    assert_eq!(index(None, 3), Ok(0));
    assert_eq!(index(Some("m2"), 4), Ok(2));
    let text = |name, channels| index(name, channels).unwrap_err().to_string();
    for (error, expected) in [
        (text(None, 5), "Missing free monitor with 5 channels"),
        (text(Some("x"), 1), "Unknown monitor x"),
        (
            text(Some("m1"), 3),
            "Too many sources for monitor m1, 3 of 2",
        ),
        (text(Some("m3"), 1), "Monitor m3 in use"),
    ] {
        assert_eq!(error, format!("[monitor error]: {expected}"));
    }
    assert_eq!(choose(&[], None, 1), Err(MonitorError::Missing));

    let live = |own, claimed: &[u8]| {
        let claimed = claimed.iter().copied().collect();
        choose_live(&monitors, own, &claimed).map(|monitor| monitor.index)
    };
    assert_eq!(live(None, &[]), Some(0));
    assert_eq!(live(None, &[0]), Some(2));
    assert_eq!(live(None, &[0, 2]), Some(1));
    assert_eq!(live(None, &[0, 1, 2]), None);
    assert_eq!(live(Some(4), &[]), Some(4));
    assert_eq!(live(Some(4), &[4]), Some(0));
}
