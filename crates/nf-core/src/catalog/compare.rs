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

//! Compatibility of the modules of two firmware builds.

use std::fmt;

use super::module::{
    ArgumentKind, Direction, LinkType, Module, Modules, PeripheralFilter, Presence, ValueType,
};
use super::quantity::Quantity;
use crate::diagnostic::{self, Diagnostic};
use crate::reader::{Location, diagnostic};

const CODE: &str = "compatibility error";

/// Part of an argument or an output that a firmware contains.
#[derive(PartialEq)]
struct Signature<'a> {
    name: &'a str,
    shape: Shape,
    presence: Presence,
}

#[derive(PartialEq)]
enum Shape {
    Peripheral(PeripheralFilter),
    Schedule(Direction),
    Link(LinkType),
    Const(ValueType),
    Text,
    Output(LinkType),
}

impl Modules {
    /// Checks that firmware with the modules `found` runs a configuration
    /// which was made for these modules and uses the module types `names`.
    /// A name that these modules do not have is left out.
    ///
    /// A module must have the same arguments and outputs in the same order:
    /// name, kind, type, direction and the words that a `mod` line gives. Documentation,
    /// class, warning, symbols, quantities, units, ranges and defaults do not count,
    /// since a firmware does not contain them. The diagnostics are at the descriptions of
    /// these modules, sorted for output.
    pub fn check_compatible<'n>(
        &self,
        found: &Self,
        names: impl IntoIterator<Item = &'n str>,
    ) -> Vec<Diagnostic> {
        let mut errors = Vec::new();
        for expected in names.into_iter().filter_map(|name| self.get(name)) {
            match found.get(&expected.name) {
                Some(module) => compare(expected, module, &mut errors),
                None => {
                    let headline = format!("Missing module {}", expected.name);
                    errors.push(diagnostic(&expected.location, CODE, headline));
                }
            }
        }
        diagnostic::sort(&mut errors);
        errors
    }

    /// Checks that the module types `names` of these modules measure their
    /// arguments and outputs in the same quantities as those of `found`: a
    /// module that takes milliseconds in place of seconds has the same
    /// interface and another function. The unit that a tool shows does not count: the
    /// values are the same.
    ///
    /// Compares the items with the same name; [`check_compatible`] reports the
    /// others. The diagnostics are at the descriptions of these modules, sorted
    /// for output.
    ///
    /// [`check_compatible`]: Self::check_compatible
    pub fn check_quantities<'n>(
        &self,
        found: &Self,
        names: impl IntoIterator<Item = &'n str>,
    ) -> Vec<Diagnostic> {
        let mut errors = Vec::new();
        for name in names {
            let (Some(expected), Some(found)) = (self.get(name), found.get(name)) else {
                continue;
            };
            let found = quantities_of(found);
            for ((kind, item), quantity, place) in quantities_of(expected) {
                let same = |(key, ..): &&(_, &Quantity, _)| *key == (kind, item);
                if let Some((_, other, _)) = found.iter().find(same)
                    && *other != quantity
                {
                    let headline = format!(
                        "Expected quantity {quantity} of {kind} {item} of {name}, found {other}"
                    );
                    errors.push(diagnostic(place, CODE, headline));
                }
            }
        }
        diagnostic::sort(&mut errors);
        errors
    }
}

/// Returns kind and name, quantity and place of every argument and output that
/// has a quantity.
fn quantities_of(module: &Module) -> Vec<((&str, &str), &Quantity, &Location)> {
    let arguments = module.arguments.iter().filter_map(|argument| {
        let quantity = argument.kind.quantity()?;
        let key = ("argument", argument.name.as_str());
        Some((key, quantity, &argument.location))
    });
    let outputs = module.outputs.iter().filter_map(|output| {
        let quantity = output.signal.quantity()?;
        let key = ("output", output.name.as_str());
        Some((key, quantity, &output.location))
    });
    arguments.chain(outputs).collect()
}

fn compare(expected: &Module, found: &Module, errors: &mut Vec<Diagnostic>) {
    let arguments = List {
        module: expected,
        what: "argument",
        places: expected.arguments.iter().map(|a| &a.location).collect(),
    };
    errors.extend(arguments.first_difference(&arguments_of(expected), &arguments_of(found)));
    let outputs = List {
        module: expected,
        what: "output",
        places: expected.outputs.iter().map(|o| &o.location).collect(),
    };
    errors.extend(outputs.first_difference(&outputs_of(expected), &outputs_of(found)));
}

/// Arguments or outputs of a module.
struct List<'a> {
    module: &'a Module,
    what: &'static str,
    places: Vec<&'a Location>,
}

impl List<'_> {
    /// Reports the first item that differs. The ones after it often differ by
    /// the same change.
    fn first_difference(
        &self,
        expected: &[Signature<'_>],
        found: &[Signature<'_>],
    ) -> Option<Diagnostic> {
        let count = expected.len().max(found.len());
        let index = (0..count).find(|index| expected.get(*index) != found.get(*index))?;
        let show = |list: &[Signature<'_>]| {
            let item = list.get(index);
            item.map_or_else(|| "nothing".to_owned(), Signature::to_string)
        };
        let headline = format!(
            "Expected {} as {} {} of {}, found {}",
            show(expected),
            self.what,
            index + 1,
            self.module.name,
            show(found)
        );
        let location = self.places.get(index).copied();
        let location = location.unwrap_or(&self.module.location);
        Some(diagnostic(location, CODE, headline))
    }
}

fn arguments_of(module: &Module) -> Vec<Signature<'_>> {
    let mut result = Vec::new();
    for argument in &module.arguments {
        result.push(Signature {
            name: &argument.name,
            shape: match &argument.kind {
                ArgumentKind::Peripheral { request, .. } => Shape::Peripheral(request.filter()),
                ArgumentKind::Schedule { port, .. } => Shape::Schedule(port.direction()),
                ArgumentKind::Link { signal, .. } => Shape::Link(signal.link_type()),
                ArgumentKind::Const(constant) => Shape::Const(constant.value_type()),
                ArgumentKind::Text { .. } | ArgumentKind::Instance { .. } => Shape::Text,
            },
            presence: argument.kind.presence(),
        });
    }
    result
}

fn outputs_of(module: &Module) -> Vec<Signature<'_>> {
    let outputs = module.outputs.iter();
    outputs
        .map(|output| Signature {
            name: &output.name,
            shape: Shape::Output(output.signal.link_type()),
            presence: Presence::Required,
        })
        .collect()
}

impl fmt::Display for Signature<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ", self.name)?;
        match self.shape {
            Shape::Peripheral(filter) => write!(f, "peripheral {filter}"),
            Shape::Schedule(direction) => write!(f, "scheduler {direction}"),
            Shape::Link(link_type) => write!(f, "link {link_type}"),
            Shape::Const(value_type) => write!(f, "const {value_type}"),
            Shape::Text => f.write_str("string"),
            Shape::Output(link_type) => write!(f, "{link_type}"),
        }?;
        match self.presence {
            Presence::Required => Ok(()),
            Presence::Optional => f.write_str(" optional"),
            Presence::List(least) => write!(f, " list={}", least.count()),
        }
    }
}
