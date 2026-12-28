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

//! Limits of a scenario on the values of a float signal.
//!
//! The values of the firmware are binary32, and so are the bounds that a limit
//! gives: a signal that is set to `0.1` reaches the bound `0.1`. A bound that is
//! computed from several numbers is rounded once, at the end.

use std::error::Error;
use std::fmt;

use nf_core::model::{At, FloatLimit, Real};

use crate::clock::Run;

/// Lowest and highest value that pass. An open side is infinite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub min: f32,
    pub max: f32,
}

/// Value of a signal at a run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// Due time of the run in microseconds.
    pub time_us: u64,
    pub value: f32,
}

/// Result of a limit on the samples of a signal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    Passed {
        /// First of the values nearest to a bound.
        worst: Point,
    },
    Failed {
        /// First value beyond a bound.
        first: Point,
        /// First of the values farthest beyond a bound.
        worst: Point,
    },
    /// The signal has a value that is not finite, in the time of the limit or
    /// outside of it.
    NotFinite { first: Point },
}

/// The signal has no sample in the time of a limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmptyWindow;

impl Bounds {
    /// Returns the distance of a finite value to the nearer bound, below 0 for a
    /// value beyond it.
    fn margin(self, value: f32) -> f64 {
        let value = f64::from(value);
        (f64::from(self.max) - value).min(value - f64::from(self.min))
    }
}

impl Outcome {
    pub fn is_passed(&self) -> bool {
        matches!(self, Self::Passed { .. })
    }
}

/// Returns the bounds that a limit gives.
pub fn bounds(limit: &FloatLimit) -> Bounds {
    match limit {
        FloatLimit::Range { bounds, .. } => Bounds {
            min: bounds
                .min()
                .map_or(f32::NEG_INFINITY, |min| min.value.get()),
            max: bounds.max().map_or(f32::INFINITY, |max| max.value.get()),
        },
        FloatLimit::Settle { to, tolerance, .. } => {
            let (to, tolerance) = (to.value.exact(), tolerance.value.exact());
            Bounds {
                min: (to - tolerance) as f32,
                max: (to + tolerance) as f32,
            }
        }
        FloatLimit::Overshoot { from, to, max, .. } => {
            let (from, to) = (from.value.exact(), to.value.exact());
            let bound = (to + max.value.exact() * (to - from)) as f32;
            if to > from {
                Bounds {
                    min: f32::NEG_INFINITY,
                    max: bound,
                }
            } else {
                Bounds {
                    min: bound,
                    max: f32::INFINITY,
                }
            }
        }
    }
}

/// Returns whether a time in seconds is one of the limit.
fn covers(limit: &FloatLimit, seconds: f64) -> bool {
    match limit {
        FloatLimit::Range { after, until, .. } => is_within(after, until.as_ref(), seconds),
        FloatLimit::Settle { after, .. } | FloatLimit::Overshoot { after, .. } => {
            is_within(after, None, seconds)
        }
    }
}

/// Returns whether a time in seconds lies between two others, which belong to
/// it.
pub(crate) fn is_within(after: &At<Real>, until: Option<&At<Real>>, seconds: f64) -> bool {
    let is_early = seconds < after.value.exact();
    !is_early && until.is_none_or(|until| seconds <= until.value.exact())
}

/// Checks a limit on all samples of a signal, in the order of time.
pub fn evaluate(
    limit: &FloatLimit,
    samples: impl IntoIterator<Item = (Run, f32)>,
) -> Result<Outcome, EmptyWindow> {
    let bounds = bounds(limit);
    let mut worst: Option<(f64, Point)> = None;
    let mut first = None;
    let mut not_finite = None;
    let mut is_empty = true;
    for (run, value) in samples {
        let is_covered = covers(limit, run.seconds);
        is_empty &= !is_covered;
        let point = Point {
            time_us: run.time_us,
            value,
        };
        if !value.is_finite() {
            not_finite.get_or_insert(point);
        } else if is_covered {
            let margin = bounds.margin(value);
            if margin < 0.0 {
                first.get_or_insert(point);
            }
            if worst.is_none_or(|(least, _)| margin < least) {
                worst = Some((margin, point));
            }
        }
    }
    match (not_finite, first, worst) {
        _ if is_empty => Err(EmptyWindow),
        (Some(first), ..) => Ok(Outcome::NotFinite { first }),
        (None, Some(first), Some((_, worst))) => Ok(Outcome::Failed { first, worst }),
        (None, None, Some((_, worst))) => Ok(Outcome::Passed { worst }),
        (None, _, None) => Err(EmptyWindow),
    }
}

impl fmt::Display for EmptyWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[check error]: Missing samples in time of limit")
    }
}

impl Error for EmptyWindow {}
