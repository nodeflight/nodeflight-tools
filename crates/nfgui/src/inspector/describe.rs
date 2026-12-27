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

//! Texts for types, quantities and ranges.

use nf_core::catalog::{
    ArgumentKind, Constant, Factor, Number, Numeric, Omission, Quantity, Signal, Units,
};

/// Returns the unit of a quantity, such as `rad/s`; empty for a value without one.
/// A quantity with a variable or without a unit in the catalog has its own words.
pub(super) fn unit(units: &Units, quantity: &Quantity) -> String {
    let symbols = quantity.powers().map(|(factor, power)| match factor {
        Factor::Named(name) => Some((units.get(name)?.symbol.as_str(), power)),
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

/// Returns the parts that are there, separated by commas.
fn list(parts: impl IntoIterator<Item = Option<String>>) -> String {
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

fn quantity(quantity: &Quantity) -> Option<String> {
    (!quantity.is_dimensionless()).then(|| quantity.to_string())
}

fn range<T: Number>(numeric: &Numeric<T>) -> Option<String> {
    let range = numeric.range;
    let has_limit = range.min.is_some() || range.max.is_some();
    has_limit.then(|| format!("{range}"))
}

/// Returns type, quantity and range.
pub(super) fn signal(signal: &Signal) -> String {
    match signal {
        Signal::Float(n) => list([Some("float".to_owned()), quantity(&n.quantity), range(n)]),
        Signal::Int(n) => list([Some("int".to_owned()), quantity(&n.quantity), range(n)]),
        Signal::Bool => "bool".to_owned(),
        Signal::Arming => "arming".to_owned(),
    }
}

fn omission<T: ToString>(omission: &Omission<T>) -> Option<String> {
    match omission {
        Omission::Invalid => None,
        Omission::Default(value) => Some(format!("default {}", value.to_string())),
        Omission::Dash => Some("optional".to_owned()),
    }
}

/// Returns what an argument takes.
pub(super) fn argument(kind: &ArgumentKind) -> String {
    let word = match kind {
        ArgumentKind::Peripheral { accepts, .. } => format!("peripheral, {accepts}"),
        ArgumentKind::Schedule { direction, .. } => format!("schedule, {direction}"),
        ArgumentKind::Text { .. } => "text".to_owned(),
        ArgumentKind::Link { signal: own, .. } => signal(own),
        ArgumentKind::Const(constant) => {
            return match constant {
                Constant::Float {
                    numeric: n,
                    omission: o,
                } => list([
                    Some("float".to_owned()),
                    quantity(&n.quantity),
                    range(n),
                    omission(o),
                ]),
                Constant::Int {
                    numeric: n,
                    omission: o,
                } => list([
                    Some("int".to_owned()),
                    quantity(&n.quantity),
                    range(n),
                    omission(o),
                ]),
                Constant::Bool { omission: o } => list([Some("bool".to_owned()), omission(o)]),
            };
        }
    };
    let optional = kind.is_optional().then(|| "optional".to_owned());
    list([Some(word), optional])
}

/// Returns whether the compiler needs a value for an argument.
pub(super) fn is_required(kind: &ArgumentKind) -> bool {
    let has_default = match kind {
        ArgumentKind::Const(Constant::Float { omission, .. }) => {
            matches!(omission, Omission::Default(_))
        }
        ArgumentKind::Const(Constant::Int { omission, .. }) => {
            matches!(omission, Omission::Default(_))
        }
        ArgumentKind::Const(Constant::Bool { omission }) => {
            matches!(omission, Omission::Default(_))
        }
        _ => false,
    };
    !has_default && !kind.is_optional()
}
