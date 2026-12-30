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

//! Streams of monitors.

use std::num::NonZeroU16;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use super::Session;
use crate::clock::Clock;
use crate::error::{Error, Failure, StreamError, StreamStep};
use crate::monitor::{
    Frame, ListMonitor, Monitor, OpenMonitor, Sample, SetChannel, Source, StartMonitor, StopMonitor,
};
use crate::operation::Operation;
use crate::param::{Value, ValueType};
use crate::transport::Transport;

/// Difference between the measured and the expected time of a gap up to which
/// the measured time covers the gap, as a part of the expected time.
const COVER_TOLERANCE: f64 = 0.1;

/// Stream to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamSetup {
    /// Index of the monitor.
    pub monitor: u8,
    pub schedule: String,
    /// Samples every n-th run of the schedule.
    pub decimation: NonZeroU16,
    /// Sources of the channels, from channel 0 on.
    pub sources: Vec<Source>,
}

/// Channel of a stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    pub source: Source,
    pub value_type: ValueType,
}

/// Sample of a stream.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamSample {
    /// Number that the device counts; wraps after 2^32 − 1.
    pub number: u32,
    /// Time since the first received sample of the stream.
    pub at: Duration,
    /// One value per channel.
    pub values: Vec<Value>,
    /// Samples missing before this one.
    pub gap: Option<Gap>,
}

/// Samples missing before a [`StreamSample`], by their cause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gap {
    /// The buffer of the device was full. The measured time covers the gap.
    Device { missing: u32 },
    /// Frames were lost on the link, with their times. `at` of the sample
    /// includes the estimate.
    Link { missing: u32, estimated: Duration },
}

/// Stream of a monitor, from [`Session::start_stream`].
///
/// The stream holds the samples that arrived during any call of the session.
/// Dropping it discards them and further ones; the device streams until
/// another stream takes the monitor or the session ends.
#[derive(Debug)]
pub struct Stream(Arc<Shared>);

/// Part of a stream that the client reaches while it receives.
#[derive(Debug)]
struct Shared {
    monitor: u8,
    schedule: String,
    decimation: NonZeroU16,
    period: Option<Duration>,
    channels: Vec<Channel>,
    received: Mutex<Received>,
}

#[derive(Debug, Default)]
struct Received {
    /// Samples that the caller has not taken.
    samples: Vec<StreamSample>,
    /// `None` until the first frame.
    progress: Option<Progress>,
}

/// Position after the last received sample.
#[derive(Debug)]
struct Progress {
    number: u32,
    at: Duration,
    /// Estimated time of the first sample on the clock of the client.
    start: Duration,
    /// Sum of the measured times between consecutive samples.
    measured_us: u64,
    /// Number of times in `measured_us`.
    intervals: u64,
}

impl Stream {
    /// Returns the index of the monitor.
    pub fn monitor(&self) -> u8 {
        self.0.monitor
    }

    pub fn schedule(&self) -> &str {
        &self.0.schedule
    }

    pub fn decimation(&self) -> NonZeroU16 {
        self.0.decimation
    }

    /// Returns the nominal period of the schedule, before the decimation;
    /// `None` for a schedule without a period source.
    pub fn period(&self) -> Option<Duration> {
        self.0.period
    }

    pub fn channels(&self) -> &[Channel] {
        &self.0.channels
    }

    /// Returns the best estimate of the time of the first received sample on
    /// the clock of the client; `None` before it. The estimate decreases as
    /// frames with less delay arrive. It aligns streams of different schedules.
    pub fn start(&self) -> Option<Duration> {
        let received = self.0.received();
        received.progress.as_ref().map(|progress| progress.start)
    }

    fn has_samples(&self) -> bool {
        self.0.has_samples()
    }

    fn take(&mut self) -> Vec<StreamSample> {
        std::mem::take(&mut self.0.received().samples)
    }
}

impl Shared {
    fn received(&self) -> MutexGuard<'_, Received> {
        // No code that holds the lock leaves an invalid state behind.
        self.received
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn has_samples(&self) -> bool {
        !self.received().samples.is_empty()
    }

    /// Adds the samples of a frame. Drops a frame that does not decode or whose
    /// number steps backwards.
    fn receive(&self, frame: &Frame<'_>, arrival: Duration) {
        let types = self.channels.iter().map(|channel| channel.value_type);
        let Ok(samples) = frame.samples(types) else {
            return;
        };
        let mut received = self.received();
        let received = &mut *received;
        if let Some(progress) = &received.progress
            && !(1..1 << 31).contains(&frame.number.wrapping_sub(progress.number))
        {
            return;
        }
        let mut number = frame.number;
        for Sample { elapsed, values } in samples {
            let (at, gap) = match &mut received.progress {
                Some(progress) => {
                    let gap = self.advance(progress, number, elapsed);
                    (progress.at, gap)
                }
                None => {
                    received.progress = Some(Progress {
                        number,
                        at: Duration::ZERO,
                        start: arrival,
                        measured_us: 0,
                        intervals: 0,
                    });
                    // The time since a sample that did not arrive has no use.
                    let gap = (number > 0).then_some(Gap::Link {
                        missing: number,
                        estimated: Duration::ZERO,
                    });
                    (Duration::ZERO, gap)
                }
            };
            received.samples.push(StreamSample {
                number,
                at,
                values,
                gap,
            });
            number = number.wrapping_add(1);
        }
        if let Some(progress) = &mut received.progress {
            let start = arrival.saturating_sub(progress.at);
            progress.start = progress.start.min(start);
        }
    }

    /// Moves to the sample `number`, `elapsed` after the last one that the
    /// device stored. Returns the gap before it.
    fn advance(&self, progress: &mut Progress, number: u32, elapsed: Duration) -> Option<Gap> {
        let missing = number.wrapping_sub(progress.number) - 1;
        let gap = (missing > 0).then(|| self.gap(progress, missing, elapsed));
        let estimated = match gap {
            Some(Gap::Link { estimated, .. }) => estimated,
            Some(Gap::Device { .. }) => Duration::ZERO,
            None => {
                let elapsed_us = elapsed.as_micros() as u64;
                progress.measured_us = progress.measured_us.saturating_add(elapsed_us);
                progress.intervals += 1;
                Duration::ZERO
            }
        };
        progress.number = number;
        progress.at = progress
            .at
            .saturating_add(elapsed)
            .saturating_add(estimated);
        gap
    }

    /// Finds the cause of a gap by the time that the sample after it covers.
    fn gap(&self, progress: &Progress, missing: u32, elapsed: Duration) -> Gap {
        let device = Gap::Device { missing };
        let Some(interval) = self.interval(progress) else {
            return device;
        };
        let runs = f64::from(missing) + 1.0;
        let elapsed = elapsed.as_secs_f64();
        let expected = runs * interval;
        if (elapsed - expected).abs() <= COVER_TOLERANCE * expected {
            return device;
        }
        let uncovered = runs - (elapsed / interval).round();
        if uncovered <= 0.0 {
            return device;
        }
        Gap::Link {
            missing,
            estimated: Duration::try_from_secs_f64(uncovered * interval).unwrap_or(Duration::MAX),
        }
    }

    /// Returns the expected time between two samples in seconds, more than
    /// zero: the mean of the measured times, or the nominal one before the
    /// first.
    fn interval(&self, progress: &Progress) -> Option<f64> {
        let interval = if progress.intervals > 0 {
            progress.measured_us as f64 / progress.intervals as f64 / 1e6
        } else {
            self.period?.as_secs_f64() * f64::from(self.decimation.get())
        };
        (interval > 0.0).then_some(interval)
    }
}

/// Running streams of the session, at most one per monitor.
///
/// The reference is the identity of a stream: a later stream on the same
/// monitor is another one. A stream that the caller dropped gets no frames.
#[derive(Debug, Default)]
pub(super) struct Streams(Vec<Weak<Shared>>);

impl Streams {
    /// Ends every stream. The samples stay in the [`Stream`] values.
    pub fn end_all(&mut self) {
        self.0.clear();
    }

    /// Ends the stream of a monitor.
    fn end(&mut self, monitor: u8) {
        self.0.retain(|stream| {
            stream
                .upgrade()
                .is_some_and(|stream| stream.monitor != monitor)
        });
    }

    fn add(&mut self, stream: &Stream) {
        self.0.push(Arc::downgrade(&stream.0));
    }

    fn contains(&self, stream: &Stream) -> bool {
        self.running()
            .any(|running| Arc::ptr_eq(&running, &stream.0))
    }

    fn running(&self) -> impl Iterator<Item = Arc<Shared>> {
        self.0.iter().filter_map(Weak::upgrade)
    }

    /// Hands the payload of a frame to the stream of its monitor, or drops it.
    pub fn receive(&self, payload: &[u8], arrival: Duration) {
        if let Ok(frame) = Frame::decode(payload)
            && let Some(stream) = self.running().find(|stream| stream.monitor == frame.index)
        {
            stream.receive(&frame, arrival);
        }
    }
}

/// Converts a channel number or count, which the device refuses from 30 on.
fn channel_field<O: Operation>(number: usize) -> Result<u8, Error> {
    u8::try_from(number).map_err(|_| Error::Failure {
        operation: O::NAME,
        failure: Failure::Range,
    })
}

impl<T: Transport, C: Clock> Session<'_, T, C> {
    /// Requests every monitor of the configuration.
    pub fn monitors(&mut self) -> Result<Vec<Monitor>, Error> {
        let mut monitors = Vec::new();
        for index in 0..=u8::MAX {
            match self.call(&ListMonitor { index }) {
                Ok(reply) => monitors.push(reply.monitor),
                Err(error) if error.failure() == Some(Failure::NotFound) => break,
                Err(error) => return Err(error),
            }
        }
        Ok(monitors)
    }

    /// Starts a stream. Several streams run at a time, each on a monitor of its
    /// own; an earlier stream of the same monitor ends.
    ///
    /// After an error, the monitor is stopped if the device is within reach. An
    /// earlier stream goes on if the device refused the schedule.
    pub fn start_stream(&mut self, setup: &StreamSetup) -> Result<Stream, StreamError> {
        let open = OpenMonitor {
            index: setup.monitor,
            decimation: setup.decimation,
            schedule: &setup.schedule,
        };
        let period = match self.call(&open) {
            Ok(period) => period,
            Err(cause) => {
                // The device may have opened the monitor. A refusal changes nothing.
                if matches!(cause, Error::NoReply { .. } | Error::Decode { .. }) {
                    self.abandon(setup.monitor, &cause);
                }
                let schedule = setup.schedule.clone();
                let step = StreamStep::Open { schedule };
                return Err(StreamError { cause, step });
            }
        };
        // Frames of an earlier stream precede the reply to OPEN.
        self.client.streams.end(setup.monitor);
        let started = self.start_opened(setup, period);
        if let Err(error) = &started {
            self.abandon(setup.monitor, &error.cause);
        }
        started
    }

    fn start_opened(
        &mut self,
        setup: &StreamSetup,
        period: Option<Duration>,
    ) -> Result<Stream, StreamError> {
        let index = setup.monitor;
        let mut channels = Vec::new();
        for source in &setup.sources {
            let value_type = channel_field::<SetChannel<'_>>(channels.len()).and_then(|channel| {
                self.call(&SetChannel {
                    index,
                    channel,
                    source,
                })
            });
            let source = source.clone();
            match value_type {
                Ok(value_type) => channels.push(Channel { source, value_type }),
                Err(cause) => {
                    let step = StreamStep::SetChannel { source };
                    return Err(StreamError { cause, step });
                }
            }
        }
        let count = channels.len();
        let stream = Stream(Arc::new(Shared {
            monitor: index,
            schedule: setup.schedule.clone(),
            decimation: setup.decimation,
            period,
            channels,
            received: Mutex::default(),
        }));
        // The first frame can arrive before the reply.
        self.client.streams.add(&stream);
        let started = channel_field::<StartMonitor>(count)
            .and_then(|channels| self.call(&StartMonitor { index, channels }));
        match started {
            Ok(()) => Ok(stream),
            Err(cause) => {
                let step = StreamStep::Start;
                Err(StreamError { cause, step })
            }
        }
    }

    /// Stops a monitor after the error `cause`.
    fn abandon(&mut self, monitor: u8, cause: &Error) {
        self.client.streams.end(monitor);
        if cause.is_unreachable() || matches!(cause, Error::SessionRestarted) {
            return;
        }
        // Without a refresh, whose report of a restarted session would be lost here.
        let _ = self.client.request(&StopMonitor { index: monitor });
    }

    /// Returns the samples that earlier calls received, the oldest first, and
    /// removes them from the stream. Works also after the end of the stream.
    pub fn take_samples(&mut self, stream: &mut Stream) -> Vec<StreamSample> {
        stream.take()
    }

    /// Returns the received samples, or waits for some until `timeout` and keeps
    /// the session alive. Returns no samples at the timeout, and
    /// [`Error::StreamEnded`] once an ended stream has no more.
    pub fn wait_samples(
        &mut self,
        stream: &mut Stream,
        timeout: Duration,
    ) -> Result<Vec<StreamSample>, Error> {
        let deadline = self.client.clock.now().saturating_add(timeout);
        loop {
            if stream.has_samples() {
                return Ok(stream.take());
            }
            if !self.client.streams.contains(stream) {
                return Err(Error::StreamEnded);
            }
            self.keep_alive()?;
            // A refresh receives frames as well.
            if !stream.has_samples() && !self.receive_until(deadline)? {
                return Ok(Vec::new());
            }
        }
    }

    /// Waits until any running stream has samples, and keeps the session alive.
    /// Returns false at the timeout, and [`Error::StreamEnded`] without a
    /// running stream.
    pub fn wait_frames(&mut self, timeout: Duration) -> Result<bool, Error> {
        let deadline = self.client.clock.now().saturating_add(timeout);
        loop {
            if self.has_samples() {
                return Ok(true);
            }
            if self.client.streams.running().next().is_none() {
                return Err(Error::StreamEnded);
            }
            self.keep_alive()?;
            if !self.has_samples() && !self.receive_until(deadline)? {
                return Ok(false);
            }
        }
    }

    fn has_samples(&self) -> bool {
        let mut running = self.client.streams.running();
        running.any(|stream| stream.has_samples())
    }

    /// Stops a stream and frees its monitor. Returns the samples that arrived
    /// before the reply and were not taken. Sends nothing for a stream that has
    /// ended. An error discards the samples.
    pub fn stop_stream(&mut self, mut stream: Stream) -> Result<Vec<StreamSample>, Error> {
        if self.client.streams.contains(&stream) {
            let index = stream.monitor();
            let stopped = self.call(&StopMonitor { index });
            self.client.streams.end(index);
            stopped?;
        }
        Ok(stream.take())
    }
}
