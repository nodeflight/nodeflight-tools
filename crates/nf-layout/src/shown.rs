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

use nf_core::catalog::{ArgumentKind, Constant, DisplayUnit, Module, Omission, Quantity};
use nf_core::model::{ArgumentValue, Block, BlockKind, Graph, Named, Param, ParamValue, Source};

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
/// its params, and only the units that descriptions and declarations choose.
pub trait Values {
    /// Returns the unit that the catalog gives a quantity, empty for none.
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
        Interface::Module(module, _) => {
            let operands = module.showable(block.input_names());
            operands.map(|own| own.name).collect()
        }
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
        Source::Wire { .. } | Source::Open => None,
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
                Interface::Unknown(_) => given(block, name, &Unit::none()),
            };
        let Some(line) = line else { continue };
        let is_later = |own: &ValueLine<'_>| rank(own.name()).is_some_and(|own| own > index);
        let at = lines.iter().position(is_later).unwrap_or(lines.len());
        lines.insert(at, line);
    }
    lines
}

/// Unit of the numbers of an item.
enum Unit {
    /// The one that the item chooses. The numbers are converted.
    Chosen(DisplayUnit),
    /// Symbol of the catalog, empty for none. The numbers keep their spelling.
    Catalog(String),
}

impl Unit {
    /// Returns the unit of an item without a type.
    fn none() -> Self {
        Self::Catalog(String::new())
    }

    fn new(chosen: Option<DisplayUnit>, quantity: Option<&Quantity>, values: &dyn Values) -> Self {
        match chosen {
            Some(unit) => Self::Chosen(unit),
            None => Self::Catalog(quantity.map_or_else(String::new, |own| values.unit(own))),
        }
    }

    /// Returns the text of a value with its unit. `number` is the value of a float, and
    /// `None` for a value of another type.
    fn text(&self, number: Option<f32>, written: String) -> String {
        match (self, number) {
            (Self::Chosen(unit), Some(number)) => format!("{} {unit}", unit.text(number)),
            // The value has the wrong type, which is an error of the file.
            (Self::Chosen(_), None) => written,
            (Self::Catalog(symbol), _) if symbol.is_empty() => written,
            (Self::Catalog(symbol), _) => format!("{written} {symbol}"),
        }
    }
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
    let measure = argument.kind.measure();
    let chosen = measure.and_then(|own| own.unit());
    let unit = Unit::new(chosen, argument.kind.quantity(), values);
    if let Some(line) = given(block, name, &unit) {
        return Some(line);
    }
    let default = match &argument.kind {
        ArgumentKind::Const(constant) => default(constant, &unit),
        _ => None,
    };
    Some(ValueLine::Own {
        name: &argument.name,
        value: default.unwrap_or_else(|| NONE.to_owned()),
        ink: Ink::Weak,
    })
}

/// Returns the line of an argument that the file has.
fn given<'a>(block: &'a Block, name: &str, unit: &Unit) -> Option<ValueLine<'a>> {
    let argument = block.arguments.get(name)?;
    let value = &argument.value.value;
    let number = match value {
        ArgumentValue::Number(number) => number.to_f32(),
        ArgumentValue::Text(_) | ArgumentValue::Bool(_) => None,
    };
    Some(ValueLine::Own {
        name: argument.name(),
        value: unit.text(number, value.to_string()),
        ink: Ink::Normal,
    })
}

/// Returns the default of a constant with its unit.
fn default(constant: &Constant, unit: &Unit) -> Option<String> {
    fn value<T: Copy>(omission: &Omission<T>) -> Option<T> {
        match omission {
            Omission::Default(value) => Some(*value),
            Omission::Invalid | Omission::Dash => None,
        }
    }
    match constant {
        Constant::Float { omission, .. } => {
            value(omission).map(|value| unit.text(Some(value), value.to_string()))
        }
        Constant::Int { omission, .. } => {
            value(omission).map(|value| unit.text(None, value.to_string()))
        }
        Constant::Bool { omission } => {
            value(omission).map(|value| unit.text(None, value.to_string()))
        }
    }
}

fn unknown() -> String {
    "unknown".to_owned()
}

/// Returns the value of a param with its unit.
fn text(state: &ParamState, param: &Param, values: &dyn Values) -> String {
    match state {
        ParamState::Given(value) | ParamState::Default(value) => {
            let quantity = param.kind.quantity().map(|own| own.quantity());
            let unit = Unit::new(param.kind.unit(), quantity.as_ref(), values);
            let number = match value {
                ParamValue::Number(number) => Some(number.get()),
                ParamValue::Bool(_) => None,
            };
            unit.text(number, value.to_string())
        }
        ParamState::Several => "several values".to_owned(),
        ParamState::Unknown => unknown(),
    }
}
