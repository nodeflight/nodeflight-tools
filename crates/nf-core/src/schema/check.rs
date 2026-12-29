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

//! Checks the nodes of a file against the table of its format.

use std::collections::BTreeSet;

use nf_kdl::{Node, Shown, Spanned, Value};

use super::field::Field;
use super::types::{QuantityText, Real};
use super::{
    ANGULAR_VELOCITY, Arguments, Constraint, DisplayUnit, NodeRule, Presence, Properties,
    PropertyRule, Schema, Type,
};
use crate::reader::{Reader, SCHEMA, property, show};

impl Schema {
    /// Checks the nodes after the format node `header`.
    pub(super) fn check(&self, reader: &mut Reader<'_>, header: &Node, nodes: &[Node]) {
        let is_header = |node: &&Node| node.name().value.as_str() == self.format.node();
        for node in nodes.iter().filter(is_header) {
            reader.duplicate_node(node);
        }
        let others = nodes.iter().filter(|node| !is_header(node));
        check_nodes(reader, header, others, self.nodes);
    }
}

/// Checks the nodes of one parent.
fn check_nodes<'n>(
    reader: &mut Reader<'_>,
    parent: &Node,
    nodes: impl Iterator<Item = &'n Node>,
    rules: &'static [NodeRule],
) {
    let mut counts = vec![0; rules.len()];
    let mut names = BTreeSet::new();
    for node in nodes {
        let Some((index, rule)) = super::find(rules, node) else {
            reader.unknown_node(node);
            continue;
        };
        counts[index] += 1;
        if counts[index] > 1 && !rule.is_repeated {
            reader.duplicate_node(node);
        }
        check_node(reader, node, rule);
        if rule.is_unique
            && let Some(name) = first_text(node, rule)
            && !names.insert((rule.name, name.clone()))
        {
            reader.duplicate(node.name().span, rule.name, &name);
        }
    }
    for (rule, count) in rules.iter().zip(counts) {
        if count < rule.min {
            reader.missing_node(parent, rule.name);
        }
    }
}

/// Returns the first argument, when it is a valid string.
fn first_text(node: &Node, rule: &NodeRule) -> Option<String> {
    let value = &node.args().next()?.value;
    let kind = match rule.arguments {
        Arguments::Fixed(types) => *types.first()?,
        Arguments::List { kind, .. } => kind,
    };
    let text = value.as_text().filter(|_| kind.accepts(value));
    text.map(|text| text.into_owned())
}

fn check_node(reader: &mut Reader<'_>, node: &Node, rule: &'static NodeRule) {
    match rule.arguments {
        Arguments::Fixed(types) => {
            let count = node.args().count();
            if count == types.len() {
                for (value, kind) in node.args().zip(types) {
                    check_value(reader, *kind, value, rule.name);
                }
            } else {
                reader.argument_count(node, types.len(), count);
            }
        }
        Arguments::List { kind, .. } => {
            for value in reader.argument_list(node) {
                check_value(reader, kind, value, rule.name);
            }
        }
    }
    let errors = reader.error_count();
    check_properties(reader, node, &rule.properties);
    // A misspelled property is one mistake.
    if reader.error_count() == errors {
        for constraint in rule.constraints {
            if !check_constraint(reader, node, constraint) {
                break;
            }
        }
    }
    let errors = reader.error_count();
    check_nodes(reader, node, node.children().iter(), rule.children);
    // A misspelled child is one mistake as well.
    if reader.error_count() == errors {
        for constraint in rule.constraints {
            check_alternatives(reader, node, constraint);
        }
    }
}

fn check_value(reader: &mut Reader<'_>, kind: Type, value: &Spanned<Value>, item: &str) {
    if !kind.accepts(&value.value) {
        match kind.words() {
            Some(words) => reader.invalid_keyword(value, &words),
            None => reader.invalid(kind.name(), value),
        }
        return;
    }
    match kind {
        Type::IntWithin(min, max) => {
            reader.integer_within(item, value, min.into(), max.into());
        }
        Type::FloatWithin(min, max) => {
            let number = Real::from_value(&value.value).map(|number| number.exact());
            if number.is_some_and(|number| !(min..=max).contains(&number)) {
                reader.outside(item, value, &format!("{min} to {max}"));
            }
        }
        _ => {}
    }
}

fn check_properties(reader: &mut Reader<'_>, node: &Node, properties: &Properties) {
    let Some(rules) = properties.rules(node) else {
        if let Properties::ByKeyword { key, tables, .. } = properties {
            check_selector(reader, node, key, tables);
        }
        return;
    };
    for rule in rules {
        match property(node, rule.key) {
            Some(value) => check_value(reader, rule.kind, &value, rule.key),
            None if rule.presence == Presence::Required => reader.missing_property(node, rule.key),
            None => {}
        }
    }
    for (key, _) in node.props() {
        let text = key.value.as_str();
        if rules.iter().any(|rule| rule.key == text) {
            continue;
        }
        match properties {
            Properties::Open { others, .. } => {
                if let Some(value) = property(node, text) {
                    check_value(reader, *others, &value, text);
                }
            }
            Properties::ByKeyword {
                key: selector,
                item,
                tables,
            } if is_in_any(tables, text) => {
                let show_of = |value: Option<&Spanned<Value>>| {
                    value.map_or(String::new(), |value| show(&value.value))
                };
                let word = show_of(node.prop(selector));
                let name = show_of(node.args().next());
                let headline = format!("Unexpected {} on {word} {item} {name}", Shown(text));
                reader.error(key.span, SCHEMA, headline);
            }
            _ => reader.unknown_property(key),
        }
    }
}

/// Reports what is wrong with the property that selects the table, and the
/// properties that no table has.
fn check_selector(
    reader: &mut Reader<'_>,
    node: &Node,
    selector: &str,
    tables: &[(&str, &[PropertyRule])],
) {
    match property(node, selector) {
        Some(value) => {
            let words: Vec<_> = tables.iter().map(|(word, _)| *word).collect();
            reader.invalid_keyword(&value, &words);
        }
        None => reader.missing_property(node, selector),
    }
    for (key, _) in node.props() {
        if !is_in_any(tables, key.value.as_str()) {
            reader.unknown_property(key);
        }
    }
}

fn is_in_any(tables: &[(&str, &[PropertyRule])], key: &str) -> bool {
    let mut rules = tables.iter().flat_map(|(_, rules)| rules.iter());
    rules.any(|rule| rule.key == key)
}

/// Checks a condition on the names of the children.
fn check_alternatives(reader: &mut Reader<'_>, node: &Node, constraint: &Constraint) {
    let count = |names: &[&str]| {
        let has = |name: &&&str| {
            let mut children = node.children().iter();
            children.any(|child| child.name().value.as_str() == **name)
        };
        names.iter().filter(has).count()
    };
    let headline = match constraint {
        Constraint::OneChild(names) if count(names) != 1 => {
            format!("Expected one of {}", names.join(", "))
        }
        Constraint::AnyChild(names) if count(names) == 0 => {
            format!("Expected at least one of {}", names.join(", "))
        }
        _ => return,
    };
    reader.node_error(node, SCHEMA, headline);
}

/// Checks a condition. Returns whether it holds.
fn check_constraint(reader: &mut Reader<'_>, node: &Node, constraint: &Constraint) -> bool {
    let has = |key: &str| node.prop(key).is_some();
    let unexpected = |item: &str| {
        let name = node.args().next();
        let name = name.map_or(String::new(), |name| show(&name.value));
        format!("Unexpected {item} on {} {name}", node.name().value.as_str())
    };
    match constraint {
        Constraint::OneOf(keys) => {
            let holds = keys.iter().filter(|key| has(key)).count() == 1;
            if !holds {
                let headline = format!("Expected one of {}", keys.join(", "));
                reader.node_error(node, SCHEMA, headline);
            }
            holds
        }
        Constraint::AtMostOneOf(keys) => {
            let holds = keys.iter().filter(|key| has(key)).count() <= 1;
            if !holds {
                let headline = format!("Expected at most one of {}", keys.join(", "));
                reader.node_error(node, SCHEMA, headline);
            }
            holds
        }
        Constraint::AnyOf(keys) => {
            let holds = keys.iter().any(|key| has(key));
            if !holds {
                let headline = format!("Expected at least one of {}", keys.join(", "));
                reader.node_error(node, SCHEMA, headline);
            }
            holds
        }
        // Conditions on children alone come after the children.
        Constraint::OneChild(_) | Constraint::AnyChild(_) => true,
        Constraint::AnyOfOrChild(keys, child) => {
            // Any child counts: a misspelled one is a mistake of its own.
            let holds = keys.iter().any(|key| has(key)) || !node.children().is_empty();
            if !holds {
                let keys = keys.join(", ");
                let headline = format!("Expected at least one of {keys}, {child}");
                reader.node_error(node, SCHEMA, headline);
            }
            holds
        }
        Constraint::Both(first, second) => {
            let holds = has(first) == has(second);
            if !holds {
                let headline = format!("Expected both {first} and {second}");
                reader.node_error(node, SCHEMA, headline);
            }
            holds
        }
        Constraint::ChildNeeds { child, property } => {
            let mut children = node.children().iter();
            let found = children.find(|node| node.name().value.as_str() == *child);
            let Some(found) = found.filter(|_| !has(property)) else {
                return true;
            };
            reader.node_error(found, SCHEMA, unexpected(child));
            false
        }
        Constraint::PropertyNeeds(key, needed) => {
            let mut keys = node.props().map(|(key, _)| key);
            let found = keys.find(|word| word.value.as_str() == *key);
            let Some(found) = found.filter(|_| !has(needed)) else {
                return true;
            };
            reader.error(found.span, SCHEMA, unexpected(key));
            false
        }
        Constraint::UnitFits => {
            let mut keys = node.props().map(|(key, _)| key);
            let found = keys.find(|word| word.value.as_str() == "unit");
            let quantity = node.prop("quantity").map(|value| &value.value);
            let quantity = quantity.and_then(QuantityText::from_value);
            let (Some(found), Some(quantity)) = (found, quantity) else {
                return true;
            };
            let holds = DisplayUnit::fits(&quantity.quantity());
            if !holds {
                let unexpected = unexpected(&format!("unit beside quantity {quantity}"));
                let headline = format!("{unexpected}, expected {ANGULAR_VELOCITY}");
                reader.error(found.span, SCHEMA, headline);
            }
            holds
        }
    }
}
