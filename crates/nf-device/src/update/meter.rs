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

//! Count of the progress within a step.

use crate::observer::{Progress, Step};

/// Reports the progress of a step. The receiver cannot send an event.
pub struct Meter<'a> {
    report: &'a mut dyn FnMut(Progress),
    progress: Progress,
}

impl<'a> Meter<'a> {
    /// Starts a step, without a report.
    pub fn new(step: Step, total: usize, report: &'a mut dyn FnMut(Progress)) -> Self {
        let done = 0;
        let progress = Progress { step, done, total };
        Self { report, progress }
    }

    /// Counts work that is done.
    pub fn advance(&mut self, bytes: usize) {
        self.progress.done += bytes;
        (self.report)(self.progress);
    }

    /// Ends the step and starts another one.
    pub fn next(self, step: Step, total: usize) -> Self {
        Self::new(step, total, self.report)
    }
}
