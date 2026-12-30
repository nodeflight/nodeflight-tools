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

//! Values of parameters: syntax, type and range.

use std::fmt;

use nf_core::netlist::{Instruction, Netlist, VarValue};
use nfcp::param::{Setting, Value};

use crate::show;

/// Reason why a text is no value of a parameter. `Display` writes a headline
/// without an error code.
#[derive(Debug, Clone, PartialEq)]
pub enum InvalidValue {
    /// The text is no value of the type of the parameter, such as `float`.
    Syntax { kind: &'static str, text: String },
    /// The value is outside of the range; `None` for the limit of the type.
    Range {
        text: String,
        min: Option<Value>,
        max: Option<Value>,
    },
}

impl fmt::Display for InvalidValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax { kind, text } => write!(f, "Invalid {kind} {text}"),
            Self::Range { text, min, max } => {
                let (min, max) = (show::limit(*min), show::limit(*max));
                write!(f, "Invalid value {text}, range {min} to {max}")
            }
        }
    }
}

impl std::error::Error for InvalidValue {}

/// Returns the word of a `var` line for the type of a parameter.
pub fn kind(setting: Setting) -> &'static str {
    match setting {
        Setting::Float { .. } => "float",
        Setting::Bool { .. } => "bool",
        Setting::Int { .. } => "int",
    }
}

/// Reads a value for a parameter, with the syntax of a `var` line and the type
/// and the range of the device.
pub fn parse(text: &str, setting: Setting) -> Result<Value, InvalidValue> {
    let kind = kind(setting);
    let invalid = || InvalidValue::Syntax {
        kind,
        text: text.to_owned(),
    };
    let netlist = Netlist::parse(format!("var value {kind} {text}"));
    let mut statements = netlist.statements();
    let statement = statements.next().ok_or_else(invalid)?;
    // A quote or a line break would change what the line means.
    let is_word = statement
        .arguments
        .get(2)
        .is_some_and(|word| word.value == text);
    let value = match statement.instruction() {
        Ok(Instruction::Var { value, .. })
            if is_word && statement.arguments.len() == 3 && statements.next().is_none() =>
        {
            of_var(value)
        }
        _ => return Err(invalid()),
    };
    let is_inside = match (value, setting) {
        (Value::Float(value), Setting::Float { min, max, .. }) => (min..=max).contains(&value),
        (Value::Int(value), Setting::Int { min, max, .. }) => (min..=max).contains(&value),
        _ => true,
    };
    if is_inside {
        return Ok(value);
    }
    let (min, max) = limits(setting);
    Err(InvalidValue::Range {
        text: text.to_owned(),
        min,
        max,
    })
}

/// Returns the range of a parameter; `None` for a limit of its type. A float
/// without a range has infinite limits.
pub fn limits(setting: Setting) -> (Option<Value>, Option<Value>) {
    let unless = |is_limit: bool, value: Value| (!is_limit).then_some(value);
    match setting {
        Setting::Float { min, max, .. } => (
            unless(min <= f32::MIN, Value::Float(min)),
            unless(max >= f32::MAX, Value::Float(max)),
        ),
        Setting::Int { min, max, .. } => (
            unless(min == i32::MIN, Value::Int(min)),
            unless(max == i32::MAX, Value::Int(max)),
        ),
        Setting::Bool { .. } => (None, None),
    }
}

/// Returns the value of a `var` line as the device reports it.
pub fn of_var(value: VarValue) -> Value {
    match value {
        VarValue::Float { value, .. } => Value::Float(value),
        VarValue::Int { value, .. } => Value::Int(value),
        VarValue::Bool(value) => Value::Bool(value),
    }
}

/// Returns the value and the range of a `var` line as the device reports them.
pub(crate) fn setting(value: VarValue) -> Setting {
    match value {
        VarValue::Float { value, range } => Setting::Float {
            value,
            min: range.map_or(f32::NEG_INFINITY, |range| range.min),
            max: range.map_or(f32::INFINITY, |range| range.max),
        },
        VarValue::Int { value, range } => Setting::Int {
            value,
            min: range.map_or(i32::MIN, |range| range.min),
            max: range.map_or(i32::MAX, |range| range.max),
        },
        VarValue::Bool(value) => Setting::Bool { value },
    }
}

/// Reports whether a value can take the place of the one of a `var` line: it has the type,
/// is inside the range, and has a spelling in a netlist.
pub(crate) fn is_valid(value: Value, var: VarValue) -> bool {
    match (value, setting(var)) {
        (Value::Float(value), Setting::Float { min, max, .. }) => {
            value.is_finite() && (min..=max).contains(&value)
        }
        // The loader reads the digits before the sign, so the smallest one does not fit.
        (Value::Int(value), Setting::Int { min, max, .. }) => {
            value != i32::MIN && (min..=max).contains(&value)
        }
        (Value::Bool(_), Setting::Bool { .. }) => true,
        _ => false,
    }
}

/// Reports whether two values have the same type and the same bits: 0 and -0
/// differ in the parameter digest.
pub fn is_same(a: Value, b: Value) -> bool {
    match (a, b) {
        (Value::Float(a), Value::Float(b)) => a.to_bits() == b.to_bits(),
        (a, b) => a == b,
    }
}
