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

//! Signals: values as functions of the simulated time, computed in `f64`.
//!
//! [`FloatSignal::Constant`], [`FloatSignal::Step`], [`FloatSignal::Ramp`] and
//! [`FloatSignal::Playback`] use the operations of IEEE 754 alone, so they have
//! the same values on every machine. [`FloatSignal::Sine`] and
//! [`FloatSignal::Chirp`] use `sin`, `ln` and `exp_m1`, whose last bits the
//! standard library leaves to the platform: after the rounding to `f32`, a sample
//! can differ in its last bit between two platforms or versions of Rust.

use std::f64::consts::TAU;

use nf_core::compile::scenario::SignalType;
use nf_core::model::simulation::is_finite_swing;
use nf_record::Value;

use crate::clock::Run;
use crate::playback::Playback;
use crate::value::{Frequency, Level, SimulatedTime, Time, ValueError};

/// Value of an input over time.
#[derive(Debug, Clone, PartialEq)]
pub enum Signal {
    Float(FloatSignal),
    Bool(BoolSignal),
}

/// Bool over time.
#[derive(Debug, Clone, PartialEq)]
pub enum BoolSignal {
    Constant(bool),
    /// `from` before the first of the times, the other value from each time on.
    Switch {
        from: bool,
        times: Vec<Time>,
    },
    Playback(Playback<bool>),
}

/// Number over time.
#[derive(Debug, Clone, PartialEq)]
pub enum FloatSignal {
    Constant(Level),
    /// `from` before the time `at`, `to` from then on.
    Step {
        at: Time,
        from: Level,
        to: Level,
    },
    /// `from` before the window, a straight line within it, `to` after it.
    Ramp {
        window: Window,
        from: Level,
        to: Level,
    },
    /// Starts at the offset, upwards for an amplitude above 0.
    Sine {
        frequency: Frequency,
        swing: Swing,
    },
    Chirp(Chirp),
    Playback(Playback<f32>),
}

/// Time from a start to a later end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    start: Time,
    end: Time,
}

impl Window {
    pub fn new(start: Time, end: Time) -> Result<Self, ValueError> {
        if start < end {
            Ok(Self { start, end })
        } else {
            let (start, end) = (start.seconds(), end.seconds());
            Err(ValueError::Window { start, end })
        }
    }

    /// Returns the part of the window before a time, 0 to 1.
    fn progress(&self, seconds: f64) -> f64 {
        let (start, end) = (self.start.seconds(), self.end.seconds());
        ((seconds - start) / (end - start)).clamp(0.0, 1.0)
    }
}

/// Amplitude and offset of a sine. Offset ± amplitude is finite, also as an
/// `f32`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Swing {
    amplitude: f64,
    offset: f64,
}

impl Swing {
    pub fn new(amplitude: f64, offset: f64) -> Result<Self, ValueError> {
        if is_finite_swing(amplitude, offset) {
            Ok(Self { amplitude, offset })
        } else {
            Err(ValueError::Swing { amplitude, offset })
        }
    }

    /// Returns the value after a number of periods.
    fn at(&self, periods: f64) -> f64 {
        // The angle stays small, where `sin` is exact to the last bits.
        self.offset + self.amplitude * (TAU * periods.fract()).sin()
    }
}

/// Sine whose frequency goes from one value to another by equal factors in equal
/// times. It starts at the offset, and keeps the last frequency after its
/// duration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chirp {
    pub from: Frequency,
    pub to: Frequency,
    pub duration: SimulatedTime,
    pub swing: Swing,
}

impl Chirp {
    /// Returns the number of periods from time 0 on: the integral of the
    /// frequency `from * (to / from)^(t / duration)`.
    fn periods(&self, seconds: f64) -> f64 {
        let (from, to) = (self.from.hertz(), self.to.hertz());
        let duration = self.duration.seconds();
        let sweep = seconds.min(duration);
        let growth = to.ln() - from.ln();
        let exponent = growth * (sweep / duration);
        // `exp_m1(x) / x` tends to 1 for a small x, where the division fails.
        let mean = if exponent == 0.0 {
            1.0
        } else {
            exponent.exp_m1() / exponent
        };
        from * sweep * mean + to * (seconds - sweep)
    }
}

impl From<FloatSignal> for Signal {
    fn from(signal: FloatSignal) -> Self {
        Self::Float(signal)
    }
}

impl From<BoolSignal> for Signal {
    fn from(signal: BoolSignal) -> Self {
        Self::Bool(signal)
    }
}

impl Signal {
    pub fn signal_type(&self) -> SignalType {
        match self {
            Self::Float(_) => SignalType::Float,
            Self::Bool(_) => SignalType::Bool,
        }
    }

    /// Returns the highest frequency; `None` for a signal that is no sine.
    pub(crate) fn highest_frequency(&self) -> Option<f64> {
        match self {
            Self::Float(signal) => signal.highest_frequency(),
            Self::Bool(_) => None,
        }
    }

    /// Returns the value at a run.
    pub(crate) fn at(&self, run: Run) -> Value {
        match self {
            Self::Float(signal) => Value::Float(signal.at(run)),
            Self::Bool(signal) => Value::Bool(signal.at(run)),
        }
    }
}

impl BoolSignal {
    fn at(&self, run: Run) -> bool {
        match self {
            Self::Constant(value) => *value,
            Self::Switch { from, times } => {
                let past = times.iter().filter(|time| time.seconds() <= run.seconds);
                from ^ (past.count() % 2 == 1)
            }
            Self::Playback(playback) => playback.at(run.time_us),
        }
    }
}

impl FloatSignal {
    /// Returns the highest frequency; `None` for a signal that is no sine.
    fn highest_frequency(&self) -> Option<f64> {
        match self {
            Self::Sine { frequency, .. } => Some(frequency.hertz()),
            Self::Chirp(chirp) => Some(chirp.from.hertz().max(chirp.to.hertz())),
            Self::Constant(_) | Self::Step { .. } | Self::Ramp { .. } | Self::Playback(_) => None,
        }
    }

    /// Returns the value at a run, whose due time is given in both forms of
    /// [`Run`].
    fn at(&self, run: Run) -> f32 {
        let seconds = run.seconds;
        let value = match self {
            Self::Constant(level) => level.get(),
            Self::Step { at, from, to } => {
                if seconds < at.seconds() {
                    from.get()
                } else {
                    to.get()
                }
            }
            Self::Ramp { window, from, to } => {
                let part = window.progress(seconds);
                // Exact at both ends.
                from.get() * (1.0 - part) + to.get() * part
            }
            Self::Sine { frequency, swing } => swing.at(frequency.hertz() * seconds),
            Self::Chirp(chirp) => chirp.swing.at(chirp.periods(seconds)),
            Self::Playback(playback) => return playback.at(run.time_us),
        };
        value as f32
    }
}
