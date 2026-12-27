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

//! Canonical form of the formats with a table.

use nf_kdl::{Form, Node, NodeForm, Order, PropertyForm, Slot, Spanned, TextForm, Value, Word};

use super::{Arguments, Presence, Properties, PropertyRule, Schema, Type, find};

// The printer asks for the nodes of checked files, which all have a row. The
// other results keep the form total.
impl Form for Schema {
    fn group(&self, node: &Node) -> usize {
        find(self.nodes, node).map_or(0, |(_, rule)| rule.group)
    }

    fn node(&self, parents: &[&Node], node: &Node) -> NodeForm {
        // The format node has no row, and comes first.
        let Some((index, rule)) = self.row(parents, node) else {
            return NodeForm {
                row: 0,
                order: Order::File,
                arguments: Order::File,
                is_omitted: false,
            };
        };
        let is_default = |(key, value): (&Spanned<Word>, &Spanned<Value>)| {
            let place = self.property(parents, node, key.value.as_str(), &value.value);
            place == PropertyForm::Omitted
        };
        NodeForm {
            row: index + 1,
            order: rule.order,
            arguments: match rule.arguments {
                Arguments::Fixed(_) => Order::File,
                Arguments::List { order, .. } => order,
            },
            is_omitted: rule.is_omittable && node.props().all(is_default),
        }
    }

    fn property(&self, parents: &[&Node], node: &Node, key: &str, value: &Value) -> PropertyForm {
        let Some((_, rule)) = self.row(parents, node) else {
            return PropertyForm::Row(0);
        };
        let text = value.as_text();
        let is_text = |other: &str| text.as_deref() == Some(other);
        let rules = rule.properties.rules(node).unwrap_or_default();
        if let Some(index) = rules.iter().position(|rule| rule.key == key) {
            return match rules[index].presence {
                Presence::Default(default) if default.is(value) => PropertyForm::Omitted,
                _ => PropertyForm::Row(index),
            };
        }
        match rule.properties {
            Properties::Open { omitted, .. } if omitted.iter().any(|word| is_text(word)) => {
                PropertyForm::Omitted
            }
            _ => PropertyForm::Row(rules.len()),
        }
    }

    fn text(&self, parents: &[&Node], node: &Node, slot: Slot<'_>, content: &str) -> TextForm {
        let kind = self.row(parents, node).and_then(|(_, rule)| match slot {
            Slot::Argument(index) => match rule.arguments {
                Arguments::Fixed(types) => types.get(index).copied(),
                Arguments::List { kind, .. } => Some(kind),
            },
            Slot::Property(key) => rule.properties.kind(node, key),
        });
        kind.unwrap_or(Type::Text).text_form(content)
    }
}

impl Properties {
    /// Returns the type of the property `key`.
    fn kind(&self, node: &Node, key: &str) -> Option<Type> {
        let rules: &[PropertyRule] = self.rules(node)?;
        let fixed = rules.iter().find(|rule| rule.key == key);
        fixed.map(|rule| rule.kind).or(match self {
            Self::Open { others, .. } => Some(*others),
            Self::Fixed(_) | Self::ByKeyword { .. } => None,
        })
    }
}
