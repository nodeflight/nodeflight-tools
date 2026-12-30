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

//! Cancel of long work, and the end of its connection, from another thread.
//!
//! [`Cancel`] is the state that both threads share. [`Cancellable`] is the observer that stops
//! the work, and [`Interruptible`] the port that ends its waits.

use std::io::{self, ErrorKind};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use nfcp::{Clock, Transport};

use crate::failure::Failure;
use crate::observer::{Observer, Progress};
use crate::{deploy, update};

/// Longest wait of the port between two looks at the state.
const SLICE: Duration = Duration::from_millis(50);

/// Time after the end of the connection in which the port still works, to end the session on
/// the device.
const FAREWELL: Duration = Duration::from_millis(300);

/// Requests to cancel work and to end its connection. Clones share one state.
///
/// Work has a point of no return, such as the first rename of a deployment. The step over it
/// and a request exclude each other: both are one atomic exchange of the same state, so a
/// request is in time and the work stops before the point, or it is too late.
///
/// A value serves one piece of work after the other in a connection. The side that sends
/// requests calls [`renew`](Self::renew) before it asks for the next one.
#[derive(Debug, Clone)]
pub struct Cancel(Arc<AtomicU8>);

/// Whether a request came before the point of no return.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// The work stops before the point.
    InTime,
    /// The work has passed the point.
    TooLate,
}

/// The work does not go on, since a request was in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Refused;

/// State of the work and its connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Phase {
    /// Before the point of no return, without a request.
    Open,
    /// Cancelled in time. The connection goes on.
    Cancelled,
    /// The connection has ended in time.
    Ended,
    /// In the part that the connection has to outlast.
    Critical,
    /// As `Critical`. The connection ends with the part.
    CriticalEnding,
    /// Beyond the point of no return and outside of the critical part.
    Passed,
    /// As `Passed`, and the connection has ended.
    PassedEnded,
}

impl Phase {
    const ALL: [Self; 7] = [
        Self::Open,
        Self::Cancelled,
        Self::Ended,
        Self::Critical,
        Self::CriticalEnding,
        Self::Passed,
        Self::PassedEnded,
    ];

    fn of(number: u8) -> Self {
        let phase = Self::ALL.into_iter().find(|phase| *phase as u8 == number);
        phase.expect("state holds numbers of phases only")
    }

    /// Returns the answer to a request that has led to this phase.
    fn request(self) -> Request {
        match self {
            Self::Open | Self::Cancelled | Self::Ended => Request::InTime,
            Self::Critical | Self::CriticalEnding | Self::Passed | Self::PassedEnded => {
                Request::TooLate
            }
        }
    }
}

impl Default for Cancel {
    fn default() -> Self {
        Self::new()
    }
}

impl Cancel {
    /// Creates the state of a connection that goes on, without a request.
    pub fn new() -> Self {
        Self(Arc::new(AtomicU8::new(Phase::Open as u8)))
    }

    /// Asks the work to stop at its next event. The connection goes on. Has no effect when it
    /// is too late.
    pub fn cancel(&self) -> Request {
        self.exchange(|phase| match phase {
            Phase::Open => Phase::Cancelled,
            other => other,
        })
        .request()
    }

    /// Ends the connection. The work stops, and an [`Interruptible`] port gives up the request
    /// that runs. Within the critical part of the work, the port goes on until the end of that
    /// part.
    pub fn end(&self) -> Request {
        self.exchange(|phase| match phase {
            Phase::Open | Phase::Cancelled => Phase::Ended,
            Phase::Critical => Phase::CriticalEnding,
            Phase::Passed => Phase::PassedEnded,
            ended @ (Phase::Ended | Phase::CriticalEnding | Phase::PassedEnded) => ended,
        })
        .request()
    }

    /// Prepares the next work after the last one has ended: drops a cancel, and moves the point
    /// of no return ahead again. An ended connection stays ended. Has no effect within a
    /// critical part.
    pub fn renew(&self) {
        self.exchange(|phase| match phase {
            Phase::Open | Phase::Cancelled | Phase::Passed => Phase::Open,
            Phase::Ended | Phase::PassedEnded => Phase::Ended,
            critical @ (Phase::Critical | Phase::CriticalEnding) => critical,
        });
    }

    /// Reports whether a request was in time. The work checks it where it has no events.
    pub fn is_due(&self) -> bool {
        matches!(self.phase(), Phase::Cancelled | Phase::Ended)
    }

    /// Reports whether the connection has ended. False within a critical part.
    pub fn is_ended(&self) -> bool {
        matches!(self.phase(), Phase::Ended | Phase::PassedEnded)
    }

    /// Takes the work over the point of no return into the critical part.
    fn enter(&self) -> Result<(), Refused> {
        match self.exchange(|phase| match phase {
            Phase::Open | Phase::Passed => Phase::Critical,
            other => other,
        }) {
            Phase::Critical | Phase::CriticalEnding => Ok(()),
            // `PassedEnded` is the end of the connection after earlier work.
            _ => Err(Refused),
        }
    }

    /// Ends the critical part, and then the connection if that was asked for meanwhile.
    fn leave(&self) {
        self.exchange(|phase| match phase {
            Phase::Critical => Phase::Passed,
            Phase::CriticalEnding => Phase::PassedEnded,
            other => other,
        });
    }

    /// Takes the work over the point of no return, without a critical part.
    fn pass(&self) -> Result<(), Refused> {
        match self.exchange(|phase| match phase {
            Phase::Open => Phase::Passed,
            other => other,
        }) {
            Phase::Cancelled | Phase::Ended => Err(Refused),
            _ => Ok(()),
        }
    }

    fn phase(&self) -> Phase {
        Phase::of(self.0.load(Ordering::Acquire))
    }

    /// Replaces the phase by the one that `next` returns for it, and returns the new one.
    fn exchange(&self, next: impl Fn(Phase) -> Phase) -> Phase {
        let mut phase = self.phase();
        loop {
            let new = next(phase);
            let result = self.0.compare_exchange_weak(
                phase as u8,
                new as u8,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
            match result {
                Ok(_) => return new,
                Err(other) => phase = Phase::of(other),
            }
        }
    }
}

/// What an event means for a request to stop the work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    /// The work is outside of its critical part. It can stop here unless it has passed the
    /// point of no return.
    Free,
    /// The point of no return. The connection can end at any time.
    Final,
    /// The point of no return, from which the critical part goes on to the next `Free` or
    /// `Final` event, the failure or the end of the work.
    Critical,
    /// Event within the critical part.
    Within,
}

/// Event of work with a point of no return.
pub trait WorkEvent {
    fn moment(&self) -> Moment;
}

impl WorkEvent for deploy::Event {
    fn moment(&self) -> Moment {
        match self {
            Self::Renaming { .. } => Moment::Critical,
            Self::RenameUnconfirmed(_) => Moment::Within,
            // The only point of a deployment without a file to write.
            Self::Restarting => Moment::Final,
            Self::DeviceLoad(_)
            | Self::Firmware(_)
            | Self::Compared { .. }
            | Self::UnusedFile { .. }
            | Self::TemporaryRemoved(_)
            | Self::AlreadyRunning
            | Self::Uploading { .. }
            | Self::RestartedMeanwhile
            | Self::Stored(_)
            | Self::WritesDropped { .. }
            | Self::RestartLog(_)
            | Self::Verified => Moment::Free,
        }
    }
}

impl WorkEvent for update::Event {
    fn moment(&self) -> Moment {
        match self {
            Self::Writing { .. } => Moment::Critical,
            // The board has to start its content.
            Self::FlashUnchanged => Moment::Final,
            Self::ExpectedChipNotCompared
            | Self::ChipNotCompared(_)
            | Self::KeptFile(_)
            | Self::KeptModules
            | Self::CardErrors(_)
            | Self::CardUnreadable(_)
            | Self::Device { .. }
            | Self::BootLoaderFound
            | Self::BootLoaderReset
            | Self::Reading { .. }
            | Self::BackupWritten { .. }
            | Self::BackupLeftOut { .. }
            | Self::FlashVerified
            | Self::StartNotChecked(_)
            | Self::Answered { .. }
            | Self::Confirmed { .. } => Moment::Free,
        }
    }
}

/// Reason why a [`Cancellable`] stops the work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped<S> {
    /// A request was in time.
    Cancelled,
    /// The inner observer has stopped the work.
    Observer(S),
}

/// Observer that stops the work after a request in time, and passes everything else to
/// another observer. Does not pass on the event of a point of no return that the work does not
/// pass.
///
/// A critical part ends at the latest with this value, so it lives no longer than the work.
#[derive(Debug)]
pub struct Cancellable<'a, O> {
    cancel: &'a Cancel,
    observer: O,
}

impl<'a, O> Cancellable<'a, O> {
    pub fn new(cancel: &'a Cancel, observer: O) -> Self {
        Self { cancel, observer }
    }
}

impl<O> Drop for Cancellable<'_, O> {
    fn drop(&mut self) {
        // The work has no event after its critical part when the inner observer has stopped it
        // there.
        self.cancel.leave();
    }
}

impl<E: WorkEvent, O: Observer<E>> Observer<E> for Cancellable<'_, O> {
    type Stop = Stopped<O::Stop>;

    fn event(&mut self, event: E) -> Result<(), Self::Stop> {
        let moment = event.moment();
        // Before the inner observer, which can take any time.
        let entered = match moment {
            Moment::Free => {
                self.cancel.leave();
                Ok(())
            }
            Moment::Final => {
                self.cancel.leave();
                self.cancel.pass()
            }
            Moment::Critical => self.cancel.enter(),
            Moment::Within => Ok(()),
        };
        entered.map_err(|Refused| Stopped::Cancelled)?;
        let result = self.observer.event(event).map_err(Stopped::Observer);
        if result.is_err() && moment == Moment::Critical {
            self.cancel.leave();
        }
        result?;
        if self.cancel.is_due() {
            return Err(Stopped::Cancelled);
        }
        Ok(())
    }

    fn failed(&mut self, failure: &Failure) {
        self.cancel.leave();
        self.observer.failed(failure);
    }

    fn progress(&mut self, progress: Progress) {
        self.observer.progress(progress);
    }
}

/// Port whose waits end soon after [`Cancel::end`].
///
/// The first call after the end of the connection fails, which gives up the request that runs.
/// The next ones work for 300 ms, so that the session can be ended on the device, and fail
/// after that.
#[derive(Debug)]
pub struct Interruptible<T, K> {
    port: T,
    clock: K,
    cancel: Cancel,
    /// Time at which the port has noticed the end of the connection.
    noticed: Option<Duration>,
}

impl<T: Transport, K: Clock> Interruptible<T, K> {
    /// Wraps an open port. `clock` is the one of the timeouts of `port`.
    pub fn new(port: T, clock: K, cancel: Cancel) -> Self {
        Self {
            port,
            clock,
            cancel,
            noticed: None,
        }
    }

    fn check(&mut self) -> io::Result<()> {
        if !self.cancel.is_ended() {
            return Ok(());
        }
        let now = self.clock.now();
        match self.noticed {
            None => {
                self.noticed = Some(now);
                let error = "Connection ended by user";
                Err(io::Error::new(ErrorKind::ConnectionAborted, error))
            }
            Some(since) if now >= since + FAREWELL => Err(ErrorKind::TimedOut.into()),
            Some(_) => Ok(()),
        }
    }
}

impl<T: Transport, K: Clock> Transport for Interruptible<T, K> {
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let end = self.clock.now().saturating_add(timeout);
        loop {
            self.check()?;
            let rest = end.saturating_sub(self.clock.now());
            let count = self.port.read(buffer, rest.min(SLICE))?;
            if count > 0 || self.clock.now() >= end {
                return Ok(count);
            }
        }
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.check()?;
        self.port.write(bytes)
    }

    fn reopen(&mut self) -> io::Result<()> {
        self.check()?;
        self.port.reopen()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::convert::Infallible;
    use std::sync::Barrier;
    use std::thread;

    use super::*;

    /// Each step is one atomic exchange, so the orders of the steps are all interleavings of
    /// both threads.
    #[test]
    fn a_request_is_in_time_or_the_critical_part_begins() {
        for (request, is_end) in [
            (Cancel::cancel as fn(&Cancel) -> Request, false),
            (Cancel::end, true),
        ] {
            for place in 0..3 {
                let cancel = Cancel::new();
                let mut answer = None;
                let mut at = |step| {
                    if step == place {
                        answer = Some(request(&cancel));
                    }
                };
                at(0);
                let entered = cancel.enter();
                at(1);
                let is_ended_within = cancel.is_ended();
                cancel.leave();
                at(2);
                let is_early = place == 0;
                assert_eq!(answer == Some(Request::InTime), is_early);
                assert_eq!(entered.is_err(), is_early);
                assert_eq!(is_ended_within, is_early && is_end);
                assert_eq!(cancel.is_ended(), is_end);
                assert_eq!(cancel.is_due(), is_early);
                assert_eq!(request(&cancel), answer.unwrap(), "same answer again");
            }
        }
    }

    #[test]
    fn two_threads_agree_on_the_answer() {
        for round in 0..2000 {
            let cancel = Cancel::new();
            let start = Barrier::new(2);
            thread::scope(|scope| {
                let requester = scope.spawn(|| {
                    start.wait();
                    if round % 2 == 0 {
                        cancel.end()
                    } else {
                        cancel.cancel()
                    }
                });
                start.wait();
                let entered = cancel.enter();
                if entered.is_ok() {
                    assert!((0..20).all(|_| !cancel.is_ended()));
                }
                cancel.leave();
                let answer = requester.join().unwrap();
                assert_eq!(entered.is_err(), answer == Request::InTime);
            });
        }
    }

    #[test]
    fn the_next_work_can_be_cancelled_again() {
        let cancel = Cancel::new();
        assert_eq!(cancel.cancel(), Request::InTime);
        cancel.renew();
        assert!(!cancel.is_due());
        cancel.enter().unwrap();
        cancel.renew();
        assert_eq!(cancel.cancel(), Request::TooLate);
        cancel.leave();
        cancel.renew();
        assert_eq!(cancel.cancel(), Request::InTime);
        assert_eq!(cancel.end(), Request::InTime);
        cancel.renew();
        assert!(cancel.is_ended() && cancel.is_due());
        assert_eq!(cancel.enter(), Err(Refused));
    }

    /// Passes the events to an observer that never stops. Returns the results.
    fn pass(cancel: &Cancel, events: Vec<update::Event>) -> Vec<bool> {
        let inner = |_: update::Event| Ok::<(), Infallible>(());
        let mut observer = Cancellable::new(cancel, inner);
        let events = events.into_iter();
        events.map(|event| observer.event(event).is_ok()).collect()
    }

    #[test]
    fn an_update_cannot_be_cancelled_from_its_write_on() {
        let reading = || update::Event::Reading { bytes: 1 };
        let writing = || update::Event::Writing { sectors: 1 };
        let cancel = Cancel::new();
        cancel.cancel();
        assert_eq!(pass(&cancel, vec![reading(), writing()]), [false, false]);

        for last in [writing(), update::Event::FlashUnchanged] {
            let cancel = Cancel::new();
            assert_eq!(pass(&cancel, vec![reading(), last]), [true, true]);
            assert_eq!(cancel.cancel(), Request::TooLate);
            let end = vec![update::Event::FlashVerified];
            assert_eq!(pass(&cancel, end), [true]);
        }
    }

    /// Silent port, whose waits let the time pass and end the connection at a time.
    struct Silent<'a> {
        now: &'a Cell<Duration>,
        end: Duration,
        cancel: Cancel,
    }

    impl Transport for Silent<'_> {
        fn read(&mut self, _: &mut [u8], timeout: Duration) -> io::Result<usize> {
            self.now.set(self.now.get() + timeout);
            if self.now.get() >= self.end {
                self.cancel.end();
            }
            Ok(0)
        }

        fn write(&mut self, _: &[u8]) -> io::Result<()> {
            Ok(())
        }

        fn reopen(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct Time<'a>(&'a Cell<Duration>);

    impl Clock for Time<'_> {
        fn now(&self) -> Duration {
            self.0.get()
        }

        fn sleep(&self, duration: Duration) {
            self.0.set(self.0.get() + duration);
        }
    }

    #[test]
    fn a_port_ends_its_waits_and_then_works_for_a_farewell() {
        let now = Cell::new(Duration::ZERO);
        let cancel = Cancel::new();
        let end = Duration::from_millis(1100);
        let silent = Silent {
            now: &now,
            end,
            cancel: cancel.clone(),
        };
        let mut port = Interruptible::new(silent, Time(&now), cancel);
        let second = Duration::from_secs(1);
        assert_eq!(port.read(&mut [0], second).unwrap(), 0);
        assert_eq!(now.get(), second);
        let kind = |result: io::Result<()>| result.map_err(|error| error.kind());
        let read = port.read(&mut [0], second).map(|_| ());
        assert_eq!(kind(read), Err(ErrorKind::ConnectionAborted));
        assert_eq!(now.get(), end);
        assert_eq!(kind(port.write(&[0])), Ok(()));
        assert_eq!(kind(port.reopen()), Ok(()));
        now.set(end + FAREWELL);
        assert_eq!(kind(port.write(&[0])), Err(ErrorKind::TimedOut));
        assert_eq!(kind(port.reopen()), Err(ErrorKind::TimedOut));
    }
}
