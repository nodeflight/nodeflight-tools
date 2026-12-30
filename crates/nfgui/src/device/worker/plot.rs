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

//! Stream of the signals that the window plots, in a session of the thread.

use std::time::{Duration, Instant};

use nf_device::signals::{Event, Selection, SignalStream};
use nfcp::state::ChipId;
use nfcp::{Clock, Error, Session, Transport};

use super::{Message, Run, Server, SharedClock, Ticket, ends_session};

/// Signals that the window plots.
#[derive(Debug)]
pub struct Plotted {
    /// The thread starts another stream for another one, also for the same signals: the window
    /// can have dropped the begin of the stream before.
    pub ticket: Ticket,
    /// Any other run gives no samples: its signals can be other ones with the same names.
    pub run: Run,
    pub selection: Selection,
}

/// Events of a stream.
#[derive(Debug)]
pub struct News {
    pub events: Vec<Event>,
    /// Time of the events.
    pub at: Instant,
    /// The same time on the clock of the stream.
    pub clock: Duration,
}

/// Stream in a session.
pub struct Plot<K> {
    /// Reason for no samples that the window has.
    told: Option<String>,
    stage: Stage<K>,
}

enum Stage<K> {
    /// No complete load of the session is known.
    Unloaded,
    Ready,
    Running {
        ticket: Ticket,
        stream: Box<SignalStream<SharedClock<K>>>,
    },
    /// The device has refused a request. Another attempt follows the next state.
    Failed,
}

impl<K> Default for Plot<K> {
    fn default() -> Self {
        Self {
            told: None,
            stage: Stage::Unloaded,
        }
    }
}

impl<K: Clock> Plot<K> {
    /// Returns the index of the monitor in use, which the live values have to leave.
    pub fn monitor(&self) -> Option<u8> {
        match &self.stage {
            Stage::Running { stream, .. } => stream.monitor(),
            Stage::Unloaded | Stage::Ready | Stage::Failed => None,
        }
    }

    /// Adapts the stream to the load of a state. Another load has other signals.
    pub fn follow_load<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        is_complete: bool,
    ) -> Result<(), Error> {
        match &self.stage {
            Stage::Unloaded | Stage::Failed if is_complete => self.stage = Stage::Ready,
            _ if is_complete => {}
            _ => {
                self.end(session)?;
                self.stage = Stage::Unloaded;
            }
        }
        Ok(())
    }

    /// Ends the stream on the device. The next one asks the device anew.
    pub fn end<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
    ) -> Result<(), Error> {
        self.told = None;
        if let Stage::Unloaded = self.stage {
            return Ok(());
        }
        match std::mem::replace(&mut self.stage, Stage::Ready) {
            Stage::Running { mut stream, .. } => match stream.stop(session) {
                Err(error) if ends_session(&error) => Err(error),
                // The device has refused it, so nothing is left to stop.
                _ => Ok(()),
            },
            _ => Ok(()),
        }
    }
}

impl<K: Clock> Server<K> {
    /// Reads samples for the window until `timeout`, or ends the stream. Returns `false` without
    /// any wait when there is nothing to read. `live` is the monitor of the live values.
    pub(super) fn show_plot<T: Transport, C: Clock>(
        &self,
        session: &mut Session<'_, T, C>,
        chip: &Option<ChipId>,
        plot: &mut Plot<K>,
        live: Option<u8>,
        timeout: Duration,
    ) -> Result<bool, Error> {
        let run = self.run_of(chip);
        let Some(plotted) = self.plotted.as_ref().filter(|own| own.run == run) else {
            plot.end(session)?;
            return Ok(false);
        };
        let ticket = plotted.ticket;
        if let Stage::Running { ticket: last, .. } = &plot.stage
            && *last != ticket
        {
            plot.end(session)?;
        }
        if let Stage::Ready = plot.stage {
            let stream = SignalStream::new(SharedClock(self.patience.clone()));
            let stream = Box::new(stream);
            plot.stage = Stage::Running { ticket, stream };
        }
        let Stage::Running { stream, .. } = &mut plot.stage else {
            return Ok(false);
        };
        let selected = stream.select(session, Some(plotted.selection.clone()));
        match selected.and_then(|()| stream.advance(session, live, timeout)) {
            Ok(events) => {
                if events.iter().any(|own| matches!(own, Event::Samples(_))) {
                    plot.told = None;
                }
                if !events.is_empty() {
                    let news = Ok(News {
                        events,
                        at: Instant::now(),
                        clock: self.patience.clock.now(),
                    });
                    self.outbox.send(Message::Plot { ticket, news });
                }
                Ok(true)
            }
            Err(error) if ends_session(&error) => Err(error),
            Err(error) => {
                let reason = error.to_string();
                let is_known = plot.told.as_ref() == Some(&reason);
                plot.end(session)?;
                plot.stage = Stage::Failed;
                plot.told = Some(reason.clone());
                if !is_known {
                    let news = Err(reason);
                    self.outbox.send(Message::Plot { ticket, news });
                }
                Ok(false)
            }
        }
    }
}
