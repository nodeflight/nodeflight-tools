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

//! Channel of a record as a signal.

use std::error::Error;
use std::fmt;
use std::io::Read;

use nf_core::Shown;
use nf_core::compile::scenario::SignalType;
use nf_record::{Name, ReadError, Reader, Type, Value};

use crate::value::Time;

/// Samples of a channel, played back at their recorded times.
///
/// The value holds from one sample to the next. Before the first sample it is
/// the first one, after the last sample the last one.
#[derive(Debug, Clone, PartialEq)]
pub struct Playback<T> {
    first: T,
    /// Later samples with their simulated time in microseconds, which never
    /// falls.
    later: Vec<(u64, T)>,
}

/// Reason why a channel cannot be played back.
#[derive(Debug)]
pub enum PlaybackError {
    Read(ReadError),
    /// The record does not have the channel.
    Missing(Name),
    /// The channel has another type than the input.
    Type {
        channel: Name,
        expected: SignalType,
        found: Type,
    },
    /// A sample is not finite.
    Value {
        channel: Name,
        value: f32,
        /// Since the first sample of the record.
        time_us: u64,
    },
    /// The record has no samples.
    Empty,
}

impl Playback<f32> {
    /// Reads the float channel `channel`. The first sample of the record is at
    /// the simulated time `offset`, rounded to the nearest microsecond.
    pub fn read<R: Read>(
        record: Reader<R>,
        channel: &Name,
        offset: Time,
    ) -> Result<Self, PlaybackError> {
        Self::read_with(record, channel, offset, |value| match value {
            Value::Float(value) if value.is_finite() => Ok(value),
            Value::Float(value) => Err(Refused::NotFinite(value)),
            _ => Err(Refused::Type(SignalType::Float)),
        })
    }
}

impl Playback<bool> {
    /// Reads the bool channel `channel`. The first sample of the record is at the
    /// simulated time `offset`, rounded to the nearest microsecond.
    pub fn read<R: Read>(
        record: Reader<R>,
        channel: &Name,
        offset: Time,
    ) -> Result<Self, PlaybackError> {
        Self::read_with(record, channel, offset, |value| match value {
            Value::Bool(value) => Ok(value),
            _ => Err(Refused::Type(SignalType::Bool)),
        })
    }
}

/// Reason why a value cannot be played back.
enum Refused {
    /// The input has this type.
    Type(SignalType),
    NotFinite(f32),
}

impl<T: Copy> Playback<T> {
    fn read_with<R: Read>(
        mut record: Reader<R>,
        channel: &Name,
        offset: Time,
        convert: impl Fn(Value) -> Result<T, Refused>,
    ) -> Result<Self, PlaybackError> {
        let mut channels = record.header().channels.iter();
        let Some(index) = channels.position(|found| found.name == *channel) else {
            return Err(PlaybackError::Missing(channel.clone()));
        };
        let offset_us = (offset.seconds() * 1e6).round() as u64;
        let mut time_us = 0_u64;
        let mut samples = record.by_ref().map(|sample| {
            let sample = sample.map_err(PlaybackError::Read)?;
            time_us = time_us.saturating_add(sample.time_us.into());
            // A sample has a value for every channel.
            let value = sample.values.get(index).copied();
            let value = value.ok_or_else(|| PlaybackError::Missing(channel.clone()))?;
            let converted = convert(value).map_err(|refused| match refused {
                Refused::Type(expected) => PlaybackError::Type {
                    channel: channel.clone(),
                    expected,
                    found: value.value_type(),
                },
                Refused::NotFinite(value) => PlaybackError::Value {
                    channel: channel.clone(),
                    value,
                    time_us,
                },
            })?;
            Ok((offset_us.saturating_add(time_us), converted))
        });
        let (_, first) = samples.next().ok_or(PlaybackError::Empty)??;
        Ok(Self {
            first,
            later: samples.collect::<Result<_, _>>()?,
        })
    }

    /// Returns the value at a time.
    pub(crate) fn at(&self, time_us: u64) -> T {
        let past = self.later.partition_point(|(time, _)| *time <= time_us);
        let last = past.checked_sub(1).and_then(|index| self.later.get(index));
        last.map_or(self.first, |(_, value)| *value)
    }
}

impl fmt::Display for PlaybackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(error) => error.fmt(f),
            Self::Missing(channel) => write!(
                f,
                "[playback error]: Missing channel {}",
                Shown(channel.as_str())
            ),
            Self::Type {
                channel,
                expected,
                found,
            } => write!(
                f,
                "[playback error]: Invalid type of channel {}, expected {expected}, found {found}",
                Shown(channel.as_str())
            ),
            Self::Value {
                channel,
                value,
                time_us,
            } => write!(
                f,
                "[playback error]: Invalid value {value} of channel {} at {time_us} us, \
                 expected finite float",
                Shown(channel.as_str())
            ),
            Self::Empty => f.write_str("[playback error]: Missing samples"),
        }
    }
}

impl Error for PlaybackError {}
