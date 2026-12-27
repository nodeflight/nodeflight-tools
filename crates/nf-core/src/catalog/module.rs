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

//! Module types and their description files, `.nfmod`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use nf_kdl::{Node, Spanned, Value};

use super::peripheral::InterfaceType;
use super::quantity::{Factor, Quantity, factors};
use super::range::{Bounds, Number};
use super::units::Units;
use crate::diagnostic::Diagnostic;
use crate::format::Format;
use crate::reader::{Location, ParsedFile, QUANTITY, RANGE, REFERENCE, Reader, SCHEMA, property};

/// Module type.
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub name: String,
    pub doc: String,
    /// In the order of the words of a `mod` line.
    pub arguments: Vec<Argument>,
    pub outputs: Vec<Output>,
    pub location: Location,
}

/// Argument of a module.
#[derive(Debug, Clone, PartialEq)]
pub struct Argument {
    pub name: String,
    pub doc: String,
    pub kind: ArgumentKind,
    pub location: Location,
}

/// Output of a module.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub name: String,
    pub doc: String,
    pub signal: Signal,
    pub location: Location,
}

/// What a `mod` line gives for an argument. An `optional` argument takes `-`.
#[derive(Debug, Clone, PartialEq)]
pub enum ArgumentKind {
    /// Tag of a `per` line.
    Peripheral {
        accepts: PeripheralFilter,
        optional: bool,
    },
    /// Name of a schedule.
    Schedule {
        direction: Direction,
        optional: bool,
    },
    /// Output of an instance, or a parameter.
    Link { signal: Signal, optional: bool },
    /// Number, `true` or `false`.
    Const(Constant),
    /// Any word.
    Text { optional: bool },
}

/// Peripherals that an argument accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeripheralFilter {
    Any,
    Only(InterfaceType),
}

/// Relation of a module to a schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// The schedule runs the module.
    In,
    /// The module is the source of the schedule.
    Out,
}

/// Structural type of a link, a constant or a parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueType {
    Float,
    Bool,
    Int,
}

/// Value of a link or an output.
#[derive(Debug, Clone, PartialEq)]
pub enum Signal {
    Float(Numeric<f32>),
    Int(Numeric<i32>),
    Bool,
}

/// Quantity and range of a number.
#[derive(Debug, Clone, PartialEq)]
pub struct Numeric<T> {
    pub quantity: Quantity,
    pub range: Bounds<T>,
}

/// Value of an argument that a `mod` line writes out.
#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    Float {
        numeric: Numeric<f32>,
        omission: Omission<f32>,
    },
    Int {
        numeric: Numeric<i32>,
        omission: Omission<i32>,
    },
    Bool {
        omission: Omission<bool>,
    },
}

/// Effect of leaving out a constant in the source of a configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Omission<T> {
    /// The source gives a value.
    Invalid,
    /// The `mod` line has this value.
    Default(T),
    /// The argument is optional: the `mod` line has `-`.
    Dash,
}

impl Module {
    /// Returns whether the quantity of an output of the module follows from
    /// what the output feeds only: it has a variable, and no argument has one of
    /// its variables.
    pub fn is_free(&self, output: &Output) -> bool {
        let Some(quantity) = output.signal.quantity() else {
            return false;
        };
        let arguments = self.arguments.iter();
        let arguments = arguments.filter_map(|argument| argument.kind.quantity());
        let bound: BTreeSet<char> = arguments.flat_map(Quantity::variables).collect();
        quantity.variables().next().is_some() && quantity.variables().all(|v| !bound.contains(&v))
    }
}

impl ArgumentKind {
    /// Returns the quantity; `None` for a bool and a kind without values.
    pub fn quantity(&self) -> Option<&Quantity> {
        match self {
            Self::Link { signal, .. } => signal.quantity(),
            Self::Const(constant) => constant.quantity(),
            Self::Peripheral { .. } | Self::Schedule { .. } | Self::Text { .. } => None,
        }
    }

    /// Returns whether a `mod` line may give `-`.
    pub fn is_optional(&self) -> bool {
        match self {
            Self::Peripheral { optional, .. }
            | Self::Schedule { optional, .. }
            | Self::Link { optional, .. }
            | Self::Text { optional } => *optional,
            Self::Const(constant) => match constant {
                Constant::Float { omission, .. } => matches!(omission, Omission::Dash),
                Constant::Int { omission, .. } => matches!(omission, Omission::Dash),
                Constant::Bool { omission } => matches!(omission, Omission::Dash),
            },
        }
    }
}

impl PeripheralFilter {
    /// Returns whether the argument accepts a peripheral of the type.
    pub fn accepts(self, interface: InterfaceType) -> bool {
        match self {
            Self::Any => true,
            Self::Only(only) => only == interface,
        }
    }
}

impl Signal {
    /// Returns the structural type.
    pub fn value_type(&self) -> ValueType {
        match self {
            Self::Float(_) => ValueType::Float,
            Self::Int(_) => ValueType::Int,
            Self::Bool => ValueType::Bool,
        }
    }

    /// Returns the quantity; `None` for a bool, which has none.
    pub fn quantity(&self) -> Option<&Quantity> {
        match self {
            Self::Float(numeric) => Some(&numeric.quantity),
            Self::Int(numeric) => Some(&numeric.quantity),
            Self::Bool => None,
        }
    }
}

impl Constant {
    /// Returns the structural type.
    pub fn value_type(&self) -> ValueType {
        match self {
            Self::Float { .. } => ValueType::Float,
            Self::Int { .. } => ValueType::Int,
            Self::Bool { .. } => ValueType::Bool,
        }
    }

    /// Returns the quantity; `None` for a bool, which has none.
    pub fn quantity(&self) -> Option<&Quantity> {
        match self {
            Self::Float { numeric, .. } => Some(&numeric.quantity),
            Self::Int { numeric, .. } => Some(&numeric.quantity),
            Self::Bool { .. } => None,
        }
    }
}

const VALUE_TYPES: [(&str, ValueType); 3] = [
    ("float", ValueType::Float),
    ("bool", ValueType::Bool),
    ("int", ValueType::Int),
];

impl fmt::Display for ValueType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Float => "float",
            Self::Bool => "bool",
            Self::Int => "int",
        })
    }
}

impl fmt::Display for PeripheralFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Any => f.write_str("any"),
            Self::Only(interface) => interface.fmt(f),
        }
    }
}

impl fmt::Display for Direction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::In => "in",
            Self::Out => "out",
        })
    }
}

/// Module types, by name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Modules {
    modules: BTreeMap<String, Module>,
}

impl Modules {
    /// Returns the module type `name`.
    pub fn get(&self, name: &str) -> Option<&Module> {
        self.modules.get(name)
    }

    /// Returns the module types, sorted by name.
    pub fn iter(&self) -> impl Iterator<Item = &Module> {
        self.modules.values()
    }

    /// Returns whether there are no module types.
    pub fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }

    /// Adds a module type. Returns the one that has its name already.
    pub(super) fn insert(&mut self, module: Module) -> Result<(), &Module> {
        use std::collections::btree_map::Entry;
        match self.modules.entry(module.name.clone()) {
            Entry::Occupied(entry) => Err(entry.into_mut()),
            Entry::Vacant(entry) => {
                entry.insert(module);
                Ok(())
            }
        }
    }
}

/// Reads a module description file. Without `units`, the names of quantities
/// are not checked.
pub(super) fn read(
    file: &ParsedFile<'_>,
    units: Option<&Units>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Vec<Module>> {
    file.read(Format::Modules, errors, |reader, header, nodes| {
        let mut modules = Vec::new();
        let mut names = BTreeSet::new();
        for node in nodes {
            if node.name().value.as_str() != "module" {
                reader.unknown_node(node);
            } else if let Some(module) = module(reader, node, units) {
                if !names.insert(module.name.clone()) {
                    reader.duplicate(node.name().span, "module", &module.name);
                }
                modules.push(module);
            }
        }
        if nodes.is_empty() {
            reader.missing_node(header, "module");
        }
        Some(modules)
    })
}

fn module(reader: &mut Reader<'_>, node: &Node, units: Option<&Units>) -> Option<Module> {
    const CHILDREN: [&str; 3] = ["doc", "arg", "output"];
    let errors = reader.error_count();
    let name = reader.arguments(node).map(|[value]| value);
    let identifier = name.and_then(|value| reader.identifier(value));
    reader.properties(node, &[]);
    reader.children(node, &CHILDREN);
    let doc = reader.doc(node);
    reader.order(node, &CHILDREN);

    let mut arguments: Vec<Argument> = Vec::new();
    let mut bound = BTreeSet::new();
    let has_kind = |kind| {
        let children = node.children().iter();
        children.filter(move |child| child.name().value.as_str() == kind)
    };
    let before_arguments = reader.error_count();
    for child in has_kind("arg") {
        let mut item = Item::new(child, units, &mut bound);
        if let Some(argument) = item.argument(reader) {
            if arguments.iter().any(|a| a.name == argument.name) {
                reader.duplicate(child.name().span, "arg", &argument.name);
            }
            arguments.push(argument);
        }
    }
    // An argument with an error may be the one that binds a variable.
    let is_bound_known = reader.error_count() == before_arguments;

    let mut outputs: Vec<Output> = Vec::new();
    // Variables of each output, in the order of the file.
    let mut used = Vec::new();
    for child in has_kind("output") {
        let mut variables = BTreeSet::new();
        let mut item = Item::new(child, units, &mut variables);
        if let Some(output) = item.output(reader) {
            if outputs.iter().any(|o| o.name == output.name) {
                reader.duplicate(child.name().span, "output", &output.name);
            }
            outputs.push(output);
        }
        let quantity = property(child, "quantity");
        let text = quantity.as_ref().and_then(|value| value.value.as_text());
        // An output that is the variable alone declares it. In any other
        // expression, a letter without an argument is more likely a mistake.
        if text.is_some_and(|text| text.len() == 1) {
            bound.extend(&variables);
        }
        used.push((quantity.and_then(|value| value.span), variables));
    }
    if is_bound_known {
        for (quantity, variables) in used {
            for variable in variables.difference(&bound) {
                reader.error(quantity, QUANTITY, format!("Unbound variable {variable}"));
            }
        }
    }
    if reader.error_count() > errors {
        return None;
    }
    Some(Module {
        name: identifier?,
        doc: doc?,
        arguments,
        outputs,
        location: reader.location(name?),
    })
}

/// `arg` or `output` node of a module.
struct Item<'n> {
    node: &'n Node,
    units: Option<&'n Units>,
    /// Collects the variables of the quantity, as they are written.
    variables: &'n mut BTreeSet<char>,
}

/// Kinds of the property `kind`.
#[derive(Clone, Copy)]
enum Kind {
    Peripheral,
    Scheduler,
    Link,
    Const,
    String,
}

const KINDS: [(&str, Kind); 5] = [
    ("peripheral", Kind::Peripheral),
    ("scheduler", Kind::Scheduler),
    ("link", Kind::Link),
    ("const", Kind::Const),
    ("string", Kind::String),
];

const FILTERS: [(&str, PeripheralFilter); 5] = [
    ("any", PeripheralFilter::Any),
    ("gpio", PeripheralFilter::Only(InterfaceType::Gpio)),
    ("serial", PeripheralFilter::Only(InterfaceType::Serial)),
    ("pwm", PeripheralFilter::Only(InterfaceType::Pwm)),
    ("spi", PeripheralFilter::Only(InterfaceType::Spi)),
];

const DIRECTIONS: [(&str, Direction); 2] = [("in", Direction::In), ("out", Direction::Out)];

impl<'n> Item<'n> {
    fn new(node: &'n Node, units: Option<&'n Units>, variables: &'n mut BTreeSet<char>) -> Self {
        Self {
            node,
            units,
            variables,
        }
    }

    fn argument(&mut self, reader: &mut Reader<'_>) -> Option<Argument> {
        let (name, doc) = self.head(reader);
        let kind = self.kind(reader);
        let name = name?;
        Some(Argument {
            location: reader.location(name),
            name: name.value.as_text()?.into_owned(),
            doc: doc?,
            kind: kind?,
        })
    }

    fn output(&mut self, reader: &mut Reader<'_>) -> Option<Output> {
        let (name, doc) = self.head(reader);
        reader.properties(self.node, &["type", "quantity", "min", "max"]);
        let signal = self.signal(reader);
        let name = name?;
        Some(Output {
            location: reader.location(name),
            name: name.value.as_text()?.into_owned(),
            doc: doc?,
            signal: signal?,
        })
    }

    /// Reads the name and the documentation.
    fn head(&self, reader: &mut Reader<'_>) -> (Option<&'n Spanned<Value>>, Option<String>) {
        let name = reader.arguments(self.node).map(|[value]| value);
        let name = name.filter(|value| reader.identifier(value).is_some());
        reader.children(self.node, &["doc"]);
        (name, reader.doc(self.node))
    }

    fn property<T: Copy>(
        &self,
        reader: &mut Reader<'_>,
        key: &str,
        table: &[(&str, T)],
    ) -> Option<T> {
        let value = reader.required(self.node, key)?;
        reader.keyword(&value, table)
    }

    fn kind(&mut self, reader: &mut Reader<'_>) -> Option<ArgumentKind> {
        let node = self.node;
        // Which properties are valid depends on the kind.
        let kind = self.property(reader, "kind", &KINDS)?;
        let optional = match property(node, "optional") {
            Some(value) => reader.bool(&value),
            None => Some(false),
        };
        Some(match kind {
            Kind::Peripheral => {
                reader.properties(node, &["kind", "type", "optional"]);
                ArgumentKind::Peripheral {
                    accepts: self.property(reader, "type", &FILTERS)?,
                    optional: optional?,
                }
            }
            Kind::Scheduler => {
                reader.properties(node, &["kind", "dir", "optional"]);
                ArgumentKind::Schedule {
                    direction: self.property(reader, "dir", &DIRECTIONS)?,
                    optional: optional?,
                }
            }
            Kind::String => {
                reader.properties(node, &["kind", "optional"]);
                ArgumentKind::Text {
                    optional: optional?,
                }
            }
            Kind::Link => {
                let allowed = ["kind", "type", "quantity", "min", "max", "optional"];
                reader.properties(node, &allowed);
                ArgumentKind::Link {
                    signal: self.signal(reader)?,
                    optional: optional?,
                }
            }
            Kind::Const => {
                let allowed = [
                    "kind", "type", "quantity", "min", "max", "default", "optional",
                ];
                reader.properties(node, &allowed);
                let signal = self.signal(reader)?;
                ArgumentKind::Const(self.constant(reader, signal, optional?)?)
            }
        })
    }

    /// Reads type, quantity and range.
    fn signal(&mut self, reader: &mut Reader<'_>) -> Option<Signal> {
        match self.property(reader, "type", &VALUE_TYPES)? {
            ValueType::Float => self.numeric(reader).map(Signal::Float),
            ValueType::Int => self.numeric(reader).map(Signal::Int),
            ValueType::Bool => {
                let mut is_valid = true;
                for (key, _) in self.node.props() {
                    let key_text = key.value.as_str();
                    if matches!(key_text, "quantity" | "min" | "max") {
                        let headline = format!("Unexpected {key_text} on bool {}", self.shown());
                        reader.error(key.span, SCHEMA, headline);
                        is_valid = false;
                    }
                }
                is_valid.then_some(Signal::Bool)
            }
        }
    }

    fn numeric<T: Number>(&mut self, reader: &mut Reader<'_>) -> Option<Numeric<T>> {
        let quantity = reader.required(self.node, "quantity");
        let quantity = quantity.and_then(|value| self.quantity(reader, &value));
        let range = self.range(reader);
        Some(Numeric {
            quantity: quantity?,
            range: range?,
        })
    }

    fn quantity(&mut self, reader: &mut Reader<'_>, value: &Spanned<Value>) -> Option<Quantity> {
        let factors = reader.parse("quantity", value, |v| factors(&v.as_text()?))?;
        let mut is_known = true;
        for (factor, _) in &factors {
            match factor {
                Factor::Variable(letter) => {
                    self.variables.insert(*letter);
                }
                Factor::Named(name) => {
                    if self.units.is_some_and(|units| units.get(name).is_none()) {
                        reader.error(value.span, REFERENCE, format!("Unknown quantity {name}"));
                        is_known = false;
                    }
                }
            }
        }
        is_known.then(|| factors.into_iter().collect())
    }

    fn range<T: Number>(&self, reader: &mut Reader<'_>) -> Option<Bounds<T>> {
        // `None` for a limit with an error.
        let mut limit = |key| match property(self.node, key) {
            Some(value) => reader.number(&value).map(Some),
            None => Some(None),
        };
        let (min, max) = (limit("min"), limit("max"));
        let range = Bounds {
            min: min?,
            max: max?,
        };
        if range.is_empty() {
            let headline = format!("Invalid range {range} of {}", self.shown());
            let min = property(self.node, "min");
            reader.error(min.and_then(|value| value.span), RANGE, headline);
            return None;
        }
        Some(range)
    }

    fn constant(
        &self,
        reader: &mut Reader<'_>,
        signal: Signal,
        optional: bool,
    ) -> Option<Constant> {
        if optional {
            if let Some(value) = property(self.node, "default") {
                let headline = format!("Unexpected default on optional {}", self.shown());
                reader.error(value.span, SCHEMA, headline);
                return None;
            }
            return Some(match signal {
                Signal::Float(numeric) => Constant::Float {
                    numeric,
                    omission: Omission::Dash,
                },
                Signal::Int(numeric) => Constant::Int {
                    numeric,
                    omission: Omission::Dash,
                },
                Signal::Bool => Constant::Bool {
                    omission: Omission::Dash,
                },
            });
        }
        Some(match signal {
            Signal::Float(numeric) => Constant::Float {
                omission: self.omission(reader, &numeric)?,
                numeric,
            },
            Signal::Int(numeric) => Constant::Int {
                omission: self.omission(reader, &numeric)?,
                numeric,
            },
            Signal::Bool => Constant::Bool {
                omission: match property(self.node, "default") {
                    Some(value) => Omission::Default(reader.bool(&value)?),
                    None => Omission::Invalid,
                },
            },
        })
    }

    /// Reads the default of a number.
    fn omission<T: Number>(
        &self,
        reader: &mut Reader<'_>,
        numeric: &Numeric<T>,
    ) -> Option<Omission<T>> {
        let Some(value) = property(self.node, "default") else {
            return Some(Omission::Invalid);
        };
        let number = reader.number(&value)?;
        if !numeric.range.contains(number) {
            reader.outside(&self.name(), &value, &numeric.range);
            return None;
        }
        Some(Omission::Default(number))
    }

    fn name(&self) -> String {
        let name = self.node.args().next();
        name.map_or_else(String::new, |name| crate::reader::show(&name.value))
    }

    /// Returns the node as messages name it: `arg gain`.
    fn shown(&self) -> String {
        format!("{} {}", self.node.name().value, self.name())
            .trim_end()
            .to_owned()
    }
}
