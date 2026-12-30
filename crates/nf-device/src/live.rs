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

//! Present values of many sources, over the monitors of a device.
//!
//! A stream has only the channels of one monitor, so more sources take turns.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::num::NonZeroU16;
use std::time::Duration;

use nfcp::client::{Stream, StreamSetup};
use nfcp::monitor::{Monitor, MonitorState, Source};
use nfcp::param::Value;
use nfcp::state::{Schedule, Timing};
use nfcp::{Clock, Error, Failure, Session, StreamError, StreamStep, Transport};

use crate::monitor::{MonitorError, choose_live};

/// Least time between two turns of a source, and so of a round through all
/// sources. Also the time between two samples of a stream that has all sources.
pub const ROUND_INTERVAL: Duration = Duration::from_millis(200);

/// Least time between two samples of a turn, and between the starts of two turns.
///
/// The device takes the first sample at the first run after the start, whatever
/// the decimation is. A turn of the length `t` has at most `t / TURN_INTERVAL`
/// samples, rounded up. With `t` of at least `TURN_INTERVAL`, this is at most
/// [`MAX_SAMPLE_RATE`].
pub const TURN_INTERVAL: Duration = Duration::from_millis(20);

/// Most samples per second that the device takes, with any number of sources:
/// two per [`TURN_INTERVAL`].
pub const MAX_SAMPLE_RATE: u32 = 100;

/// Time without a sample after which a turn ends.
pub const SILENCE: Duration = Duration::from_secs(1);

/// Least time between two requests for the list of the monitors.
pub const LOOK_INTERVAL: Duration = Duration::from_secs(1);

/// Longest period of a schedule that is preferred for its low rate: 10 ms, and
/// 1 % for the jitter of the measured period.
const SLOWEST_PERIOD: Duration = Duration::from_micros(10_100);

/// Reason why a device gives no live values.
#[derive(Debug)]
pub enum LiveError {
    /// The configuration has no monitor.
    MissingMonitor,
    /// No schedule has run twice.
    MissingSchedule,
    /// A request failed.
    Device(Error),
}

impl fmt::Display for LiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingMonitor => MonitorError::Missing.fmt(f),
            Self::MissingSchedule => f.write_str("[schedule error]: Missing running schedule"),
            Self::Device(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for LiveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Device(error) => Some(error),
            Self::MissingMonitor | Self::MissingSchedule => None,
        }
    }
}

impl From<Error> for LiveError {
    fn from(error: Error) -> Self {
        Self::Device(error)
    }
}

/// Result of [`LiveValues::advance`].
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Present value of a source.
    Reading { source: Source, value: Value },
    /// The device has no value for the source. Comes once per source.
    Refused { source: Source, failure: Failure },
    /// The schedule of the samples does not run. Comes once until the next
    /// reading.
    NoSamples,
    /// Every monitor is claimed or in use. Comes once until the next stream.
    NoMonitor,
}

/// Present values of a set of sources, in one session of a device.
///
/// After an error of a method, the value is of no use: the caller creates
/// another one in the next session. Dropping the value leaves its stream
/// running; [`stop`](Self::stop) ends it.
#[derive(Debug)]
pub struct LiveValues<C> {
    clock: C,
    schedule: Running,
    /// Monitors at the time `looked`, with what the requests since then have shown
    /// of their state.
    monitors: Vec<Monitor>,
    looked: Duration,
    /// Sources to show in the order of their turns, without the refused ones.
    wanted: Vec<Source>,
    verdicts: HashMap<Source, Verdict>,
    /// Times of the last turns, also of sources that are not shown any more: one that
    /// comes back keeps the pace.
    turns: HashMap<Source, Duration>,
    /// Start of this round. A source with a turn since then waits for the next round.
    round: Duration,
    /// Earliest start of the next turn.
    next_turn: Duration,
    pulse: Pulse,
    state: State,
}

/// Schedule that runs.
#[derive(Debug)]
struct Running {
    name: String,
    /// Measured period, more than zero.
    period: Duration,
}

/// Answer of the device to a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Accepted,
    Refused,
}

/// What the samples tell of the schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pulse {
    /// No sample in this round so far.
    Awaited,
    /// This round has samples.
    Present,
    /// No sample since [`Event::NoSamples`].
    Missing,
}

#[derive(Debug)]
enum State {
    /// No stream.
    Stopped,
    /// The stream of one group runs until its first sample.
    Turn(Receiving),
    /// The stream of all sources runs on.
    Steady(Receiving),
    /// The stream has done its work, and holds the monitor until the next turn.
    Resting(Stream),
    /// No monitor is left, which the caller knows.
    Unavailable,
}

#[derive(Debug)]
struct Receiving {
    stream: Stream,
    /// Time of the start or of the last sample.
    since: Duration,
}

/// Group of sources to start next.
struct Group {
    sources: Vec<Source>,
    /// The group has all sources.
    is_whole: bool,
    starts_round: bool,
}

impl Running {
    /// Returns the slowest running schedule up to [`SLOWEST_PERIOD`], or the
    /// fastest running one.
    fn choose(schedules: Vec<Schedule>) -> Option<Self> {
        let running = schedules.into_iter().filter_map(|schedule| {
            let Timing::Running { period, .. } = schedule.timing else {
                return None;
            };
            let period = period.last;
            (!period.is_zero()).then_some(Self {
                name: schedule.name,
                period,
            })
        });
        running.min_by_key(|schedule| {
            let period = schedule.period;
            if period <= SLOWEST_PERIOD {
                (false, SLOWEST_PERIOD - period)
            } else {
                (true, period)
            }
        })
    }

    /// Returns the decimation for samples at least `interval` apart, as far as
    /// the protocol has one.
    fn decimation(&self, interval: Duration) -> NonZeroU16 {
        let runs = interval.as_nanos().div_ceil(self.period.as_nanos());
        let runs = u16::try_from(runs).ok().and_then(NonZeroU16::new);
        runs.unwrap_or(NonZeroU16::MAX)
    }

    /// Returns the time without a sample after which a stream counts as silent.
    fn silence(&self, stream: &Stream) -> Duration {
        let interval = self.period.saturating_mul(stream.decimation().get().into());
        SILENCE.max(interval.saturating_mul(2))
    }
}

impl State {
    fn stream(&self) -> Option<&Stream> {
        match self {
            Self::Turn(receiving) | Self::Steady(receiving) => Some(&receiving.stream),
            Self::Resting(stream) => Some(stream),
            Self::Stopped | Self::Unavailable => None,
        }
    }

    fn into_stream(self) -> Option<Stream> {
        match self {
            Self::Turn(receiving) | Self::Steady(receiving) => Some(receiving.stream),
            Self::Resting(stream) => Some(stream),
            Self::Stopped | Self::Unavailable => None,
        }
    }
}

impl<C: Clock> LiveValues<C> {
    /// Reads the monitors and the schedules, after the load of the configuration.
    /// Shows no source yet.
    pub fn new<T: Transport, S: Clock>(
        session: &mut Session<'_, T, S>,
        clock: C,
    ) -> Result<Self, LiveError> {
        let monitors = session.monitors()?;
        if monitors.is_empty() {
            return Err(LiveError::MissingMonitor);
        }
        let schedule = Running::choose(session.schedules()?);
        let schedule = schedule.ok_or(LiveError::MissingSchedule)?;
        let now = clock.now();
        Ok(Self {
            clock,
            schedule,
            monitors,
            looked: now,
            wanted: Vec::new(),
            verdicts: HashMap::new(),
            turns: HashMap::new(),
            round: now,
            next_turn: now,
            pulse: Pulse::Awaited,
            state: State::Stopped,
        })
    }

    /// Returns the name of the schedule of the samples.
    pub fn schedule(&self) -> &str {
        &self.schedule.name
    }

    /// Returns the index of the monitor in use. Another use of the program that
    /// claims it can count it as free.
    pub fn monitor(&self) -> Option<u8> {
        self.state.stream().map(Stream::monitor)
    }

    /// Sets the sources to show. The next [`advance`](Self::advance) does the
    /// requests for it.
    ///
    /// Sources that were shown before keep their order, and new ones follow
    /// them. A source that the device has refused stays out.
    pub fn show(&mut self, sources: impl IntoIterator<Item = Source>) {
        let mut new: HashSet<Source> = HashSet::new();
        let mut order = Vec::new();
        for source in sources {
            let is_refused = self.verdicts.get(&source) == Some(&Verdict::Refused);
            if !is_refused && new.insert(source.clone()) {
                order.push(source);
            }
        }
        // What is left in `new` was not shown before.
        self.wanted.retain(|source| new.remove(source));
        order.retain(|source| new.contains(source));
        self.wanted.extend(order);
    }

    /// Stops the stream and frees the monitor. The next
    /// [`advance`](Self::advance) starts another stream for the same sources.
    pub fn stop<T: Transport, S: Clock>(
        &mut self,
        session: &mut Session<'_, T, S>,
    ) -> Result<(), Error> {
        let state = std::mem::replace(&mut self.state, State::Stopped);
        let Some(stream) = state.into_stream() else {
            return Ok(());
        };
        self.note(stream.monitor(), MonitorState::Free);
        // Sends nothing when another stream of the session has the monitor.
        match session.stop_stream(stream) {
            // The monitor belongs to another link, as the next request shows.
            Err(error) if error.failure().is_some() => Ok(()),
            result => result.map(drop),
        }
    }

    /// Starts the next stream when it is due, or waits for samples until
    /// `timeout`. Returns as soon as there is an event, and no event at the
    /// timeout. The requests of one start can exceed the timeout.
    ///
    /// `claimed` has the indexes of the monitors that another use of the program
    /// has or is about to open. A stream on one of them stops at once.
    pub fn advance<T: Transport, S: Clock>(
        &mut self,
        session: &mut Session<'_, T, S>,
        claimed: &BTreeSet<u8>,
        timeout: Duration,
    ) -> Result<Vec<Event>, Error> {
        let deadline = self.clock.now().saturating_add(timeout);
        loop {
            let is_claimed = self
                .monitor()
                .is_some_and(|monitor| claimed.contains(&monitor));
            if self.wanted.is_empty() || is_claimed {
                self.stop(session)?;
            }
            self.settle();
            let events = if self.wanted.is_empty() {
                self.pause(session, deadline)?;
                Vec::new()
            } else if matches!(self.state, State::Turn(_) | State::Steady(_)) {
                self.receive(session, deadline)?
            } else {
                self.begin(session, claimed, deadline)?
            };
            if !events.is_empty() || self.clock.now() >= deadline {
                return Ok(events);
            }
        }
    }

    /// Takes note of the state of a monitor.
    fn note(&mut self, index: u8, state: MonitorState) {
        let mut monitors = self.monitors.iter_mut();
        if let Some(monitor) = monitors.find(|monitor| monitor.index == index) {
            monitor.state = state;
        }
    }

    /// Ends the work of a stream that has nothing more to give.
    fn settle(&mut self) {
        let is_done = match &self.state {
            State::Turn(receiving) => !self.is_awaited(&receiving.stream),
            State::Steady(receiving) => {
                !self.is_awaited(&receiving.stream) && !self.has_all(&receiving.stream)
            }
            State::Stopped | State::Resting(_) | State::Unavailable => false,
        };
        if is_done && let Some(stream) = self.take_stream() {
            self.state = State::Resting(stream);
        }
    }

    fn take_stream(&mut self) -> Option<Stream> {
        std::mem::replace(&mut self.state, State::Stopped).into_stream()
    }

    /// Reports whether a source of the stream still has its turn.
    fn is_awaited(&self, stream: &Stream) -> bool {
        let mut channels = stream.channels().iter();
        channels.any(|channel| {
            !self.has_passed(&channel.source) && self.wanted.contains(&channel.source)
        })
    }

    /// Reports whether a source has had its turn in this round.
    fn has_passed(&self, source: &Source) -> bool {
        self.turns
            .get(source)
            .is_some_and(|&turn| turn >= self.round)
    }

    /// Reports whether the stream has every source to show.
    fn has_all(&self, stream: &Stream) -> bool {
        let channels = stream.channels();
        let mut wanted = self.wanted.iter();
        wanted.all(|source| channels.iter().any(|channel| channel.source == *source))
    }

    /// Waits until `end`, or a part of the time.
    fn pause<T: Transport, S: Clock>(
        &self,
        session: &mut Session<'_, T, S>,
        end: Duration,
    ) -> Result<(), Error> {
        let rest = end.saturating_sub(self.clock.now());
        // The session adds the duration to its own time, which must not overflow.
        session.pause(rest.min(LOOK_INTERVAL))
    }

    /// Waits for samples of the running stream until `deadline`.
    fn receive<T: Transport, S: Clock>(
        &mut self,
        session: &mut Session<'_, T, S>,
        deadline: Duration,
    ) -> Result<Vec<Event>, Error> {
        let is_steady = matches!(self.state, State::Steady(_));
        let is_awaited = self
            .state
            .stream()
            .is_some_and(|stream| self.is_awaited(stream));
        let (State::Turn(receiving) | State::Steady(receiving)) = &mut self.state else {
            return Ok(Vec::new());
        };
        // A steady stream goes on after the event, until samples come again.
        let silent_at = (is_awaited || self.pulse != Pulse::Missing)
            .then(|| receiving.since + self.schedule.silence(&receiving.stream));
        let end = silent_at.map_or(deadline, |silent_at| silent_at.min(deadline));
        let rest = end.saturating_sub(self.clock.now());
        let samples = match session.wait_samples(&mut receiving.stream, rest) {
            Err(Error::StreamEnded) => {
                // Another stream of the session has taken the monitor.
                if let Some(stream) = self.take_stream() {
                    self.note(stream.monitor(), MonitorState::Streaming);
                }
                return Ok(Vec::new());
            }
            samples => samples?,
        };
        let now = self.clock.now();
        let channels = receiving.stream.channels();
        let sources = channels.iter().map(|channel| channel.source.clone());
        if let Some(sample) = samples.into_iter().next_back() {
            // Each sample of a steady stream is a turn of its own.
            let turn = if is_steady { now } else { receiving.since };
            self.turns
                .extend(sources.clone().map(|source| (source, turn)));
            self.pulse = Pulse::Present;
            let readings = sources.zip(sample.values);
            let readings = readings.filter(|(source, _)| self.wanted.contains(source));
            let events = readings.map(|(source, value)| Event::Reading { source, value });
            let events = events.collect();
            receiving.since = now;
            return Ok(events);
        }
        if silent_at.is_none_or(|silent_at| now < silent_at) {
            return Ok(Vec::new());
        }
        let turn = receiving.since;
        self.turns.extend(sources.map(|source| (source, turn)));
        let is_missing = match self.pulse {
            Pulse::Awaited => is_steady || self.waiting().next().is_none(),
            // Samples of a steady stream have ended.
            Pulse::Present => is_steady,
            Pulse::Missing => false,
        };
        if !is_missing {
            return Ok(Vec::new());
        }
        self.pulse = Pulse::Missing;
        Ok(vec![Event::NoSamples])
    }

    /// Returns the sources without a turn in this round.
    fn waiting(&self) -> impl Iterator<Item = &Source> {
        let wanted = self.wanted.iter();
        wanted.filter(|source| !self.has_passed(source))
    }

    /// Returns the next group for a monitor with the number of channels.
    fn group(&self, channels: usize) -> Group {
        let is_whole = self.wanted.len() <= channels;
        let mut sources: Vec<Source> = if is_whole {
            self.wanted.clone()
        } else {
            self.waiting().take(channels).cloned().collect()
        };
        let starts_round = is_whole || sources.is_empty();
        if sources.is_empty() {
            sources.extend(self.wanted.iter().take(channels).cloned());
        }
        // The first refusal ends a start. Unknown sources in front keep the number of
        // requests before it low.
        sources.sort_by_key(|source| self.verdicts.contains_key(source));
        Group {
            sources,
            is_whole,
            starts_round,
        }
    }

    /// Starts the next stream, or looks for a monitor. Waits until one of them is
    /// due, or until `deadline`.
    fn begin<T: Transport, S: Clock>(
        &mut self,
        session: &mut Session<'_, T, S>,
        claimed: &BTreeSet<u8>,
        deadline: Duration,
    ) -> Result<Vec<Event>, Error> {
        let now = self.clock.now();
        let chosen = choose_live(&self.monitors, self.monitor(), claimed);
        let chosen = chosen.map(|monitor| (monitor.index, monitor.channels));
        let channels = chosen.map_or(0, |(_, channels)| channels);
        // Another link may have freed a monitor that needs fewer turns.
        let has_better = usize::from(channels) < self.wanted.len()
            && self
                .monitors
                .iter()
                .any(|monitor| monitor.channels > channels && !claimed.contains(&monitor.index));
        let look_at = has_better.then(|| self.looked + LOOK_INTERVAL);
        if look_at.is_some_and(|look_at| now >= look_at) {
            self.monitors = session.monitors()?;
            self.looked = now;
            return Ok(Vec::new());
        }
        let Some((monitor, channels)) = chosen else {
            if !matches!(self.state, State::Unavailable) {
                self.state = State::Unavailable;
                return Ok(vec![Event::NoMonitor]);
            }
            let end = look_at.map_or(deadline, |look_at| look_at.min(deadline));
            self.pause(session, end)?;
            return Ok(Vec::new());
        };
        let group = self.group(channels.into());
        let turns = group.sources.iter();
        let turns = turns.filter_map(|source| self.turns.get(source));
        let due = turns
            .max()
            .map_or(Duration::ZERO, |&turn| turn + ROUND_INTERVAL);
        let due = due.max(self.next_turn);
        if now < due {
            self.pause(session, due.min(deadline))?;
            return Ok(Vec::new());
        }
        self.start(session, monitor, group)
    }

    fn start<T: Transport, S: Clock>(
        &mut self,
        session: &mut Session<'_, T, S>,
        monitor: u8,
        group: Group,
    ) -> Result<Vec<Event>, Error> {
        if self.monitor().is_some_and(|own| own != monitor) {
            self.stop(session)?;
        }
        // An earlier stream of the same monitor ends with the start. Without one, the
        // state tells whether the caller knows of a missing monitor.
        if matches!(self.state, State::Resting(_)) {
            self.state = State::Stopped;
        }
        let interval = if group.is_whole {
            ROUND_INTERVAL
        } else {
            TURN_INTERVAL
        };
        let setup = StreamSetup {
            monitor,
            schedule: self.schedule.name.clone(),
            decimation: self.schedule.decimation(interval),
            sources: group.sources,
        };
        let now = self.clock.now();
        match session.start_stream(&setup) {
            Ok(stream) => {
                self.accept(setup.sources);
                self.next_turn = now + TURN_INTERVAL;
                if group.starts_round {
                    self.round = now;
                    if self.pulse == Pulse::Present {
                        self.pulse = Pulse::Awaited;
                    }
                }
                let since = self.clock.now();
                let receiving = Receiving { stream, since };
                self.state = if group.is_whole {
                    State::Steady(receiving)
                } else {
                    State::Turn(receiving)
                };
                Ok(Vec::new())
            }
            Err(StreamError { cause, step }) => match (cause.failure(), step) {
                (
                    Some(failure @ (Failure::Type | Failure::NotFound)),
                    StreamStep::SetChannel { source },
                ) => {
                    // The client has stopped the monitor.
                    self.note(monitor, MonitorState::Free);
                    let sources = setup.sources.into_iter();
                    self.accept(sources.take_while(|accepted| *accepted != source));
                    self.verdicts.insert(source.clone(), Verdict::Refused);
                    self.wanted.retain(|wanted| *wanted != source);
                    Ok(vec![Event::Refused { source, failure }])
                }
                (Some(Failure::Busy), _) => {
                    // The next choice is another monitor, or none until the next look.
                    self.note(monitor, MonitorState::Streaming);
                    Ok(Vec::new())
                }
                _ => Err(cause),
            },
        }
    }

    fn accept(&mut self, sources: impl IntoIterator<Item = Source>) {
        let accepted = sources.into_iter();
        let accepted = accepted.map(|source| (source, Verdict::Accepted));
        self.verdicts.extend(accepted);
    }
}
