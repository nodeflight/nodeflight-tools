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

//! Variables, `.nfvars`.

use nf_kdl::Node;

use super::items::named;
use super::{At, HierarchicalName, Items, ParamValue};
use crate::schema::{Build, Model, Schema, View, tables};

/// Values that replace the defaults of params.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variables {
    /// Values, sorted by name.
    pub values: Items<VariableValue>,
}

/// Value of one param.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableValue {
    /// Name of the param in the netlist.
    pub name: At<HierarchicalName>,
    pub value: At<ParamValue>,
}

named!(VariableValue);

impl VariableValue {
    pub(super) fn read(node: &View<'_>) -> Option<Self> {
        Some(Self {
            name: node.argument(0)?,
            value: node.argument(1)?,
        })
    }

    /// Returns the value as a node `node`.
    pub(super) fn write(&self, node: &str) -> Node {
        Node::build(node)
            .argument(&self.name.value)
            .argument(&self.value.value)
    }
}

impl Model for Variables {
    const SCHEMA: &'static Schema = &tables::VARIABLES;

    fn read(file: &View<'_>) -> Option<Self> {
        Some(Self {
            values: Items::new(file.read_all("value", VariableValue::read)?)?,
        })
    }

    fn write(&self) -> Vec<Node> {
        let values = self.values.iter();
        values.map(|value| value.write("value")).collect()
    }
}
