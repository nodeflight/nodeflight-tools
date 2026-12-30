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
use nf_core::compile::scenario::SignalType;
use nf_record::{ReadError, Reader, Type, Value};

use crate::clock::Clock;
use crate::value::SimulatedTime;

/// Values of channels, one per run of the schedule from run 0 on. A run that a pause
/// skips has none.
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    channels: BTreeMap<String, Values>,
}

/// Values of a channel.
#[derive(Debug, Clone, PartialEq)]
enum Values {
    Float(Vec<f32>),
    Bool(Vec<bool>),
}

/// Returns the type of the channel of a signal.
pub(crate) fn record_type(signal_type: SignalType) -> Type {
    match signal_type {
        SignalType::Float => Type::Float,
        SignalType::Bool => Type::Bool,
    }
}

impl Values {
    fn new(signal_type: SignalType) -> Self {
        match signal_type {
            SignalType::Float => Self::Float(Vec::new()),
            SignalType::Bool => Self::Bool(Vec::new()),
        }
    }

    /// Adds a value, or returns the expected type for one of another type.
    fn push(&mut self, value: Value) -> Result<(), SignalType> {
        match (self, value) {
            (Self::Float(values), Value::Float(value)) => values.push(value),
            (Self::Float(_), _) => return Err(SignalType::Float),
            (Self::Bool(values), Value::Bool(value)) => values.push(value),
            (Self::Bool(_), _) => return Err(SignalType::Bool),
        }
        Ok(())
    }
}

/// Reason why a record is not the one of a complete run.
#[derive(Debug)]
pub enum RecordingError {
    Read(ReadError),
    /// The record does not have the channel.
    Missing(String),
    /// The channel has another type than the signal.
    Type {
        channel: String,
        expected: SignalType,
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
    /// Checks that the record has the channels `signals`, given by name and type, and one
    /// sample for each run of the clock. Keeps the values of the channels for which
    /// `is_kept` is true, 4 bytes for a float and 1 for a bool.
    ///
    /// The times of a record count from its first sample, so the times of the
    /// values are those of [`Clock::runs`].
    pub fn read<'n, R: Read>(
        mut record: Reader<R>,
        clock: &Clock,
        duration: SimulatedTime,
        signals: impl IntoIterator<Item = (&'n str, SignalType)>,
        is_kept: impl Fn(&str) -> bool,
    ) -> Result<Self, RecordingError> {
        let mut indices = Vec::new();
        let mut channels = BTreeMap::new();
        for (name, signal_type) in signals {
            let mut found = record.header().channels.iter().enumerate();
            let found = found.find(|(_, channel)| channel.name.as_str() == name);
            let (index, channel) = found.ok_or_else(|| RecordingError::Missing(name.to_owned()))?;
            if channel.value_type != record_type(signal_type) {
                return Err(RecordingError::Type {
                    channel: name.to_owned(),
                    expected: signal_type,
                    found: channel.value_type,
                });
            }
            if is_kept(name) {
                indices.push((name, index));
                channels.insert(name.to_owned(), Values::new(signal_type));
            }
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
                // A sample has a value for every channel.
                let value = sample.values.get(*index).copied();
                let value = value.ok_or_else(|| RecordingError::Missing((*name).to_owned()))?;
                if let Some(values) = channels.get_mut(*name) {
                    values
                        .push(value)
                        .map_err(|expected| RecordingError::Type {
                            channel: (*name).to_owned(),
                            expected,
                            found: value.value_type(),
                        })?;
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

    /// Returns the values of a float channel that was read; none for another one.
    pub fn floats(&self, channel: &str) -> &[f32] {
        match self.channels.get(channel) {
            Some(Values::Float(values)) => values,
            Some(Values::Bool(_)) | None => &[],
        }
    }

    /// Returns the values of a bool channel that was read; none for another one.
    pub fn bools(&self, channel: &str) -> &[bool] {
        match self.channels.get(channel) {
            Some(Values::Bool(values)) => values,
            Some(Values::Float(_)) | None => &[],
        }
    }
}

impl fmt::Display for RecordingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(error) => error.fmt(f),
            Self::Missing(channel) => {
                write!(f, "[record error]: Missing channel {}", Shown(channel))
            }
            Self::Type {
                channel,
                expected,
                found,
            } => write!(
                f,
                "[record error]: Invalid type of channel {}, expected {expected}, found {found}",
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
