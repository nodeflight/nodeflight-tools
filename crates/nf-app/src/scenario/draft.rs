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

//! Draft of a scenario, which the user makes in the editor.

use std::collections::{BTreeMap, BTreeSet};

use nf_core::catalog::LinkType;
use nf_core::compile::scenario::{
    BlockSupport, NeededInput, NeededSchedule, NeededType, Needs, SignalType, block_support, needs,
};
use nf_core::diagnostic::Diagnostic;
use nf_core::model::{
    At, GraphReference, Items, Name, Place, ProjectPath, Real, Scenario, ScenarioCatalog,
    ScenarioSchedule, ScheduleRates, SignalReference, SourceFile, Stimulus, Waveform,
};

use super::ProjectScenarios;
use crate::policy::relative;
use crate::storage::Storage;

/// Name of a draft without a file, for its diagnostics.
const UNSAVED: &str = "draft.nfscen";

/// Scenario that is being made. It has what the user has chosen, and nothing that follows from
/// the project: see [`DraftNeeds`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    /// Graph that runs; `None` for the top graph of the project.
    pub graph: Option<GraphReference>,
    pub extent: Extent,
    /// Catalog of the native firmware, relative to the directory of the project.
    pub catalog: ProjectPath,
    /// Simulated time in seconds.
    pub duration: Real,
    /// Paths of records are relative to the directory of the project. A curve stays when the
    /// project no longer has its input.
    pub curves: BTreeMap<SignalReference, Waveform>,
    /// Rates in Hz.
    pub frequencies: BTreeMap<Name, u32>,
    pub priorities: BTreeMap<Name, u8>,
    pub records: Recorded,
}

/// Signals that a [`Draft`] records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recorded {
    /// The results of the graph, whatever they are: [`Needs::results`].
    Results,
    /// Each signal once.
    Chosen(Vec<SignalReference>),
}

/// Blocks of the graph that run. Those that no simulation can run are left out in both cases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Extent {
    Whole,
    Blocks(BTreeSet<Name>),
}

/// What a [`Draft`] means in one state of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftNeeds {
    /// Blocks that run, sorted by name.
    pub running: Vec<Name>,
    /// Blocks that would run, but that no simulation can run, sorted by name.
    pub foreign: Vec<Name>,
    /// Every block that is left out, those of `foreign` among them, sorted by name.
    pub cut: Vec<Name>,
    pub needs: Needs,
}

/// Reason why a draft cannot run yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    /// No block runs.
    Block,
    Curve(SignalReference),
    /// The input has a type that no curve can have.
    Type(SignalReference, LinkType),
    Frequency(Name),
    Priority(Name),
    /// Nothing is recorded.
    Record,
}

impl Draft {
    /// Returns a draft of 1 s without curves.
    pub fn new(graph: Option<GraphReference>, extent: Extent, catalog: ProjectPath) -> Self {
        Self {
            graph,
            extent,
            catalog,
            duration: 1.into(),
            curves: BTreeMap::new(),
            frequencies: BTreeMap::new(),
            priorities: BTreeMap::new(),
            records: Recorded::Results,
        }
    }

    /// Returns the signals to record.
    pub fn recorded<'a>(&'a self, needs: &'a Needs) -> &'a [SignalReference] {
        match &self.records {
            Recorded::Results => &needs.results,
            Recorded::Chosen(signals) => signals,
        }
    }

    /// Adds a signal to the recorded ones, or takes it out.
    pub fn toggle_record(&mut self, needs: &Needs, signal: &SignalReference) {
        let mut signals = self.recorded(needs).to_vec();
        match signals.iter().position(|own| own == signal) {
            Some(index) => drop(signals.remove(index)),
            None => signals.push(signal.clone()),
        }
        self.records = Recorded::Chosen(signals);
    }

    /// Returns the curve of an input; `None` without one that has its type.
    pub fn curve(&self, input: &NeededInput) -> Option<&Waveform> {
        let curve = self.curves.get(&input.signal)?;
        let is_fitting = match (input.signal_type, curve) {
            (NeededType::Unsupported(_), _)
            | (NeededType::Known(SignalType::Bool), Waveform::Float(_))
            | (NeededType::Known(SignalType::Float), Waveform::Bool(_)) => false,
            (NeededType::Known(_), _) | (NeededType::Open, _) => true,
        };
        is_fitting.then_some(curve)
    }

    /// Returns the signals whose curves have no input, or one of another type.
    pub fn unused(&self, needs: &Needs) -> Vec<&SignalReference> {
        let used = needs
            .inputs
            .iter()
            .filter(|input| self.curve(input).is_some());
        let used: BTreeSet<_> = used.map(|input| &input.signal).collect();
        self.curves
            .keys()
            .filter(|signal| !used.contains(signal))
            .collect()
    }

    /// Returns the first reason why the draft cannot run.
    pub fn missing(&self, needs: &DraftNeeds) -> Option<Missing> {
        if needs.running.is_empty() {
            return Some(Missing::Block);
        }
        let needs = &needs.needs;
        let input = needs.inputs.iter().find_map(|input| {
            let signal = || input.signal.clone();
            match input.signal_type {
                NeededType::Unsupported(link_type) => Some(Missing::Type(signal(), link_type)),
                _ if self.curve(input).is_none() => Some(Missing::Curve(signal())),
                _ => None,
            }
        });
        let schedule = || {
            needs.schedules.iter().find_map(|schedule| {
                let name = &schedule.name;
                if schedule.needs_frequency && !self.frequencies.contains_key(name) {
                    Some(Missing::Frequency(name.clone()))
                } else if schedule.needs_priority && !self.priorities.contains_key(name) {
                    Some(Missing::Priority(name.clone()))
                } else {
                    None
                }
            })
        };
        let record = || self.recorded(needs).is_empty().then_some(Missing::Record);
        input.or_else(schedule).or_else(record)
    }

    /// Returns the scenario, with paths relative to its directory. `project` is the path of the
    /// project file, and `directory` that of the scenario, both from the directory of the
    /// project. What the graph does not need is not there.
    fn scenario(
        &self,
        project: &ProjectPath,
        directory: &str,
        cut: &[Name],
        needs: &Needs,
    ) -> Scenario {
        let path = |path: &ProjectPath| {
            let path = relative(directory, path.as_str());
            At::from(ProjectPath::new(&path).expect("path between two paths of a project"))
        };
        let schedules = needs.schedules.iter();
        let schedules = schedules.filter_map(|schedule| {
            Some(ScenarioSchedule {
                name: schedule.name.clone().into(),
                rates: Some(self.rates(schedule)?),
                is_override: false,
                pauses: Vec::new(),
            })
        });
        let stimuli = needs.inputs.iter().filter_map(|input| {
            let mut waveform = self.curve(input)?.clone();
            if let Waveform::Playback(channel) = &mut waveform {
                channel.path = path(&channel.path.value);
            }
            Some(Stimulus {
                signal: input.signal.clone().into(),
                waveform,
            })
        });
        Scenario {
            doc: None,
            project: path(project),
            catalog: ScenarioCatalog {
                node: Place::from(()),
                path: path(&self.catalog),
            },
            graphs: Items::default(),
            test: self.graph.clone().map(At::from),
            cut: cut.iter().cloned().map(At::from).collect(),
            duration: self.duration.clone().into(),
            schedules: Items::new(schedules.collect()).expect("graph has each schedule once"),
            params: Items::default(),
            stimuli: Items::new(stimuli.collect()).expect("each input is needed once"),
            records: self.recorded(needs).iter().cloned().map(At::from).collect(),
            checks: Items::default(),
        }
    }

    /// Returns the values that the graph lacks and the draft has.
    fn rates(&self, schedule: &NeededSchedule) -> Option<ScheduleRates> {
        let frequency = self.frequencies.get(&schedule.name);
        let frequency = frequency.filter(|_| schedule.needs_frequency).copied();
        let priority = self.priorities.get(&schedule.name);
        let priority = priority.filter(|_| schedule.needs_priority).copied();
        match (frequency.map(At::from), priority.map(At::from)) {
            (Some(frequency), Some(priority)) => Some(ScheduleRates::Both {
                frequency,
                priority,
            }),
            (Some(frequency), None) => Some(ScheduleRates::Frequency(frequency)),
            (None, Some(priority)) => Some(ScheduleRates::Priority(priority)),
            (None, None) => None,
        }
    }
}

impl ProjectScenarios {
    /// Finds what a draft needs in the open texts, or returns the errors that keep its graph
    /// from being known. `storage` is the one of the project.
    pub fn examine(
        &self,
        storage: &impl Storage,
        draft: &Draft,
    ) -> Result<DraftNeeds, Vec<Diagnostic>> {
        let load = |cut: &[Name]| {
            let scenario = draft.scenario(&self.project, "", cut, &Needs::default());
            self.load(storage, file(UNSAVED, &scenario))
        };
        // A module that the catalog lacks is no error of the load.
        let BlockSupport { simulated, foreign } = block_support(&load(&[])?);
        let is_wanted = |block: &Name| match &draft.extent {
            Extent::Whole => true,
            Extent::Blocks(blocks) => blocks.contains(block),
        };
        let (running, mut cut): (Vec<_>, Vec<_>) = simulated.into_iter().partition(is_wanted);
        let (foreign, others): (Vec<_>, Vec<_>) = foreign.into_iter().partition(is_wanted);
        cut.extend(others);
        cut.extend(foreign.iter().cloned());
        cut.sort();
        let needs = needs(&load(&cut)?)?;
        Ok(DraftNeeds {
            running,
            foreign,
            cut,
            needs,
        })
    }

    /// Returns the file of a draft. `path` is the place of the file relative to the directory of
    /// the project, below which it lies; `None` for a draft that has no file.
    pub fn write(
        &self,
        draft: &Draft,
        needs: &DraftNeeds,
        path: Option<&ProjectPath>,
    ) -> SourceFile {
        let name = path.map_or(UNSAVED, ProjectPath::as_str);
        let (directory, _) = name.rsplit_once('/').unwrap_or(("", name));
        let scenario = draft.scenario(&self.project, directory, &needs.cut, &needs.needs);
        file(name, &scenario)
    }
}

fn file(name: &str, scenario: &Scenario) -> SourceFile {
    SourceFile {
        name: name.to_owned(),
        bytes: scenario.to_text().into_bytes(),
    }
}
