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

//! Values of a simulation and their limits, which the scenario format and the
//! simulation share.

use std::fmt;

/// Lowest frequency of a sine or a chirp, in Hz. It keeps the ratio of the two
/// frequencies of a chirp within the range of `exp`.
pub const MIN_FREQUENCY: f64 = 1e-9;

/// Lowest rate of a schedule that a `sch_sim` drives, in Hz.
pub const MIN_SCHEDULE_RATE: i32 = 1;
/// Highest rate of a schedule that a `sch_sim` drives, in Hz.
pub const MAX_SCHEDULE_RATE: i32 = 1_000_000;

/// Shortest simulated time in seconds: one microsecond, the unit of the
/// simulated clock.
pub const MIN_DURATION: f64 = 1e-6;
/// Longest simulated time in whole seconds: the clock has 64 bits.
pub const MAX_DURATION: f64 = 18_446_744_073_709.0;

/// Latest time of a pause in seconds: `sch_sim_pause` takes microseconds as an
/// `i32`.
pub const MAX_PAUSE_TIME: f64 = i32::MAX as f64 / 1e6;

/// Time in which a schedule of a `sch_sim` skips its runs, in whole microseconds.
/// A run that is due at the start is skipped, one that is due at the end is not.
///
/// The end is after the start. Pauses compare by their start, then by their end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pause {
    after_us: u32,
    until_us: u32,
}

impl Pause {
    /// Returns the pause between two times in microseconds; `None` when
    /// `sch_sim_pause` does not take them.
    pub fn new(after_us: u32, until_us: u32) -> Option<Self> {
        let is_valid = after_us < until_us && until_us <= i32::MAX.unsigned_abs();
        is_valid.then_some(Self { after_us, until_us })
    }

    pub fn after_us(self) -> u32 {
        self.after_us
    }

    pub fn until_us(self) -> u32 {
        self.until_us
    }

    /// Returns whether both pauses skip the runs of some time.
    pub fn overlaps(self, other: Self) -> bool {
        self.after_us < other.until_us && other.after_us < self.until_us
    }
}

impl fmt::Display for Pause {
    /// Writes the times in seconds.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [after, until] = [self.after_us, self.until_us].map(|us| f64::from(us) / 1e6);
        write!(f, "{after} to {until}")
    }
}

/// Pauses of one schedule, in the order of time and without overlap. One can start
/// at the end of another.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pauses(Vec<Pause>);

impl Pauses {
    /// Adds a pause, or returns the first one that it overlaps.
    pub fn insert(&mut self, pause: Pause) -> Result<(), Pause> {
        if let Some(other) = self.iter().find(|other| other.overlaps(pause)) {
            return Err(other);
        }
        let place = self.0.partition_point(|other| *other < pause);
        self.0.insert(place, pause);
        Ok(())
    }

    /// Returns the pauses in the order of time.
    pub fn iter(&self) -> impl Iterator<Item = Pause> {
        self.0.iter().copied()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Returns a time in seconds as microseconds; `None` when it is not the binary64
/// value nearest to a whole number of them.
pub fn whole_microseconds(seconds: f64) -> Option<u32> {
    let microseconds = (seconds * 1e6).round();
    let is_whole = microseconds / 1e6 == seconds && (0.0..=u32::MAX.into()).contains(&microseconds);
    is_whole.then_some(microseconds as u32)
}

/// Returns whether the extremes of a sine, offset ± amplitude, are finite as
/// an `f32`, the type of the inputs of the firmware.
pub fn is_finite_swing(amplitude: f64, offset: f64) -> bool {
    ((amplitude.abs() + offset.abs()) as f32).is_finite()
}
