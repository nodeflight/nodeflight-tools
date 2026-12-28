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

//! Limits of a scenario on the values of a bool signal.

use std::error::Error;
use std::fmt;

use nf_core::model::{At, BoolLimit, Real};

use crate::clock::Run;
use crate::limit::{EmptyWindow, is_within};

/// Value that a bool signal has from a run on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    /// Due time of the run in microseconds.
    pub time_us: u64,
    pub value: bool,
}

/// Result of a limit on the samples of a bool signal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoolOutcome {
    Holds(HoldsOutcome),
    Changes(ChangesOutcome),
}

/// Result of `holds`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldsOutcome {
    Passed,
    Failed {
        /// First sample with the other value.
        first: Change,
    },
}

/// Result of `changes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangesOutcome {
    Passed {
        /// Every change of the signal.
        changes: Vec<Change>,
    },
    /// The first difference is a change that the limit does not have.
    Unexpected(Change),
    /// The first difference is a change that the signal does not have.
    Missing(MissingChange),
}

/// Change that is not there in its time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingChange {
    /// Value that the signal does not take.
    pub value: bool,
    /// Due time of the first run of the time in microseconds.
    pub start_us: u64,
    /// Due time of the last run of the time in microseconds.
    pub end_us: u64,
}

/// Reason why a limit on a bool signal has no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoolLimitError {
    EmptyWindow(EmptyWindow),
    /// The signal has no sample at or after the time of a change.
    MissingSample(Real),
    /// One sample can have the changes of both times.
    Overlap(Real, Real),
}

impl From<EmptyWindow> for BoolLimitError {
    fn from(error: EmptyWindow) -> Self {
        Self::EmptyWindow(error)
    }
}

impl BoolOutcome {
    pub fn is_passed(&self) -> bool {
        matches!(
            self,
            Self::Holds(HoldsOutcome::Passed) | Self::Changes(ChangesOutcome::Passed { .. })
        )
    }
}

/// Checks a limit on all samples of a bool signal, in the order of time.
pub fn evaluate_bool(
    limit: &BoolLimit,
    samples: impl IntoIterator<Item = (Run, bool)>,
) -> Result<BoolOutcome, BoolLimitError> {
    let samples: Vec<_> = samples.into_iter().collect();
    Ok(match limit {
        BoolLimit::Holds {
            value,
            after,
            until,
        } => {
            let covered = samples.iter();
            let mut covered =
                covered.filter(|(run, _)| is_within(after, until.as_ref(), run.seconds));
            BoolOutcome::Holds(holds(value.value, &mut covered)?)
        }
        BoolLimit::Changes {
            times,
            from,
            within,
        } => {
            let windows = windows(times, within, &samples)?;
            BoolOutcome::Changes(changes(from.value, &windows, &samples))
        }
    })
}

fn holds<'a>(
    expected: bool,
    samples: &mut impl Iterator<Item = &'a (Run, bool)>,
) -> Result<HoldsOutcome, EmptyWindow> {
    let mut samples = samples.peekable();
    if samples.peek().is_none() {
        return Err(EmptyWindow);
    }
    Ok(match samples.find(|(_, value)| *value != expected) {
        Some(&(run, value)) => HoldsOutcome::Failed {
            first: Change {
                time_us: run.time_us,
                value,
            },
        },
        None => HoldsOutcome::Passed,
    })
}

/// Samples that can have a change, by their indices.
struct Window {
    first: usize,
    last: usize,
}

/// Finds the samples of each change, which are different ones.
fn windows(
    times: &[At<Real>],
    within: &At<Real>,
    samples: &[(Run, bool)],
) -> Result<Vec<Window>, BoolLimitError> {
    let mut windows: Vec<Window> = Vec::new();
    let mut earlier: Option<&Real> = None;
    for At { value: time, .. } in times {
        let first = samples.partition_point(|(run, _)| run.seconds < time.exact());
        let Some((start, _)) = samples.get(first) else {
            return Err(BoolLimitError::MissingSample(time.clone()));
        };
        // The distance of two times in microseconds has no error of a sum of
        // binary fractions.
        let is_late = |run: &Run| (run.time_us - start.time_us) as f64 / 1e6 > within.value.exact();
        let count = samples[first..].partition_point(|(run, _)| !is_late(run));
        if let (Some(before), Some(earlier)) = (windows.last(), earlier)
            && first <= before.last
        {
            return Err(BoolLimitError::Overlap(earlier.clone(), time.clone()));
        }
        // The first sample is never late.
        let last = first + count.saturating_sub(1);
        windows.push(Window { first, last });
        earlier = Some(time);
    }
    Ok(windows)
}

/// Compares the changes of the samples with one change per window, up to the
/// first difference.
fn changes(from: bool, windows: &[Window], samples: &[(Run, bool)]) -> ChangesOutcome {
    let mut changes = Vec::new();
    let mut current = from;
    let mut windows = windows.iter().peekable();
    for (index, &(run, value)) in samples.iter().enumerate() {
        if value != current {
            let change = Change {
                time_us: run.time_us,
                value,
            };
            if windows.next_if(|window| window.first <= index).is_none() {
                return ChangesOutcome::Unexpected(change);
            }
            changes.push(change);
            current = value;
        } else if let Some(window) = windows.next_if(|window| window.last == index) {
            return ChangesOutcome::Missing(MissingChange {
                value: !current,
                start_us: samples[window.first].0.time_us,
                end_us: run.time_us,
            });
        }
    }
    ChangesOutcome::Passed { changes }
}

impl fmt::Display for BoolLimitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyWindow(error) => error.fmt(f),
            Self::MissingSample(time) => {
                write!(f, "[check error]: Missing sample from time {time} on")
            }
            Self::Overlap(earlier, time) => write!(
                f,
                "[check error]: Overlapping samples of times {earlier} and {time}"
            ),
        }
    }
}

impl Error for BoolLimitError {}
