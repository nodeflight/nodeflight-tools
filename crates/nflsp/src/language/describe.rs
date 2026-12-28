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

//! Documentation of the items of a catalog, as Markdown.

use nf_core::catalog::{
    Argument, ArgumentKind, Bounds, Catalog, Constant, Factor, Module, Number, Omission, Output,
    PeripheralType, Quantity, SchedulePort, Signal, Units,
};

/// Returns the unit of a quantity, such as `rad/s²`; `None` for one without
/// unit, with a variable or with a name that is not known.
pub fn unit(quantity: &Quantity, units: Option<&Units>) -> Option<String> {
    let power = |symbol: &str, power: i32| {
        const DIGITS: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
        let mut text = symbol.to_owned();
        if power != 1 {
            let digits = power.to_string();
            text.extend(
                digits
                    .bytes()
                    .map(|digit| DIGITS[usize::from(digit - b'0')]),
            );
        }
        text
    };
    let mut above = Vec::new();
    let mut below = Vec::new();
    for (factor, exponent) in quantity.powers() {
        let Factor::Named(name) = factor else {
            return None;
        };
        let symbol = &units?.get(name)?.symbol;
        if exponent > 0 {
            above.push(power(symbol, exponent));
        } else {
            below.push(power(symbol, exponent.saturating_neg()));
        }
    }
    if above.is_empty() && below.is_empty() {
        return None;
    }
    let mut text = if above.is_empty() {
        "1".to_owned()
    } else {
        above.join("·")
    };
    for symbol in below {
        text += "/";
        text += &symbol;
    }
    Some(text)
}

/// Returns a quantity with its unit, `angle/time [rad/s]`.
pub fn quantity(quantity: &Quantity, units: Option<&Units>) -> String {
    match unit(quantity, units) {
        Some(unit) => format!("{quantity} [{unit}]"),
        None => quantity.to_string(),
    }
}

fn range<T: Number>(bounds: &Bounds<T>) -> Option<String> {
    (bounds.min.is_some() || bounds.max.is_some()).then(|| format!("range {bounds}"))
}

fn numeric<T: Number>(
    kind: &str,
    of: &Quantity,
    bounds: &Bounds<T>,
    units: Option<&Units>,
) -> Vec<String> {
    let mut parts = vec![format!("{kind} {}", quantity(of, units))];
    parts.extend(range(bounds));
    parts
}

fn signal(signal: &Signal, units: Option<&Units>) -> Vec<String> {
    match signal {
        Signal::Float(n) => numeric("float", n.quantity.quantity(), &n.range, units),
        Signal::Floats { quantity: own, .. } => {
            vec![format!(
                "{} {}",
                signal.link_type(),
                quantity(own.quantity(), units)
            )]
        }
        Signal::Int(n) => numeric("int", &n.quantity, &n.range, units),
        Signal::Bool => vec!["bool".to_owned()],
        Signal::Arming => vec!["arming".to_owned()],
    }
}

fn omission<T: ToString>(omission: &Omission<T>) -> Option<String> {
    match omission {
        Omission::Invalid => None,
        Omission::Default(value) => Some(format!("default {}", value.to_string())),
        Omission::Dash => Some("optional".to_owned()),
    }
}

/// Returns kind, type, quantity, range, marks and default of an argument in one line.
pub fn argument_kind(kind: &ArgumentKind, units: Option<&Units>) -> String {
    let (word, mut parts, last) = match kind {
        ArgumentKind::Peripheral { accepts, .. } => ("peripheral", vec![accepts.to_string()], None),
        ArgumentKind::Schedule { port, .. } => {
            let mut parts = vec![port.direction().to_string()];
            if let SchedulePort::Out { rate: Some(rate) } = port {
                parts.push(format!("{rate} Hz"));
            }
            ("schedule", parts, None)
        }
        ArgumentKind::Link {
            signal: s,
            downsample,
            ..
        } => {
            let mut parts = signal(s, units);
            if *downsample {
                parts.push("downsample".to_owned());
            }
            ("link", parts, None)
        }
        ArgumentKind::Const(constant) => {
            let (parts, last) = match constant {
                Constant::Float {
                    numeric: n,
                    omission: o,
                } => (
                    numeric("float", n.quantity.quantity(), &n.range, units),
                    omission(o),
                ),
                Constant::Int {
                    numeric: n,
                    omission: o,
                } => (numeric("int", &n.quantity, &n.range, units), omission(o)),
                Constant::Bool { omission: o } => (vec!["bool".to_owned()], omission(o)),
            };
            ("const", parts, last)
        }
        ArgumentKind::Text { .. } => ("string", Vec::new(), None),
    };
    match last {
        Some(last) => parts.push(last),
        None if kind.is_optional() && !matches!(kind, ArgumentKind::Const(_)) => {
            parts.push("optional".to_owned());
        }
        None => {}
    }
    format!("{word} {}", parts.join(", ")).trim_end().to_owned()
}

/// Returns type, quantity and range of an output in one line.
pub fn output_kind(output: &Output, units: Option<&Units>) -> String {
    signal(&output.signal, units).join(", ")
}

/// Returns a heading, a line of facts and the text of the description.
pub fn section(kind: &str, name: &str, facts: &str, doc: &str) -> String {
    let mut text = format!("**{kind}** `{name}`");
    for part in [facts, doc] {
        if !part.is_empty() {
            text += "\n\n";
            text += part;
        }
    }
    text
}

/// Returns the text of a module before the description: its warning.
pub fn warning(module: &Module) -> String {
    let warning = module.warning.as_ref();
    warning.map_or_else(String::new, |text| format!("**Warning:** {text}\n\n"))
}

/// Returns the description of a module after its warning.
pub fn module_doc(module: &Module) -> String {
    warning(module) + &module.doc
}

pub fn module(module: &Module, catalog: &Catalog) -> String {
    let units = catalog.units();
    let mut list = String::new();
    for argument in &module.arguments {
        let kind = argument_kind(&argument.kind, units);
        list += &format!("\n- `{}`: {kind}", argument.name);
    }
    for output in &module.outputs {
        let kind = output_kind(output, units);
        list += &format!("\n- output `{}`: {kind}", output.name);
    }
    let class = module.class.map(|class| format!("class {class}"));
    let class = class.unwrap_or_default();
    let doc = format!("{}\n{list}", module.doc);
    warning(module) + &section("module", &module.name, &class, &doc)
}

pub fn argument(module: &Module, argument: &Argument, catalog: &Catalog) -> String {
    let name = format!("{}.{}", module.name, argument.name);
    let kind = argument_kind(&argument.kind, catalog.units());
    section("argument", &name, &kind, &argument.doc)
}

pub fn output(module: &Module, output: &Output, catalog: &Catalog) -> String {
    let name = format!("{}.{}", module.name, output.name);
    let kind = output_kind(output, catalog.units());
    section("output", &name, &kind, &output.doc)
}

pub fn peripheral(peripheral: &PeripheralType) -> String {
    let slots = peripheral.slots.iter();
    let slots = slots.map(|slot| format!("\n- `{}`: {}", slot.name, slot.kind.as_str()));
    let doc = format!("{}\n{}", peripheral.doc, slots.collect::<String>());
    let facts = format!("interface {}", peripheral.interface);
    section("peripheral type", &peripheral.name, &facts, doc.trim_end())
}
