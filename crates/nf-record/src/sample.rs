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

//! Samples and their values.

use std::fmt;

use crate::error::SequenceError;

/// Type of the values of a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Float,
    Bool,
    Int,
}

impl Type {
    /// Returns the code in a file.
    pub(crate) fn code(self) -> u8 {
        match self {
            Self::Float => 1,
            Self::Bool => 2,
            Self::Int => 3,
        }
    }

    pub(crate) fn from_code(code: u8) -> Option<Self> {
        let types = [Self::Float, Self::Bool, Self::Int];
        types
            .into_iter()
            .find(|value_type| value_type.code() == code)
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Float => "float",
            Self::Bool => "bool",
            Self::Int => "int",
        })
    }
}

/// Value of a channel in a sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Float(f32),
    Bool(bool),
    Int(i32),
}

impl Value {
    pub fn value_type(self) -> Type {
        match self {
            Self::Float(_) => Type::Float,
            Self::Bool(_) => Type::Bool,
            Self::Int(_) => Type::Int,
        }
    }

    pub(crate) fn to_bytes(self) -> [u8; 4] {
        match self {
            Self::Float(value) => value.to_be_bytes(),
            Self::Bool(value) => u32::from(value).to_be_bytes(),
            Self::Int(value) => value.to_be_bytes(),
        }
    }
}

/// Values of all channels at one run of the schedule.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// Counts every sample due, also one that is missing; wraps after
    /// `u32::MAX`.
    pub number: u32,
    /// Time since the previous sample of the record in microseconds, 0 for the
    /// first one. It covers the samples that are missing between them.
    pub time_us: u32,
    /// One value per channel, in their order.
    pub values: Vec<Value>,
}

/// Returns how many samples are missing between two samples of a record, by
/// their numbers; `None` when the second number does not follow the first one.
pub fn missing(previous: u32, number: u32) -> Option<u32> {
    // A step of 2^31 or more is one backwards.
    let step = number.wrapping_sub(previous);
    (step <= i32::MAX.unsigned_abs())
        .then(|| step.checked_sub(1))
        .flatten()
}

/// Checks number and time of a sample after the one with the number
/// `previous`; `None` for the first sample.
pub(crate) fn check_sequence(
    previous: Option<u32>,
    number: u32,
    time_us: u32,
) -> Result<(), SequenceError> {
    match previous {
        None if time_us != 0 => Err(SequenceError::FirstTime(time_us)),
        Some(previous) if missing(previous, number).is_none() => {
            Err(SequenceError::Number { previous, number })
        }
        None | Some(_) => Ok(()),
    }
}
