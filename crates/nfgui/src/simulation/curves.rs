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

//! Recorded signals of a run, for the plot.

use std::fs;
use std::io::BufReader;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::time::Duration;

use nf_app::Snapshot;
use nf_core::compile::bench::{Bench, BenchOutput};
use nf_core::compile::scenario::SignalType;
use nf_core::compile::{Computed, Signals, computed, signals};
use nf_core::model::{ArgumentValue, BlockKind, HierarchicalName, Source};
use nf_record::{Name, Type};
use nf_sim::{Clock, SimulatedTime, SimulationError};
use nf_trace::File;

use crate::device;
use crate::plot::{Signal, Unit, Values};

/// Name of the argument of an output module that has the name of the channel.
const CHANNEL: &str = "name";
/// Input of an output module.
const VALUE: &str = "value";

/// Recorded signals of a run.
pub struct Curves {
    /// Path of the scenario, relative to the directory of the project.
    pub scenario: String,
    /// Schedules with a record, in the order of the graph. At least one.
    pub schedules: Vec<ScheduleCurves>,
}

/// Record of a schedule.
pub struct ScheduleCurves {
    pub name: String,
    pub file: File,
    /// Signals of the scenario in it, the checked ones first.
    pub signals: Vec<Recorded>,
}

/// Signal that a scenario records.
pub struct Recorded {
    /// Has the name of the channel.
    pub signal: Signal,
    /// Names of the source in the project. Empty when the scenario runs another graph than the
    /// top graph, whose names stand for other blocks.
    pub sources: Vec<String>,
}

impl Recorded {
    pub fn is_of(&self, source: &Name) -> bool {
        self.sources.iter().any(|own| own == source.as_str())
    }
}

/// Test bench with what the compiler knows of it.
struct Known<'a> {
    bench: &'a Bench<'a>,
    project: Snapshot,
    computed: Computed,
    signals: Signals,
}

/// Reads the records of a run. `is_top` tells that the scenario runs the top graph of the
/// project, and `duration` is the simulated time of the run.
pub fn read(
    scenario: String,
    bench: &Bench<'_>,
    paths: &[PathBuf],
    is_top: bool,
    duration: SimulatedTime,
    limit: NonZeroUsize,
) -> Result<Curves, SimulationError> {
    let known = Known {
        bench,
        project: Snapshot::from(bench.project.clone()),
        computed: computed(&bench.project),
        signals: signals(&bench.project),
    };
    let mut schedules = Vec::new();
    for schedule in &bench.schedules {
        let name = schedule.name.to_string();
        let own = |path: &&PathBuf| path.file_stem().is_some_and(|stem| *stem == *name);
        let Some(path) = paths.iter().find(own) else {
            continue;
        };
        let failed = |error: &dyn std::fmt::Display| {
            SimulationError::Other(format!("{error} in {name}.nfrec"))
        };
        let file = fs::File::open(path);
        let file = file.map_err(|error| failed(&format!("[io error]: Cannot read: {error}")))?;
        let file = File::read(name.clone(), BufReader::new(file), limit);
        let file = file.map_err(|error| failed(&error))?;
        // The times of a record count from its first sample, those of the checks from the begin
        // of the simulation.
        let clock = Clock::of_schedule(&schedule.clock).map_err(|error| failed(&error))?;
        let first_us = clock.run_times(duration).next().unwrap_or(0);
        let file = file.begin_at(Duration::from_micros(first_us));
        let outputs = bench.outputs.iter();
        let outputs = outputs.filter(|output| output.schedule == schedule.name);
        schedules.push(ScheduleCurves {
            signals: outputs
                .filter_map(|output| known.recorded(output, is_top))
                .collect(),
            name,
            file,
        });
    }
    Ok(Curves {
        scenario,
        schedules,
    })
}

impl Known<'_> {
    /// Returns a recorded signal with its unit. The block that records it knows the quantity
    /// and the source, which an output of an instance has behind it.
    fn recorded(&self, output: &BenchOutput<'_>, is_top: bool) -> Option<Recorded> {
        let blocks = &self.bench.project.top().content().blocks;
        let module = output.limits.signal_type().output_module();
        let recorder = blocks.iter().find(|block| {
            let is_recorder =
                matches!(&block.kind, BlockKind::Module(name) if *name.value == *module);
            let channel = block.arguments.get(CHANNEL).map(|own| &own.value.value);
            let is_own =
                matches!(channel, Some(ArgumentValue::Text(name)) if *name == output.channel);
            is_recorder && is_own
        });
        let source = recorder.and_then(|block| match &block.inputs.get(VALUE)?.source {
            Source::Wire { from, .. } => self.signals.get(None, &from.value),
            _ => None,
        });
        let source = source.map(ToString::to_string);
        let quantity = recorder.and_then(|block| {
            let block = HierarchicalName::new(block.name.value.as_str())?;
            self.computed.quantities.get(&(block, VALUE.to_owned()))
        });
        let units = &self.bench.project.catalog().units;
        let unit = quantity.map(|own| units.symbol_of(own)).unwrap_or_default();
        let declared = source.as_deref();
        let declared = declared.and_then(|name| device::plotted_again(&self.project, name, &unit));
        let values = match output.limits.signal_type() {
            SignalType::Bool => Values::Bool,
            SignalType::Float => match declared.map(|own| own.values) {
                Some(values @ Values::Float(_)) => values,
                _ => Values::Float(Unit::Stored(unit)),
            },
        };
        let name = Name::new(output.channel.as_str())?;
        // A left-out block has the name in the project alone.
        let own = is_top.then(|| output.signal.to_string());
        let sources = own.into_iter().chain(source.filter(|_| is_top));
        Some(Recorded {
            signal: Signal { name, values },
            sources: sources.collect(),
        })
    }
}

/// Returns the type of the values of a channel.
pub fn is_type(values: &Values, value_type: Type) -> bool {
    matches!(
        (values, value_type),
        (Values::Float(_), Type::Float) | (Values::Int, Type::Int) | (Values::Bool, Type::Bool)
    )
}
