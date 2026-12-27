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

//! Conversion of the types to and from KDL values.

use nf_kdl::{Text, Value};

use super::types::{
    ArgumentValue, Digits, GraphReference, Literal, ParamValue, Real, Release, Requirement,
    WireReference,
};
use crate::digest::Digest;
use crate::netlist::Version;

/// Value of a type in the table of types.
pub(crate) trait Field: Sized {
    /// Reads a value; `None` when it is not of the type.
    fn from_value(value: &Value) -> Option<Self>;

    /// Returns the value for a file. Its spelling is any valid one: the
    /// canonical form sets it.
    fn to_value(&self) -> Value;
}

/// Type whose values are words of a list.
pub(crate) trait Keyword: Copy + PartialEq + 'static {
    const TABLE: &'static [(&'static str, Self)];

    fn word(self) -> &'static str {
        let mut entries = Self::TABLE.iter();
        entries
            .find(|(_, value)| *value == self)
            .map_or("", |(word, _)| word)
    }
}

impl<K: Keyword> Field for K {
    fn from_value(value: &Value) -> Option<Self> {
        let text = value.as_text()?;
        let mut entries = K::TABLE.iter();
        entries
            .find(|(word, _)| *word == text)
            .map(|(_, value)| *value)
    }

    fn to_value(&self) -> Value {
        Value::Text(Text::bare(self.word()))
    }
}

/// Digest with the prefix `sha256:`.
pub(crate) struct Tagged(pub(crate) Digest);

const DIGEST_PREFIX: &str = "sha256:";

/// Implements [`Field`] for a type that `$parse` reads from a string and
/// `Display` writes.
macro_rules! parsed_field {
    ($type:ty, $parse:expr) => {
        impl Field for $type {
            fn from_value(value: &Value) -> Option<Self> {
                let parse: fn(&str) -> Option<Self> = $parse;
                parse(&value.as_text()?)
            }

            fn to_value(&self) -> Value {
                Value::Text(Text::quoted(&self.to_string()))
            }
        }
    };
}

parsed_field!(GraphReference, Self::parse);
parsed_field!(WireReference, Self::parse);
parsed_field!(Release, Self::parse);
parsed_field!(Requirement, Self::parse);
parsed_field!(Digest, Self::parse);
parsed_field!(String, |text| Some(text.to_owned()));
// `Version::parse` accepts leading zeros, which the project formats do not.
parsed_field!(Version, |text| Self::parse(text)
    .filter(|version| version.to_string() == text));

impl Field for Tagged {
    fn from_value(value: &Value) -> Option<Self> {
        let text = value.as_text()?;
        Digest::parse(text.strip_prefix(DIGEST_PREFIX)?).map(Self)
    }

    fn to_value(&self) -> Value {
        Value::Text(Text::quoted(&format!("{DIGEST_PREFIX}{}", self.0)))
    }
}

impl Field for i32 {
    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::Integer(integer) => integer.to_i64()?.try_into().ok(),
            _ => None,
        }
    }

    fn to_value(&self) -> Value {
        Value::Integer(i64::from(*self).into())
    }
}

impl Field for u8 {
    fn from_value(value: &Value) -> Option<Self> {
        i32::from_value(value)?.try_into().ok()
    }

    fn to_value(&self) -> Value {
        i32::from(*self).to_value()
    }
}

impl Field for u32 {
    fn from_value(value: &Value) -> Option<Self> {
        i32::from_value(value)?.try_into().ok()
    }

    fn to_value(&self) -> Value {
        Value::Integer(i64::from(*self).into())
    }
}

impl Field for bool {
    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::Bool(value) => Some(*value),
            _ => None,
        }
    }

    fn to_value(&self) -> Value {
        Value::Bool(*self)
    }
}

impl Field for Literal {
    fn from_value(value: &Value) -> Option<Self> {
        Some(Self(match value {
            Value::Integer(integer) => Digits::Integer(integer.canonical()),
            Value::Float(float) => Digits::Float(float.canonical()),
            Value::Text(_) | Value::Bool(_) => return None,
        }))
    }

    fn to_value(&self) -> Value {
        match &self.0 {
            Digits::Integer(integer) => Value::Integer(integer.clone()),
            Digits::Float(float) => Value::Float(float.clone()),
        }
    }
}

impl Field for Real {
    fn from_value(value: &Value) -> Option<Self> {
        let literal = Literal::from_value(value)?;
        literal.to_f32().is_some().then_some(Self(literal))
    }

    fn to_value(&self) -> Value {
        self.0.to_value()
    }
}

impl Field for ParamValue {
    fn from_value(value: &Value) -> Option<Self> {
        let number = Real::from_value(value).map(Self::Number);
        number.or_else(|| bool::from_value(value).map(Self::Bool))
    }

    fn to_value(&self) -> Value {
        match self {
            Self::Number(number) => number.to_value(),
            Self::Bool(value) => value.to_value(),
        }
    }
}

impl Field for ArgumentValue {
    fn from_value(value: &Value) -> Option<Self> {
        Some(match value {
            Value::Text(text) => Self::Text(text.content().into_owned()),
            Value::Bool(value) => Self::Bool(*value),
            Value::Integer(_) | Value::Float(_) => Self::Number(Literal::from_value(value)?),
        })
    }

    fn to_value(&self) -> Value {
        match self {
            Self::Text(text) => text.to_value(),
            Self::Number(number) => number.to_value(),
            Self::Bool(value) => value.to_value(),
        }
    }
}
