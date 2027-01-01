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

//! Data that the recorders of a project write to a disk.

use std::fmt;
use std::num::NonZeroU16;

use super::design::{Argument, Block, Design, Slot};
use super::timing;
use super::value::Constant;
use crate::catalog::{Modules, Rate};
use crate::diagnostic::{Diagnostic, Severity};
use crate::model::{HierarchicalName, LoadedProject};

const INFO: &str = "recorder info";

/// Module that writes samples to a disk.
const MODULE: &str = "recorder";
/// Arguments of [`MODULE`]: size of its ring in bytes, runs of its schedule per sample, and
/// most values of a sample.
const BUFFER: &str = "buffer";
const DECIMATION: &str = "decimation";
const CHANNELS: &str = "channels";

/// Bytes of a sample beside its values, and of a value.
const SAMPLE_BYTES: u16 = 8;
const VALUE_BYTES: u16 = 4;
/// Memory of a recorder beside its ring: for each channel, and about that of its task and a
/// write.
const CHANNEL_MEMORY: u64 = 12;
const TASK_MEMORY: u64 = 20 * 1024;

/// What a recorder writes while it records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorder {
    pub name: HierarchicalName,
    pub recording: Recording,
    /// Size of the ring in bytes.
    pub buffer: u32,
    channels: u32,
}

/// Samples of a recorder. The values are the blocks that add one to a sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recording {
    /// No block adds a value, and the firmware writes no file.
    Never,
    /// The rate of the schedule is not known.
    UnknownRate { values: NonZeroU16 },
    /// Samples per second, nominal for the schedule of a sensor.
    Samples { values: NonZeroU16, rate: Rate },
}

/// Bytes per second. `Display` writes them in kB/s of 1000 bytes.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Speed(f64);

/// Time in seconds for which a ring holds the samples. `Display` writes it with its unit.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Pause(f64);

/// All recorders of a project, recording at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecorderSum {
    /// Of the recorders with a known rate.
    pub speed: Speed,
    /// Pause of the disk that every one of them bridges; `None` without such a recorder.
    pub pause: Option<Pause>,
    /// Number of recorders whose rate is not known, and which the sum lacks.
    pub unknown: usize,
    /// Sum of the rings in bytes.
    pub buffers: u64,
    /// See [`Recorder::memory`].
    pub memory: u64,
}

impl Recorder {
    /// Returns the speed at which the recorder writes; `None` without samples of a known rate.
    pub fn speed(&self) -> Option<Speed> {
        let Recording::Samples { values, rate } = self.recording else {
            return None;
        };
        let bytes = f64::from(SAMPLE_BYTES) + f64::from(VALUE_BYTES) * f64::from(values.get());
        Some(Speed(bytes * f64::from(rate.hertz())))
    }

    /// Returns about the longest pause of the disk without a lost sample; `None` without
    /// samples of a known rate.
    pub fn pause(&self) -> Option<Pause> {
        let Speed(speed) = self.speed()?;
        Some(Pause(f64::from(self.buffer) / speed))
    }

    /// Returns about the memory in bytes, with the ring.
    pub fn memory(&self) -> u64 {
        u64::from(self.buffer) + CHANNEL_MEMORY * u64::from(self.channels) + TASK_MEMORY
    }
}

impl Recording {
    /// Returns the number of values of a sample.
    pub fn values(self) -> u16 {
        match self {
            Self::Never => 0,
            Self::UnknownRate { values } | Self::Samples { values, .. } => values.get(),
        }
    }

    /// Returns what tools show for the rate, with at most two decimals.
    pub fn rate(self) -> String {
        match self {
            Self::Never => "never records".to_owned(),
            Self::UnknownRate { .. } => "not known".to_owned(),
            Self::Samples { rate, .. } => {
                let rate = (f64::from(rate.hertz()) * 100.0).round() / 100.0;
                format!("{rate} Hz")
            }
        }
    }
}

impl RecorderSum {
    pub fn of(recorders: &[Recorder]) -> Self {
        let speeds = recorders.iter().filter_map(Recorder::speed);
        let pauses = recorders.iter().filter_map(Recorder::pause);
        Self {
            speed: Speed(speeds.map(|speed| speed.0).sum()),
            pause: pauses.min_by(|a, b| a.0.total_cmp(&b.0)),
            unknown: recorders
                .iter()
                .filter(|own| matches!(own.recording, Recording::UnknownRate { .. }))
                .count(),
            buffers: recorders.iter().map(|own| u64::from(own.buffer)).sum(),
            memory: recorders.iter().map(Recorder::memory).sum(),
        }
    }
}

/// Writes a number with two digits or more, as far as it has them.
fn short(f: &mut fmt::Formatter<'_>, number: f64) -> fmt::Result {
    let decimals = match number {
        0.0..1.0 => 2,
        1.0..10.0 => 1,
        _ => 0,
    };
    write!(f, "{number:.decimals$}")
}

impl fmt::Display for Speed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        short(f, self.0 / 1000.0)?;
        f.write_str(" kB/s")
    }
}

impl fmt::Display for Pause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        short(f, self.0)?;
        f.write_str(" s")
    }
}

/// Returns the recorders, sorted by name. One with an error in its arguments is left out. A
/// catalog without the mark of the modules that name a recorder is one of an older firmware:
/// its values are not known, and it has none.
pub(super) fn read<'p, A: Slot<'p>>(design: &Design<'p, A>, modules: &Modules) -> Vec<Recorder> {
    if modules.naming(MODULE).next().is_none() {
        return Vec::new();
    }
    let rates = timing::rates(design);
    let mut values = vec![0_u16; design.blocks.len()];
    for block in &design.blocks {
        for (_, named) in block.named() {
            values[named.0] = values[named.0].saturating_add(1);
        }
    }
    let blocks = design
        .blocks()
        .filter(|(_, block)| block.module.name == MODULE);
    let recorders = blocks.filter_map(|(id, block)| {
        let decimation = number(block, DECIMATION)?;
        let rate = rates[block.run_by()?.0].and_then(Constant::number);
        #[expect(clippy::cast_possible_truncation)]
        let rate = rate.and_then(|rate| Rate::new((rate / f64::from(decimation)) as f32));
        Some(Recorder {
            name: block.name.clone(),
            recording: match (NonZeroU16::new(values[id.0]), rate) {
                (None, _) => Recording::Never,
                (Some(values), None) => Recording::UnknownRate { values },
                (Some(values), Some(rate)) => Recording::Samples { values, rate },
            },
            buffer: number(block, BUFFER)?,
            channels: number(block, CHANNELS)?,
        })
    });
    recorders.collect()
}

fn number<'p, A: Slot<'p>>(block: &Block<'p, A>, argument: &str) -> Option<u32> {
    let mut given = block.given();
    given.find_map(|(operand, value)| match value {
        Argument::Constant(Constant::Int(number)) if operand.name == argument => {
            u32::try_from(number).ok()
        }
        _ => None,
    })
}

/// Reports what each recorder writes, and the sum of several.
pub(super) fn report(
    project: &LoadedProject,
    design: &Design<'_, Argument<'_>>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let recorders = read(design, &project.catalog().modules);
    for recorder in &recorders {
        let Some(block) = design
            .blocks
            .iter()
            .find(|block| block.name == recorder.name)
        else {
            continue;
        };
        let (values, rate) = (recorder.recording.values(), recorder.recording.rate());
        let plural = if values == 1 { "" } else { "s" };
        let samples = match (recorder.recording, recorder.speed()) {
            // Refused as an error.
            (Recording::Never, _) => continue,
            (_, Some(speed)) => format!("writes {values} value{plural} at {rate}, {speed}"),
            (_, None) => format!("writes {values} value{plural}, rate {rate}"),
        };
        let parts = [
            Some(samples),
            recorder
                .pause()
                .map(|pause| format!("bridges pause of about {pause}")),
        ];
        let headline = format!(
            "Recorder {} {}, {} memory",
            recorder.name,
            parts.into_iter().flatten().collect::<Vec<_>>().join(", "),
            kilobytes(recorder.memory())
        );
        let place = block.item.name.span;
        let graph = block.origin.graph;
        diagnostics.push(graph.diagnostic(place, Severity::Info, INFO, headline));
    }
    if recorders.len() < 2 {
        return;
    }
    let sum = RecorderSum::of(&recorders);
    let speed = match sum.unknown {
        0 => format!("{}", sum.speed),
        count => format!("at least {}, {count} of unknown rate", sum.speed),
    };
    let parts = [
        Some(speed),
        sum.pause
            .map(|pause| format!("bridge pause of about {pause}")),
    ];
    let headline = format!(
        "{} recorders write {}, {} memory",
        recorders.len(),
        parts.into_iter().flatten().collect::<Vec<_>>().join(", "),
        kilobytes(sum.memory)
    );
    let top = project.top();
    diagnostics.push(top.diagnostic(top.header().span, Severity::Info, INFO, headline));
}

/// Returns a size of memory in KB of 1024 bytes, which is not exact.
fn kilobytes(bytes: u64) -> String {
    format!("about {} KB", bytes.div_ceil(1024))
}
