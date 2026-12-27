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

//! Scenario, `.nfscen`.

use std::fmt;

use nf_kdl::Node;

use super::items::named;
use super::{
    At, ChannelName, GraphEntry, GraphReference, Items, Name, Named, Place, ProjectPath, Real,
    SignalReference, VariableValue,
};
use crate::schema::field::Field;
use crate::schema::{Build, Model, Schema, View, doc_node, tables};

/// Test of a graph in simulation: inputs, time and checks.
///
/// Paths are relative to the directory of the scenario file. Times are in
/// seconds from the start of the simulation, values in the base unit of their
/// signal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scenario {
    pub doc: Option<String>,
    pub project: At<ProjectPath>,
    /// Catalog of the native firmware, in place of the one of the project.
    pub catalog: ScenarioCatalog,
    /// Graphs beside those of the project.
    pub graphs: Items<GraphEntry<ProjectPath>>,
    /// Graph that runs; `None` for the top graph of the project.
    pub test: Option<At<GraphReference>>,
    /// Blocks of the graph that are left out, sorted by name. A name may
    /// repeat, which is an error of the third phase of the checks.
    pub cut: Vec<At<Name>>,
    /// Simulated time.
    pub duration: At<Real>,
    pub schedules: Items<ScenarioSchedule>,
    /// Values above those of the variables files of the project.
    pub params: Items<VariableValue>,
    pub stimuli: Items<Stimulus>,
    /// Signals to record beside the checked ones, in the order of the file.
    pub records: Vec<At<SignalReference>>,
    pub checks: Items<Check>,
}

/// Catalog of a scenario.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioCatalog {
    pub node: Place,
    pub path: At<ProjectPath>,
}

/// Rate and priority of a schedule in a scenario.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioSchedule {
    pub name: At<Name>,
    pub rates: ScheduleRates,
    /// Whether the values may replace those of the project.
    pub is_override: bool,
}

/// Values that a scenario gives a schedule: at least one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleRates {
    Frequency(At<u32>),
    Priority(At<u8>),
    Both {
        frequency: At<u32>,
        priority: At<u8>,
    },
}

/// Input of the simulation with its values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stimulus {
    pub signal: At<SignalReference>,
    pub waveform: Waveform,
}

/// Values of a [`Stimulus`] over time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waveform {
    Constant(At<Real>),
    /// `from` before the time `at`, `to` from then on.
    Step {
        at: At<Real>,
        from: At<Real>,
        to: At<Real>,
    },
    /// Straight line between the times `at` and `until`, with its first and its
    /// last value outside of them.
    Ramp {
        at: At<Real>,
        until: At<Real>,
        from: At<Real>,
        to: At<Real>,
    },
    Sine {
        /// In Hz.
        frequency: At<Real>,
        amplitude: At<Real>,
        offset: At<Real>,
    },
    /// Sine whose frequency goes from one value to the other by equal factors
    /// in equal times over the duration of the scenario.
    Chirp {
        /// First frequency in Hz.
        first: At<Real>,
        /// Last frequency in Hz.
        last: At<Real>,
        amplitude: At<Real>,
        offset: At<Real>,
    },
    /// Channel of a record.
    Playback {
        path: At<ProjectPath>,
        channel: At<ChannelName>,
        /// Time of the first sample.
        start: At<Real>,
    },
}

/// Limits of a signal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub signal: At<SignalReference>,
    /// At least one: ranges, then settling, then overshoot.
    pub limits: Vec<Limit>,
}

/// Condition on the samples of a signal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Limit {
    /// Every sample of the time lies within the bounds.
    Range {
        bounds: LimitBounds,
        after: At<Real>,
        /// `None` for the end of the scenario.
        until: Option<At<Real>>,
    },
    /// Every sample from `after` on lies within `to` ± `tolerance`.
    Settle {
        to: At<Real>,
        tolerance: At<Real>,
        after: At<Real>,
    },
    /// No sample from `after` on passes `to` by more than `max` times the
    /// step from `from` to `to`.
    Overshoot {
        from: At<Real>,
        to: At<Real>,
        max: At<Real>,
        after: At<Real>,
    },
}

/// Bounds of a range: at least one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LimitBounds {
    Min(At<Real>),
    Max(At<Real>),
    Both { min: At<Real>, max: At<Real> },
}

named!(ScenarioSchedule);

impl Named for Stimulus {
    fn name(&self) -> &str {
        &self.signal.value
    }
}

impl Named for Check {
    fn name(&self) -> &str {
        &self.signal.value
    }
}

impl ScheduleRates {
    /// Returns the frequency in Hz.
    pub fn frequency(self) -> Option<At<u32>> {
        match self {
            Self::Frequency(frequency) | Self::Both { frequency, .. } => Some(frequency),
            Self::Priority(_) => None,
        }
    }

    pub fn priority(self) -> Option<At<u8>> {
        match self {
            Self::Priority(priority) | Self::Both { priority, .. } => Some(priority),
            Self::Frequency(_) => None,
        }
    }
}

impl LimitBounds {
    pub fn min(&self) -> Option<&At<Real>> {
        match self {
            Self::Min(min) | Self::Both { min, .. } => Some(min),
            Self::Max(_) => None,
        }
    }

    pub fn max(&self) -> Option<&At<Real>> {
        match self {
            Self::Max(max) | Self::Both { max, .. } => Some(max),
            Self::Min(_) => None,
        }
    }
}

impl fmt::Display for Limit {
    /// Writes the node as a file has it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Range {
                bounds,
                after,
                until,
            } => {
                f.write_str("range")?;
                for (key, value) in [("min", bounds.min()), ("max", bounds.max())] {
                    if let Some(value) = value {
                        write!(f, " {key}={}", value.value)?;
                    }
                }
                write!(f, " after={}", after.value)?;
                match until {
                    Some(until) => write!(f, " until={}", until.value),
                    None => Ok(()),
                }
            }
            Self::Settle {
                to,
                tolerance,
                after,
            } => write!(
                f,
                "settle to={} tolerance={} after={}",
                to.value, tolerance.value, after.value
            ),
            Self::Overshoot {
                from,
                to,
                max,
                after,
            } => write!(
                f,
                "overshoot from={} to={} max={} after={}",
                from.value, to.value, max.value, after.value
            ),
        }
    }
}

impl Model for Scenario {
    const SCHEMA: &'static Schema = &tables::SCENARIO;

    fn read(file: &View<'_>) -> Option<Self> {
        let catalog = file.child("catalog")?;
        Some(Self {
            doc: file.doc(),
            project: file.child_argument("project")?,
            catalog: ScenarioCatalog {
                node: catalog.place(),
                path: catalog.argument(0)?,
            },
            graphs: Items::new(file.read_all("graph", GraphEntry::read)?)?,
            test: file.child_argument("test"),
            cut: match file.child("cut") {
                Some(node) => node.arguments()?,
                None => Vec::new(),
            },
            duration: file.child_argument("duration")?,
            schedules: Items::new(file.read_all("schedule", ScenarioSchedule::read)?)?,
            params: Items::new(file.read_all("param", VariableValue::read)?)?,
            stimuli: Items::new(file.read_all("stimulus", |node| {
                Some(Stimulus {
                    signal: node.argument(0)?,
                    waveform: Waveform::read(node)?,
                })
            })?)?,
            records: {
                let records: Vec<Vec<_>> = file.read_all("record", View::arguments)?;
                records.into_iter().flatten().collect()
            },
            checks: Items::new(file.read_all("check", |node| {
                Some(Check {
                    signal: node.argument(0)?,
                    limits: Limit::read_all(node)?,
                })
            })?)?,
        })
    }

    fn write(&self) -> Vec<Node> {
        let mut nodes = vec![
            Node::build("project").argument(&self.project.value),
            Node::build("catalog").argument(&self.catalog.path.value),
            Node::build("duration").argument(&self.duration.value),
        ];
        nodes.extend(doc_node(&self.doc));
        nodes.extend(self.graphs.iter().map(GraphEntry::write));
        let test = self.test.iter();
        nodes.extend(test.map(|graph| Node::build("test").argument(&graph.value)));
        nodes.extend(list("cut", &self.cut));
        nodes.extend(self.schedules.iter().map(ScenarioSchedule::write));
        nodes.extend(self.params.iter().map(|param| param.write("param")));
        nodes.extend(self.stimuli.iter().map(|stimulus| {
            Node::build("stimulus")
                .argument(&stimulus.signal.value)
                .containing([stimulus.waveform.write()])
        }));
        nodes.extend(list("record", &self.records));
        nodes.extend(self.checks.iter().map(|check| {
            Node::build("check")
                .argument(&check.signal.value)
                .containing(check.limits.iter().map(Limit::write))
        }));
        nodes
    }
}

/// Returns a node with the items as arguments; `None` without any.
fn list<T: Field>(name: &str, items: &[At<T>]) -> Option<Node> {
    let node = items
        .iter()
        .fold(Node::build(name), |node, item| node.argument(&item.value));
    (!items.is_empty()).then_some(node)
}

impl ScenarioSchedule {
    fn read(node: &View<'_>) -> Option<Self> {
        let rates = match (node.property("frequency"), node.property("priority")) {
            (Some(frequency), Some(priority)) => ScheduleRates::Both {
                frequency,
                priority,
            },
            (Some(frequency), None) => ScheduleRates::Frequency(frequency),
            (None, Some(priority)) => ScheduleRates::Priority(priority),
            (None, None) => return None,
        };
        Some(Self {
            name: node.argument(0)?,
            rates,
            is_override: node.property("override").is_some_and(|value| value.value),
        })
    }

    fn write(&self) -> Node {
        let frequency = self.rates.frequency().map(|value| value.value);
        let priority = self.rates.priority().map(|value| value.value);
        Node::build("schedule")
            .argument(&self.name.value)
            .with_optional("frequency", frequency.as_ref())
            .with_optional("priority", priority.as_ref())
            .with("override", &self.is_override)
    }
}

impl Waveform {
    fn read(stimulus: &View<'_>) -> Option<Self> {
        if let Some(value) = stimulus.child_argument("constant") {
            Some(Self::Constant(value))
        } else if let Some(node) = stimulus.child("step") {
            Some(Self::Step {
                at: node.property("at")?,
                from: node.number_or_zero("from"),
                to: node.property("to")?,
            })
        } else if let Some(node) = stimulus.child("ramp") {
            Some(Self::Ramp {
                at: node.property("at")?,
                until: node.property("until")?,
                from: node.number_or_zero("from"),
                to: node.property("to")?,
            })
        } else if let Some(node) = stimulus.child("sine") {
            Some(Self::Sine {
                frequency: node.property("frequency")?,
                amplitude: node.property("amplitude")?,
                offset: node.number_or_zero("offset"),
            })
        } else if let Some(node) = stimulus.child("chirp") {
            Some(Self::Chirp {
                first: node.property("from")?,
                last: node.property("to")?,
                amplitude: node.property("amplitude")?,
                offset: node.number_or_zero("offset"),
            })
        } else {
            let node = stimulus.child("playback")?;
            Some(Self::Playback {
                path: node.argument(0)?,
                channel: node.property("channel")?,
                start: node.number_or_zero("start"),
            })
        }
    }

    fn write(&self) -> Node {
        match self {
            Self::Constant(value) => Node::build("constant").argument(&value.value),
            Self::Step { at, from, to } => Node::build("step")
                .with("at", &at.value)
                .with("from", &from.value)
                .with("to", &to.value),
            Self::Ramp {
                at,
                until,
                from,
                to,
            } => Node::build("ramp")
                .with("at", &at.value)
                .with("until", &until.value)
                .with("from", &from.value)
                .with("to", &to.value),
            Self::Sine {
                frequency,
                amplitude,
                offset,
            } => Node::build("sine")
                .with("frequency", &frequency.value)
                .with("amplitude", &amplitude.value)
                .with("offset", &offset.value),
            Self::Chirp {
                first,
                last,
                amplitude,
                offset,
            } => Node::build("chirp")
                .with("from", &first.value)
                .with("to", &last.value)
                .with("amplitude", &amplitude.value)
                .with("offset", &offset.value),
            Self::Playback {
                path,
                channel,
                start,
            } => Node::build("playback")
                .argument(&path.value)
                .with("channel", &channel.value)
                .with("start", &start.value),
        }
    }
}

impl Limit {
    fn read_all(check: &View<'_>) -> Option<Vec<Self>> {
        let mut limits: Vec<Self> = check.read_all("range", |node| {
            let bounds = match (node.property("min"), node.property("max")) {
                (Some(min), Some(max)) => LimitBounds::Both { min, max },
                (Some(min), None) => LimitBounds::Min(min),
                (None, Some(max)) => LimitBounds::Max(max),
                (None, None) => return None,
            };
            Some(Self::Range {
                bounds,
                after: node.number_or_zero("after"),
                until: node.property("until"),
            })
        })?;
        let settling: Vec<Self> = check.read_all("settle", |node| {
            Some(Self::Settle {
                to: node.property("to")?,
                tolerance: node.property("tolerance")?,
                after: node.property("after")?,
            })
        })?;
        let overshoot: Vec<Self> = check.read_all("overshoot", |node| {
            Some(Self::Overshoot {
                from: node.property("from")?,
                to: node.property("to")?,
                max: node.property("max")?,
                after: node.property("after")?,
            })
        })?;
        limits.extend(settling.into_iter().chain(overshoot));
        (!limits.is_empty()).then_some(limits)
    }

    fn write(&self) -> Node {
        match self {
            Self::Range {
                bounds,
                after,
                until,
            } => Node::build("range")
                .with_optional("min", bounds.min().map(|min| &min.value))
                .with_optional("max", bounds.max().map(|max| &max.value))
                .with("after", &after.value)
                .with_optional("until", until.as_ref().map(|until| &until.value)),
            Self::Settle {
                to,
                tolerance,
                after,
            } => Node::build("settle")
                .with("to", &to.value)
                .with("tolerance", &tolerance.value)
                .with("after", &after.value),
            Self::Overshoot {
                from,
                to,
                max,
                after,
            } => Node::build("overshoot")
                .with("from", &from.value)
                .with("to", &to.value)
                .with("max", &max.value)
                .with("after", &after.value),
        }
    }
}
