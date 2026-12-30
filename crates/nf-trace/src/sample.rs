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

//! Samples as a source gives them, and what is missing between them.

use std::num::NonZeroU32;
use std::ops::RangeInclusive;
use std::time::Duration;

use nf_record::Value;

/// Sample to add to a run.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// Time since the start of the run.
    pub time: Duration,
    /// One value per channel, in their order.
    pub values: Vec<Value>,
    /// Samples missing before this one.
    pub gap: Option<Gap>,
}

/// Samples missing between two others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    pub missing: NonZeroU32,
    pub cause: Cause,
}

/// Reason why samples are missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// The buffer of the device was full. The device measured the time.
    Device,
    /// Frames were lost on the link, with their times.
    Link {
        /// Part of the time over the gap that is an estimate.
        estimated: Duration,
    },
    /// The source tells no cause, as a record.
    Unknown,
}

/// Time without samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blank {
    /// Times of the samples before and after it. Both are the time of the sample
    /// after it when the history has no sample of the run before it.
    pub range: RangeInclusive<Duration>,
    pub reason: Reason,
}

/// Reason of a time without samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Samples of a run are missing.
    Gap(Gap),
    /// One run has ended and the next one has not begun.
    BetweenRuns,
}
