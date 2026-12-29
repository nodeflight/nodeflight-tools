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

//! Vocabulary of the project formats: the nodes, properties and words that a
//! place of a file can have, for tools that suggest text.

use super::{Arguments, Constraint, NodeRule, Presence, Properties, PropertyRule, Schema, Type};
use crate::catalog::{DisplayUnit, Quantity};
use crate::format::Format;

/// Node that a parent can have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeEntry {
    pub name: &'static str,
    /// Whether the parent can have more than one.
    pub is_repeated: bool,
    /// Types of the arguments. A node with a list of arguments has the type of
    /// all of them.
    pub arguments: Vec<ValueEntry>,
    pub takes_list: bool,
}

/// Property that a node can have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertyEntry {
    pub key: &'static str,
    pub is_required: bool,
    pub value: ValueEntry,
}

/// Type of a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueEntry {
    /// Name of the type in messages.
    pub kind: &'static str,
    /// Words of a keyword; empty for every other type.
    pub words: Vec<&'static str>,
    /// Whether the canonical form quotes every string of the type.
    pub is_quoted: bool,
}

/// Returns the nodes that the innermost of `parents`, or the file without any,
/// can have, in canonical order. `parents` holds the names of the nodes around
/// the place, outermost first.
///
/// Empty for an unknown parent and for the formats that `nodeflight-fw`
/// defines.
pub fn nodes(format: Format, parents: &[&str]) -> Vec<NodeEntry> {
    let mut entries: Vec<NodeEntry> = Vec::new();
    for rule in children(format, parents).unwrap_or_default() {
        if entries.iter().any(|entry| entry.name == rule.name) {
            continue;
        }
        let (types, takes_list) = match rule.arguments {
            Arguments::Fixed(types) => (types.to_vec(), false),
            Arguments::List { kind, .. } => (vec![kind], true),
        };
        entries.push(NodeEntry {
            name: rule.name,
            is_repeated: rule.is_repeated,
            arguments: types.into_iter().map(ValueEntry::of).collect(),
            takes_list,
        });
    }
    entries
}

/// Returns the names of the children of which the innermost of `parents` has
/// exactly one, `step` or `sine` in a `stimulus` for example. Empty for a parent
/// without such children.
pub fn alternatives(format: Format, parents: &[&str]) -> &'static [&'static str] {
    let Some((name, outer)) = parents.split_last() else {
        return &[];
    };
    let mut constraints = children(format, outer)
        .unwrap_or_default()
        .iter()
        .filter(|rule| rule.name == *name)
        .flat_map(|rule| rule.constraints);
    let names = constraints.find_map(|constraint| match constraint {
        Constraint::OneChild(names) => Some(*names),
        _ => None,
    });
    names.unwrap_or_default()
}

/// Returns whether the innermost of `parents` can have a child `child`, by the
/// properties that it has: `via` needs `from`, for example.
pub fn takes_child(
    format: Format,
    parents: &[&str],
    child: &str,
    has: impl Fn(&str) -> bool,
) -> bool {
    let Some((name, outer)) = parents.split_last() else {
        return true;
    };
    let rules = children(format, outer).unwrap_or_default().iter();
    let mut constraints = rules
        .filter(|rule| rule.name == *name)
        .flat_map(|rule| rule.constraints);
    constraints.all(|constraint| match constraint {
        Constraint::ChildNeeds {
            child: name,
            property,
        } => *name != child || has(property),
        Constraint::OneOf(_)
        | Constraint::AtMostOneOf(_)
        | Constraint::AnyOf(_)
        | Constraint::AnyOfOrChild(..)
        | Constraint::OneChild(_)
        | Constraint::AnyChild(_)
        | Constraint::Both(..)
        | Constraint::PropertyNeeds(..)
        | Constraint::UnitFits => true,
    })
}

/// Returns the properties with a fixed key that the node `name` below `parents`
/// can have, in canonical order. `value` gives the text of a property that the
/// node has already: the type of a param selects its properties. Without it,
/// the properties of every type are there. A property that one of the others
/// excludes is left out.
pub fn properties(
    format: Format,
    parents: &[&str],
    name: &str,
    value: impl Fn(&str) -> Option<String>,
) -> Vec<PropertyEntry> {
    let mut entries: Vec<PropertyEntry> = Vec::new();
    let rules = children(format, parents).unwrap_or_default().iter();
    for rule in rules.filter(|rule| rule.name == name) {
        let tables: Vec<&[PropertyRule]> = match rule.properties {
            Properties::Fixed(rules) | Properties::Open { fixed: rules, .. } => vec![rules],
            Properties::ByKeyword { key, tables, .. } => {
                let word = value(key);
                let selected = tables
                    .iter()
                    .filter(|(name, _)| Some(*name) == word.as_deref());
                let selected: Vec<_> = selected.map(|(_, rules)| *rules).collect();
                if selected.is_empty() {
                    tables.iter().map(|(_, rules)| *rules).collect()
                } else {
                    selected
                }
            }
        };
        for property in tables.into_iter().flatten() {
            if is_excluded(rule, property.key, &value) {
                continue;
            }
            if entries.iter().all(|entry| entry.key != property.key) {
                entries.push(PropertyEntry {
                    key: property.key,
                    is_required: property.presence == Presence::Required,
                    value: ValueEntry::of(property.kind),
                });
            }
        }
    }
    entries
}

/// Returns whether a node with the properties that have a `value` cannot have
/// the property `key` as well.
fn is_excluded(rule: &NodeRule, key: &str, value: &impl Fn(&str) -> Option<String>) -> bool {
    let has_other = |key: &str| {
        rule.constraints.iter().any(|constraint| match constraint {
            Constraint::OneOf(keys) | Constraint::AtMostOneOf(keys) => {
                keys.contains(&key) && keys.iter().any(|k| *k != key && value(k).is_some())
            }
            _ => false,
        })
    };
    let needs_excluded = rule.constraints.iter().any(|constraint| match constraint {
        Constraint::PropertyNeeds(own, needed) => *own == key && has_other(needed),
        _ => false,
    });
    let has_no_unit = key == "unit"
        && rule.constraints.contains(&Constraint::UnitFits)
        && value("quantity")
            .and_then(|text| Quantity::parse(&text))
            .is_some_and(|quantity| !DisplayUnit::fits(&quantity));
    has_other(key) || needs_excluded || has_no_unit
}

impl ValueEntry {
    fn of(kind: Type) -> Self {
        Self {
            kind: kind.name(),
            words: kind.words().unwrap_or_default(),
            is_quoted: kind.text_form("a") == nf_kdl::TextForm::Quoted,
        }
    }
}

fn children(format: Format, parents: &[&str]) -> Option<&'static [NodeRule]> {
    let mut rules = Schema::of(format)?.nodes;
    for parent in parents {
        rules = rules.iter().find(|rule| rule.name == *parent)?.children;
    }
    Some(rules)
}

#[cfg(test)]
mod tests {
    use super::{alternatives, nodes, properties, takes_child};
    use crate::format::Format;

    #[test]
    fn nodes_follow_the_tables() {
        let names = |format, parents: &[&str]| -> Vec<_> {
            nodes(format, parents).iter().map(|n| n.name).collect()
        };
        assert_eq!(
            names(Format::Graph, &[]),
            [
                "doc", "schedule", "param", "inport", "outport", "label", "block", "note"
            ]
        );
        assert_eq!(names(Format::Graph, &["block", "input"]), ["via"]);
        assert_eq!(
            names(Format::Graph, &["label"]),
            ["at", "doc", "via", "tag"]
        );
        assert_eq!(names(Format::Graph, &["label", "tag"]), ["at"]);
        assert_eq!(names(Format::Project, &["output", "stage"]), ["include"]);
        assert!(names(Format::Graph, &["unknown"]).is_empty());
        assert!(names(Format::Modules, &[]).is_empty());
        assert!(nodes(Format::Project, &["output", "stage"])[0].takes_list);
    }

    #[test]
    fn the_type_of_a_param_selects_its_properties() {
        let keys = |word: Option<&str>| -> Vec<_> {
            let value = |key: &str| word.filter(|_| key == "type").map(str::to_owned);
            let found = properties(Format::Graph, &[], "param", value);
            found.iter().map(|p| p.key).collect()
        };
        assert_eq!(keys(Some("bool")), ["type", "default"]);
        let all = ["type", "quantity", "default", "min", "max"];
        assert_eq!(keys(Some("int")), all);
        let all = ["type", "quantity", "unit", "default", "min", "max"];
        assert_eq!(keys(Some("float")), all);
        assert_eq!(keys(None), all);
        let number = |quantity: &'static str| {
            let value = move |key: &str| match key {
                "type" => Some("float".to_owned()),
                "quantity" => Some(quantity.to_owned()),
                _ => None,
            };
            properties(Format::Graph, &[], "param", value)
        };
        let is_unit = |entry: &&super::PropertyEntry| entry.key == "unit";
        assert_eq!(number("1/time").iter().find(is_unit), None);
        let entries = number("angle/time");
        let unit = &entries.iter().find(is_unit).expect("unit is offered").value;
        assert!(unit.is_quoted && unit.words == ["Hz", "rpm"]);
        let orient = properties(Format::Graph, &["block"], "at", |_| None);
        assert_eq!(orient[0].value.words, ["right", "left", "up", "down"]);
        let from = properties(Format::Graph, &["block"], "input", |_| None);
        assert!(from[0].value.is_quoted && !from[1].value.is_quoted);
        let side = properties(Format::Graph, &["block"], "output", |_| None);
        assert_eq!(side[0].value.words, ["left", "right", "top", "bottom"]);
    }

    #[test]
    fn properties_of_a_node_exclude_others() {
        let keys = |parents: &[&str], name, given: &str| -> Vec<_> {
            let value = |key: &str| (key == given).then(String::new);
            let found = properties(Format::Graph, parents, name, value);
            found.iter().map(|p| p.key).collect()
        };
        assert_eq!(keys(&["block"], "input", ""), ["from", "param", "side"]);
        assert_eq!(keys(&["block"], "input", "side"), ["from", "param", "side"]);
        assert_eq!(keys(&["block"], "input", "from"), ["from", "side"]);
        assert_eq!(keys(&["block"], "input", "param"), ["param"]);
        assert_eq!(keys(&[], "block", "module"), ["module"]);
        assert_eq!(keys(&[], "block", "graph"), ["graph"]);
    }

    #[test]
    fn children_need_properties_of_their_parent() {
        let takes = |parents: &[&str], child, given: &str| {
            takes_child(Format::Graph, parents, child, |key| key == given)
        };
        assert!(takes(&["block"], "param", "graph"));
        assert!(!takes(&["block"], "param", "module"));
        assert!(takes(&["block"], "input", "module"));
        assert!(takes(&["block", "input"], "via", "from"));
        assert!(!takes(&["block", "input"], "via", "param"));
        assert!(takes(&["label"], "via", "from"));
        assert!(!takes(&["label"], "via", ""));
        assert!(takes(&[], "param", ""));
    }

    #[test]
    fn a_stimulus_has_one_of_its_children() {
        let format = Format::Scenario;
        assert_eq!(alternatives(format, &["stimulus"]).len(), 7);
        assert!(alternatives(format, &["check"]).is_empty());
        assert!(alternatives(format, &[]).is_empty());
        let names: Vec<_> = nodes(format, &["check"]).iter().map(|n| n.name).collect();
        assert_eq!(names, ["range", "settle", "overshoot", "holds", "changes"]);
    }
}
