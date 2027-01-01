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

//! Read of live values for an AI client, in a session of the thread.
//!
//! The thread does one read at a time, and answers each one once: with its samples, or with the
//! reason for none.

use std::fmt;
use std::time::Duration;

use nf_device::signals::{Event, Obstacle, Selection, SignalStream, Started};
use nfcp::client::StreamSample;
use nfcp::monitor::Source;
use nfcp::{Clock, Error, Failure, Session, Transport};

use super::plot::Plot;
use super::{Change, Kind, Message, Run, Server, SharedClock, Ticket, ends_session};

/// Time for the first sample.
const START: Duration = Duration::from_secs(4);
/// Time for the last samples to arrive.
const ARRIVAL: Duration = Duration::from_millis(200);

/// Samples that a client wants.
#[derive(Debug)]
pub struct Wanted {
    pub ticket: Ticket,
    /// Any other run gives no samples: its signals can be other ones with the same names.
    pub run: Run,
    pub selection: Selection,
    pub duration: Duration,
    /// Largest number of samples.
    pub samples: usize,
}

/// Samples of a read.
#[derive(Debug)]
pub struct Captured {
    pub started: Started,
    /// Sources without a value.
    pub refused: Vec<(Source, Failure)>,
    pub samples: Vec<StreamSample>,
}

/// Reason why a read has no samples.
#[derive(Debug)]
pub enum Abort {
    LinkLost,
    Restart,
    /// The device loads a configuration.
    Load,
    Job(Kind),
    /// The user has started a plot, which comes first.
    Plot,
    /// The plot of the user has no monitor, and comes first.
    PlotWaits,
    Obstacle(Obstacle),
    /// The device has a value for none of the sources.
    Refused(Vec<(Source, Failure)>),
    /// The schedule gives no samples.
    Silent,
    /// The device does not give a stream.
    Device(Option<Failure>),
}

impl fmt::Display for Abort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LinkLost => f.write_str("[device error]: Read ended, link to device lost"),
            Self::Restart => f.write_str("[device error]: Read ended by restart of device"),
            Self::Load => f.write_str("[device error]: Read ended by load of device"),
            Self::Job(kind) => write!(f, "[device error]: Read ended by {}", kind.name()),
            Self::Plot => f.write_str("[device error]: Read ended by plot of user"),
            Self::PlotWaits => {
                f.write_str("[monitor error]: Missing free monitor, plot of user waits for one")
            }
            Self::Obstacle(obstacle) => obstacle.fmt(f),
            Self::Refused(refused) => {
                f.write_str("[device error]: Missing source with a value: ")?;
                for (index, (source, failure)) in refused.iter().enumerate() {
                    let separator = if index == 0 { "" } else { ", " };
                    write!(f, "{separator}{source} ({failure})")?;
                }
                Ok(())
            }
            Self::Silent => {
                f.write_str("[device error]: No samples, schedule of sources not running")
            }
            Self::Device(Some(failure)) => {
                write!(f, "[device error]: Stream refused by device: {failure}")
            }
            Self::Device(None) => f.write_str("[device error]: Cannot read stream of device"),
        }
    }
}

/// Read that runs.
pub struct Capture<K> {
    wanted: Wanted,
    stream: SignalStream<SharedClock<K>>,
    refused: Vec<(Source, Failure)>,
    stage: Stage,
}

enum Stage {
    /// The first sample has to come before this time of the clock.
    Starting(Duration),
    Running {
        started: Started,
        samples: Vec<StreamSample>,
    },
}

/// State of a read after a step.
enum Step {
    Open,
    Complete,
    Aborted(Abort),
}

impl<K: Clock> Capture<K> {
    /// Takes the events of the stream.
    fn take(&mut self, events: Vec<Event>, now: Duration) -> Step {
        for event in events {
            match event {
                Event::Refused { source, failure } => self.refused.push((source, failure)),
                Event::Blocked(Obstacle::NoSource) => {
                    return Step::Aborted(Abort::Refused(std::mem::take(&mut self.refused)));
                }
                Event::Blocked(obstacle) => return Step::Aborted(Abort::Obstacle(obstacle)),
                Event::Started(started) => {
                    let samples = Vec::new();
                    self.stage = Stage::Running { started, samples };
                }
                Event::Samples(new) => {
                    let Stage::Running { samples, .. } = &mut self.stage else {
                        continue;
                    };
                    for sample in new {
                        if sample.at >= self.wanted.duration {
                            return Step::Complete;
                        }
                        samples.push(sample);
                        if samples.len() >= self.wanted.samples {
                            return Step::Complete;
                        }
                    }
                }
                // The samples of a schedule that stops are fewer, and the time ends the read.
                Event::Silent => {
                    if let Stage::Starting(_) = self.stage {
                        return Step::Aborted(Abort::Silent);
                    }
                }
            }
        }
        match &self.stage {
            Stage::Starting(end) if now >= *end => Step::Aborted(Abort::Silent),
            Stage::Running { started, .. }
                if now >= started.start + self.wanted.duration + ARRIVAL =>
            {
                Step::Complete
            }
            Stage::Starting(_) | Stage::Running { .. } => Step::Open,
        }
    }

    /// Ends the stream on the device.
    fn stop<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
    ) -> Result<(), Error> {
        match self.stream.stop(session) {
            Err(error) if ends_session(&error) => Err(error),
            // The device has refused it, so nothing is left to stop.
            _ => Ok(()),
        }
    }
}

impl<K: Clock> Server<K> {
    /// Begins a read for the present run. The window asks for one at a time.
    pub(super) fn begin_capture(&mut self, wanted: Wanted) {
        let known = self.known.as_ref();
        let change = match known.map(|known| self.run_of(&known.chip)) {
            Some(run) => run.change(&wanted.run),
            None => Some(Change::Interrupted),
        };
        if let Some(change) = change {
            return self.refuse_capture(
                &wanted,
                match change {
                    Change::Restarted => Abort::Restart,
                    Change::Chip | Change::Interrupted => Abort::LinkLost,
                },
            );
        }
        let clock = SharedClock(self.patience.clone());
        self.capture = Some(Capture {
            wanted,
            stream: SignalStream::new(clock),
            refused: Vec::new(),
            stage: Stage::Starting(self.patience.clock.now() + START),
        });
    }

    pub(super) fn refuse_capture(&self, wanted: &Wanted, abort: Abort) {
        let (ticket, result) = (wanted.ticket, Err(abort));
        self.outbox.send(Message::Captured { ticket, result });
    }

    /// Returns the index of the monitor of the read, which the live values have to leave.
    pub(super) fn capture_monitor(&self) -> Option<u8> {
        self.capture.as_ref()?.stream.monitor()
    }

    /// Reads samples until `timeout`. Returns `false` without any wait when there is nothing to
    /// read. `live` is the monitor of the live values.
    pub(super) fn show_capture<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        plot: &Plot<K>,
        live: Option<u8>,
        timeout: Duration,
    ) -> Result<bool, Error> {
        let has_plot = self.plotted.is_some();
        let Some(capture) = &mut self.capture else {
            return Ok(false);
        };
        let now = self.patience.clock.now();
        if let Stage::Starting(end) = capture.stage
            && capture.stream.monitor().is_none()
            && has_plot
            && plot.monitor().is_none()
        {
            if now >= end {
                self.end_capture(session, Abort::PlotWaits)?;
            }
            return Ok(false);
        }
        // The live values have not left a monitor yet that the plot has taken from them.
        let live = live.filter(|live| plot.monitor() != Some(*live));
        let selection = Some(capture.wanted.selection.clone());
        let selected = capture.stream.select(session, selection);
        let events = selected.and_then(|()| capture.stream.advance(session, live, timeout));
        let step = match events {
            Ok(events) => capture.take(events, self.patience.clock.now()),
            Err(error) if ends_session(&error) => return Err(error),
            Err(error) => Step::Aborted(Abort::Device(error.failure())),
        };
        match step {
            Step::Open => {}
            Step::Aborted(abort) => self.end_capture(session, abort)?,
            Step::Complete => {
                let capture = self.capture.take();
                let Some(mut capture) = capture else {
                    return Ok(true);
                };
                let stopped = capture.stop(session);
                if let Stage::Running { started, samples } = capture.stage {
                    let ticket = capture.wanted.ticket;
                    let refused = capture.refused;
                    let result = Ok(Captured {
                        started,
                        refused,
                        samples,
                    });
                    self.outbox.send(Message::Captured { ticket, result });
                }
                stopped?;
            }
        }
        Ok(true)
    }

    /// Ends the read, if there is one, for this reason.
    pub(super) fn end_capture<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        abort: Abort,
    ) -> Result<(), Error> {
        let Some(mut capture) = self.capture.take() else {
            return Ok(());
        };
        let stopped = capture.stop(session);
        self.refuse_capture(&capture.wanted, abort);
        stopped
    }

    /// Ends the read, if there is one. The window has answered the client.
    pub(super) fn cancel_capture<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
    ) -> Result<(), Error> {
        let capture = self.capture.take();
        capture.map_or(Ok(()), |mut capture| capture.stop(session))
    }

    /// Ends the read, if there is one, whose stream is gone with the session.
    pub(super) fn lose_capture(&mut self, abort: Abort) {
        if let Some(capture) = self.capture.take() {
            self.refuse_capture(&capture.wanted, abort);
        }
    }
}
