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

//! Tables of nodes and properties, and what follows from them: the checks of
//! a file, its canonical form, and the access to the checked nodes.
//!
//! [`tables`] has the tables of the formats.

mod check;
pub(crate) mod field;
mod form;
pub(crate) mod tables;
pub(crate) mod types;
mod view;
pub mod vocabulary;

use nf_kdl::{Node, Order, TextForm, Value};

use crate::catalog::{ANGULAR_VELOCITY, DisplayUnit};
use crate::digest::Digest;
use crate::format::Format;
use crate::netlist::Version;
use field::{Field, Keyword, Tagged};
use types::{
    Access, ArgumentValue, BuildId, ChannelName, Commit, CommitTime, DevicePath, GraphReference,
    HierarchicalName, InnerPath, Name, Orientation, ParamType, ParamValue, ProjectPath,
    QuantityText, Real, Release, Requirement, Side, SignalReference, WireReference, Word, is_name,
};
pub(crate) use view::{Build, Model, View, doc_node, read, validate};

/// Table of a format.
#[derive(Debug)]
pub(crate) struct Schema {
    pub(crate) format: Format,
    /// Top-level nodes after the format node, in canonical order.
    pub(crate) nodes: &'static [NodeRule],
}

/// Row of the node table, with the rows of the children.
#[derive(Debug, Clone, Copy)]
pub(crate) struct NodeRule {
    name: &'static str,
    /// Property that a node of the row has and one of a later row with the
    /// same name lacks.
    with: Option<&'static str>,
    arguments: Arguments,
    properties: Properties,
    /// Fewest nodes in one parent.
    min: usize,
    /// Whether one parent may have any number of nodes.
    is_repeated: bool,
    order: Order,
    /// Whether the nodes of one parent have different first arguments.
    is_unique: bool,
    /// Whether the canonical form leaves out a node whose properties all have
    /// their default.
    is_omittable: bool,
    /// Group of a top-level node in the canonical form.
    group: usize,
    constraints: &'static [Constraint],
    /// Child nodes in canonical order.
    children: &'static [NodeRule],
}

#[derive(Debug, Clone, Copy)]
enum Arguments {
    Fixed(&'static [Type]),
    /// One or more, which the canonical form writes in the order `order`.
    List {
        kind: Type,
        order: Order,
    },
}

/// Properties in canonical order.
#[derive(Debug, Clone, Copy)]
enum Properties {
    Fixed(&'static [PropertyRule]),
    /// Properties of any other name follow the fixed ones, in the order of
    /// the file.
    Open {
        fixed: &'static [PropertyRule],
        others: Type,
        /// Texts that mean the same as no property.
        omitted: &'static [&'static str],
    },
    /// The word of the property `key` selects the table. Every table has the
    /// property itself.
    ByKeyword {
        key: &'static str,
        /// What messages call the node.
        item: &'static str,
        tables: &'static [(&'static str, &'static [PropertyRule])],
    },
}

/// Row of the property table.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PropertyRule {
    key: &'static str,
    kind: Type,
    presence: Presence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Presence {
    Required,
    Optional,
    /// A property that is left out has this value.
    Default(DefaultValue),
}

/// Value of a property that is left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DefaultValue {
    Word(&'static str),
    /// The number 0, however it is spelled, without a sign.
    Zero,
    False,
}

/// Condition on the properties and children of one node.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Constraint {
    /// The node has exactly one of the properties.
    OneOf(&'static [&'static str]),
    /// The node has one of the properties or none.
    AtMostOneOf(&'static [&'static str]),
    /// The node has one of the properties or several.
    AnyOf(&'static [&'static str]),
    /// The node has one of the properties, a child of the name, or several of
    /// them.
    AnyOfOrChild(&'static [&'static str], &'static str),
    /// The node has children of exactly one of the names.
    OneChild(&'static [&'static str]),
    /// The node has children of one of the names or of several.
    AnyChild(&'static [&'static str]),
    /// The node has both properties or none.
    Both(&'static str, &'static str),
    /// Children of this name need the property.
    ChildNeeds {
        child: &'static str,
        property: &'static str,
    },
    /// The first property needs the second one.
    PropertyNeeds(&'static str, &'static str),
    /// The property `unit` needs a `quantity` that has a choice of units.
    UnitFits,
}

/// Row of the type table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Type {
    Name,
    HierarchicalName,
    Word,
    Text,
    InnerPath,
    ProjectPath,
    GraphReference,
    WireReference,
    SignalReference,
    ChannelName,
    Quantity,
    /// Version of two numbers.
    Version,
    /// Version of three numbers.
    Release,
    /// Version of two or three numbers.
    Requirement,
    DevicePath,
    Commit,
    CommitTime,
    /// Digest with its prefix.
    Digest,
    /// SHA-256 without a prefix.
    Sha256,
    BuildId,
    Int,
    /// Integer from the first number to the second.
    IntWithin(i32, i32),
    Float,
    /// Number from the first one to the second, compared before it is rounded
    /// to binary32. The second can be infinite.
    FloatWithin(f64, f64),
    Bool,
    FloatOrBool,
    ParamValue,
    ArgumentValue,
    Access,
    Orientation,
    Side,
    ParamKeyword,
    DisplayUnit,
}

impl Schema {
    /// Returns the table of a format; `None` for the formats that
    /// `nodeflight-fw` defines.
    pub(crate) fn of(format: Format) -> Option<&'static Self> {
        Some(match format {
            Format::Project => &tables::PROJECT,
            Format::Library => &tables::LIBRARY,
            Format::Graph => &tables::GRAPH,
            Format::Hardware => &tables::HARDWARE,
            Format::Variables => &tables::VARIABLES,
            Format::Manifest => &tables::MANIFEST,
            Format::Catalog => &tables::CATALOG,
            Format::Scenario => &tables::SCENARIO,
            Format::Modules
            | Format::Symbols
            | Format::Units
            | Format::Peripherals
            | Format::Chip
            | Format::Board => return None,
        })
    }

    /// Returns the row of a node, whose `parents` are outermost first.
    fn row(&self, parents: &[&Node], node: &Node) -> Option<(usize, &'static NodeRule)> {
        let mut rules = self.nodes;
        for parent in parents {
            rules = find(rules, parent)?.1.children;
        }
        find(rules, node)
    }
}

/// Returns the row of a node with its index.
fn find(rules: &'static [NodeRule], node: &Node) -> Option<(usize, &'static NodeRule)> {
    let mut rules = rules.iter().enumerate();
    rules.find(|(_, rule)| {
        rule.name == node.name().value.as_str()
            && rule.with.is_none_or(|key| node.prop(key).is_some())
    })
}

impl NodeRule {
    /// Row of a node that a parent has at most once.
    pub(crate) const fn new(name: &'static str, arguments: &'static [Type]) -> Self {
        Self {
            name,
            with: None,
            arguments: Arguments::Fixed(arguments),
            properties: Properties::Fixed(&[]),
            min: 0,
            is_repeated: false,
            order: Order::File,
            is_unique: false,
            is_omittable: false,
            group: 0,
            constraints: &[],
            children: &[],
        }
    }

    /// Row of a node that takes one or more arguments, whose order has no
    /// meaning: the canonical form sorts them.
    pub(crate) const fn set(name: &'static str, kind: Type) -> Self {
        let order = Order::Sorted;
        Self {
            arguments: Arguments::List { kind, order },
            ..Self::new(name, &[])
        }
    }

    /// Row of a node that takes one or more arguments, which keep their order.
    pub(crate) const fn list(name: &'static str, kind: Type) -> Self {
        let order = Order::File;
        Self {
            arguments: Arguments::List { kind, order },
            ..Self::new(name, &[])
        }
    }

    /// The parent needs `min` nodes.
    pub(crate) const fn at_least(self, min: usize) -> Self {
        Self { min, ..self }
    }

    /// The parent may have any number of nodes, which keep their order.
    pub(crate) const fn repeated(self) -> Self {
        Self {
            is_repeated: true,
            ..self
        }
    }

    /// The parent may have any number of nodes, which the first argument
    /// sorts.
    pub(crate) const fn sorted(self) -> Self {
        Self {
            order: Order::Sorted,
            ..self.repeated()
        }
    }

    /// The parent may have any number of nodes, which the number of the property
    /// `key` sorts.
    pub(crate) const fn sorted_by_number(self, key: &'static str) -> Self {
        Self {
            order: Order::ByNumber(key),
            ..self.repeated()
        }
    }

    /// The nodes of one parent have different first arguments.
    pub(crate) const fn unique(self) -> Self {
        Self {
            is_unique: true,
            ..self
        }
    }

    /// The canonical form leaves out a node whose properties all have their
    /// default.
    pub(crate) const fn omittable(self) -> Self {
        Self {
            is_omittable: true,
            ..self
        }
    }

    /// The row is for nodes with the property `key`; the next row is for the
    /// others.
    pub(crate) const fn with(self, key: &'static str) -> Self {
        Self {
            with: Some(key),
            ..self
        }
    }

    pub(crate) const fn group(self, group: usize) -> Self {
        Self { group, ..self }
    }

    pub(crate) const fn properties(self, rules: &'static [PropertyRule]) -> Self {
        Self {
            properties: Properties::Fixed(rules),
            ..self
        }
    }

    /// The node has the properties `fixed`, and others of any name.
    pub(crate) const fn open(
        self,
        fixed: &'static [PropertyRule],
        others: Type,
        omitted: &'static [&'static str],
    ) -> Self {
        Self {
            properties: Properties::Open {
                fixed,
                others,
                omitted,
            },
            ..self
        }
    }

    /// The word of the property `key` selects the table of the properties.
    pub(crate) const fn by_keyword(
        self,
        key: &'static str,
        item: &'static str,
        tables: &'static [(&'static str, &'static [PropertyRule])],
    ) -> Self {
        Self {
            properties: Properties::ByKeyword { key, item, tables },
            ..self
        }
    }

    pub(crate) const fn constraints(self, constraints: &'static [Constraint]) -> Self {
        Self {
            constraints,
            ..self
        }
    }

    pub(crate) const fn children(self, children: &'static [NodeRule]) -> Self {
        Self { children, ..self }
    }
}

impl PropertyRule {
    pub(crate) const fn required(key: &'static str, kind: Type) -> Self {
        Self {
            key,
            kind,
            presence: Presence::Required,
        }
    }

    pub(crate) const fn optional(key: &'static str, kind: Type) -> Self {
        Self {
            key,
            kind,
            presence: Presence::Optional,
        }
    }

    pub(crate) const fn default(key: &'static str, kind: Type, value: &'static str) -> Self {
        Self {
            key,
            kind,
            presence: Presence::Default(DefaultValue::Word(value)),
        }
    }

    /// Row of a number that is 0 when it is left out.
    pub(crate) const fn or_zero(key: &'static str, kind: Type) -> Self {
        Self {
            key,
            kind,
            presence: Presence::Default(DefaultValue::Zero),
        }
    }

    /// Row of a bool that is false when it is left out.
    pub(crate) const fn or_false(key: &'static str) -> Self {
        Self {
            key,
            kind: Type::Bool,
            presence: Presence::Default(DefaultValue::False),
        }
    }
}

impl DefaultValue {
    /// Returns whether a property with `value` means the same as none.
    fn is(self, value: &Value) -> bool {
        match self {
            Self::Word(word) => value.as_text().as_deref() == Some(word),
            Self::Zero => Real::from_value(value).is_some_and(|number| number.is_zero()),
            Self::False => matches!(value, Value::Bool(false)),
        }
    }
}

impl Properties {
    /// Returns the rows with a fixed key that apply to `node`; `None` when
    /// the property that selects them is missing or has another value.
    fn rules(&self, node: &Node) -> Option<&'static [PropertyRule]> {
        match self {
            Self::Fixed(rules) | Self::Open { fixed: rules, .. } => Some(rules),
            Self::ByKeyword { key, tables, .. } => {
                let word = node.prop(key)?.value.as_text()?;
                let mut tables = tables.iter();
                tables
                    .find(|(name, _)| *name == word)
                    .map(|(_, rules)| *rules)
            }
        }
    }
}

impl Type {
    /// Returns the name of the type in messages.
    fn name(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::HierarchicalName => "hierarchical name",
            Self::Word => "word",
            Self::Text => "text",
            Self::InnerPath | Self::ProjectPath => "path",
            Self::GraphReference => "graph reference",
            Self::WireReference => "wire reference",
            Self::SignalReference => "signal",
            Self::ChannelName => "channel name",
            Self::Quantity => "quantity",
            Self::Version | Self::Release | Self::Requirement => "version",
            Self::DevicePath => "device path",
            Self::Commit => "commit",
            Self::CommitTime => "time",
            Self::Digest => "digest",
            Self::Sha256 | Self::BuildId => "hex",
            Self::Int | Self::IntWithin(..) => "int",
            Self::Float | Self::FloatWithin(..) => "float",
            Self::Bool => "bool",
            Self::FloatOrBool => "float or bool",
            Self::ParamValue => "int, float or bool",
            Self::ArgumentValue => "argument value",
            Self::Access
            | Self::Orientation
            | Self::Side
            | Self::ParamKeyword
            | Self::DisplayUnit => "keyword",
        }
    }

    /// Returns the words of a keyword; `None` for another type.
    fn words(self) -> Option<Vec<&'static str>> {
        fn words<K: Keyword>() -> Option<Vec<&'static str>> {
            Some(K::TABLE.iter().map(|(word, _)| *word).collect())
        }
        match self {
            Self::Access => words::<Access>(),
            Self::Orientation => words::<Orientation>(),
            Self::Side => words::<Side>(),
            Self::ParamKeyword => words::<ParamType>(),
            Self::DisplayUnit => words::<DisplayUnit>(),
            _ => None,
        }
    }

    /// Returns whether a value is of the type. The range of a number is a check
    /// of its own.
    fn accepts(self, value: &Value) -> bool {
        fn is<T: Field>(value: &Value) -> bool {
            T::from_value(value).is_some()
        }
        match self {
            Self::Name => is::<Name>(value),
            Self::HierarchicalName => is::<HierarchicalName>(value),
            Self::Word => is::<Word>(value),
            Self::Text => is::<String>(value),
            Self::InnerPath => is::<InnerPath>(value),
            Self::ProjectPath => is::<ProjectPath>(value),
            Self::GraphReference => is::<GraphReference>(value),
            Self::WireReference => is::<WireReference>(value),
            Self::SignalReference => is::<SignalReference>(value),
            Self::ChannelName => is::<ChannelName>(value),
            Self::Quantity => is::<QuantityText>(value),
            Self::Version => is::<Version>(value),
            Self::Release => is::<Release>(value),
            Self::Requirement => is::<Requirement>(value),
            Self::DevicePath => is::<DevicePath>(value),
            Self::Commit => is::<Commit>(value),
            Self::CommitTime => is::<CommitTime>(value),
            Self::Digest => is::<Tagged>(value),
            Self::Sha256 => is::<Digest>(value),
            Self::BuildId => is::<BuildId>(value),
            Self::Int | Self::IntWithin(..) => is::<i32>(value),
            Self::Float | Self::FloatWithin(..) => is::<Real>(value),
            Self::Bool => is::<bool>(value),
            // Every int is a valid spelling of a float.
            Self::FloatOrBool | Self::ParamValue => is::<ParamValue>(value),
            Self::ArgumentValue => is::<ArgumentValue>(value),
            Self::Access => is::<Access>(value),
            Self::Orientation => is::<Orientation>(value),
            Self::Side => is::<Side>(value),
            Self::ParamKeyword => is::<ParamType>(value),
            Self::DisplayUnit => is::<DisplayUnit>(value),
        }
    }

    /// Returns the canonical spelling of the string `content`.
    fn text_form(self, content: &str) -> TextForm {
        let is_bare = match self {
            Self::Name
            | Self::Word
            | Self::Access
            | Self::Orientation
            | Self::Side
            | Self::ParamKeyword => true,
            Self::HierarchicalName | Self::ArgumentValue => is_name(content),
            _ => false,
        };
        if is_bare {
            TextForm::Bare
        } else {
            TextForm::Quoted
        }
    }
}
