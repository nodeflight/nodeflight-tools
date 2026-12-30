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

//! Test bench of a scenario: a project for the native firmware, built in memory.
//!
//! [`build`] changes a copy of the project of the scenario, and the compiler
//! takes the result like any other project. The graph that runs becomes the top
//! graph. Modules of the simulation join it:
//!
//! - `sim_in_f` or `sim_in_b`, by the type, for each inport and each output of a
//!   block that is left out.
//! - `sch_sim` for each schedule that the scenario drives.
//! - `sch_sim_pause` for each pause of a schedule.
//! - `sim_out_f` or `sim_out_b` for each recorded signal. The graphs around a
//!   signal of an instance get an outport for it, which gives no line in a
//!   netlist.
//!
//! A block of these modules has the place of an item in the files of the user,
//! so every diagnostic of the compiler points there.
//!
//! Direct wires replace the labels of the diagrams, whose names could be those of
//! added blocks.
//!
//! The compiler orders the blocks of the graph before any of them is left out,
//! and the bench keeps this order: the ones that run have the delays of the
//! whole graph. A block that takes a value from outside has the turn of the block
//! whose output it replaces.

mod edit;
mod unknown;

use std::collections::{BTreeMap, BTreeSet};

use nf_kdl::Span;

use edit::{
    Names, add, block, drives, graph_mut, graphs_mut, include, outport, output_of,
    replace_in_stages, set_schedule, unique, wires,
};

use super::design::{Argument, Block as FlatBlock, BlockId, Design, Draft, Link, Slot};
use super::device::Internal;
use super::flatten::{End, Flat, flatten};
use super::graphs::{GraphId, Graphs};
use super::scenario::{
    INPUT_NAME, InputOrigin, InputValues, OutputOrigin, ResolvedScenario, ScenarioInput,
    ScenarioOutput, ScheduleFrequency, SchedulePriority, SignalLimits, SignalType,
};
use super::stages::Stages;
use super::timing::RATE_WARNING;
use super::value::Constant;
use super::{Resolution, order, quantity, timing};
use crate::catalog::{self, ArgumentKind, Direction, Module};
use crate::diagnostic::{self, Diagnostic, Severity};
use crate::model::simulation::{Pause, Pauses};
use crate::model::{
    ArgumentValue, At, BlockKind, BlockOrder, File, Graph, GraphReference, HierarchicalName, Items,
    Literal, LoadedProject, LoadedScenario, MAX_NAME_BYTES, Name, Named, SchedulePause,
    ScheduleRole, SignalParts, SignalReference, Variables, WireReference,
};
use crate::reader::SCENARIO;

/// Output of the modules that take a value from outside.
const INPUT_OUTPUT: &str = "out";
/// Arguments of the modules that record their input, with the name of the
/// channel and the value. The names of all of them are unique together.
const OUTPUT_NAME: &str = "name";
const OUTPUT_VALUE: &str = "value";
/// Module that drives a schedule in simulated time, with the argument for the
/// rate.
const SOURCE_MODULE: (&str, &str) = ("sch_sim", "frequency");
/// Module that stops a schedule of [`SOURCE_MODULE`] for some time, with the
/// arguments for the start and the end in microseconds.
const PAUSE_MODULE: (&str, &str, &str) = ("sch_sim_pause", "after", "until");
/// Module that drives a schedule by the runs of another one, with the argument
/// for their number.
const DIVIDER_MODULE: (&str, &str) = ("sch_decim", "decimation_factor");
/// Argument of [`DIVIDER_MODULE`] with the rate of the schedule that it drives.
const DIVIDED_RATE: &str = "out_frequency";
/// Argument of the modules of the simulation with their schedule.
const SCHEDULE: &str = "schedule";

/// Test bench of a scenario.
///
/// What it says about schedules and signals holds when its project compiles.
#[derive(Debug, Clone, PartialEq)]
pub struct Bench<'s> {
    /// Project for the native firmware, which exists in memory only.
    pub project: LoadedProject,
    /// Sorted by signal.
    pub inputs: Vec<BenchInput<'s>>,
    /// In the order of [`ResolvedScenario::outputs`].
    pub outputs: Vec<BenchOutput<'s>>,
    /// In the order of the graph that runs.
    pub schedules: Vec<BenchSchedule>,
    /// Effects of the scenario that the compiler does not see, sorted.
    pub warnings: Vec<Diagnostic>,
}

/// Input of a test bench, a `sim_in_f` or `sim_in_b`.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchInput<'s> {
    /// Signal, with its place at the stimulus.
    pub signal: &'s At<SignalReference>,
    pub values: InputValues<'s>,
    /// Name of the channel that the firmware reads: the signal, or a shorter name
    /// for one that no channel can have.
    pub channel: String,
    /// Schedule that reads the channel.
    pub schedule: Name,
}

/// Recorded signal of a test bench, a `sim_out_f` or `sim_out_b`.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchOutput<'s> {
    pub signal: &'s SignalReference,
    pub limits: SignalLimits<'s>,
    /// Name of the channel in the record of the schedule: the signal, or another
    /// name where the graph records one of that name itself.
    pub channel: String,
    /// Schedule that computes the signal.
    pub schedule: Name,
}

/// Schedule of a test bench.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchSchedule {
    pub name: Name,
    pub clock: ScheduleClock,
    pub frequency: FrequencyOrigin,
    pub priority: SchedulePriority,
}

/// Input that takes the delay of a feedback: it reads the value of the previous run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delay {
    /// Hierarchical name of the block, a dot, and the name of the input.
    pub input: String,
    /// Signal that the input reads: an output of a block of a module, or an input of
    /// the bench.
    pub signal: String,
}

/// What drives a schedule: a `sch_sim`, and any number of `sch_decim` after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleClock {
    /// Rate of the `sch_sim` in Hz.
    pub rate: u32,
    /// Times in which the `sch_sim` skips its runs.
    pub pauses: Pauses,
    /// Runs of the source per run, of each `sch_decim`.
    pub factors: Vec<u32>,
}

/// Where the rate of a schedule comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FrequencyOrigin {
    Project,
    /// The project has none.
    Scenario,
    Override {
        /// Rate in Hz that the project has; `None` when its source does not tell
        /// one.
        project: Option<f64>,
    },
}

impl Bench<'_> {
    /// Returns the schedule `name`.
    pub fn schedule(&self, name: &str) -> Option<&BenchSchedule> {
        self.schedules.iter().find(|s| *s.name == *name)
    }

    /// Returns the inputs with a feedback delay, in the order of the names of their
    /// blocks, then of the `mod` line. A project with errors has none.
    ///
    /// The added blocks have no such input: those that record run last, and the
    /// others read nothing.
    pub fn delays(&self) -> Vec<Delay> {
        let resolution = Resolution::read(&self.project, &mut Vec::new());
        let flat = resolution.flat(&self.project, &mut Vec::new());
        let Some((design, _)) = flat.complete() else {
            return Vec::new();
        };
        let stages = Stages::read(&self.project);
        let executions = order::order(&design, &stages, &self.project.order);
        let timing = timing::Timing::new(&design, &executions);
        let mut delays = Vec::new();
        for (id, block) in design.blocks() {
            for (operand, link) in block.links() {
                if timing.is_delayed(id, link) {
                    delays.push(Delay {
                        input: format!("{}.{}", block.name, operand.name),
                        signal: self.signal_of(&design, link),
                    });
                }
            }
        }
        delays
    }

    /// Returns the signal that a wire reads. A block that takes the place of a signal
    /// has a name that the user does not know.
    fn signal_of(&self, design: &Design<'_, Argument<'_>>, link: Link) -> String {
        if let Link::Output { block, .. } = link
            && let block = design.block(block)
            && SignalType::of_input_module(&block.module.name).is_some()
            && let Some(channel) = text(block, INPUT_NAME)
            && let Some(input) = self.inputs.iter().find(|input| input.channel == channel)
        {
            return input.signal.value.to_string();
        }
        design.link_word(link)
    }
}

impl ScheduleClock {
    /// Returns the rate of the schedule in Hz, outside of its pauses.
    pub fn hertz(&self) -> f64 {
        let factors = self.factors.iter().copied().map(f64::from);
        f64::from(self.rate) / factors.product::<f64>()
    }
}

/// Builds the test bench of a scenario, or returns the sorted reasons why the
/// simulation cannot drive its schedules. The compiler finds the errors of the
/// blocks and wires in the project of the bench.
pub fn build<'s>(
    loaded: &'s LoadedScenario,
    resolved: &ResolvedScenario<'s>,
) -> Result<Bench<'s>, Vec<Diagnostic>> {
    let mut errors = missing_modules(loaded, resolved);
    if resolved.schedules.is_empty() {
        let headline = format!("Missing schedule in {}", resolved.graph.path());
        let scenario = loaded.scenario();
        errors.push(scenario.error(scenario.header().span, SCENARIO, headline));
    }
    if errors.is_empty() {
        let mut builder = Builder::new(loaded, resolved);
        let bench = builder.build();
        if builder.errors.is_empty() {
            builder.errors.extend(builder.check_quantities());
        }
        errors = builder.errors;
        if errors.is_empty() {
            return Ok(bench);
        }
    }
    diagnostic::sort(&mut errors);
    Err(errors)
}

/// Reports the modules of the simulation that the catalog lacks. Those for bools
/// are needed by a scenario with bools alone.
fn missing_modules(loaded: &LoadedScenario, resolved: &ResolvedScenario<'_>) -> Vec<Diagnostic> {
    let modules = &loaded.project().catalog().modules;
    let float = SignalType::Float;
    let mut needed = vec![float.input_module(), float.output_module(), SOURCE_MODULE.0];
    let mut inputs = resolved.inputs.iter();
    if inputs.any(|input| input.values.signal_type() == SignalType::Bool) {
        needed.push(SignalType::Bool.input_module());
    }
    let mut outputs = resolved.outputs.iter();
    if outputs.any(|output| output.limits.signal_type() == SignalType::Bool) {
        needed.push(SignalType::Bool.output_module());
    }
    let mut schedules = resolved.schedules.iter();
    if schedules.any(|schedule| !schedule.pauses.is_empty()) {
        needed.push(PAUSE_MODULE.0);
    }
    let missing = needed
        .into_iter()
        .filter(|name| modules.get(name).is_none());
    let scenario = loaded.scenario();
    let path = &scenario.content().catalog.path;
    missing
        .map(|name| {
            let headline = format!("Missing module {name} in {}", path.value);
            scenario.error(path.span, SCENARIO, headline)
        })
        .collect()
}

/// Returns an argument of a block with a constant integer.
fn integer(block: &FlatBlock<'_, Option<Argument<'_>>>, argument: &str) -> Option<u32> {
    let mut given = block.given();
    let (_, value) = given.find(|(other, _)| other.name == argument)?;
    match value {
        Argument::Constant(Constant::Int(value)) => u32::try_from(value).ok(),
        _ => None,
    }
}

/// Returns the pause of a block of [`PAUSE_MODULE`]; `None` for another block, and
/// for times that the firmware refuses.
fn pause_of(block: &FlatBlock<'_, Option<Argument<'_>>>) -> Option<Pause> {
    let (module, after, until) = PAUSE_MODULE;
    let is_pause = block.module.name == module;
    let time = |argument| integer(block, argument).filter(|_| is_pause);
    Pause::new(time(after)?, time(until)?)
}

/// Returns the rate in Hz that a schedule has in the project, from the blocks
/// that are left out too; `None` when its source does not tell one.
fn project_rate(draft: &Draft<'_>, schedule: &str) -> Option<f64> {
    let mut divisor = 1.0;
    let mut seen = BTreeSet::new();
    let mut schedule = schedule;
    while seen.insert(schedule) {
        let mut blocks = draft.blocks.iter();
        let (source, argument) =
            blocks.find_map(|block| Some((block, driving_argument(draft, block, schedule)?)))?;
        if source.module.name != DIVIDER_MODULE.0 {
            return Some(timing::rate(source, argument)?.number()? / divisor);
        }
        divisor *= f64::from(integer(source, DIVIDER_MODULE.1)?);
        schedule = &draft.schedule(source.run_by()?).name.value;
    }
    None
}

/// Returns the argument by which a block is the source of a schedule; `None` when it
/// is not its source.
fn driving_argument<'p>(
    draft: &Draft<'p>,
    block: &FlatBlock<'p, Option<Argument<'p>>>,
    schedule: &str,
) -> Option<&'p catalog::Argument> {
    let mut driven = block.schedules(Direction::Out);
    let found = driven.find(|(_, id)| *draft.schedule(*id).name.value == *schedule);
    found.map(|(argument, _)| argument)
}

/// Input of the bench, before its schedule is known.
#[derive(Clone)]
struct StandIn<'s> {
    input: ScenarioInput<'s>,
    channel: String,
    feed: Feed,
}

/// Where the values of a [`StandIn`] come from.
#[derive(Clone)]
enum Feed {
    /// Block of the bench.
    Added(Name),
    /// Block of a graph of the user.
    Own(HierarchicalName),
}

/// Added block that records a signal.
struct Recorder<'s> {
    output: ScenarioOutput<'s>,
    block: Name,
    channel: String,
}

/// What the graph with all of its blocks tells.
struct Whole {
    /// Names of the blocks in execution order.
    order: Vec<HierarchicalName>,
    /// Names of the params.
    params: BTreeSet<HierarchicalName>,
    /// Drivers of the signals of blocks that are left out.
    drivers: BTreeMap<SignalReference, Driver>,
}

/// Block that computes a signal.
struct Driver {
    name: HierarchicalName,
    /// Schedule that the output belongs to.
    schedule: Name,
    /// Whether the schedule runs the block, so that it has a turn in it.
    has_turn: bool,
}

struct Builder<'a, 's> {
    loaded: &'s LoadedScenario,
    resolved: &'a ResolvedScenario<'s>,
    graphs: Graphs<'s>,
    /// Graph that runs.
    test: GraphId,
    /// Names of the blocks that are left out.
    cut: BTreeSet<&'s str>,
    /// Names of blocks in use.
    names: Names,
    /// Names of the channels of the inputs by signal.
    channels: BTreeMap<&'s str, String>,
    /// One per schedule of the graph, in its order.
    schedules: Vec<BenchSchedule>,
    warnings: Vec<Diagnostic>,
    errors: Vec<Diagnostic>,
}

impl<'a, 's> Builder<'a, 's> {
    fn new(loaded: &'s LoadedScenario, resolved: &'a ResolvedScenario<'s>) -> Self {
        let project = loaded.project();
        // The scenario is resolved, so the graphs have no errors.
        let graphs = Graphs::read(project, &mut Vec::new());
        let test = loaded.scenario().content().test.as_ref();
        let test = test.and_then(|test| graphs.get(&test.value));
        let blocks = resolved.graph.content().blocks.iter();
        let own = blocks.map(|block| block.name.value.to_string());
        Self {
            loaded,
            resolved,
            graphs,
            test: test.unwrap_or(Graphs::TOP),
            cut: resolved.cut.iter().map(|block| block.name()).collect(),
            names: Names::new(own.chain(device_blocks(project))),
            channels: input_channels(&resolved.inputs),
            schedules: Vec::new(),
            warnings: Vec::new(),
            errors: Vec::new(),
        }
    }

    fn build(&mut self) -> Bench<'s> {
        let mut project = self.top_project();
        let mut inputs = self.inports(&mut project.top);
        let own = read(&project, |flat| {
            self.schedules = self.clocks(&flat.draft);
            self.check_overrides(&flat.draft);
            self.check_pauses(&flat.draft);
            self.check_divided_rates(&flat.draft);
            own_inputs(&flat.draft)
        });
        self.follow_readers(&mut project, &inputs);
        let recorders = self.recorders(&mut project, &inputs, &own);
        let whole = self.whole(&project);

        let added = self.leave_out(&mut project, &whole);
        project.order = BlockOrder::Kept(self.order(&whole, &added, &recorders));
        inputs.extend(added.into_iter().map(|(_, input)| input));
        self.drive(&mut project);
        self.pause(&mut project);
        self.reduce(&mut project, &whole);
        self.follow_drivers(&mut project, &recorders);

        let own = self.resolved.inputs.iter().filter_map(|input| {
            let name = own.get(input.signal.value.as_str())?.clone();
            (input.origin == InputOrigin::Module).then(|| StandIn {
                input: input.clone(),
                channel: input.signal.value.as_str().to_owned(),
                feed: Feed::Own(name),
            })
        });
        inputs.extend(own);
        inputs.sort_by(|a, b| {
            let signal = |input: &StandIn<'s>| &input.input.signal.value;
            signal(a).cmp(signal(b))
        });
        let schedules = read(&project, |flat| {
            let scheduled = flat.draft.blocks.iter().filter_map(|block| {
                let schedule = flat.draft.schedule(block.run_by()?);
                Some((block.name.clone(), schedule.name.value.clone()))
            });
            scheduled.collect::<BTreeMap<_, _>>()
        });
        let schedule = |block: &str| {
            let schedule = schedules.get(block).cloned();
            schedule.unwrap_or_else(|| self.first_schedule())
        };
        Bench {
            inputs: inputs
                .into_iter()
                .map(|input| BenchInput {
                    signal: input.input.signal,
                    values: input.input.values,
                    channel: input.channel,
                    schedule: match &input.feed {
                        Feed::Added(name) => schedule(name),
                        Feed::Own(name) => schedule(name),
                    },
                })
                .collect(),
            outputs: recorders
                .into_iter()
                .map(|recorder| BenchOutput {
                    signal: recorder.output.signal,
                    limits: recorder.output.limits,
                    schedule: schedule(&recorder.block),
                    channel: recorder.channel,
                })
                .collect(),
            schedules: self.schedules.clone(),
            warnings: std::mem::take(&mut self.warnings),
            project,
        }
    }

    /// Returns the first error of the quantities in the graph that runs. Its inports have
    /// their quantities here: the blocks in their places take those of what they feed. The
    /// blocks that are left out do not count.
    fn check_quantities(&self) -> Option<Diagnostic> {
        if self.test == Graphs::TOP {
            // It has no inports, and the compiler checks the rest.
            return None;
        }
        let project = self.loaded.project();
        let mut ignored = Vec::new();
        let resolution = Resolution::read(project, &mut ignored);
        let graphs = &resolution.graphs;
        let mut flat = flatten(graphs, &resolution.units, self.test, &mut ignored);
        let kept = flat.wires.iter().map(|wire| {
            let source = match wire.source {
                End::Output { block, .. } => Some(&flat.draft.block(block).name),
                End::Argument { .. } | End::Inport { .. } | End::Param { .. } => None,
            };
            let mut ends = flat.reader(wire).into_iter().chain(source);
            !ends.any(|block| self.is_cut(block))
        });
        let mut kept = kept.collect::<Vec<_>>().into_iter();
        flat.wires.retain(|_| kept.next().unwrap_or(true));
        quantity::check(&flat, &project.catalog().units)
    }

    fn is_cut(&self, block: &str) -> bool {
        let top = block.split('/').next().unwrap_or(block);
        self.cut.contains(top)
    }

    fn first_schedule(&self) -> Name {
        let first = self.resolved.graph.content().schedules.iter().next();
        let first = first.expect("graph that runs has a schedule");
        first.name.value.clone()
    }

    /// Returns the project with the graph that runs as its top graph, with the
    /// priorities and the params of the scenario.
    fn top_project(&self) -> LoadedProject {
        let mut project = self.loaded.project().clone();
        project.top = self.resolved.graph.clone();
        for graph in graphs_mut(&mut project) {
            graph.connect_labels();
        }
        let content = project.top.content_mut();
        for (schedule, resolved) in content.schedules.iter_mut().zip(&self.resolved.schedules) {
            let span = match &schedule.role {
                ScheduleRole::Definition { priority } => priority.span,
                ScheduleRole::Port => schedule.name.span,
            };
            let value = match resolved.priority {
                SchedulePriority::Project(value) | SchedulePriority::Scenario(value) => value,
                SchedulePriority::Override { scenario, .. } => scenario,
            };
            let priority = At { value, span };
            schedule.role = ScheduleRole::Definition { priority };
        }
        if self.test != Graphs::TOP {
            // The top graph refers to graphs as the project does, a library to its
            // own ones by their name alone.
            if let Some(GraphReference::Library { library, .. }) = self.graphs.reference(self.test)
            {
                for block in content.blocks.iter_mut() {
                    if let BlockKind::Graph { reference, .. } = &mut block.kind
                        && let GraphReference::Own(graph) = &reference.value
                    {
                        reference.value = GraphReference::Library {
                            library: library.clone(),
                            graph: graph.clone(),
                        };
                    }
                }
            }
            // The stages name blocks of the top graph of the project.
            let stages = &mut project.project.content_mut().output.stages;
            let first = stages.iter().next().map(|stage| stage.name.value.clone());
            stages.retain(|stage| Some(&stage.name.value) == first.as_ref());
        }
        let scenario = self.loaded.scenario();
        project.variables.push(scenario.with_content(Variables {
            values: scenario.content().params.clone(),
        }));
        project
    }

    /// Puts a block in the place of each inport.
    fn inports(&mut self, top: &mut File<Graph>) -> Vec<StandIn<'s>> {
        let graph = top.content_mut();
        let ports = std::mem::take(&mut graph.inports);
        graph.outports = Items::default();
        let mut names = BTreeMap::new();
        let mut inputs = Vec::new();
        for input in &self.resolved.inputs {
            let port = ports.get(input.signal.value.as_str());
            let Some(port) = port.filter(|_| input.origin == InputOrigin::Inport) else {
                continue;
            };
            let name = self.names.add(&port.name.value);
            let span = port.name.span;
            let input = self.stand_in(input, name.clone(), span, graph);
            inputs.push(input);
            names.insert(port.name.value.clone(), name);
        }
        for wire in wires(graph) {
            if let WireReference::Inport(port) = wire
                && let Some(block) = names.get(port)
            {
                *wire = output_of(block.clone());
            }
        }
        inputs
    }

    /// Adds a block for the values of an input, with the first schedule.
    fn stand_in(
        &mut self,
        input: &ScenarioInput<'s>,
        name: Name,
        span: Option<Span>,
        graph: &mut Graph,
    ) -> StandIn<'s> {
        let channel = self.channels[input.signal.value.as_str()].clone();
        let arguments = vec![
            (
                SCHEDULE,
                ArgumentValue::Text(self.first_schedule().to_string()),
            ),
            (INPUT_NAME, ArgumentValue::Text(channel.clone())),
        ];
        let module = input.values.signal_type().input_module();
        add(graph, block(&name, module, span, arguments, None));
        StandIn {
            input: input.clone(),
            channel,
            feed: Feed::Added(name),
        }
    }

    /// Finds the clock of every schedule, and reports the sources that do not
    /// follow the simulated time.
    fn clocks(&mut self, draft: &Draft<'_>) -> Vec<BenchSchedule> {
        let mut found = Vec::new();
        for resolved in &self.resolved.schedules {
            let clock = self.clock(draft, resolved.name);
            let frequency = match resolved.frequency {
                ScheduleFrequency::Project => FrequencyOrigin::Project,
                ScheduleFrequency::Scenario(_) => FrequencyOrigin::Scenario,
                ScheduleFrequency::Override(_) => {
                    let source = self.sources(draft, resolved.name).next();
                    let rate = source.and_then(|source| {
                        timing::rate(source, driving_argument(draft, source, resolved.name)?)
                    });
                    FrequencyOrigin::Override {
                        project: rate.and_then(Constant::number),
                    }
                }
            };
            found.push(BenchSchedule {
                name: Name::new(resolved.name).expect("schedule has a name"),
                clock,
                frequency,
                priority: resolved.priority,
            });
        }
        found
    }

    /// Returns the running blocks that drive a schedule.
    fn sources<'d, 'p>(
        &self,
        draft: &'d Draft<'p>,
        schedule: &str,
    ) -> impl Iterator<Item = &'d FlatBlock<'p, Option<Argument<'p>>>> {
        draft.blocks.iter().filter(move |block| {
            driving_argument(draft, block, schedule).is_some() && !self.is_cut(&block.name)
        })
    }

    fn clock(&mut self, draft: &Draft<'_>, name: &str) -> ScheduleClock {
        let mut factors = Vec::new();
        let mut seen = BTreeSet::new();
        let mut schedule = name.to_owned();
        loop {
            let resolved = self.resolved.schedules.iter();
            let mut resolved = resolved.filter(|resolved| resolved.name == schedule);
            let given = resolved.next().map(|resolved| resolved.frequency);
            if let Some(ScheduleFrequency::Scenario(rate) | ScheduleFrequency::Override(rate)) =
                given
            {
                let pauses = self.pauses(draft, &schedule);
                return ScheduleClock {
                    rate,
                    pauses,
                    factors,
                };
            }
            // Without a source or a valid argument, the compiler has an error, and
            // the clock does not count.
            let unknown = ScheduleClock {
                rate: 1,
                pauses: Pauses::default(),
                factors: Vec::new(),
            };
            let Some(source) = self.sources(draft, &schedule).next() else {
                return unknown;
            };
            let is_loop = !seen.insert(schedule.clone());
            if source.module.name == SOURCE_MODULE.0 {
                return match integer(source, SOURCE_MODULE.1) {
                    Some(rate) => ScheduleClock {
                        rate,
                        pauses: self.pauses(draft, &schedule),
                        factors,
                    },
                    None => unknown,
                };
            }
            if source.module.name != DIVIDER_MODULE.0 || is_loop {
                let headline = format!(
                    "Invalid source {} of schedule {schedule}, expected {} or {}",
                    source.name, SOURCE_MODULE.0, DIVIDER_MODULE.0
                );
                let span = source.item.name.span;
                let error = source.origin.graph.error(span, SCENARIO, headline);
                self.errors.push(error);
                return unknown;
            }
            match (integer(source, DIVIDER_MODULE.1), source.run_by()) {
                (Some(factor), Some(id)) => {
                    factors.push(factor);
                    schedule = draft.schedule(id).name.value.to_string();
                }
                _ => return unknown,
            }
        }
    }

    /// Returns the running blocks that pause a schedule, with their times.
    fn own_pauses<'d, 'p>(
        &self,
        draft: &'d Draft<'p>,
        schedule: &str,
    ) -> impl Iterator<Item = (&'d HierarchicalName, Pause)> {
        draft.blocks.iter().filter_map(move |block| {
            let paused = draft.schedule(block.run_by()?);
            let is_own = *paused.name.value == *schedule && !self.is_cut(&block.name);
            Some((&block.name, pause_of(block).filter(|_| is_own)?))
        })
    }

    /// Returns the pauses of a schedule: those of the graph and of the scenario.
    fn pauses(&self, draft: &Draft<'_>, schedule: &str) -> Pauses {
        let mut resolved = self.resolved.schedules.iter();
        let resolved = resolved.find(|resolved| resolved.name == schedule);
        let given = resolved.map_or(&[][..], |resolved| resolved.pauses);
        let given = given.iter().filter_map(SchedulePause::time);
        let own = self.own_pauses(draft, schedule).map(|(_, pause)| pause);
        let mut pauses = Pauses::default();
        for pause in own.chain(given) {
            // An overlap has an error of `check_pauses`, or of the firmware for two
            // blocks of the graph.
            let _: Result<(), Pause> = pauses.insert(pause);
        }
        pauses
    }

    /// Checks that a `sch_sim` drives each schedule with a pause of the scenario, and
    /// that the graph has no pause at the same time.
    fn check_pauses(&mut self, draft: &Draft<'_>) {
        let file = self.loaded.scenario();
        for resolved in &self.resolved.schedules {
            let Some(first) = resolved.pauses.first() else {
                continue;
            };
            let name = resolved.name;
            let mut schedules = self.schedules.iter();
            if schedules.any(|found| *found.name == *name && !found.clock.factors.is_empty()) {
                let headline = format!(
                    "Invalid pause of schedule {name}, expected source {}, found {}",
                    SOURCE_MODULE.0, DIVIDER_MODULE.0
                );
                let error = file.error(first.node.span, SCENARIO, headline);
                self.errors.push(error);
                continue;
            }
            let own: Vec<_> = self.own_pauses(draft, name).collect();
            for pause in resolved.pauses {
                let Some(time) = pause.time() else { continue };
                let mut own = own.iter();
                if let Some((block, other)) = own.find(|(_, other)| other.overlaps(time)) {
                    let headline =
                        format!("Invalid pause {time} of {name}, overlaps {other} of {block}");
                    let error = file.error(pause.node.span, SCENARIO, headline);
                    self.errors.push(error);
                }
            }
        }
    }

    /// Checks that a source that the scenario replaces does nothing else.
    fn check_overrides(&mut self, draft: &Draft<'_>) {
        let file = self.loaded.scenario();
        for resolved in &self.resolved.schedules {
            if !matches!(resolved.frequency, ScheduleFrequency::Override(_)) {
                continue;
            }
            let given = file.content().schedules.get(resolved.name);
            let span = given.and_then(|given| Some(given.frequency()?.span));
            for source in self.sources(draft, resolved.name).collect::<Vec<_>>() {
                let count = source.schedules(Direction::Out).count();
                if count > 1 || !source.module.outputs.is_empty() {
                    let headline = format!(
                        "Invalid override of schedule {}, expected {} in cut",
                        resolved.name, source.name
                    );
                    let error = file.error(span.flatten(), SCENARIO, headline);
                    self.errors.push(error);
                }
            }
        }
    }

    /// Warns of each `sch_decim` whose `out_frequency` is wrong by a rate of the
    /// scenario. The firmware takes the nominal period of the schedule from it.
    fn check_divided_rates(&mut self, draft: &Draft<'_>) {
        let file = self.loaded.scenario();
        for divided in &self.resolved.schedules {
            // Without a source of the project, the scenario drives it.
            if divided.frequency != ScheduleFrequency::Project {
                continue;
            }
            let Some(block) = self.sources(draft, divided.name).next() else {
                continue;
            };
            let Some(nominal) = integer(block, DIVIDED_RATE).map(f64::from) else {
                continue;
            };
            if block.module.name != DIVIDER_MODULE.0 {
                continue;
            }
            let Some(span) = self.given_rate(draft, divided.name) else {
                continue;
            };
            let mut schedules = self.schedules.iter();
            let schedule = schedules.find(|schedule| *schedule.name == *divided.name);
            let rate = schedule.map(|schedule| schedule.clock.hertz());
            // The argument is an integer, which a rate need not be.
            let is_nominal = |rate: f64| (rate - nominal).abs() < 1.0;
            let project = project_rate(draft, divided.name);
            if let Some(rate) = rate.filter(|rate| !is_nominal(*rate))
                && project.is_none_or(is_nominal)
            {
                let headline = format!(
                    "{} drives {} at {rate} Hz, {DIVIDED_RATE} is {nominal} Hz",
                    block.name, divided.name
                );
                let warning = file.diagnostic(span, Severity::Warning, RATE_WARNING, headline);
                self.warnings.push(warning);
            }
        }
        diagnostic::sort(&mut self.warnings);
    }

    /// Returns the place in the scenario of the rate that a schedule follows
    /// through any number of `sch_decim`; `None` when the project has that rate.
    fn given_rate(&self, draft: &Draft<'_>, schedule: &str) -> Option<Option<Span>> {
        let schedules = &self.loaded.scenario().content().schedules;
        let mut seen = BTreeSet::new();
        let mut schedule = schedule;
        while seen.insert(schedule) {
            let given = schedules.get(schedule);
            if let Some(rate) = given.and_then(|given| given.frequency()) {
                return Some(rate.span);
            }
            let source = self.sources(draft, schedule).next()?;
            schedule = &draft.schedule(source.run_by()?).name.value;
        }
        None
    }

    /// Moves each added input to the schedule of its readers: the fastest one, of
    /// equal ones that with the highest priority, then the first one.
    fn follow_readers(&self, project: &mut LoadedProject, inputs: &[StandIn<'s>]) {
        let names: BTreeSet<&str> = inputs
            .iter()
            .filter_map(|input| match &input.feed {
                Feed::Added(name) => Some(name.as_str()),
                Feed::Own(_) => None,
            })
            .collect();
        let found = read(project, |flat| {
            let draft = &flat.draft;
            let mut found: BTreeMap<String, usize> = BTreeMap::new();
            for reader in &draft.blocks {
                let is_recorder = is_output_module(&reader.module.name);
                let is_reader = !self.is_cut(&reader.name) && !is_recorder;
                let Some(schedule) = reader.run_by().filter(|_| is_reader) else {
                    continue;
                };
                for (_, link) in reader.links() {
                    let Link::Output { block, .. } = link else {
                        continue;
                    };
                    let name = &draft.block(block).name;
                    if names.contains(name.as_str()) {
                        let best = found.entry(name.to_string()).or_insert(schedule.0);
                        if self.precedes(schedule.0, *best) {
                            *best = schedule.0;
                        }
                    }
                }
            }
            found
        });
        for (name, schedule) in found {
            let schedule = self.schedules[schedule].name.clone();
            set_schedule(project.top.content_mut(), &name, &schedule);
        }
    }

    /// Returns whether the readers on one schedule count more than those on
    /// another one.
    fn precedes(&self, a: usize, b: usize) -> bool {
        let key = |index: usize| {
            let schedule = &self.schedules[index];
            let priority = match schedule.priority {
                SchedulePriority::Project(value) | SchedulePriority::Scenario(value) => value,
                SchedulePriority::Override { scenario, .. } => scenario,
            };
            (schedule.clock.hertz(), priority)
        };
        let ((rate_a, priority_a), (rate_b, priority_b)) = (key(a), key(b));
        let order = rate_a.total_cmp(&rate_b);
        let order = order.then(priority_a.cmp(&priority_b)).then(b.cmp(&a));
        order.is_gt()
    }

    /// Adds a block for each recorded signal, on the first schedule.
    fn recorders(
        &mut self,
        project: &mut LoadedProject,
        inputs: &[StandIn<'s>],
        own: &BTreeMap<String, HierarchicalName>,
    ) -> Vec<Recorder<'s>> {
        let mut taken = read(project, |flat| self.recorded(&flat.draft));
        let mut recorders = Vec::new();
        for output in &self.resolved.outputs {
            let signal = output.signal;
            let Some((wire, span)) = self.recorded_wire(project, output, inputs, own) else {
                continue;
            };
            let channel = unique(signal, &taken);
            taken.insert(channel.clone());
            let base = signal.replace(['/', '.'], "_");
            let name = self.names.add(&format!("out_{base}"));
            let arguments = vec![
                (
                    SCHEDULE,
                    ArgumentValue::Text(self.first_schedule().to_string()),
                ),
                (OUTPUT_NAME, ArgumentValue::Text(channel.clone())),
            ];
            let input = Some((OUTPUT_VALUE, wire));
            let module = output.limits.signal_type().output_module();
            let added = block(&name, module, span, arguments, input);
            add(project.top.content_mut(), added);
            recorders.push(Recorder {
                output: output.clone(),
                block: name,
                channel,
            });
        }
        recorders
    }

    /// Returns the names of the channels that the graph records itself.
    fn recorded(&self, draft: &Draft<'_>) -> BTreeSet<String> {
        let blocks = draft.blocks.iter();
        let blocks = blocks.filter(|block| !self.is_cut(&block.name));
        let recorders = blocks.filter(|block| is_output_module(&block.module.name));
        let names = recorders.filter_map(|block| text(block, OUTPUT_NAME));
        names.map(str::to_owned).collect()
    }

    /// Returns the wire of the top graph for a recorded signal, and the place of
    /// the item of the graph that has the signal.
    fn recorded_wire(
        &self,
        project: &mut LoadedProject,
        output: &ScenarioOutput<'s>,
        inputs: &[StandIn<'s>],
        own: &BTreeMap<String, HierarchicalName>,
    ) -> Option<(WireReference, Option<Span>)> {
        let graph = self.resolved.graph.content();
        let of_inport = |port: &str| {
            let mut inputs = inputs.iter();
            let input = inputs.find(|input| input.input.signal.value.as_str() == port)?;
            match &input.feed {
                Feed::Added(name) => Some(output_of(name.clone())),
                Feed::Own(_) => None,
            }
        };
        let signal = output.signal;
        match (output.origin, signal.parts()) {
            (OutputOrigin::Outport, _) => {
                let port = graph.outports.get(signal)?;
                let wire = match graph.direct(&port.from.as_ref()?.value) {
                    WireReference::Inport(inport) => of_inport(inport)?,
                    wire => wire.clone(),
                };
                Some((wire, port.name.span))
            }
            (OutputOrigin::Input, SignalParts::Port(port)) if graph.inports.get(port).is_some() => {
                Some((of_inport(port)?, graph.inports.get(port)?.name.span))
            }
            (OutputOrigin::Input, _) if own.contains_key(signal.as_str()) => {
                self.expose(project, own.get(signal.as_str())?, INPUT_OUTPUT)
            }
            (_, SignalParts::Output { block, output }) => self.expose(project, block, output),
            (_, SignalParts::Port(_)) => None,
        }
    }

    /// Gives the graphs around a block of an instance an outport for one of its
    /// outputs. Returns the wire of the top graph that reads the output.
    ///
    /// An outport gives no line in a netlist, so other instances of the graphs may
    /// have it too, and the execution order stays.
    fn expose(
        &self,
        project: &mut LoadedProject,
        block: &str,
        output: &str,
    ) -> Option<(WireReference, Option<Span>)> {
        let path: Vec<Name> = block.split('/').map(Name::new).collect::<Option<_>>()?;
        let (last, instances) = path.split_last()?;
        let mut graphs = vec![self.test];
        for name in instances {
            graphs.push(self.graphs.target(*graphs.last()?, name)?);
        }
        let mut wire = WireReference::Output {
            block: last.clone(),
            output: Name::new(output)?,
        };
        for (instance, graph) in instances.iter().zip(&graphs[1..]).rev() {
            let graph = graph_mut(project, &self.graphs.reference(*graph)?)?;
            wire = WireReference::Output {
                block: instance.clone(),
                output: outport(graph, &wire),
            };
        }
        let top = self.resolved.graph.content().blocks.get(path.first()?)?;
        Some((wire, top.name.span))
    }

    /// Reads the graph with all of its blocks. A module that the catalog lacks
    /// counts with what its blocks show of it.
    fn whole(&self, project: &LoadedProject) -> Whole {
        let mut project = project.clone();
        for module in self.unknown_modules() {
            // A known module stays.
            let _: Result<(), &Module> = project.catalog.modules.insert(module);
        }
        read(&project, |flat| {
            let draft = &flat.draft;
            let stages = Stages::read(&project);
            let executions = order::order(draft, &stages, &BlockOrder::Computed);
            let order = executions.iter().flat_map(order::Execution::blocks);
            let root = flat.instances_of(Graphs::TOP).next();
            let inputs = self.resolved.inputs.iter();
            let signals = inputs.filter(|input| input.origin == InputOrigin::CutBlock);
            let drivers = signals.filter_map(|input| {
                let signal = &input.signal.value;
                let End::Output { block, .. } =
                    flat.source_end(root?, &wire_of(signal)?, |_, _| {})?
                else {
                    return None;
                };
                Some((signal.clone(), driver(draft, block)?))
            });
            Whole {
                order: order.map(|id| draft.block(id).name.clone()).collect(),
                params: params(draft),
                drivers: drivers.collect(),
            }
        })
    }

    /// Returns the graph that runs and those that it instantiates, directly or
    /// not. Without `with_cut`, the blocks that are left out do not count.
    fn reached(&self, with_cut: bool) -> BTreeSet<GraphId> {
        let mut reached = BTreeSet::from([self.test]);
        let mut pending = vec![self.test];
        while let Some(id) = pending.pop() {
            for block in &self.graphs.source(id).content().blocks {
                let name = block.name();
                if id == self.test && !with_cut && self.cut.contains(name) {
                    continue;
                }
                if let Some(target) = self.graphs.target(id, name)
                    && reached.insert(target)
                {
                    pending.push(target);
                }
            }
        }
        reached
    }

    /// Removes the blocks that are left out, and puts a block in the place of
    /// each of their signals. Returns these with their signals.
    fn leave_out(
        &mut self,
        project: &mut LoadedProject,
        whole: &Whole,
    ) -> Vec<(SignalReference, StandIn<'s>)> {
        let graph = project.top.content_mut();
        graph
            .blocks
            .retain(|block| !self.cut.contains(block.name()));
        for name in &self.cut {
            self.names.remove(name);
        }
        let mut added: Vec<(SignalReference, StandIn<'s>)> = Vec::new();
        let mut names: BTreeMap<WireReference, Name> = BTreeMap::new();
        let cut = self.cut.iter();
        let mut replaced: BTreeMap<&str, Vec<Name>> = cut.map(|name| (*name, Vec::new())).collect();
        let inputs = self.resolved.inputs.iter();
        let inputs: Vec<_> = inputs
            .filter(|input| input.origin == InputOrigin::CutBlock)
            .collect();
        for input in &inputs {
            let signal = &input.signal.value;
            let Some(WireReference::Output { block, output }) = wire_of(signal) else {
                continue;
            };
            let Some(item) = self.resolved.graph.content().blocks.get(&block) else {
                continue;
            };
            let is_of_block = |other: &&&ScenarioInput<'_>| {
                let wire = wire_of(&other.signal.value);
                matches!(wire, Some(WireReference::Output { block: other, .. }) if other == block)
            };
            let name = if inputs.iter().filter(is_of_block).count() == 1 {
                self.names.add(&block)
            } else {
                self.names.add(&format!("{block}_{output}"))
            };
            let stand_in = self.stand_in(input, name.clone(), item.name.span, graph);
            if let Some(driver) = whole.drivers.get(signal) {
                set_schedule(graph, &name, &driver.schedule);
            }
            replaced.entry(item.name()).or_default().push(name.clone());
            names.insert(WireReference::Output { block, output }, name);
            added.push((signal.clone(), stand_in));
        }
        for wire in wires(graph) {
            if let Some(name) = names.get(wire) {
                *wire = output_of(name.clone());
            }
        }
        replace_in_stages(project, &replaced);
        let open: Vec<_> = added
            .iter()
            .filter(|(signal, _)| !whole.drivers.contains_key(signal))
            .map(|(_, input)| input.clone())
            .collect();
        self.follow_readers(project, &open);
        added
    }

    /// Returns the blocks of the bench in execution order.
    fn order(
        &self,
        whole: &Whole,
        added: &[(SignalReference, StandIn<'s>)],
        recorders: &[Recorder<'s>],
    ) -> Vec<HierarchicalName> {
        let mut turns: BTreeMap<&HierarchicalName, Vec<HierarchicalName>> = BTreeMap::new();
        let mut order = Vec::new();
        for (signal, input) in added {
            let Feed::Added(name) = &input.feed else {
                continue;
            };
            let name = HierarchicalName::from(name.clone());
            match whole.drivers.get(signal) {
                Some(driver) if driver.has_turn => {
                    turns.entry(&driver.name).or_default().push(name);
                }
                // The value is there before the run.
                _ => order.push(name),
            }
        }
        for block in &whole.order {
            order.extend(turns.remove(block).unwrap_or_default());
            let mut recorders = recorders.iter();
            if !self.is_cut(block) && !recorders.any(|recorder| *recorder.block == **block) {
                order.push(block.clone());
            }
        }
        order.extend(
            recorders
                .iter()
                .map(|recorder| recorder.block.clone().into()),
        );
        order
    }

    /// Adds a `sch_sim` for each schedule that the scenario drives, in place of
    /// its source.
    fn drive(&mut self, project: &mut LoadedProject) {
        let modules = &self.loaded.project().catalog().modules;
        for schedule in &self.resolved.schedules {
            let (ScheduleFrequency::Scenario(rate) | ScheduleFrequency::Override(rate)) =
                schedule.frequency
            else {
                continue;
            };
            let graph = self.resolved.graph.content();
            let span = graph.schedules.get(schedule.name);
            let span = span.and_then(|schedule| schedule.name.span);
            let rate = i32::try_from(rate).unwrap_or(i32::MAX);
            let arguments = vec![
                (SCHEDULE, ArgumentValue::Text(schedule.name.to_owned())),
                (SOURCE_MODULE.1, ArgumentValue::Number(Literal::from(rate))),
            ];
            let name = self.names.add(&format!("clock_{}", schedule.name));
            let blocks = &mut project.top.content_mut().blocks;
            // The scenario drives a schedule without a source, or replaces its one.
            let sources = blocks
                .iter()
                .filter(|block| drives(block, schedule.name, modules));
            let sources: Vec<Name> = sources.map(|block| block.name.value.clone()).collect();
            blocks.retain(|block| !sources.contains(&block.name.value));
            let added = block(&name, SOURCE_MODULE.0, span, arguments, None);
            add(project.top.content_mut(), added);
            let names = sources
                .iter()
                .map(|source| (source.as_str(), vec![name.clone()]));
            replace_in_stages(project, &names.collect());
        }
    }

    /// Adds a `sch_sim_pause` for each pause of the scenario, in the stage of the
    /// `sch_sim` of its schedule: the firmware reads that line first.
    fn pause(&mut self, project: &mut LoadedProject) {
        let mut added = Vec::new();
        for schedule in &self.resolved.schedules {
            let graph = self.resolved.graph.content();
            let span = graph.schedules.get(schedule.name);
            let span = span.and_then(|schedule| schedule.name.span);
            for time in schedule.pauses.iter().filter_map(SchedulePause::time) {
                let microseconds = |time: u32| {
                    let time = i32::try_from(time).expect("time of a pause is an i32");
                    ArgumentValue::Number(Literal::from(time))
                };
                let (module, after, until) = PAUSE_MODULE;
                let arguments = vec![
                    (SCHEDULE, ArgumentValue::Text(schedule.name.to_owned())),
                    (after, microseconds(time.after_us())),
                    (until, microseconds(time.until_us())),
                ];
                let name = self.names.add(&format!("pause_{}", schedule.name));
                let pause = block(&name, module, span, arguments, None);
                add(project.top.content_mut(), pause);
                added.push((name, span));
            }
        }
        let stages = read(project, |flat| {
            let stages = Stages::read(project);
            let sources = stages.of_schedules(&flat.draft);
            let paused = flat.draft.blocks.iter().filter_map(|block| {
                let stage = sources[block.run_by()?.0]?;
                Some((block.name.to_string(), stage.0))
            });
            paused.collect::<BTreeMap<_, _>>()
        });
        for (name, span) in added {
            if let Some(stage) = stages.get(name.as_str()) {
                include(project, *stage, name, span);
            }
        }
    }

    /// Removes what the blocks that run do not use: graphs, peripherals and values
    /// of params. The catalog of the native firmware need not fit them.
    fn reduce(&self, project: &mut LoadedProject, whole: &Whole) {
        let reached = self.reached(false).into_iter();
        let reached: BTreeSet<Name> = reached
            .filter_map(|id| match self.graphs.reference(id)? {
                GraphReference::Own(name) if id != self.test => Some(name),
                _ => None,
            })
            .collect();
        project.graphs.retain(|name, _| reached.contains(name));
        let modules = &project.catalog.modules;
        let mut tags = BTreeSet::new();
        for block in &project.top.content().blocks {
            let BlockKind::Module(name) = &block.kind else {
                continue;
            };
            let arguments = modules
                .get(&name.value)
                .into_iter()
                .flat_map(|m| &m.arguments);
            for argument in arguments {
                if matches!(argument.kind, ArgumentKind::Peripheral { .. })
                    && let Some(given) = block.arguments.get(&argument.name)
                    && let ArgumentValue::Text(tag) = &given.value.value
                {
                    tags.insert(tag.clone());
                }
            }
        }
        if let Some(hardware) = &mut project.hardware {
            let peripherals = &mut hardware.content_mut().peripherals;
            peripherals.retain(|item| tags.contains(item.name()));
        }
        let left = read(project, |flat| params(&flat.draft));
        let is_top = self.test == Graphs::TOP;
        for file in &mut project.variables {
            // A name that the project does not know either stays, for the warning
            // of the compiler. Of another graph than the top one, the files have
            // no names to know.
            let is_kept = |name: &HierarchicalName| {
                left.contains(name) || (is_top && !whole.params.contains(name))
            };
            file.content_mut()
                .values
                .retain(|value| is_kept(&value.name.value));
        }
    }

    /// Moves each recording block to the schedule and the stage of the block that
    /// computes its signal.
    fn follow_drivers(&self, project: &mut LoadedProject, recorders: &[Recorder<'s>]) {
        let found = read(project, |flat| {
            let stages = Stages::read(project);
            let draft = &flat.draft;
            let sources = stages.of_schedules(draft);
            let mut found = Vec::new();
            for block in &draft.blocks {
                let mut recorders = recorders.iter();
                if !recorders.any(|recorder| *recorder.block == *block.name) {
                    continue;
                }
                let driver = block.links().find_map(|(_, link)| match link {
                    Link::Output { block, .. } => Some(draft.block(block)),
                    Link::Param(_) => None,
                });
                let schedule = driver.and_then(FlatBlock::outputs_belong_to);
                let schedule = schedule.map_or(0, |schedule| schedule.0);
                let stage = driver.map(|driver| stages.of(&driver.name));
                let stage = stage.max(sources.get(schedule).copied().flatten());
                let name = draft.schedules.get(schedule);
                let name = name.map_or_else(|| self.first_schedule(), |s| s.name.value.clone());
                let place = block.item.name.span;
                found.push((
                    block.name.to_string(),
                    place,
                    name,
                    stage.map_or(0, |s| s.0),
                ));
            }
            found
        });
        for (block, span, schedule, stage) in found {
            set_schedule(project.top.content_mut(), &block, &schedule);
            let name = Name::new(&block).expect("block has a name");
            include(project, stage, name, span);
        }
    }
}

/// Names the channels of the inputs: by the signal, or a shorter name for one
/// that no channel can have.
fn input_channels<'s>(inputs: &[ScenarioInput<'s>]) -> BTreeMap<&'s str, String> {
    let signals = inputs.iter().map(|input| input.signal.value.as_str());
    let (short, long): (Vec<_>, Vec<_>) =
        signals.partition(|signal| signal.len() <= MAX_NAME_BYTES);
    let mut taken: BTreeSet<String> = short.iter().map(|&signal| signal.to_owned()).collect();
    let mut channels: BTreeMap<_, _> = short.into_iter().map(|s| (s, s.to_owned())).collect();
    for signal in long {
        let channel = unique(signal, &taken);
        taken.insert(channel.clone());
        channels.insert(signal, channel);
    }
    channels
}

/// Returns the names of the blocks in the netlists of the device, which a
/// project cannot use.
fn device_blocks(project: &LoadedProject) -> Vec<String> {
    let internal = Internal::read(project.catalog());
    internal.blocks().map(str::to_owned).collect()
}

/// Instantiates the top graph of a project, which may have errors.
fn read<R>(project: &LoadedProject, use_flat: impl FnOnce(&Flat<'_, '_>) -> R) -> R {
    let mut ignored = Vec::new();
    let resolution = Resolution::read(project, &mut ignored);
    use_flat(&resolution.flat(project, &mut ignored))
}

/// Returns the names of the blocks that take a value from outside by their
/// signal.
fn own_inputs(draft: &Draft<'_>) -> BTreeMap<String, HierarchicalName> {
    let texts = draft.blocks.iter().filter_map(|block| {
        SignalType::of_input_module(&block.module.name)?;
        let text = text(block, INPUT_NAME)?;
        Some((text.to_owned(), block.name.clone()))
    });
    texts.collect()
}

fn is_output_module(module: &str) -> bool {
    let mut types = SignalType::ALL.into_iter();
    types.any(|signal_type| signal_type.output_module() == module)
}

/// Returns the text of an argument of a block.
fn text<'p, A: Slot<'p>>(block: &FlatBlock<'p, A>, argument: &str) -> Option<&'p str> {
    let mut given = block.given();
    given.find_map(|(other, value)| match value {
        Argument::Text(text) if other.name == argument => Some(text),
        _ => None,
    })
}

fn params(draft: &Draft<'_>) -> BTreeSet<HierarchicalName> {
    draft
        .params
        .iter()
        .map(|param| param.name.clone())
        .collect()
}

/// Describes the block that computes a signal; `None` for one whose outputs
/// belong to no schedule.
fn driver(draft: &Draft<'_>, id: BlockId) -> Option<Driver> {
    let block = draft.block(id);
    let schedule = block.outputs_belong_to()?;
    Some(Driver {
        name: block.name.clone(),
        schedule: draft.schedule(schedule).name.value.clone(),
        has_turn: block.run_by().is_some(),
    })
}

/// Returns the wire that reads a signal of a block of the top graph.
fn wire_of(signal: &SignalReference) -> Option<WireReference> {
    let SignalParts::Output { block, output } = signal.parts() else {
        return None;
    };
    Some(WireReference::Output {
        block: Name::new(block)?,
        output: Name::new(output)?,
    })
}
