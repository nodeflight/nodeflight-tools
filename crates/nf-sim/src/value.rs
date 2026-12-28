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

//! Validated numbers: times, levels and frequencies.

use std::error::Error;
use std::fmt;
use std::num::NonZeroU64;

use nf_core::model::simulation::{MAX_DURATION, MIN_DURATION, MIN_FREQUENCY};

/// Reason why a value is refused.
#[derive(Debug, Clone, PartialEq)]
pub enum ValueError {
    /// Below 0 or not finite.
    Time(f64),
    /// Below 1 µs, not finite or beyond the range of the firmware.
    Duration(f64),
    /// Not finite as an `f32`, the type of the inputs of the firmware.
    Level(f64),
    /// Not finite or below 1 nHz.
    Frequency(f64),
    /// Outside of the range of `sch_sim`.
    Rate(u32),
    Decimation(u32),
    /// The runs of the schedule are too far apart for the times of a record.
    Period {
        rate: u32,
        decimation: u64,
        /// Due times of the `sch_sim` in its pauses.
        skipped: u128,
    },
    /// The end is not after the start.
    Window {
        start: f64,
        end: f64,
    },
    /// An extreme of the signal is not finite as an `f32`.
    Swing {
        amplitude: f64,
        offset: f64,
    },
    /// The runs of the schedule are too few to show the frequency.
    Aliasing {
        frequency: f64,
        rate: f64,
    },
}

impl fmt::Display for ValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[value error]: ")?;
        match self {
            Self::Time(value) => {
                write!(f, "Invalid time {value} s, expected finite number from 0")
            }
            Self::Duration(value) => {
                write!(f, "Invalid duration {value} s, expected at least 1 us")
            }
            Self::Level(value) => write!(f, "Invalid value {value}, expected finite float"),
            Self::Frequency(value) => {
                write!(
                    f,
                    "Invalid frequency {value} Hz, expected finite number from {}",
                    MIN_FREQUENCY
                )
            }
            Self::Rate(value) => write!(
                f,
                "Invalid schedule rate {value} Hz, range 1 to {}",
                crate::clock::MAX_RATE
            ),
            Self::Decimation(value) => {
                write!(f, "Invalid decimation {value}, expected at least 1")
            }
            Self::Period {
                rate,
                decimation,
                skipped,
            } => {
                write!(
                    f,
                    "Schedule period >2^32 us: {rate} Hz, decimation {decimation}"
                )?;
                match skipped {
                    0 => Ok(()),
                    _ => write!(f, ", {skipped} runs in pauses"),
                }
            }
            Self::Window { start, end } => {
                write!(f, "Invalid end {end} s, expected after start {start} s")
            }
            Self::Swing { amplitude, offset } => write!(
                f,
                "Invalid amplitude {amplitude} at offset {offset}, expected finite float"
            ),
            Self::Aliasing { frequency, rate } => write!(
                f,
                "Invalid frequency {frequency} Hz, expected below half of schedule rate {rate} Hz"
            ),
        }
    }
}

impl Error for ValueError {}

/// Time since the start of the simulation: finite, from 0.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Time(f64);

impl Time {
    pub const ZERO: Self = Self(0.0);

    pub fn from_seconds(seconds: f64) -> Result<Self, ValueError> {
        if seconds.is_finite() && seconds >= 0.0 {
            Ok(Self(seconds))
        } else {
            Err(ValueError::Time(seconds))
        }
    }

    pub fn seconds(self) -> f64 {
        self.0
    }
}

/// Simulated time of a run, in whole microseconds from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SimulatedTime(NonZeroU64);

impl SimulatedTime {
    pub fn from_microseconds(microseconds: NonZeroU64) -> Self {
        Self(microseconds)
    }

    /// Rounds to the nearest microsecond.
    pub fn from_seconds(seconds: f64) -> Result<Self, ValueError> {
        let is_valid = (MIN_DURATION..=MAX_DURATION).contains(&seconds);
        // Every valid time has from 1 to 2^64 - 1 microseconds.
        let microseconds = NonZeroU64::new((seconds * 1e6).round() as u64);
        let microseconds = microseconds.filter(|_| is_valid);
        microseconds.map(Self).ok_or(ValueError::Duration(seconds))
    }

    pub fn microseconds(self) -> u64 {
        self.0.get()
    }

    pub fn seconds(self) -> f64 {
        self.microseconds() as f64 / 1e6
    }
}

/// Value of a signal: finite, also as an `f32`.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Level(f64);

impl Level {
    pub fn new(value: f64) -> Result<Self, ValueError> {
        if (value as f32).is_finite() {
            Ok(Self(value))
        } else {
            Err(ValueError::Level(value))
        }
    }

    pub fn get(self) -> f64 {
        self.0
    }
}

/// Frequency: finite, from 1 nHz.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Frequency(f64);

impl Frequency {
    pub fn from_hertz(hertz: f64) -> Result<Self, ValueError> {
        if hertz.is_finite() && hertz >= MIN_FREQUENCY {
            Ok(Self(hertz))
        } else {
            Err(ValueError::Frequency(hertz))
        }
    }

    pub fn hertz(self) -> f64 {
        self.0
    }
}
