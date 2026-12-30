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

//! Samples for a plot, from a live stream of a device or from a record.
//!
//! A [`Trace`] holds a [`History`]: runs of samples on one time axis. The time
//! of a sample counts from the start of its [`Run`], and the start of a run is
//! its place on the axis. Ranges of time are ranges on the axis, with both ends
//! included.

mod block;
mod error;
mod file;
mod history;
mod live;
mod outline;
mod rate;
mod run;
mod sample;

pub use error::PushError;
pub use file::{Ending, File};
pub use history::History;
pub use live::Live;
pub use outline::{Piece, Point};
pub use rate::{DEFAULT_RATE, default_decimation};
pub use run::{Run, SampleRef};
pub use sample::{Blank, Cause, Gap, Reason, Sample};

/// Samples of one plot, by their source.
#[derive(Debug)]
pub enum Trace {
    Live(Live),
    File(File),
}

impl Trace {
    /// Returns the samples to draw.
    pub fn history(&self) -> &History {
        match self {
            Self::Live(live) => live.history(),
            Self::File(file) => file.history(),
        }
    }
}
