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

//! Texts of the values that decide the result of a limit.

use nf_core::model::FloatLimit;

use crate::bool_limit::{BoolOutcome, Change, ChangesOutcome, HoldsOutcome, MissingChange};
use crate::limit::{Bounds, Outcome, Point, bounds};
use crate::simulation::LimitResult;

impl LimitResult<'_> {
    /// Returns the values that decide the result, with their times in seconds; `None` for a
    /// passed `holds`.
    pub fn details(&self) -> Option<String> {
        match self {
            Self::Float { limit, outcome } => Some(float_text(limit, *outcome)),
            Self::Bool { outcome, .. } => bool_text(outcome),
        }
    }
}

/// Returns a time in seconds.
fn seconds(time_us: u64) -> f64 {
    time_us as f64 / 1e6
}

fn float_text(limit: &FloatLimit, outcome: Outcome) -> String {
    let bounds = bounds_text(bounds(limit));
    match outcome {
        Outcome::Passed { worst } => format!("worst {}, {bounds}", point_text(worst)),
        Outcome::Failed { first, worst } => {
            let (first, worst) = (point_text(first), point_text(worst));
            format!("first {first}, worst {worst}, {bounds}")
        }
        Outcome::NotFinite { first } => format!("not finite: {}", point_text(first)),
    }
}

fn bool_text(outcome: &BoolOutcome) -> Option<String> {
    Some(match outcome {
        BoolOutcome::Holds(HoldsOutcome::Passed) => return None,
        BoolOutcome::Holds(HoldsOutcome::Failed { first }) => {
            format!("first {}", change_text(*first))
        }
        BoolOutcome::Changes(ChangesOutcome::Passed { changes }) => {
            let changes: Vec<_> = changes.iter().copied().map(change_text).collect();
            format!("changes: {}", changes.join(", "))
        }
        BoolOutcome::Changes(ChangesOutcome::Unexpected(change)) => {
            format!("first difference: unexpected {}", change_text(*change))
        }
        BoolOutcome::Changes(ChangesOutcome::Missing(missing)) => {
            let MissingChange {
                value,
                start_us,
                end_us,
            } = *missing;
            let start = seconds(start_us);
            if start_us == end_us {
                format!("first difference: missing {value} at {start} s")
            } else {
                let end = seconds(end_us);
                format!("first difference: missing {value} from {start} s to {end} s")
            }
        }
    })
}

fn change_text(change: Change) -> String {
    format!("{} at {} s", change.value, seconds(change.time_us))
}

fn point_text(point: Point) -> String {
    format!("{:?} at {} s", point.value, seconds(point.time_us))
}

fn bounds_text(Bounds { min, max }: Bounds) -> String {
    match (min.is_finite(), max.is_finite()) {
        (true, true) => format!("bounds {min:?} to {max:?}"),
        (true, false) => format!("bound {min:?} below"),
        (false, true) => format!("bound {max:?} above"),
        (false, false) => "no bound".to_owned(),
    }
}
