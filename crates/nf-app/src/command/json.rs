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

//! JSON form of the types of `nf-core`.
//!
//! The modules [`one`], [`optional`], [`many`], [`setting`] and [`map`] are for
//! `#[serde(with = "...")]`.

use std::fmt;

use nf_core::Shown;
use nf_core::catalog::DisplayUnit;
use nf_core::compile::WireTarget;
use nf_core::model::{
    ArgumentValue, GraphReference, HierarchicalName, InnerPath, Literal, Name, Orientation, Point,
    QuantityText, Real, Side, Size, WireReference,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{Constant, NewBinding, NewInput, NewOutput, NewTag, ParamType};

/// Type with a JSON form.
pub trait Json: Sized {
    type Raw: Serialize + DeserializeOwned;

    /// Reads the JSON form, or returns the headline of the error.
    fn from_raw(raw: Self::Raw) -> Result<Self, String>;

    fn to_raw(&self) -> Self::Raw;
}

/// Implements [`Json`] for types that are a string.
macro_rules! string {
    ($($type:ty, $kind:literal, $parse:expr;)+) => {
        $(impl Json for $type {
            type Raw = String;

            fn from_raw(raw: String) -> Result<Self, String> {
                let parse: fn(&str) -> Option<Self> = $parse;
                parse(&raw).ok_or_else(|| invalid($kind, &raw))
            }

            fn to_raw(&self) -> String {
                self.to_string()
            }
        })+
    };
}
string! {
    Name, "name", Name::new;
    HierarchicalName, "hierarchical name", HierarchicalName::new;
    InnerPath, "path", InnerPath::new;
    QuantityText, "quantity", QuantityText::new;
    WireReference, "wire reference", wire_reference;
    WireTarget, "reader", wire_target;
    GraphReference, "graph reference", graph_reference;
}

fn invalid(kind: &str, text: &str) -> String {
    let text = if text.is_empty() { "\"\"" } else { text };
    format!("Invalid {kind} {}", Shown(text))
}

pub fn wire_reference(text: &str) -> Option<WireReference> {
    Some(match text.split_once('.') {
        None => WireReference::Inport(Name::new(text)?),
        Some((block, output)) => WireReference::Output {
            block: Name::new(block)?,
            output: Name::new(output)?,
        },
    })
}

/// Reads the name of an outport, or an input as `<block>.<input>`.
pub fn wire_target(text: &str) -> Option<WireTarget> {
    Some(match text.split_once('.') {
        None => WireTarget::Outport(Name::new(text)?),
        Some((block, input)) => WireTarget::Input {
            block: Name::new(block)?,
            input: Name::new(input)?,
        },
    })
}

pub fn graph_reference(text: &str) -> Option<GraphReference> {
    Some(match text.split_once('/') {
        None => GraphReference::Own(Name::new(text)?),
        Some((library, graph)) => GraphReference::Library {
            library: Name::new(library)?,
            graph: Name::new(graph)?,
        },
    })
}

/// Implements [`Json`] for types that are a word of a list.
macro_rules! keyword {
    ($($type:ty, $parse:expr, $words:literal;)+) => {
        $(impl Json for $type {
            type Raw = String;

            fn from_raw(raw: String) -> Result<Self, String> {
                let parse: fn(&str) -> Option<Self> = $parse;
                parse(&raw).ok_or_else(|| {
                    format!("{}, expected {}", invalid("keyword", &raw), $words)
                })
            }

            fn to_raw(&self) -> String {
                self.to_string()
            }
        })+
    };
}
keyword! {
    Side, Side::parse, "left, right, top, bottom";
    Orientation, Orientation::parse, "right, left, up, down";
    ParamType, ParamType::parse, "float, int, bool";
    DisplayUnit, DisplayUnit::parse, "Hz, rpm";
}

impl Json for String {
    type Raw = Self;

    fn from_raw(raw: Self) -> Result<Self, String> {
        Ok(raw)
    }

    fn to_raw(&self) -> Self {
        self.clone()
    }
}

impl Json for Point {
    type Raw = [i32; 2];

    fn from_raw([x, y]: [i32; 2]) -> Result<Self, String> {
        Ok(Self { x, y })
    }

    fn to_raw(&self) -> [i32; 2] {
        [self.x, self.y]
    }
}

impl Json for Size {
    type Raw = [i32; 2];

    fn from_raw([width, height]: [i32; 2]) -> Result<Self, String> {
        let error = || format!("Invalid size {width} {height}, expected at least 1");
        Self::new(width, height).ok_or_else(error)
    }

    fn to_raw(&self) -> [i32; 2] {
        [self.width(), self.height()]
    }
}

/// Number, bool or string of a JSON text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, expecting = "invalid value, expected number, bool or string")]
pub enum Scalar {
    Bool(bool),
    Integer(i64),
    // As binary32, so that the shortest decimal is written.
    Float(f32),
    Text(String),
}

impl fmt::Display for Scalar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool(value) => value.fmt(f),
            Self::Integer(value) => value.fmt(f),
            Self::Float(value) if value.is_infinite() => f.write_str("beyond float"),
            Self::Float(value) => value.fmt(f),
            Self::Text(text) => Shown(text).fmt(f),
        }
    }
}

impl Scalar {
    /// Returns the number. An integer outside the range of `int32_t` becomes
    /// a number with a fraction; `None` for a value that is not finite.
    fn literal(&self) -> Option<Literal> {
        match self {
            Self::Integer(value) => match i32::try_from(*value) {
                Ok(value) => Some(value.into()),
                Err(_) => {
                    // Rounds to binary32 as every number of the formats does.
                    #[allow(clippy::cast_precision_loss)]
                    let value = *value as f32;
                    Real::new(value).map(|real| real.literal().clone())
                }
            },
            Self::Float(value) => Real::new(*value).map(|real| real.literal().clone()),
            Self::Bool(_) | Self::Text(_) => None,
        }
    }
}

impl From<&Literal> for Scalar {
    fn from(literal: &Literal) -> Self {
        match literal.to_i32() {
            Some(value) => Self::Integer(value.into()),
            None => Self::Float(literal.to_f32().unwrap_or_default()),
        }
    }
}

impl Json for Literal {
    type Raw = Scalar;

    fn from_raw(raw: Scalar) -> Result<Self, String> {
        raw.literal().ok_or_else(|| format!("Invalid number {raw}"))
    }

    fn to_raw(&self) -> Scalar {
        self.into()
    }
}

impl Json for Constant {
    type Raw = Scalar;

    fn from_raw(raw: Scalar) -> Result<Self, String> {
        match raw {
            Scalar::Bool(value) => Ok(Self::Bool(value)),
            raw => match raw.literal() {
                Some(number) => Ok(Self::Number(number)),
                None => Err(format!("Invalid number or bool {raw}")),
            },
        }
    }

    fn to_raw(&self) -> Scalar {
        match self {
            Self::Bool(value) => Scalar::Bool(*value),
            Self::Number(number) => number.into(),
        }
    }
}

impl Json for ArgumentValue {
    type Raw = Scalar;

    fn from_raw(raw: Scalar) -> Result<Self, String> {
        match raw {
            Scalar::Text(text) => Ok(Self::Text(text)),
            Scalar::Bool(value) => Ok(Self::Bool(value)),
            raw => Literal::from_raw(raw).map(Self::Number),
        }
    }

    fn to_raw(&self) -> Scalar {
        match self {
            Self::Text(text) => Scalar::Text(text.clone()),
            Self::Bool(value) => Scalar::Bool(*value),
            Self::Number(number) => number.into(),
        }
    }
}

impl<T: Json> Json for Option<T> {
    type Raw = Option<T::Raw>;

    fn from_raw(raw: Self::Raw) -> Result<Self, String> {
        raw.map(T::from_raw).transpose()
    }

    fn to_raw(&self) -> Self::Raw {
        self.as_ref().map(T::to_raw)
    }
}

impl<T: Json> Json for Vec<T> {
    type Raw = Vec<T::Raw>;

    fn from_raw(raw: Self::Raw) -> Result<Self, String> {
        raw.into_iter().map(T::from_raw).collect()
    }

    fn to_raw(&self) -> Self::Raw {
        self.iter().map(T::to_raw).collect()
    }
}

/// Implements [`Json`] for types that derive the traits of serde.
macro_rules! derived {
    ($($type:ty),+) => {
        $(impl Json for $type {
            type Raw = Self;

            fn from_raw(raw: Self) -> Result<Self, String> {
                Ok(raw)
            }

            fn to_raw(&self) -> Self {
                self.clone()
            }
        })+
    };
}
derived!(NewBinding, NewOutput, NewInput, NewTag);

fn read<'de, T: Json, D: Deserializer<'de>>(raw: T::Raw) -> Result<T, D::Error> {
    T::from_raw(raw).map_err(serde::de::Error::custom)
}

/// Value that is there.
pub mod one {
    use super::*;

    pub fn serialize<T: Json, S: Serializer>(value: &T, serializer: S) -> Result<S::Ok, S::Error> {
        value.to_raw().serialize(serializer)
    }

    pub fn deserialize<'de, T: Json, D: Deserializer<'de>>(json: D) -> Result<T, D::Error> {
        read::<T, D>(T::Raw::deserialize(json)?)
    }
}

/// Value that may be left out. `null` is an error.
pub mod optional {
    use super::*;

    pub fn serialize<T: Json, S: Serializer>(
        value: &Option<T>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        value.as_ref().map(Json::to_raw).serialize(serializer)
    }

    pub fn deserialize<'de, T: Json, D: Deserializer<'de>>(json: D) -> Result<Option<T>, D::Error> {
        one::deserialize(json).map(Some)
    }
}

/// List of values.
pub mod many {
    use super::*;

    pub fn serialize<T: Json, S: Serializer>(
        values: &[T],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(values.iter().map(Json::to_raw))
    }

    pub fn deserialize<'de, T: Json, D: Deserializer<'de>>(json: D) -> Result<Vec<T>, D::Error> {
        let raw: Vec<T::Raw> = Vec::deserialize(json)?;
        raw.into_iter().map(read::<T, D>).collect()
    }
}

/// [`Setting`](crate::command::Setting): left out, `null`, or a value.
pub mod setting {
    use super::*;
    use crate::command::Setting;

    pub fn serialize<T: Json, S: Serializer>(
        setting: &Setting<T>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let value = match setting {
            Setting::Set(value) => Some(value.to_raw()),
            Setting::Keep | Setting::Clear => None,
        };
        value.serialize(serializer)
    }

    pub fn deserialize<'de, T: Json, D: Deserializer<'de>>(
        json: D,
    ) -> Result<Setting<T>, D::Error> {
        match Option::<T::Raw>::deserialize(json)? {
            Some(raw) => read::<T, D>(raw).map(Setting::Set),
            None => Ok(Setting::Clear),
        }
    }
}

/// Object whose keys are names. A key that is there twice is an error.
pub mod map {
    use std::collections::BTreeMap;
    use std::marker::PhantomData;

    use serde::de::{Error, MapAccess, Visitor};

    use super::*;

    pub fn serialize<K: AsRef<str>, T: Json, S: Serializer>(
        map: &BTreeMap<K, T>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let entries = map
            .iter()
            .map(|(name, value)| (name.as_ref(), value.to_raw()));
        serializer.collect_map(entries)
    }

    pub fn deserialize<'de, T: Json, D: Deserializer<'de>>(
        json: D,
    ) -> Result<BTreeMap<Name, T>, D::Error> {
        json.deserialize_map(Entries(PhantomData))
    }

    struct Entries<T>(PhantomData<T>);

    impl<'de, T: Json> Visitor<'de> for Entries<T> {
        type Value = BTreeMap<Name, T>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an object")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Self::Value, A::Error> {
            let mut map = BTreeMap::new();
            while let Some(key) = entries.next_key::<String>()? {
                let name = Name::from_raw(key).map_err(Error::custom)?;
                if map.contains_key(&name) {
                    return Err(Error::custom(format!("Duplicate key {name}")));
                }
                let value = T::from_raw(entries.next_value()?).map_err(Error::custom)?;
                map.insert(name, value);
            }
            Ok(map)
        }
    }
}
