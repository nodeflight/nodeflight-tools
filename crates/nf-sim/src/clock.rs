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

//! Times of the runs of a schedule in simulated time.

use std::num::{NonZeroU32, NonZeroU64};

use nf_core::compile::bench::ScheduleClock;
use nf_core::model::simulation::MAX_SCHEDULE_RATE;

use crate::value::{SimulatedTime, ValueError};

/// Highest rate of a `sch_sim`, in Hz.
pub(crate) const MAX_RATE: u32 = MAX_SCHEDULE_RATE.unsigned_abs();

const MICROSECONDS: u128 = 1_000_000;

/// Schedule that a `sch_sim` drives, directly or through `sch_decim`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    /// Rate of the `sch_sim` in Hz, up to [`MAX_RATE`].
    rate: NonZeroU32,
    /// Runs of the source per run of the schedule.
    decimation: NonZeroU64,
}

/// Run of a schedule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run {
    /// Due time in microseconds, rounded down as the clock of the firmware
    /// shows it.
    pub time_us: u64,
    /// Due time in seconds, the `f64` nearest to the exact one. It equals a
    /// time that is given with the decimals of the exact one.
    pub seconds: f64,
}

impl Clock {
    /// Returns the clock of a schedule that a `sch_sim` with the rate drives.
    pub fn new(rate: u32) -> Result<Self, ValueError> {
        let source = NonZeroU32::new(rate).filter(|_| rate <= MAX_RATE);
        Ok(Self {
            rate: source.ok_or(ValueError::Rate(rate))?,
            decimation: NonZeroU64::MIN,
        })
    }

    /// Returns the clock of a schedule that a `sch_decim` with the factor
    /// drives, whose source has this clock.
    pub fn decimated(self, factor: u32) -> Result<Self, ValueError> {
        let factor = NonZeroU64::new(factor.into()).ok_or(ValueError::Decimation(factor))?;
        let decimation = self.decimation.saturating_mul(factor);
        let clock = Self { decimation, ..self };
        // A record has the time between two samples as a `u32`; rounding adds
        // up to 1 µs.
        if clock.due_us(decimation.get().into()) >= u64::from(u32::MAX) {
            let (rate, decimation) = (self.rate.get(), decimation.get());
            return Err(ValueError::Period { rate, decimation });
        }
        Ok(clock)
    }

    /// Returns the clock of a schedule of a test bench.
    pub fn of_schedule(schedule: &ScheduleClock) -> Result<Self, ValueError> {
        let mut factors = schedule.factors.iter();
        factors.try_fold(Self::new(schedule.rate)?, |clock, factor| {
            clock.decimated(*factor)
        })
    }

    /// Returns the rate of the schedule in Hz.
    pub fn hertz(self) -> f64 {
        f64::from(self.rate.get()) / self.decimation.get() as f64
    }

    /// Returns the due times of the runs of a simulation, in microseconds
    /// rounded down.
    ///
    /// Run n gives sample n of the output record of the schedule. The times of a
    /// record count from its first sample, which a decimated schedule does not
    /// have at time 0.
    pub fn run_times(self, duration: SimulatedTime) -> impl Iterator<Item = u64> {
        self.runs(duration).map(|run| run.time_us)
    }

    /// Returns the runs that are due before `duration`.
    ///
    /// Run n of a `sch_sim` is due at n / rate. A `sch_decim` counts the runs of
    /// its source and triggers on the last one of each group, so run n of its
    /// schedule is due with run (n + 1) × factor − 1 of the source.
    pub fn runs(self, duration: SimulatedTime) -> impl Iterator<Item = Run> {
        let decimation = u128::from(self.decimation.get());
        let sources = (1_u128..).map(move |count| count * decimation - 1);
        let runs = sources.map(move |source| Run {
            time_us: self.due_us(source),
            seconds: source as f64 / f64::from(self.rate.get()),
        });
        runs.take_while(move |run| run.time_us < duration.microseconds())
    }

    /// Returns the due time of a run of the `sch_sim`.
    fn due_us(self, source: u128) -> u64 {
        let time = source.saturating_mul(MICROSECONDS) / u128::from(self.rate.get());
        u64::try_from(time).unwrap_or(u64::MAX)
    }
}
