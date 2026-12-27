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

//! Reasons why a record cannot be read or written. `Display` writes
//! `[<code>]: <headline>` for an error and the headline alone for a part of one.

use std::error::Error;
use std::fmt;
use std::io;

use crate::header::Name;
use crate::{MAX_BUILD_ID_BYTES, MAX_CHANNELS, MAX_NAME_BYTES, VERSION};

/// Reason why a record cannot be read.
#[derive(Debug)]
pub enum ReadError {
    Io(io::Error),
    /// The file is malformed.
    Format {
        /// Position in the file of the field with the problem, in bytes.
        offset: u64,
        problem: Problem,
    },
}

/// Violation of the format by a file.
#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    Magic,
    /// Version of a format that this crate does not know.
    Version(u16),
    /// The file ends within its header.
    CutHeader,
    /// The samples start before the end of the channels.
    HeaderSize(u16),
    BuildIdLength(u8),
    /// The period is below 0 or not finite.
    Period(f32),
    /// The decimation is 0.
    Decimation,
    /// Code of no type.
    Type(u8),
    ScheduleLength(u8),
    /// Length of the name of a channel.
    NameLength(u8),
    /// The name is not UTF-8.
    NameText,
    /// The name contains 0x00.
    NameByte,
    Channels(ChannelsError),
    /// A `bool` has another value than 0 and 1.
    Bool(u32),
    Sequence(SequenceError),
}

/// Reason why channels do not fit in one record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelsError {
    Count(usize),
    /// Two channels have the name.
    Duplicate(Name),
}

/// Reason why a sample cannot follow the one before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SequenceError {
    /// The first sample has another time than 0.
    FirstTime(u32),
    /// The step to the number is 0, or 2^31 and more.
    Number { previous: u32, number: u32 },
}

/// Reason why a [`Writer`](crate::Writer) did not write a sample.
#[derive(Debug)]
pub enum WriteError {
    /// The record may end within a sample, and takes no further one.
    Io(io::Error),
    /// An earlier error of the output.
    Stopped,
    /// Number or types of the values are not those of the channels.
    Values,
    Sequence(SequenceError),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "[io error]: Cannot read record: {error}"),
            Self::Format { offset, problem } => {
                write!(f, "[format error]: {problem}, byte {offset}")
            }
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Magic => f.write_str("Invalid magic"),
            Self::Version(found) => write!(f, "Unknown version {found}, expected {VERSION}"),
            Self::CutHeader => f.write_str("Truncated header"),
            Self::HeaderSize(size) => {
                write!(f, "Invalid header size {size}, end within header")
            }
            Self::BuildIdLength(length) => write!(
                f,
                "Invalid build ID length {length}, range 0 to {MAX_BUILD_ID_BYTES}"
            ),
            Self::Period(period) => {
                write!(f, "Invalid period {period}, expected finite number from 0")
            }
            Self::Decimation => f.write_str("Invalid decimation 0, expected at least 1"),
            Self::Type(code) => write!(f, "Unknown channel type {code}"),
            Self::ScheduleLength(length) => write!(
                f,
                "Invalid schedule name length {length}, range 0 to {MAX_NAME_BYTES}"
            ),
            Self::NameLength(length) => write!(
                f,
                "Invalid channel name length {length}, range 1 to {MAX_NAME_BYTES}"
            ),
            Self::NameText => f.write_str("Invalid name, expected UTF-8"),
            Self::NameByte => f.write_str("Invalid name, 0x00 inside"),
            Self::Channels(error) => error.fmt(f),
            Self::Bool(value) => write!(f, "Invalid bool {value}, expected 0 or 1"),
            Self::Sequence(error) => error.fmt(f),
        }
    }
}

impl fmt::Display for ChannelsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Count(count) => {
                write!(
                    f,
                    "Invalid channel count {count}, range 1 to {MAX_CHANNELS}"
                )
            }
            Self::Duplicate(name) => write!(f, "Duplicate channel {}", shown(name.as_str())),
        }
    }
}

impl fmt::Display for SequenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FirstTime(time_us) => {
                write!(f, "Invalid time {time_us} of first sample, expected 0")
            }
            Self::Number { previous, number } => {
                write!(f, "Invalid sample number {number} after {previous}")
            }
        }
    }
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "[io error]: Cannot write record: {error}"),
            Self::Stopped => f.write_str("[io error]: Cannot write record after failed write"),
            Self::Values => {
                f.write_str("[sample error]: Invalid values, expected those of channels")
            }
            Self::Sequence(error) => write!(f, "[sample error]: {error}"),
        }
    }
}

impl Error for ReadError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Format { .. } => None,
        }
    }
}

impl Error for WriteError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Stopped | Self::Values | Self::Sequence(_) => None,
        }
    }
}

impl Error for ChannelsError {}

impl From<io::Error> for ReadError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Escapes control characters, so that a text of a file stays on the line of its
/// message.
pub(crate) fn shown(text: &str) -> String {
    let mut result = String::new();
    for c in text.chars() {
        if c.is_control() || c == '\u{feff}' {
            result.extend(c.escape_default());
        } else {
            result.push(c);
        }
    }
    result
}
