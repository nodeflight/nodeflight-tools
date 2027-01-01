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
use nf_core::model::{
    ArgumentValue, BlockKind, Graph, GraphReference, HierarchicalName, LoadedScenario, Name,
    Source, WireReference,
};
use nf_record::Type;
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
    /// One record per schedule that has one, with its name, in the order of the graph.
    pub files: Vec<File>,
    /// Signals of the scenario in the records, the checked ones first.
    pub signals: Vec<Recorded>,
    /// Channels of blocks of the graph that have the values of one of `signals`.
    pub copies: Vec<nf_record::Name>,
}

/// Signal that a scenario records.
pub struct Recorded {
    /// Has the name of the channel.
    pub signal: Signal,
    /// Names of the source in the project. Empty when the scenario runs another graph than the
    /// top graph, and the name stands for another block there.
    pub sources: Vec<String>,
}

impl Recorded {
    pub fn is_of(&self, source: &nf_record::Name) -> bool {
        self.sources.iter().any(|own| own == source.as_str())
    }
}

/// Graph that a scenario runs.
#[derive(Clone, Copy)]
pub enum Tested<'a> {
    Top,
    /// Graph beside the top graph of the project, such as a copy of it with probes.
    Own {
        graph: &'a Graph,
        top: &'a Graph,
    },
    /// Graph of a library. Its references to graphs have another meaning than those of the
    /// project.
    Library,
}

impl<'a> Tested<'a> {
    pub fn of(loaded: &'a LoadedScenario) -> Self {
        let project = loaded.project();
        let test = loaded.scenario().content().test.as_ref();
        match test.map(|test| &test.value) {
            None => Self::Top,
            Some(GraphReference::Own(name)) => match project.graph(name.as_str()) {
                Some(graph) => Self::Own {
                    graph: graph.content(),
                    top: project.top().content(),
                },
                // The simulation has refused the scenario before.
                None => Self::Library,
            },
            Some(GraphReference::Library { .. }) => Self::Library,
        }
    }

    /// Returns whether a signal of the tested graph stands for the one of this name in the
    /// project. In a graph of its own, the block at the top has to be the one of the project: of
    /// the same module or graph file, with the same inputs. What feeds the blocks before it does
    /// not count, since a probe changes only what it reads.
    fn is_in_project(self, signal: &str) -> bool {
        match self {
            Self::Top => true,
            Self::Library => false,
            Self::Own { graph, top } => {
                // A name without a block is one of an inport or an outport.
                let block = signal.split_once(['/', '.']).map(|(block, _)| block);
                let find = |graph: &'a Graph| graph.blocks.get(block?);
                match (find(graph), find(top)) {
                    (Some(own), Some(other)) => {
                        is_same_kind(&own.kind, &other.kind)
                            && own.inputs.iter().count() == other.inputs.iter().count()
                            && own.inputs.iter().all(|input| {
                                let other = other.inputs.get(input.name.value.as_str());
                                other.is_some_and(|other| {
                                    feed(graph, &input.source) == feed(top, &other.source)
                                })
                            })
                    }
                    _ => false,
                }
            }
        }
    }
}

/// Returns whether two blocks are of the same module or graph file. A project and the graphs of
/// its scenario have each name of a graph once.
fn is_same_kind(own: &BlockKind, other: &BlockKind) -> bool {
    match (own, other) {
        (BlockKind::Module(own), BlockKind::Module(other)) => own.value == other.value,
        (
            BlockKind::Graph { reference: own, .. },
            BlockKind::Graph {
                reference: other, ..
            },
        ) => own.value == other.value,
        _ => false,
    }
}

/// What an input reads, without its layout.
#[derive(PartialEq)]
enum Feed<'a> {
    Signal(&'a WireReference),
    Param(&'a Name),
    Open,
}

fn feed<'a>(graph: &'a Graph, source: &'a Source) -> Feed<'a> {
    match source {
        Source::Wire { from, .. } => Feed::Signal(graph.direct(&from.value)),
        Source::Param(name) => Feed::Param(&name.value),
        Source::Open => Feed::Open,
    }
}

/// Test bench with what the compiler knows of it.
struct Known<'a> {
    bench: &'a Bench<'a>,
    project: Snapshot,
    computed: Computed,
    signals: Signals,
}

/// Reads the records of a run. `duration` is the simulated time of the run.
pub fn read(
    scenario: String,
    bench: &Bench<'_>,
    paths: &[PathBuf],
    tested: Tested<'_>,
    duration: SimulatedTime,
    limit: NonZeroUsize,
) -> Result<Curves, SimulationError> {
    let known = Known {
        bench,
        project: Snapshot::from(bench.project.clone()),
        computed: computed(&bench.project),
        signals: signals(&bench.project),
    };
    let mut files = Vec::new();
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
        files.push(file.begin_at(Duration::from_micros(first_us)));
    }
    let outputs = bench.outputs.iter();
    let outputs = outputs.filter(|output| {
        let schedule = output.schedule.as_str();
        files.iter().any(|file| file.name() == schedule)
    });
    let signals = outputs.filter_map(|output| known.recorded(output, tested));
    let copies = known.copies();
    Ok(Curves {
        scenario,
        copies,
        signals: signals.collect(),
        files,
    })
}

impl Known<'_> {
    /// Returns the channels of blocks of the graph that read the same signal as a recorder of the
    /// scenario.
    fn copies(&self) -> Vec<nf_record::Name> {
        let blocks = self.bench.project.top().content().blocks.iter();
        let channels = blocks.filter_map(|block| {
            let BlockKind::Module(module) = &block.kind else {
                return None;
            };
            let (Source::Wire { from, .. }, true) = (
                &block.inputs.get(VALUE)?.source,
                SignalType::is_output_module(&module.value),
            ) else {
                return None;
            };
            let ArgumentValue::Text(channel) = &block.arguments.get(CHANNEL)?.value.value else {
                return None;
            };
            let source = self.signals.get(None, &from.value)?.to_string();
            let is_recorder = self.bench.outputs.iter().any(|own| own.channel == *channel);
            Some((channel, source, is_recorder))
        });
        let (recorders, own): (Vec<_>, Vec<_>) = channels.partition(|(.., own)| *own);
        let own = own.into_iter().filter(|(_, source, _)| {
            let mut recorders = recorders.iter();
            recorders.any(|(_, recorded, _)| recorded == source)
        });
        own.filter_map(|(channel, ..)| nf_record::Name::new(channel.as_str()))
            .collect()
    }

    /// Returns a recorded signal with its unit. The block that records it knows the quantity
    /// and the source, which an output of an instance has behind it.
    fn recorded(&self, output: &BenchOutput<'_>, tested: Tested<'_>) -> Option<Recorded> {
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
        let name = nf_record::Name::new(output.channel.as_str())?;
        // A left-out block has the name in the project alone.
        let sources = [Some(output.signal.to_string()), source]
            .into_iter()
            .flatten();
        let sources = sources.filter(|name| tested.is_in_project(name));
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn copy(from: &Path, to: &Path) {
        fs::create_dir_all(to).expect("directory is created");
        for entry in fs::read_dir(from).expect("directory is readable") {
            let path = entry.expect("entry is readable").path();
            let target = to.join(path.file_name().expect("entry has a name"));
            if path.is_dir() {
                copy(&path, &target);
            } else {
                fs::copy(&path, &target).expect("file is copied");
            }
        }
    }

    /// Returns which signals of a scenario of the example `loop-sim` stand for those of the
    /// project.
    fn in_project(scenario: &str, signals: &[&str]) -> Vec<bool> {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        let scratch = tempfile::tempdir().expect("directory is new");
        for (from, to) in [
            ("examples/loop-sim", ""),
            ("examples/nf-wave", "lib/nf-wave"),
            ("sim/catalog", "catalog"),
        ] {
            copy(&fixtures.join(from), &scratch.path().join(to));
        }
        let loaded = LoadedScenario::open(&scratch.path().join(scenario));
        let loaded = loaded.expect("scenario loads");
        let tested = Tested::of(&loaded);
        let signals = signals.iter();
        signals.map(|name| tested.is_in_project(name)).collect()
    }

    /// The scenario runs the controller of the project with another source of its error.
    #[test]
    fn a_graph_of_its_own_shares_the_blocks_with_the_same_inputs() {
        let signals = ["ctrl.u", "ctrl/sum.out", "err.out", "y", "missing.out"];
        let found = in_project("scenarios/loop.nfscen", &signals);
        assert_eq!(found, [true, true, false, false, false]);
    }

    #[test]
    fn the_top_graph_has_every_signal_of_the_project() {
        assert_eq!(in_project("step.nfscen", &["ctrl.u", "err.out"]), [true; 2]);
    }
}
