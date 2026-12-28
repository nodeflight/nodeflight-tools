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

//! Quantities and their units, `.nfunits`.

use std::collections::BTreeMap;

use nf_kdl::{Node, Spanned, Value};

use super::{Factor, Quantity};
use crate::diagnostic::Diagnostic;
use crate::format::Format;
use crate::reader::{Location, NAME, ParsedFile, Reader};

/// Quantities of a units file, by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Units {
    units: BTreeMap<String, Unit>,
}

/// Quantity with its unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    /// Symbol of the unit, such as `m/s²`.
    pub symbol: String,
    pub doc: String,
    pub location: Location,
}

impl Units {
    /// Returns the quantity `name`.
    pub fn get(&self, name: &str) -> Option<&Unit> {
        self.units.get(name)
    }

    /// Returns the quantities with their names, sorted.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Unit)> {
        self.units.iter().map(|(name, unit)| (name.as_str(), unit))
    }

    /// Returns the unit of a quantity, such as `rad/s`; empty for a value without one.
    /// A quantity with a variable or without a unit in the catalog has its own words.
    pub fn symbol_of(&self, quantity: &Quantity) -> String {
        let symbols = quantity.powers().map(|(factor, power)| match factor {
            Factor::Named(name) => Some((self.get(name)?.symbol.as_str(), power)),
            Factor::Variable(_) => None,
        });
        let Some(symbols) = symbols.collect::<Option<Vec<_>>>() else {
            return quantity.to_string();
        };
        let side = |is_above: bool| {
            let side = symbols.iter().filter(|(_, power)| (*power > 0) == is_above);
            let side = side.map(|(symbol, power)| match power.unsigned_abs() {
                1 => (*symbol).to_owned(),
                power => format!("{symbol}^{power}"),
            });
            side.collect::<Vec<_>>()
        };
        let (above, below) = (side(true), side(false));
        let above = if above.is_empty() && !below.is_empty() {
            "1".to_owned()
        } else {
            above.join("·")
        };
        below
            .iter()
            .fold(above, |text, unit| format!("{text}/{unit}"))
    }
}

/// Reads a units file.
pub(super) fn read(file: &ParsedFile<'_>, errors: &mut Vec<Diagnostic>) -> Option<Units> {
    file.read(Format::Units, errors, |reader, header, nodes| {
        let mut units = BTreeMap::new();
        for node in nodes {
            if node.name().value.as_str() != "unit" {
                reader.unknown_node(node);
            } else if let Some((name, unit)) = unit(reader, node) {
                if units.contains_key(&name) {
                    reader.duplicate(node.name().span, "unit", &name);
                }
                units.insert(name, unit);
            }
        }
        if nodes.is_empty() {
            reader.missing_node(header, "unit");
        }
        Some(Units { units })
    })
}

fn unit(reader: &mut Reader<'_>, node: &Node) -> Option<(String, Unit)> {
    let argument = reader.arguments(node).map(|[value]| value);
    let name = argument.and_then(|value| name(reader, value));
    reader.properties(node, &["symbol"]);
    reader.children(node, &["doc"]);
    let symbol = reader.required(node, "symbol");
    let symbol = symbol.and_then(|value| reader.filled_text(&value, "symbol"));
    let doc = reader.doc(node);
    let unit = Unit {
        symbol: symbol?,
        doc: doc?,
        location: reader.location(argument?),
    };
    Some((name?, unit))
}

fn name(reader: &mut Reader<'_>, value: &Spanned<Value>) -> Option<String> {
    let name = reader.identifier(value)?;
    // An expression cannot name it: the letter is a variable there.
    if matches!(name.as_bytes(), [b'a'..=b'z']) {
        let headline = format!("Invalid unit name {name}, one letter is a variable");
        reader.error(value.span, NAME, headline);
        return None;
    }
    Some(name)
}
