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

//! Class `PARAM`: the `var` parameters of the loaded configuration (section 7.6
//! of the specification).

use std::fmt;

use crate::error::DecodeError;
use crate::fields::Fields;
use crate::identity::Digest;
use crate::operation::{Operation, ReplyError, after_status};
use crate::packet::Class;

/// Type of a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueType {
    Float,
    Bool,
    Int,
}

impl ValueType {
    pub(crate) fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Float),
            2 => Some(Self::Bool),
            3 => Some(Self::Int),
            _ => None,
        }
    }

    fn code(self) -> u8 {
        match self {
            Self::Float => 1,
            Self::Bool => 2,
            Self::Int => 3,
        }
    }

    pub(crate) fn decode(fields: &mut Fields<'_>) -> Result<Self, DecodeError> {
        let code = fields.u8()?;
        Self::from_code(code).ok_or(DecodeError::unknown_value_type(code))
    }
}

/// Value with its type.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Float(f32),
    Bool(bool),
    Int(i32),
}

impl Value {
    /// Returns the type of the value.
    pub fn value_type(self) -> ValueType {
        match self {
            Self::Float(_) => ValueType::Float,
            Self::Bool(_) => ValueType::Bool,
            Self::Int(_) => ValueType::Int,
        }
    }

    fn encode(self) -> [u8; 4] {
        match self {
            Self::Float(value) => value.to_be_bytes(),
            Self::Bool(value) => u32::from(value).to_be_bytes(),
            Self::Int(value) => value.to_be_bytes(),
        }
    }

    fn decode(fields: &mut Fields<'_>) -> Result<Self, DecodeError> {
        let value_type = ValueType::decode(fields)?;
        Self::decode_as(value_type, fields)
    }

    /// Decodes a `value` field, whose type another packet gave.
    pub(crate) fn decode_as(
        value_type: ValueType,
        fields: &mut Fields<'_>,
    ) -> Result<Self, DecodeError> {
        Ok(match value_type {
            ValueType::Float => Self::Float(float(fields)?),
            ValueType::Bool => Self::Bool(boolean(fields)?),
            ValueType::Int => Self::Int(int(fields)?),
        })
    }
}

fn float(fields: &mut Fields<'_>) -> Result<f32, DecodeError> {
    fields.array().map(f32::from_be_bytes)
}

fn int(fields: &mut Fields<'_>) -> Result<i32, DecodeError> {
    fields.array().map(i32::from_be_bytes)
}

fn boolean(fields: &mut Fields<'_>) -> Result<bool, DecodeError> {
    match fields.u32()? {
        0 => Ok(false),
        1 => Ok(true),
        value => Err(DecodeError::UnknownValue {
            field: "bool value",
            value,
        }),
    }
}

/// Name of a parameter: 1 to 64 bytes of printable ASCII without spaces.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ParameterName(String);

/// Text that is no [`ParameterName`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidParameterName;

impl fmt::Display for InvalidParameterName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[parameter error]: Invalid parameter name, expected 1 to 64 printable ASCII characters")
    }
}

impl std::error::Error for InvalidParameterName {}

impl ParameterName {
    /// Checks and creates a name.
    pub fn new(name: impl Into<String>) -> Result<Self, InvalidParameterName> {
        let name = name.into();
        let valid = (1..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_graphic());
        valid.then_some(Self(name)).ok_or(InvalidParameterName)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ParameterName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Current value of a parameter and its range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Setting {
    Float { value: f32, min: f32, max: f32 },
    Bool { value: bool },
    Int { value: i32, min: i32, max: i32 },
}

impl Setting {
    /// Returns the current value.
    pub fn value(self) -> Value {
        match self {
            Self::Float { value, .. } => Value::Float(value),
            Self::Bool { value } => Value::Bool(value),
            Self::Int { value, .. } => Value::Int(value),
        }
    }
}

/// Parameter of the loaded configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    pub name: ParameterName,
    pub setting: Setting,
}

/// Requests the number of parameters and their digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetDigest;

/// Reply to [`GetDigest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    /// Number of parameters.
    pub count: u16,
    /// Number of accepted writes since the start of the device.
    pub changes: u32,
    /// Digest of the names, types and values.
    pub digest: Digest,
}

impl Operation for GetDigest {
    type Reply = Summary;
    const CLASS: Class = Class::PARAM;
    const OP: u8 = 0;
    const NAME: &'static str = "PARAM GET_DIGEST";

    fn encode_payload(&self, _payload: &mut Vec<u8>) {}

    fn decode_reply(&self, payload: &[u8]) -> Result<Summary, ReplyError> {
        let mut fields = after_status(payload)?;
        let summary = Summary {
            count: fields.u16()?,
            changes: fields.u32()?,
            digest: Digest(fields.array()?),
        };
        fields.end()?;
        Ok(summary)
    }
}

/// Requests a parameter by number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct List {
    pub index: u16,
}

impl Operation for List {
    type Reply = Parameter;
    const CLASS: Class = Class::PARAM;
    const OP: u8 = 1;
    const NAME: &'static str = "PARAM LIST";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.extend(self.index.to_be_bytes());
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<Parameter, ReplyError> {
        let mut fields = after_status(payload)?;
        let setting = match ValueType::decode(&mut fields)? {
            ValueType::Float => Setting::Float {
                value: float(&mut fields)?,
                min: float(&mut fields)?,
                max: float(&mut fields)?,
            },
            ValueType::Bool => {
                let value = boolean(&mut fields)?;
                // The range of a bool is fixed.
                fields.array::<8>()?;
                Setting::Bool { value }
            }
            ValueType::Int => Setting::Int {
                value: int(&mut fields)?,
                min: int(&mut fields)?,
                max: int(&mut fields)?,
            },
        };
        let name = ParameterName::new(fields.name()?).map_err(|_| DecodeError::InvalidText)?;
        Ok(Parameter { name, setting })
    }
}

fn decode_value(payload: &[u8]) -> Result<Value, ReplyError> {
    let mut fields = after_status(payload)?;
    let value = Value::decode(&mut fields)?;
    fields.end()?;
    Ok(value)
}

/// Requests the value of a parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Get<'a> {
    pub name: &'a ParameterName,
}

impl Operation for Get<'_> {
    type Reply = Value;
    const CLASS: Class = Class::PARAM;
    const OP: u8 = 2;
    const NAME: &'static str = "PARAM GET";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.extend(self.name.0.as_bytes());
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<Value, ReplyError> {
        decode_value(payload)
    }
}

/// Writes the value of a parameter. The reply is the value after the write.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Set<'a> {
    pub name: &'a ParameterName,
    pub value: Value,
}

impl Operation for Set<'_> {
    type Reply = Value;
    const CLASS: Class = Class::PARAM;
    const OP: u8 = 3;
    const NAME: &'static str = "PARAM SET";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.push(self.value.value_type().code());
        payload.extend(self.value.encode());
        payload.extend(self.name.0.as_bytes());
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<Value, ReplyError> {
        decode_value(payload)
    }
}
