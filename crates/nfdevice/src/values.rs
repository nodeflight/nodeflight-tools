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

//! Values of the command line.

use nf_core::netlist::{Instruction, Netlist};
use nfcp::param::{Setting, Value};

use crate::show;

/// Reads a value for a parameter, with the syntax of a `var` line and the type
/// and the range of the device. Returns the reason why it is invalid.
pub fn parse(text: &str, setting: Setting) -> Result<Value, String> {
    let kind = match setting {
        Setting::Float { .. } => "float",
        Setting::Bool { .. } => "bool",
        Setting::Int { .. } => "int",
    };
    let invalid = || format!("Invalid {kind} {text}");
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
            show::var_value(value)
        }
        _ => return Err(invalid()),
    };
    let (min, max) = limits(setting);
    let is_inside = match (value, setting) {
        (Value::Float(value), Setting::Float { min, max, .. }) => (min..=max).contains(&value),
        (Value::Int(value), Setting::Int { min, max, .. }) => (min..=max).contains(&value),
        _ => true,
    };
    if is_inside {
        Ok(value)
    } else {
        Err(format!("Invalid value {text}, range {min} to {max}"))
    }
}

/// Returns the range of a parameter; `-` for a limit of its type. A float
/// without a range has infinite limits.
pub fn limits(setting: Setting) -> (String, String) {
    let text = |value: Value, is_limit: bool| {
        if is_limit {
            "-".to_owned()
        } else {
            show::value(value)
        }
    };
    match setting {
        Setting::Float { min, max, .. } => (
            text(Value::Float(min), min <= f32::MIN),
            text(Value::Float(max), max >= f32::MAX),
        ),
        Setting::Int { min, max, .. } => (
            text(Value::Int(min), min == i32::MIN),
            text(Value::Int(max), max == i32::MAX),
        ),
        Setting::Bool { .. } => ("-".to_owned(), "-".to_owned()),
    }
}
