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

//! Signals sampled into input records.

use std::io::Write;

use nf_record::{Channel, Channels, Header, Name, Period, Sample, Value, WriteError, Writer};

use crate::clock::{Clock, Run};
use crate::recording::record_type;
use crate::signal::Signal;
use crate::value::{SimulatedTime, ValueError};

/// Signal for one input, a `sim_in_f` or `sim_in_b` by its type.
#[derive(Debug, Clone, PartialEq)]
pub struct Stimulus {
    input: Name,
    clock: Clock,
    signal: Signal,
}

impl Stimulus {
    /// Combines a signal with the input that it feeds and the schedule that
    /// reads the input.
    ///
    /// A sine or chirp from half of the rate of the schedule on is an error: its
    /// samples show another frequency.
    pub fn new(input: Name, clock: Clock, signal: impl Into<Signal>) -> Result<Self, ValueError> {
        let signal = signal.into();
        let rate = clock.hertz();
        match signal.highest_frequency() {
            Some(frequency) if frequency >= rate / 2.0 => {
                Err(ValueError::Aliasing { frequency, rate })
            }
            _ => Ok(Self {
                input,
                clock,
                signal,
            }),
        }
    }

    /// Returns the name of the input.
    pub fn input(&self) -> &Name {
        &self.input
    }

    /// Returns the samples of a simulation: time in microseconds and value at
    /// each run of the schedule.
    ///
    /// A sample at time 0 comes first, also when the schedule has no run there, by a
    /// `sch_decim` or a pause: the firmware counts the times of a record from its
    /// first sample.
    pub fn samples(&self, duration: SimulatedTime) -> impl Iterator<Item = (u64, Value)> {
        let start = Run {
            time_us: 0,
            seconds: 0.0,
        };
        // Run 0 of a schedule without decimation is the sample at time 0.
        let later = self.clock.runs(duration).filter(|run| run.time_us > 0);
        let all = std::iter::once(start).chain(later);
        all.map(|run| (run.time_us, self.signal.at(run)))
    }

    /// Writes the samples of a simulation as a record with one channel, the
    /// name of the input.
    pub fn write_record(
        &self,
        duration: SimulatedTime,
        output: impl Write,
    ) -> Result<(), WriteError> {
        let channel = Channel {
            name: self.input.clone(),
            value_type: record_type(self.signal.signal_type()),
        };
        let channels = Channels::new(vec![channel]).expect("one channel is within the limits");
        let header = Header {
            period: Period::from_seconds((1.0 / self.clock.hertz()) as f32),
            ..Header::new(channels)
        };
        let mut writer = Writer::new(output, &header).map_err(WriteError::Io)?;
        let mut last_us = 0;
        let numbers = std::iter::successors(Some(0_u32), |number| Some(number.wrapping_add(1)));
        for (number, (time_us, value)) in numbers.zip(self.samples(duration)) {
            writer.write(&Sample {
                number,
                // The clock keeps the step within the type.
                time_us: u32::try_from(time_us - last_us).unwrap_or(u32::MAX),
                values: vec![value],
            })?;
            last_us = time_us;
        }
        writer.finish().map_err(WriteError::Io)?;
        Ok(())
    }
}
