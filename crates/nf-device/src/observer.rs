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

//! Progress of long work, and the ways in which it ends early.

use nfcp::Error;

use crate::failure::Failure;

/// Receiver of the events of long work, such as a deployment.
///
/// A closure that takes an event and returns a result is an observer. One that
/// never stops the work returns `Result<(), Infallible>`.
pub trait Observer<E> {
    /// Reason of the observer to stop the work.
    type Stop;

    /// Takes an event. An error stops the work at the next place where the
    /// device can be left.
    fn event(&mut self, event: E) -> Result<(), Self::Stop>;

    /// Takes a failure as soon as it ended the work. What follows, such as the
    /// questions for the state of the device, can take minutes. The result of
    /// the work has the failure as well.
    fn failed(&mut self, failure: &Failure) {
        let _ = failure;
    }

    /// Takes the progress of work between two events. Cannot stop the work,
    /// which waits for the return.
    fn progress(&mut self, progress: Progress) {
        let _ = progress;
    }
}

/// Progress of a step of long work.
///
/// Within a step, `done` rises with every report and ends at `total`, unless the
/// step fails. `total` stays the same and is not zero.
///
/// Both count the bytes that a step transfers. A write leaves out blocks of
/// 0xff, the content of erased flash, so they do not count. The erase of a
/// sector transfers nothing and takes a second or more for a large one: it
/// counts as an eighth of the size of the sector, in one report at its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub step: Step,
    pub done: usize,
    pub total: usize,
}

/// Step of long work that reports its progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    /// Read of the whole flash before a change.
    Read,
    /// Erase and write of the sectors that change.
    Write,
    /// Read of the whole flash and its comparison with the written content.
    Compare,
}

impl<E, S, F: FnMut(E) -> Result<(), S>> Observer<E> for F {
    type Stop = S;

    fn event(&mut self, event: E) -> Result<(), S> {
        self(event)
    }
}

/// Reason why observed work ended early.
#[derive(Debug)]
pub enum Reason<S> {
    /// The work failed.
    Failed(Failure),
    /// The observer stopped it.
    Stopped(S),
}

impl<S> Reason<S> {
    /// Returns the error of a request, for [`close`](crate::connect::close).
    pub fn device_error(&self) -> Option<&Error> {
        match self {
            Self::Failed(failure) => failure.device_error(),
            Self::Stopped(_) => None,
        }
    }
}

impl<S, F: Into<Failure>> From<F> for Reason<S> {
    fn from(failure: F) -> Self {
        Self::Failed(failure.into())
    }
}
