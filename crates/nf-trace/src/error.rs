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

//! Reasons why a sample is refused.

use std::error::Error;
use std::fmt;
use std::time::Duration;

/// Reason why a sample cannot follow those before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushError {
    /// No run has begun.
    Run,
    /// Number or types of the values are not those of the channels.
    Values,
    /// The time is before that of the last sample.
    Time { previous: Duration, time: Duration },
}

impl fmt::Display for PushError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[sample error]: ")?;
        match self {
            Self::Run => f.write_str("Missing run for sample"),
            Self::Values => f.write_str("Invalid values, expected those of channels"),
            Self::Time { previous, time } => {
                write!(f, "Invalid time {time:?} after {previous:?}")
            }
        }
    }
}

impl Error for PushError {}
