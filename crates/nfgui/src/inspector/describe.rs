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
    ArgumentKind, Bounds, Constant, Measure, Number, Numeric, Omission, Quantity, SchedulePort,
    Signal,
};

/// Returns the parts that are there, separated by commas.
fn list(parts: impl IntoIterator<Item = Option<String>>) -> String {
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

fn quantity(quantity: &Quantity) -> Option<String> {
    (!quantity.is_dimensionless()).then(|| quantity.to_string())
}

/// Returns the quantity of a float, with the unit of the numbers beside it when the
/// description chooses one.
pub(super) fn measure(measure: &Measure) -> Option<String> {
    let quantity = quantity(measure.quantity())?;
    Some(match measure.unit() {
        Some(unit) => format!("{quantity} ({unit})"),
        None => quantity,
    })
}

fn has_limit<T: Number>(range: &Bounds<T>) -> bool {
    range.min.is_some() || range.max.is_some()
}

/// Returns type, quantity and range of a float.
fn float(numeric: &Numeric<f32, Measure>) -> [Option<String>; 3] {
    let own = &numeric.quantity;
    let range = has_limit(&numeric.range).then(|| own.range(&numeric.range));
    [Some("float".to_owned()), measure(own), range]
}

/// Returns type, quantity and range of a whole number.
fn int(numeric: &Numeric<i32>) -> [Option<String>; 3] {
    let range = has_limit(&numeric.range).then(|| numeric.range.to_string());
    [Some("int".to_owned()), quantity(&numeric.quantity), range]
}

/// Returns type, quantity and range.
pub(super) fn signal(signal: &Signal) -> String {
    match signal {
        Signal::Float(numeric) => list(float(numeric)),
        Signal::Floats { quantity, .. } => {
            list([Some(signal.link_type().to_string()), measure(quantity)])
        }
        Signal::Int(numeric) => list(int(numeric)),
        Signal::Bool => "bool".to_owned(),
        Signal::Arming => "arming".to_owned(),
        Signal::Heartbeat => "heartbeat".to_owned(),
    }
}

fn omission<T>(omission: &Omission<T>, text: impl Fn(&T) -> String) -> Option<String> {
    match omission {
        Omission::Invalid => None,
        Omission::Default(value) => Some(format!("default {}", text(value))),
        Omission::Dash => Some("optional".to_owned()),
    }
}

/// Returns what an argument takes.
pub(super) fn argument(kind: &ArgumentKind) -> String {
    let word = match kind {
        ArgumentKind::Peripheral { request, .. } => format!("peripheral, {}", request.filter()),
        ArgumentKind::Schedule { port, .. } => {
            let more = match port {
                SchedulePort::In { any_stage } => any_stage.then(|| "any stage".to_owned()),
                SchedulePort::Out { rate } => rate.map(|rate| format!("{rate} Hz")),
            };
            list([Some(format!("schedule, {}", port.direction())), more])
        }
        ArgumentKind::Text { .. } => "text".to_owned(),
        ArgumentKind::Instance { module } => format!("name of a {module} block"),
        ArgumentKind::Link {
            signal: own,
            downsample,
            ..
        } => list([
            Some(signal(own)),
            downsample.then(|| "downsample".to_owned()),
            kind.least().map(|least| format!("list of {least}")),
        ]),
        ArgumentKind::Const(constant) => {
            return match constant {
                Constant::Float {
                    numeric,
                    omission: own,
                } => {
                    let default = omission(own, |value| numeric.quantity.number(*value));
                    list(float(numeric).into_iter().chain([default]))
                }
                Constant::Int {
                    numeric,
                    omission: own,
                } => {
                    let default = omission(own, ToString::to_string);
                    list(int(numeric).into_iter().chain([default]))
                }
                Constant::Bool { omission: own } => {
                    list([Some("bool".to_owned()), omission(own, ToString::to_string)])
                }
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
