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

//! Lines with the values that a block shows.

use nf_core::catalog::{ArgumentKind, Constant, Module, Omission, Quantity};
use nf_core::model::{Block, BlockKind, Graph, Named, Param, ParamValue, Source};

use crate::shape::Interface;
use crate::text::{Ink, Line, SMALL_FONT};

/// Text for an argument that is left out and has no default.
const NONE: &str = "none";

/// Value of a param in a drawing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamState {
    /// A variables file gives it.
    Given(ParamValue),
    Default(ParamValue),
    /// The instances that the drawing stands for differ.
    Several,
    /// A file that decides on the value is not known.
    Unknown,
}

/// What the lines of values need beside the graph. By itself, a graph has the defaults of
/// its params, and no units.
pub trait Values {
    /// Returns the unit of a quantity, empty for none.
    fn unit(&self, _quantity: &Quantity) -> String {
        String::new()
    }

    /// Returns the value of a param of the graph.
    fn param(&self, param: &Param) -> ParamState {
        ParamState::Default(param.kind.default_value())
    }

    /// Returns the value of a param of an instance in the graph that has no binding.
    fn inner(&self, _block: &str, param: &Param) -> ParamState {
        ParamState::Default(param.kind.default_value())
    }
}

/// Graph without its project.
pub(crate) struct Alone;

impl Values for Alone {}

/// Line of a block below its name and its module or graph.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ValueLine<'a> {
    /// Input or param that follows a param of the graph. The value is there when the
    /// block shows it.
    Follows {
        name: &'a str,
        param: &'a str,
        value: Option<String>,
    },
    /// Value of the block itself.
    Own {
        name: &'a str,
        value: String,
        ink: Ink,
    },
}

impl<'a> ValueLine<'a> {
    fn name(&self) -> &'a str {
        let (Self::Follows { name, .. } | Self::Own { name, .. }) = self;
        name
    }

    pub(crate) fn line(&self) -> Line {
        let (text, ink) = match self {
            Self::Follows {
                name,
                param,
                value: None,
            } => (format!("{name} = {param}"), Ink::Normal),
            Self::Follows {
                name,
                param,
                value: Some(value),
            } => (format!("{name} = {param} = {value}"), Ink::Normal),
            Self::Own { name, value, ink } => (format!("{name} = {value}"), *ink),
        };
        Line {
            ink,
            ..Line::new(text, SMALL_FONT)
        }
    }
}

/// Returns the lines of a block: the inputs and params that follow a param of the graph,
/// and what the block shows. The first ones are in the order of the file, and the others
/// go between them by the order of the interface.
pub(crate) fn lines<'a>(
    graph: &'a Graph,
    block: &'a Block,
    interface: Interface<'a>,
    values: &dyn Values,
) -> Vec<ValueLine<'a>> {
    let names: Vec<&str> = match interface {
        Interface::Module(module, _) => module.showable().map(|own| own.name.as_str()).collect(),
        Interface::Graph(target) => target.showable().collect(),
        // Every name that the file gives a value counts.
        Interface::Unknown(_) => block.shown.iter().map(|own| own.value.as_str()).collect(),
    };
    let is_shown = |name: &str| {
        let mut shown = block.shown.iter();
        names.contains(&name) && shown.any(|own| *own.value == *name)
    };
    let follows = |(name, param): (&'a str, &'a str)| ValueLine::Follows {
        name,
        param,
        value: is_shown(name).then(|| {
            let param = graph.params.get(param);
            param.map_or_else(unknown, |own| text(&values.param(own), own, values))
        }),
    };
    let inputs = block.inputs.iter().filter_map(|input| match &input.source {
        Source::Param(param) => Some((input.name(), param.value.as_str())),
        Source::Wire { .. } => None,
    });
    let bindings = match &block.kind {
        BlockKind::Module(_) => None,
        BlockKind::Graph { bindings, .. } => Some(bindings),
    };
    let is_bound = |name: &str| bindings.is_some_and(|own| own.get(name).is_some());
    let bindings = bindings.into_iter().flatten();
    let bindings = bindings.map(|binding| (binding.name(), binding.from.value.as_str()));
    let mut lines: Vec<ValueLine<'a>> = match interface {
        // A param hides the inport of the same name.
        Interface::Graph(target) => {
            let is_hidden = |name: &str| target.params.get(name).is_some();
            let inputs = inputs.map(|(name, param)| match is_hidden(name) {
                true => ValueLine::Follows {
                    name,
                    param,
                    value: None,
                },
                false => follows((name, param)),
            });
            inputs.chain(bindings.map(follows)).collect()
        }
        Interface::Module(..) | Interface::Unknown(_) => {
            inputs.chain(bindings).map(follows).collect()
        }
    };

    let rank = |name: &str| names.iter().position(|own| *own == name);
    for (index, name) in names.iter().enumerate() {
        if !is_shown(name) {
            continue;
        }
        let line =
            match interface {
                Interface::Module(module, _) => of_module(module, block, name, values),
                Interface::Graph(target) => target
                    .params
                    .get(name)
                    .filter(|_| !is_bound(name))
                    .map(|param| {
                        let state = values.inner(block.name(), param);
                        let ink = match state {
                            ParamState::Default(_) => Ink::Weak,
                            ParamState::Given(_) | ParamState::Several | ParamState::Unknown => {
                                Ink::Normal
                            }
                        };
                        let value = text(&state, param, values);
                        ValueLine::Own {
                            name: param.name(),
                            value,
                            ink,
                        }
                    }),
                Interface::Unknown(_) => given(block, name, String::new()),
            };
        let Some(line) = line else { continue };
        let is_later = |own: &ValueLine<'_>| rank(own.name()).is_some_and(|own| own > index);
        let at = lines.iter().position(is_later).unwrap_or(lines.len());
        lines.insert(at, line);
    }
    lines
}

/// Returns the line of an argument; `None` for an input that no param feeds.
fn of_module<'a>(
    module: &'a Module,
    block: &'a Block,
    name: &str,
    values: &dyn Values,
) -> Option<ValueLine<'a>> {
    let argument = module.arguments.iter().find(|own| own.name == name)?;
    if matches!(argument.kind, ArgumentKind::Link { .. }) {
        return None;
    }
    let quantity = argument.kind.quantity();
    let unit = quantity.map_or_else(String::new, |own| values.unit(own));
    if let Some(line) = given(block, name, unit.clone()) {
        return Some(line);
    }
    let default = match &argument.kind {
        ArgumentKind::Const(constant) => default(constant),
        _ => None,
    };
    Some(ValueLine::Own {
        name: &argument.name,
        value: default.map_or_else(|| NONE.to_owned(), |value| with_unit(&value, &unit)),
        ink: Ink::Weak,
    })
}

/// Returns the line of an argument that the file has.
fn given<'a>(block: &'a Block, name: &str, unit: String) -> Option<ValueLine<'a>> {
    let argument = block.arguments.get(name)?;
    Some(ValueLine::Own {
        name: argument.name(),
        value: with_unit(&argument.value.value.to_string(), &unit),
        ink: Ink::Normal,
    })
}

fn default(constant: &Constant) -> Option<String> {
    fn text<T: ToString>(omission: &Omission<T>) -> Option<String> {
        match omission {
            Omission::Default(value) => Some(value.to_string()),
            Omission::Invalid | Omission::Dash => None,
        }
    }
    match constant {
        Constant::Float { omission, .. } => text(omission),
        Constant::Int { omission, .. } => text(omission),
        Constant::Bool { omission } => text(omission),
    }
}

fn unknown() -> String {
    "unknown".to_owned()
}

/// Returns the value of a param with its unit.
fn text(state: &ParamState, param: &Param, values: &dyn Values) -> String {
    match state {
        ParamState::Given(value) | ParamState::Default(value) => {
            let quantity = param.kind.quantity();
            let unit = quantity.map_or_else(String::new, |own| values.unit(&own.quantity()));
            with_unit(&value.to_string(), &unit)
        }
        ParamState::Several => "several values".to_owned(),
        ParamState::Unknown => unknown(),
    }
}

fn with_unit(value: &str, unit: &str) -> String {
    match unit {
        "" => value.to_owned(),
        unit => format!("{value} {unit}"),
    }
}
