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

//! Constants and values of params, with the checks of type and range.

use std::fmt;

use crate::catalog::{Bounds, Number};
use crate::model::{ParamKind, ParamValue};
use crate::netlist::format_float;
use crate::reader::{RANGE, TYPE, show};
use crate::schema::field::Field;

/// Value of a constant argument or a param. `Display` writes the word of a
/// netlist.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Constant {
    /// Finite.
    Float(f32),
    Int(i32),
    Bool(bool),
}

/// Integers with a spelling in a netlist: the loader negates the digits after
/// a `-`, so it does not read the smallest `int32_t`.
pub(super) const INTEGERS: Bounds<i32> = Bounds {
    min: Some(-i32::MAX),
    max: Some(i32::MAX),
};

/// Reason why a value is not valid: code and headline of the error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Rejection {
    pub(super) code: &'static str,
    pub(super) headline: String,
}

impl Constant {
    /// Returns the number; `None` for a bool.
    pub(super) fn number(self) -> Option<f64> {
        match self {
            Self::Float(value) => Some(value.into()),
            Self::Int(value) => Some(value.into()),
            Self::Bool(_) => None,
        }
    }
}

impl fmt::Display for Constant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Float(value) => f.write_str(&format_float(*value).ok_or(fmt::Error)?),
            Self::Int(value) => value.fmt(f),
            Self::Bool(value) => value.fmt(f),
        }
    }
}

/// Builds the error of a value of another type.
pub(super) fn type_error(expected: &str, name: &str, value: &impl Field) -> Rejection {
    Rejection {
        code: TYPE,
        headline: format!(
            "Expected {expected} for {name}, found {}",
            show(&value.to_value())
        ),
    }
}

fn check_range<T: Number>(
    name: &str,
    number: T,
    shown: &impl Field,
    range: &Bounds<T>,
) -> Result<(), Rejection> {
    if range.contains(number) {
        return Ok(());
    }
    let shown = show(&shown.to_value());
    Err(Rejection {
        code: RANGE,
        headline: format!("Invalid value {shown} of {name}, range {range}"),
    })
}

/// Checks a `float`. `number` is `None` when `shown`, the value as it is
/// written, is of another type.
pub(super) fn float(
    name: &str,
    number: Option<f32>,
    shown: &impl Field,
    range: &Bounds<f32>,
) -> Result<Constant, Rejection> {
    let number = number.ok_or_else(|| type_error("float", name, shown))?;
    check_range(name, number, shown, range)?;
    Ok(Constant::Float(number))
}

/// Checks an `int`, as [`float`] does.
pub(super) fn int(
    name: &str,
    number: Option<i32>,
    shown: &impl Field,
    range: &Bounds<i32>,
) -> Result<Constant, Rejection> {
    let number = number.ok_or_else(|| type_error("int", name, shown))?;
    check_range(name, number, shown, range)?;
    check_range(name, number, shown, &INTEGERS)?;
    Ok(Constant::Int(number))
}

/// Checks a value for the param `name` of a kind.
pub(super) fn param(
    name: &str,
    kind: &ParamKind,
    value: &ParamValue,
) -> Result<Constant, Rejection> {
    let number = match value {
        ParamValue::Number(number) => Some(number),
        ParamValue::Bool(_) => None,
    };
    match kind {
        ParamKind::Float(param) => {
            let number = number.map(|number| number.get());
            float(name, number, value, &param.bounds())
        }
        ParamKind::Int(param) => {
            let number = number.and_then(|number| number.literal().to_i32());
            int(name, number, value, &param.bounds())
        }
        ParamKind::Bool { .. } => match value {
            ParamValue::Bool(value) => Ok(Constant::Bool(*value)),
            ParamValue::Number(_) => Err(type_error("bool", name, value)),
        },
    }
}
