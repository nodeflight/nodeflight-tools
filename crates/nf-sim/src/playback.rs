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
use nf_record::{Name, ReadError, Reader, Type, Value};

use crate::value::Time;

/// Samples of a channel, played back at their recorded times.
///
/// The value holds from one sample to the next. Before the first sample it is
/// the first one, after the last sample the last one.
#[derive(Debug, Clone, PartialEq)]
pub struct Playback {
    first: f32,
    /// Later samples with their simulated time in microseconds, which never
    /// falls.
    later: Vec<(u64, f32)>,
}

/// Reason why a channel cannot be played back.
#[derive(Debug)]
pub enum PlaybackError {
    Read(ReadError),
    /// The record does not have the channel.
    Missing(Name),
    /// The channel is no `float`, the type of the inputs of a simulation.
    Type {
        channel: Name,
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

impl Playback {
    /// Reads the channel `channel`. The first sample of the record is at the
    /// simulated time `offset`, rounded to the nearest microsecond.
    pub fn read<R: Read>(
        mut record: Reader<R>,
        channel: &Name,
        offset: Time,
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
            match sample.values.get(index) {
                Some(Value::Float(value)) if value.is_finite() => {
                    Ok((offset_us.saturating_add(time_us), *value))
                }
                Some(Value::Float(value)) => Err(PlaybackError::Value {
                    channel: channel.clone(),
                    value: *value,
                    time_us,
                }),
                Some(value) => Err(PlaybackError::Type {
                    channel: channel.clone(),
                    found: value.value_type(),
                }),
                // A sample has a value for every channel.
                None => Err(PlaybackError::Missing(channel.clone())),
            }
        });
        let (_, first) = samples.next().ok_or(PlaybackError::Empty)??;
        Ok(Self {
            first,
            later: samples.collect::<Result<_, _>>()?,
        })
    }

    /// Returns the value at a time.
    pub(crate) fn at(&self, time_us: u64) -> f32 {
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
            Self::Type { channel, found } => write!(
                f,
                "[playback error]: Invalid type of channel {}, expected float, found {found}",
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
