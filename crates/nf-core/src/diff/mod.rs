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

//! Semantic difference of two versions of a file.
//!
//! Each comparison is a function of two typed models and returns a list of
//! changes, one enum per format. A version without a file is `None`: every
//! item of the other version is then added or removed. The order of items
//! whose order has no meaning, comments and the spelling of numbers give no
//! change. `Display` writes a change on one line, `<item>: <change>`.
//!
//! ```
//! use nf_core::diff;
//! use nf_core::model::{SourceFile, Variables};
//!
//! let read = |text: &str| {
//!     let file = SourceFile {
//!         name: "variables.nfvars".to_owned(),
//!         bytes: format!("nodeflight-vars version=1\n{text}").into_bytes(),
//!     };
//!     Variables::parse(&file).expect("file is valid")
//! };
//! let (old, new) = (read("value a 1.0; value b 10.0"), read("value b 1e1; value a 2.0"));
//! let changes = diff::variables(&[&old], &[&new]);
//! let lines: Vec<String> = changes.iter().map(ToString::to_string).collect();
//! assert_eq!(lines, ["value a: 1.0 -> 2.0"]);
//! ```

mod file;
mod files;
mod graph;
mod label;
mod layout;
mod netlist;
mod rename;
mod show;

use std::collections::BTreeMap;

pub use file::{FileDiff, file};
pub use files::{
    GraphEntryChange, HardwareChange, LibraryChange, LibraryEntryChange, ManifestChange,
    PeripheralChange, ProjectChange, StageChange, VariableChange, hardware, library, manifest,
    project, variables,
};
pub use graph::{
    BlockChange, GraphChange, GraphDiff, InportChange, OutportChange, ParamChange, Range,
    ScheduleChange, graph,
};
pub use label::{GraphVersion, LabelChange};
pub use layout::{LayoutChange, Placed};
pub use netlist::{LineChange, netlist};

use crate::model::{ArgumentValue, Literal, Named, ParamValue};

/// Values of the old and the new version.
pub type Versions<T> = [T; 2];

/// Change of an item that a version may lack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit<T> {
    Added(T),
    Removed(T),
    Changed { old: T, new: T },
}

/// Two versions that differ of a value that both files have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pair<T> {
    pub old: T,
    pub new: T,
}

/// Change of a content that is not part of the report, such as a
/// documentation text or a digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentEdit {
    Added,
    Removed,
    Changed,
}

/// Value of an argument, a param or a variable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Constant<'a> {
    Text(&'a str),
    Number(Literal),
    Bool(bool),
}

impl<T> Edit<T> {
    /// Joins the versions of an item; `None` when neither has it.
    fn join(old: Option<T>, new: Option<T>) -> Option<Self> {
        Some(match (old, new) {
            (Some(old), Some(new)) => Self::Changed { old, new },
            (Some(old), None) => Self::Removed(old),
            (None, Some(new)) => Self::Added(new),
            (None, None) => return None,
        })
    }

    /// Compares the versions of an item; `None` when `is_same` holds for them
    /// or neither has it.
    fn between(
        old: Option<T>,
        new: Option<T>,
        is_same: impl FnOnce(&T, &T) -> bool,
    ) -> Option<Self> {
        Self::join(old, new)?.differing(is_same)
    }

    /// Returns the edit; `None` when `is_same` holds for two versions.
    fn differing(self, is_same: impl FnOnce(&T, &T) -> bool) -> Option<Self> {
        match &self {
            Self::Changed { old, new } if is_same(old, new) => None,
            _ => Some(self),
        }
    }

    fn map<U>(self, mut map: impl FnMut(T) -> U) -> Edit<U> {
        match self {
            Self::Added(new) => Edit::Added(map(new)),
            Self::Removed(old) => Edit::Removed(map(old)),
            Self::Changed { old, new } => Edit::Changed {
                old: map(old),
                new: map(new),
            },
        }
    }

    /// Compares the versions of an item by equality.
    fn of(old: Option<T>, new: Option<T>) -> Option<Self>
    where
        T: PartialEq,
    {
        Self::between(old, new, T::eq)
    }
}

impl<T: PartialEq> Pair<T> {
    /// Pairs two versions; `None` when they are equal.
    fn of(old: T, new: T) -> Option<Self> {
        (old != new).then_some(Self { old, new })
    }
}

impl ContentEdit {
    fn of<T: PartialEq>(old: Option<T>, new: Option<T>) -> Option<Self> {
        Edit::of(old, new).map(|edit| match edit {
            Edit::Added(_) => Self::Added,
            Edit::Removed(_) => Self::Removed,
            Edit::Changed { .. } => Self::Changed,
        })
    }
}

impl<'a> From<&'a ArgumentValue> for Constant<'a> {
    fn from(value: &'a ArgumentValue) -> Self {
        match value {
            ArgumentValue::Text(text) => Self::Text(text),
            ArgumentValue::Number(number) => Self::Number(number.clone()),
            ArgumentValue::Bool(value) => Self::Bool(*value),
        }
    }
}

impl From<&ParamValue> for Constant<'_> {
    fn from(value: &ParamValue) -> Self {
        match value {
            ParamValue::Number(number) => Self::Number(number.literal().clone()),
            ParamValue::Bool(value) => Self::Bool(*value),
        }
    }
}

impl Constant<'_> {
    /// Returns whether both mean the same value, whatever the type of the
    /// item is: `10` and `10.0` do. Integers compare as integers, since
    /// different ones may round to one binary32 value.
    fn is_same(&self, other: &Self) -> bool {
        let (Self::Number(a), Self::Number(b)) = (self, other) else {
            return self == other;
        };
        match (a.to_i32(), b.to_i32()) {
            (Some(a), Some(b)) => a == b,
            _ => self.is_same_float(other),
        }
    }

    /// Returns whether both are the same value of an item of type `float`.
    fn is_same_float(&self, other: &Self) -> bool {
        let (Self::Number(a), Self::Number(b)) = (self, other) else {
            return self == other;
        };
        match (a.to_f32(), b.to_f32()) {
            // The bits differ for 0.0 and -0.0, and so do the netlists.
            (Some(a), Some(b)) => a.to_bits() == b.to_bits(),
            _ => a == b,
        }
    }
}

/// Returns the items of both versions, sorted by name. An item of both is
/// `Changed`, whether its versions differ or not.
fn by_name<'a, T: Named>(
    old: impl IntoIterator<Item = &'a T>,
    new: impl IntoIterator<Item = &'a T>,
) -> Vec<(&'a str, Edit<&'a T>)> {
    let mut items: BTreeMap<&str, (Option<&T>, Option<&T>)> = BTreeMap::new();
    for item in old {
        items.entry(item.name()).or_default().0 = Some(item);
    }
    for item in new {
        items.entry(item.name()).or_default().1 = Some(item);
    }
    let items = items.into_iter();
    items
        .filter_map(|(name, (old, new))| Some((name, Edit::join(old, new)?)))
        .collect()
}
