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

//! Labels in commands.

use std::collections::BTreeMap;

use nf_core::model::{Name, Orientation, Point, WireReference};
use serde::{Deserialize, Serialize};

use super::{Setting, json};

/// Label to add.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "NewLabelFields", into = "NewLabelFields")]
pub struct NewLabel {
    /// Graph that takes the label.
    pub graph: String,
    pub name: Name,
    /// `None` for a label that gets its source later.
    pub source: Option<LabelWire>,
    pub at: Point,
    pub orient: Orientation,
    pub doc: Option<String>,
    pub tags: BTreeMap<Name, NewTag>,
}

/// Wire to a label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelWire {
    /// Block output or inport.
    pub from: WireReference,
    /// Bends from the source to the label.
    pub via: Vec<Point>,
}

/// Place of a new tag, which is the key of its map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewTag {
    #[serde(with = "json::one")]
    pub at: Point,
    #[serde(default, skip_serializing_if = "super::is_right", with = "json::one")]
    pub orient: Orientation,
}

/// Label with other properties.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "ChangedLabelFields", into = "ChangedLabelFields")]
pub struct ChangedLabel {
    pub graph: String,
    pub name: Name,
    pub wire: WireChange,
    /// `None` keeps the place.
    pub at: Option<Point>,
    pub orient: Option<Orientation>,
    pub doc: Setting<String>,
}

/// Change of the wire to a label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireChange {
    Keep,
    /// Keeps the source and replaces the bends.
    Route(Vec<Point>),
    /// Leaves the label without a source.
    Clear,
    Replace(LabelWire),
}

/// JSON form of [`NewLabel`].
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NewLabelFields {
    #[serde(rename = "in")]
    graph: String,
    #[serde(with = "json::one")]
    name: Name,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    from: Option<WireReference>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    via: Option<Vec<Point>>,
    #[serde(with = "json::one")]
    at: Point,
    #[serde(default, skip_serializing_if = "super::is_right", with = "json::one")]
    orient: Orientation,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    doc: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "json::map"
    )]
    tag: BTreeMap<Name, NewTag>,
}

const VIA_WITHOUT_FROM: &str = "Unexpected via without from";

impl TryFrom<NewLabelFields> for NewLabel {
    type Error = &'static str;

    fn try_from(fields: NewLabelFields) -> Result<Self, Self::Error> {
        let source = match (fields.from, fields.via) {
            (Some(from), via) => Some(LabelWire {
                from,
                via: via.unwrap_or_default(),
            }),
            (None, Some(_)) => return Err(VIA_WITHOUT_FROM),
            (None, None) => None,
        };
        Ok(Self {
            graph: fields.graph,
            name: fields.name,
            source,
            at: fields.at,
            orient: fields.orient,
            doc: fields.doc,
            tags: fields.tag,
        })
    }
}

impl LabelWire {
    /// Returns the fields `from` and `via`.
    fn fields(self) -> (WireReference, Option<Vec<Point>>) {
        (self.from, (!self.via.is_empty()).then_some(self.via))
    }
}

impl From<NewLabel> for NewLabelFields {
    fn from(label: NewLabel) -> Self {
        let (from, via) = label.source.map(LabelWire::fields).unzip();
        Self {
            graph: label.graph,
            name: label.name,
            from,
            via: via.flatten(),
            at: label.at,
            orient: label.orient,
            doc: label.doc,
            tag: label.tags,
        }
    }
}

/// JSON form of [`ChangedLabel`].
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangedLabelFields {
    #[serde(rename = "in")]
    graph: String,
    #[serde(with = "json::one")]
    name: Name,
    #[serde(
        default,
        skip_serializing_if = "Setting::is_keep",
        with = "json::setting"
    )]
    from: Setting<WireReference>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    via: Option<Vec<Point>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    at: Option<Point>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "json::optional"
    )]
    orient: Option<Orientation>,
    #[serde(
        default,
        skip_serializing_if = "Setting::is_keep",
        with = "json::setting"
    )]
    doc: Setting<String>,
}

impl TryFrom<ChangedLabelFields> for ChangedLabel {
    type Error = &'static str;

    fn try_from(fields: ChangedLabelFields) -> Result<Self, Self::Error> {
        let wire = match (fields.from, fields.via) {
            (Setting::Keep, None) => WireChange::Keep,
            (Setting::Keep, Some(via)) => WireChange::Route(via),
            (Setting::Clear, None) => WireChange::Clear,
            (Setting::Clear, Some(_)) => return Err(VIA_WITHOUT_FROM),
            (Setting::Set(from), via) => WireChange::Replace(LabelWire {
                from,
                via: via.unwrap_or_default(),
            }),
        };
        Ok(Self {
            graph: fields.graph,
            name: fields.name,
            wire,
            at: fields.at,
            orient: fields.orient,
            doc: fields.doc,
        })
    }
}

impl From<ChangedLabel> for ChangedLabelFields {
    fn from(label: ChangedLabel) -> Self {
        let (from, via) = match label.wire {
            WireChange::Keep => (Setting::Keep, None),
            WireChange::Route(via) => (Setting::Keep, Some(via)),
            WireChange::Clear => (Setting::Clear, None),
            WireChange::Replace(wire) => {
                let (from, via) = wire.fields();
                (Setting::Set(from), via)
            }
        };
        Self {
            graph: label.graph,
            name: label.name,
            from,
            via,
            at: label.at,
            orient: label.orient,
            doc: label.doc,
        }
    }
}
