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

//! Samples of a stream that goes on.

use std::num::NonZeroUsize;
use std::time::Duration;

use nf_record::Header;

use crate::error::PushError;
use crate::history::History;
use crate::sample::Sample;

/// Samples of a device as they arrive. Receiving goes on while the view is
/// paused.
#[derive(Debug)]
pub struct Live {
    received: History,
    view: View,
}

#[derive(Debug)]
enum View {
    /// The view shows what is received.
    Following,
    /// The view shows what was received before the pause.
    Paused(History),
}

impl Live {
    /// Returns a history without runs that keeps at least `limit` samples.
    pub fn new(limit: NonZeroUsize) -> Self {
        Self {
            received: History::new(limit),
            view: View::Following,
        }
    }

    /// Begins a run of a stream that starts at `start` on the time axis, or at
    /// the end of the previous run if that is later. A stream counts its samples
    /// from 0.
    pub fn begin(&mut self, header: Header, start: Duration) {
        self.received.begin(header, start, 0);
    }

    /// Adds a sample to the last run. An error leaves the samples as they are.
    pub fn push(&mut self, sample: &Sample) -> Result<(), PushError> {
        self.received.push(sample)
    }

    /// Holds the view. A paused view stays as it is.
    pub fn pause(&mut self) {
        if !self.is_paused() {
            self.view = View::Paused(self.received.clone());
        }
    }

    /// Shows what is received again.
    pub fn resume(&mut self) {
        self.view = View::Following;
    }

    pub fn is_paused(&self) -> bool {
        matches!(self.view, View::Paused(_))
    }

    /// Returns the samples to draw.
    pub fn history(&self) -> &History {
        match &self.view {
            View::Following => &self.received,
            View::Paused(history) => history,
        }
    }
}
