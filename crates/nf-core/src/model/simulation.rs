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

//! Limits of the values of a simulation, which the scenario format and the
//! simulation share.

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

/// Returns whether the extremes of a sine, offset ± amplitude, are finite as
/// an `f32`, the type of the inputs of the firmware.
pub fn is_finite_swing(amplitude: f64, offset: f64) -> bool {
    ((amplitude.abs() + offset.abs()) as f32).is_finite()
}
