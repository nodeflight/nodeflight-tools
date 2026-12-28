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

//! Param to add.

use nf_core::model::{Limits, Literal, Name, NumericParam, ParamKind, QuantityText, Real};
use serde::{Deserialize, Serialize};

use super::{Constant, ParamType, json};

/// Param to add.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Fields", into = "Fields")]
pub struct NewParam {
    /// Graph that takes the param.
    pub graph: String,
    pub name: Name,
    pub kind: ParamKind,
    pub doc: Option<String>,
    /// Place among the params, counted from 0; `None` for the last.
    pub index: Option<usize>,
}

/// JSON form of [`NewParam`].
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    #[serde(rename = "in")]
    graph: String,
    #[serde(with = "json::one")]
    name: Name,
    #[serde(rename = "type", with = "json::one")]
    kind: ParamType,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    quantity: Option<QuantityText>,
    #[serde(with = "json::one")]
    default: Constant,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    min: Option<Literal>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    max: Option<Literal>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    doc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    index: Option<usize>,
}

impl TryFrom<Fields> for NewParam {
    type Error = String;

    fn try_from(fields: Fields) -> Result<Self, String> {
        let kind = match fields.kind {
            ParamType::Float => ParamKind::Float(number(&fields, "float", |literal| {
                literal.to_f32().and_then(Real::new)
            })?),
            ParamType::Int => ParamKind::Int(number(&fields, "int", Literal::to_i32)?),
            ParamType::Bool => {
                let unexpected = [
                    ("quantity", fields.quantity.is_some()),
                    ("min", fields.min.is_some()),
                    ("max", fields.max.is_some()),
                ];
                if let Some((field, _)) = unexpected.iter().find(|(_, is_there)| *is_there) {
                    return Err(format!("Unexpected {field} beside type bool"));
                }
                match fields.default {
                    Constant::Bool(value) => ParamKind::Bool {
                        default: value.into(),
                    },
                    Constant::Number(value) => return Err(mismatch("bool", "default", &value)),
                }
            }
        };
        Ok(Self {
            graph: fields.graph,
            name: fields.name,
            kind,
            doc: fields.doc,
            index: fields.index,
        })
    }
}

fn mismatch(kind: &str, field: &str, value: &dyn std::fmt::Display) -> String {
    format!("Expected {kind} for {field}, found {value}")
}

fn number<T, Q: From<QuantityText>>(
    fields: &Fields,
    kind: &str,
    parse: impl Fn(&Literal) -> Option<T>,
) -> Result<NumericParam<T, Q>, String> {
    let read = |field: &str, literal: &Literal| {
        parse(literal).ok_or_else(|| mismatch(kind, field, literal))
    };
    let Some(quantity) = &fields.quantity else {
        return Err(format!("Missing quantity beside type {kind}"));
    };
    let default = match &fields.default {
        Constant::Number(value) => read("default", value)?,
        Constant::Bool(value) => return Err(mismatch(kind, "default", value)),
    };
    let limits = match (&fields.min, &fields.max) {
        (Some(min), Some(max)) => Some(Limits {
            min: read("min", min)?.into(),
            max: read("max", max)?.into(),
        }),
        (None, None) => None,
        _ => return Err("Expected both min and max".to_owned()),
    };
    Ok(NumericParam {
        quantity: quantity.clone().into(),
        default: default.into(),
        limits,
    })
}

impl From<NewParam> for Fields {
    fn from(param: NewParam) -> Self {
        let real = |value: &Real| value.literal().clone();
        let int = |value: &i32| Literal::from(*value);
        let (kind, quantity, default, limits) = match &param.kind {
            ParamKind::Float(number) => {
                let limits = number.limits.as_ref();
                let limits = limits.map(|l| [real(&l.min.value), real(&l.max.value)]);
                let default = Constant::Number(real(&number.default.value));
                (
                    ParamType::Float,
                    Some(number.quantity.text()),
                    default,
                    limits,
                )
            }
            ParamKind::Int(number) => {
                let limits = number.limits.as_ref();
                let limits = limits.map(|l| [int(&l.min.value), int(&l.max.value)]);
                let default = Constant::Number(int(&number.default.value));
                (ParamType::Int, Some(&number.quantity), default, limits)
            }
            ParamKind::Bool { default } => {
                (ParamType::Bool, None, Constant::Bool(default.value), None)
            }
        };
        let quantity = quantity.map(|quantity| quantity.value.clone());
        let [min, max] = limits.map_or([None, None], |limits| limits.map(Some));
        Self {
            graph: param.graph,
            name: param.name,
            kind,
            quantity,
            default,
            min,
            max,
            doc: param.doc,
            index: param.index,
        }
    }
}
