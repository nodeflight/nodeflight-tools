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

//! Values of the record that a run wrote for a schedule.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::io::Read;

use nf_core::Shown;
use nf_record::{ReadError, Reader, Type, Value};

use crate::clock::Clock;
use crate::value::SimulatedTime;

/// Values of channels, one per run of the schedule from run 0 on.
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    channels: BTreeMap<String, Vec<f32>>,
}

/// Reason why a record is not the one of a complete run.
#[derive(Debug)]
pub enum RecordingError {
    Read(ReadError),
    /// The record does not have the channel.
    Missing(String),
    /// The channel is no `float`.
    Type {
        channel: String,
        found: Type,
    },
    /// The numbers of the samples do not count from 0.
    Number {
        expected: u64,
        found: u32,
    },
    /// The time since the first sample is not the one of the run.
    Time {
        number: u64,
        expected_us: u64,
        found_us: u64,
    },
    Count {
        expected: u64,
        found: u64,
    },
}

impl Recording {
    /// Reads the values of `names`, and checks that the record has one sample for
    /// each run of the clock.
    ///
    /// The times of a record count from its first sample, so the times of the
    /// values are those of [`Clock::runs`].
    pub fn read<'n, R: Read>(
        mut record: Reader<R>,
        clock: Clock,
        duration: SimulatedTime,
        names: impl IntoIterator<Item = &'n str>,
    ) -> Result<Self, RecordingError> {
        let mut indices = Vec::new();
        let mut channels = BTreeMap::new();
        for name in names {
            let mut found = record.header().channels.iter();
            let index = found.position(|channel| channel.name.as_str() == name);
            let index = index.ok_or_else(|| RecordingError::Missing(name.to_owned()))?;
            indices.push((name, index));
            channels.insert(name.to_owned(), Vec::new());
        }
        let mut runs = clock.run_times(duration);
        let mut start_us = None;
        let mut time_us = 0_u64;
        let mut count = 0_u64;
        for sample in record.by_ref() {
            let sample = sample.map_err(RecordingError::Read)?;
            if u64::from(sample.number) != count & u64::from(u32::MAX) {
                return Err(RecordingError::Number {
                    expected: count,
                    found: sample.number,
                });
            }
            time_us = time_us.saturating_add(sample.time_us.into());
            if let Some(due_us) = runs.next() {
                let expected_us = due_us - *start_us.get_or_insert(due_us);
                if expected_us != time_us {
                    return Err(RecordingError::Time {
                        number: count,
                        expected_us,
                        found_us: time_us,
                    });
                }
            } else {
                // The count is the error.
                count += 1;
                continue;
            }
            for (name, index) in &indices {
                let value = match sample.values.get(*index) {
                    Some(Value::Float(value)) => *value,
                    Some(value) => {
                        return Err(RecordingError::Type {
                            channel: (*name).to_owned(),
                            found: value.value_type(),
                        });
                    }
                    // A sample has a value for every channel.
                    None => return Err(RecordingError::Missing((*name).to_owned())),
                };
                if let Some(values) = channels.get_mut(*name) {
                    values.push(value);
                }
            }
            count += 1;
        }
        let expected = clock.run_times(duration).count() as u64;
        if count != expected {
            return Err(RecordingError::Count {
                expected,
                found: count,
            });
        }
        Ok(Self { channels })
    }

    /// Returns the values of a channel that was read; none for another name.
    pub fn values(&self, channel: &str) -> &[f32] {
        self.channels.get(channel).map_or(&[], Vec::as_slice)
    }
}

impl fmt::Display for RecordingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(error) => error.fmt(f),
            Self::Missing(channel) => {
                write!(f, "[record error]: Missing channel {}", Shown(channel))
            }
            Self::Type { channel, found } => write!(
                f,
                "[record error]: Invalid type of channel {}, expected float, found {found}",
                Shown(channel)
            ),
            Self::Number { expected, found } => {
                write!(
                    f,
                    "[record error]: Expected sample {expected}, found {found}"
                )
            }
            Self::Time {
                number,
                expected_us,
                found_us,
            } => write!(
                f,
                "[record error]: Expected sample {number} at {expected_us} us, found {found_us} us"
            ),
            Self::Count { expected, found } => {
                write!(
                    f,
                    "[record error]: Expected {expected} samples, found {found}"
                )
            }
        }
    }
}

impl Error for RecordingError {}
