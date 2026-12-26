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

//! Ranges of values.

use std::fmt;

use nf_kdl::Value;

/// Number type of a value.
pub trait Number: Copy + PartialOrd + fmt::Display + sealed::Sealed {
    /// Name of the type in messages.
    const TYPE: &'static str;

    /// Returns the number of a value of a description; `None` when the type
    /// does not have it.
    fn from_value(value: &Value) -> Option<Self>;
}

mod sealed {
    pub trait Sealed {}
    impl Sealed for f32 {}
    impl Sealed for i32 {}
}

impl Number for f32 {
    const TYPE: &'static str = "float";

    fn from_value(value: &Value) -> Option<Self> {
        value.to_f32().filter(|number| number.is_finite())
    }
}

impl Number for i32 {
    const TYPE: &'static str = "int";

    fn from_value(value: &Value) -> Option<Self> {
        crate::reader::integer(value)?.try_into().ok()
    }
}

/// Inclusive range, with or without a limit on each side. `Display` writes
/// `<min> to <max>`, with `-inf` and `inf` for a side without limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds<T> {
    pub min: Option<T>,
    pub max: Option<T>,
}

impl<T: Number> Bounds<T> {
    /// Returns whether `value` is within the range.
    pub fn contains(&self, value: T) -> bool {
        self.min.is_none_or(|min| value >= min) && self.max.is_none_or(|max| value <= max)
    }

    /// Returns whether no value is within the range.
    pub(crate) fn is_empty(&self) -> bool {
        matches!((self.min, self.max), (Some(min), Some(max)) if min > max)
    }
}

impl<T: Number> fmt::Display for Bounds<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.min {
            Some(min) => write!(f, "{min} to ")?,
            None => f.write_str("-inf to ")?,
        }
        match self.max {
            Some(max) => write!(f, "{max}"),
            None => f.write_str("inf"),
        }
    }
}
