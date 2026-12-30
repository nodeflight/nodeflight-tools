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

//! Samples of chosen signals of one schedule, for a plot.
//!
//! The stream lasts until the caller chooses other signals. It takes a monitor beside the
//! [live values](crate::live), and the one of these only when no other has the channels.

use std::collections::HashSet;
use std::fmt;
use std::num::{NonZeroU16, NonZeroU32};
use std::time::Duration;

use nfcp::client::{Channel, Stream, StreamSample, StreamSetup};
use nfcp::monitor::{Monitor, Source};
use nfcp::state::{Schedule, Timing};
use nfcp::{Clock, Error, Failure, Session, StreamError, StreamStep, Transport};

use crate::monitor::{MonitorError, choose_beside};

/// Largest rate of a stream without a choice of the user, in samples per second.
///
/// Every sample takes time of the processor of the device. At this rate, a stream takes
/// about 1 to 6 percentage points for 1 to 16 values. The numbers are not measured at this
/// rate: they are calculated in proportion from the measurement at 8000 samples per second
/// in `docs/nfdevice.md`, and the one for 16 values is extrapolated from up to 8 sources.
pub const DEFAULT_RATE: NonZeroU32 = NonZeroU32::new(500).expect("rate is above 0");

/// Time without a sample after which the schedule seems not to run.
pub const SILENCE: Duration = Duration::from_secs(1);

/// Time between two attempts to start a stream.
pub const RETRY_INTERVAL: Duration = Duration::from_secs(1);

/// Signals to stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    /// Schedules of the signals. The fastest running one takes the samples, and without a
    /// name in the list the fastest running one of the device.
    pub schedules: Vec<String>,
    /// Different sources, in the order of the values.
    pub sources: Vec<Source>,
    /// Largest rate in samples per second, [`DEFAULT_RATE`] without a choice of the user. The
    /// stream takes every n-th run with the [`decimation`] for it.
    pub rate: NonZeroU32,
}

/// Reason why no stream runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Obstacle {
    Monitor(MonitorError),
    /// None of the schedules has run twice, so no period is known. Without names, the
    /// configuration has no running schedule.
    Idle(Vec<String>),
    /// The device has a value for none of the sources.
    NoSource,
}

impl fmt::Display for Obstacle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Monitor(error) => error.fmt(f),
            Self::Idle(names) => match &names[..] {
                [] => f.write_str("[schedule error]: No running schedule"),
                [name] => write!(f, "[schedule error]: Schedule {name} not running"),
                names => {
                    let names = names.join(", ");
                    write!(f, "[schedule error]: Schedules {names} not running")
                }
            },
            Self::NoSource => f.write_str("[stream error]: Missing source with a value"),
        }
    }
}

/// Properties of a stream that has started.
#[derive(Debug, Clone, PartialEq)]
pub struct Started {
    /// Schedule that takes the samples.
    pub schedule: String,
    /// In the order of the values, without the refused sources.
    pub channels: Vec<Channel>,
    /// Nominal period of the schedule before the decimation; `None` without a period source.
    pub period: Option<Duration>,
    pub decimation: NonZeroU16,
    /// Time of the first sample on the clock of the session, as estimated at its arrival.
    pub start: Duration,
}

/// Result of [`SignalStream::advance`].
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The device has no value for the source. Comes once per selection.
    Refused {
        source: Source,
        failure: Failure,
    },
    /// No stream runs. Comes once until the reason changes or a stream starts.
    Blocked(Obstacle),
    /// A stream has its first sample. Numbers and times of the samples begin again.
    Started(Started),
    Samples(Vec<StreamSample>),
    /// The schedule of the stream gives no samples. Comes once until the next sample.
    Silent,
}

/// Stream of the selected signals, in one session of a device.
///
/// After an error of a method, the value is of no use: the caller creates another one in
/// the next session, or after the next load. Dropping the value leaves its stream running;
/// [`stop`](Self::stop) ends it.
#[derive(Debug)]
pub struct SignalStream<C> {
    clock: C,
    selection: Option<Selection>,
    /// Sources of the selection that the device has refused.
    refused: HashSet<Source>,
    state: State,
}

#[derive(Debug)]
enum State {
    /// No stream, for the reason that the caller knows.
    Stopped {
        obstacle: Option<Obstacle>,
        /// Earliest time of the next attempt.
        next: Duration,
    },
    Running(Receiving),
}

#[derive(Debug)]
struct Receiving {
    stream: Stream,
    schedule: String,
    /// Longest time without a sample of a schedule that runs.
    patience: Duration,
    pulse: Pulse,
}

/// What the samples tell of the schedule.
#[derive(Debug, Clone, Copy)]
enum Pulse {
    /// No sample since the start of the stream at this time.
    Awaited(Duration),
    /// Time of the last arrival.
    Present(Duration),
    /// No samples since [`Event::Silent`].
    Missing { had_samples: bool },
}

impl State {
    /// Returns the state in which the next attempt is due.
    const fn due() -> Self {
        Self::Stopped {
            obstacle: None,
            next: Duration::ZERO,
        }
    }
}

impl<C: Clock> SignalStream<C> {
    /// Creates the value without a selection. The device needs a complete load for the
    /// first stream.
    pub fn new(clock: C) -> Self {
        Self {
            clock,
            selection: None,
            refused: HashSet::new(),
            state: State::due(),
        }
    }

    /// Returns the index of the monitor in use, which the live values have to leave.
    pub fn monitor(&self) -> Option<u8> {
        match &self.state {
            State::Running(receiving) => Some(receiving.stream.monitor()),
            State::Stopped { .. } => None,
        }
    }

    /// Selects other signals, or none. Another selection ends the stream, and the next
    /// [`advance`](Self::advance) starts one.
    pub fn select<T: Transport, S: Clock>(
        &mut self,
        session: &mut Session<'_, T, S>,
        selection: Option<Selection>,
    ) -> Result<(), Error> {
        if self.selection == selection {
            return Ok(());
        }
        self.selection = selection.filter(|own| !own.sources.is_empty());
        self.refused.clear();
        self.stop(session)
    }

    /// Stops the stream and frees the monitor. The next [`advance`](Self::advance) starts
    /// another stream for the same signals.
    pub fn stop<T: Transport, S: Clock>(
        &mut self,
        session: &mut Session<'_, T, S>,
    ) -> Result<(), Error> {
        let State::Running(receiving) = std::mem::replace(&mut self.state, State::due()) else {
            return Ok(());
        };
        match session.stop_stream(receiving.stream) {
            // The monitor belongs to another link.
            Err(error) if error.failure().is_some() => Ok(()),
            result => result.map(drop),
        }
    }

    /// Starts the stream when that is due, or returns what has arrived, and waits for it
    /// until `timeout`. Returns no event at the timeout. The requests of a start can exceed
    /// the timeout. Without a selection, returns at once.
    ///
    /// `live` is the monitor of the live values. It can be the one of this stream
    /// afterwards, see [`monitor`](Self::monitor).
    pub fn advance<T: Transport, S: Clock>(
        &mut self,
        session: &mut Session<'_, T, S>,
        live: Option<u8>,
        timeout: Duration,
    ) -> Result<Vec<Event>, Error> {
        let Some(selection) = &self.selection else {
            return Ok(Vec::new());
        };
        let now = self.clock.now();
        match &self.state {
            State::Running(_) => self.receive(session, timeout),
            State::Stopped { next, .. } if now < *next => {
                session.pause(timeout.min(*next - now))?;
                Ok(Vec::new())
            }
            State::Stopped { .. } => {
                let selection = selection.clone();
                self.start(session, &selection, live)
            }
        }
    }

    /// Waits for samples of the stream.
    fn receive<T: Transport, S: Clock>(
        &mut self,
        session: &mut Session<'_, T, S>,
        timeout: Duration,
    ) -> Result<Vec<Event>, Error> {
        let State::Running(receiving) = &mut self.state else {
            return Ok(Vec::new());
        };
        let silent_at = match receiving.pulse {
            Pulse::Awaited(since) | Pulse::Present(since) => {
                Some(since.saturating_add(receiving.patience))
            }
            Pulse::Missing { .. } => None,
        };
        let now = self.clock.now();
        let rest = silent_at.map_or(timeout, |silent_at| {
            timeout.min(silent_at.saturating_sub(now))
        });
        let samples = match session.wait_samples(&mut receiving.stream, rest) {
            Err(Error::StreamEnded) => {
                // Another stream of the session has taken the monitor.
                self.state = State::due();
                return Ok(Vec::new());
            }
            samples => samples?,
        };
        let now = self.clock.now();
        if samples.is_empty() {
            if silent_at.is_none_or(|silent_at| now < silent_at) {
                return Ok(Vec::new());
            }
            let had_samples = matches!(receiving.pulse, Pulse::Present(_));
            receiving.pulse = Pulse::Missing { had_samples };
            return Ok(vec![Event::Silent]);
        }
        let is_first = match receiving.pulse {
            Pulse::Awaited(_) | Pulse::Missing { had_samples: false } => true,
            Pulse::Present(_) | Pulse::Missing { had_samples: true } => false,
        };
        receiving.pulse = Pulse::Present(now);
        let started = is_first.then(|| {
            let stream = &receiving.stream;
            Event::Started(Started {
                schedule: receiving.schedule.clone(),
                channels: stream.channels().to_vec(),
                period: stream.period(),
                decimation: stream.decimation(),
                start: stream.start().unwrap_or(now),
            })
        });
        Ok(started
            .into_iter()
            .chain([Event::Samples(samples)])
            .collect())
    }

    /// Tries to start the stream.
    fn start<T: Transport, S: Clock>(
        &mut self,
        session: &mut Session<'_, T, S>,
        selection: &Selection,
        live: Option<u8>,
    ) -> Result<Vec<Event>, Error> {
        let sources = selection.sources.iter();
        let sources = sources.filter(|source| !self.refused.contains(source));
        let sources: Vec<Source> = sources.cloned().collect();
        if sources.is_empty() {
            return Ok(self.block(Obstacle::NoSource));
        }
        let Some((schedule, period)) = fastest(session.schedules()?, &selection.schedules) else {
            return Ok(self.block(Obstacle::Idle(selection.schedules.clone())));
        };
        let mut decimation = decimation(period, selection.rate);
        let mut monitors: Vec<Monitor> = session.monitors()?;
        loop {
            let monitor = match choose_beside(&monitors, sources.len(), live) {
                Ok(monitor) => monitor.index,
                Err(error) => return Ok(self.block(Obstacle::Monitor(error))),
            };
            let setup = StreamSetup {
                monitor,
                schedule: schedule.clone(),
                decimation,
                sources: sources.clone(),
            };
            let StreamError { cause, step } = match session.start_stream(&setup) {
                Ok(stream) => {
                    // One measured period can be far from the nominal one, which only a
                    // start tells. Another start on the monitor ends this stream.
                    let period = stream.period().unwrap_or(period);
                    let nominal = self::decimation(period, selection.rate);
                    if nominal != decimation {
                        decimation = nominal;
                        continue;
                    }
                    let interval = period.saturating_mul(decimation.get().into());
                    self.state = State::Running(Receiving {
                        stream,
                        schedule,
                        patience: SILENCE.max(interval.saturating_mul(2)),
                        pulse: Pulse::Awaited(self.clock.now()),
                    });
                    return Ok(Vec::new());
                }
                Err(error) => error,
            };
            match (cause.failure(), step) {
                (
                    Some(failure @ (Failure::Type | Failure::NotFound)),
                    StreamStep::SetChannel { source },
                ) => {
                    // The next attempt has the others.
                    self.refused.insert(source.clone());
                    return Ok(vec![Event::Refused { source, failure }]);
                }
                // Another link has taken it since the list.
                (Some(Failure::Busy), _) => monitors.retain(|own| own.index != monitor),
                _ => return Err(cause),
            }
        }
    }

    /// Waits before the next attempt. Returns the reason when it is another one.
    fn block(&mut self, new: Obstacle) -> Vec<Event> {
        let is_known = matches!(
            &self.state,
            State::Stopped { obstacle: Some(last), .. } if *last == new
        );
        self.state = State::Stopped {
            obstacle: Some(new.clone()),
            next: self.clock.now() + RETRY_INTERVAL,
        };
        let new = (!is_known).then_some(Event::Blocked(new));
        new.into_iter().collect()
    }
}

/// Returns the fastest running schedule among `names`, or among all without a name, with its
/// measured period, which is more than zero.
fn fastest(schedules: Vec<Schedule>, names: &[String]) -> Option<(String, Duration)> {
    let own = schedules.into_iter();
    let own = own.filter(|schedule| names.is_empty() || names.contains(&schedule.name));
    let running = own.filter_map(|schedule| match schedule.timing {
        Timing::Running { period, .. } if !period.last.is_zero() => {
            Some((schedule.name, period.last))
        }
        _ => None,
    });
    running.min_by_key(|(_, period)| *period)
}

/// Returns the smallest decimation that gives at most `rate` samples per second for the period
/// of a schedule, or `u16::MAX` if none does.
///
/// The device takes every n-th sample without a filter. A vibration above half of the rate
/// of the samples appears as a slower one.
///
/// A measured period has jitter, so the rate can exceed the limit by 1 %: 124 µs gives 16
/// for 500 samples per second as 125 µs does.
pub fn decimation(period: Duration, rate: NonZeroU32) -> NonZeroU16 {
    let interval = Duration::from_secs(1).as_nanos() / u128::from(rate.get());
    let least = interval * 99 / 100;
    let count = match period.as_nanos() {
        0 => None,
        period => u16::try_from(least.div_ceil(period).max(1)).ok(),
    };
    count.and_then(NonZeroU16::new).unwrap_or(NonZeroU16::MAX)
}
