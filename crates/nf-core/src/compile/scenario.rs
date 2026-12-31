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

//! Scenarios: what the names of a scenario mean in its project.
//!
//! [`resolve`] finds the graph that runs, its inputs with their stimuli, the
//! signals to record and the values of schedules and params. It compiles
//! nothing: the rates of the signals, the quantities and the arguments of the
//! blocks are checked when the graph that runs is compiled.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use nf_kdl::{Shown, Span};

use super::graphs::{GraphId, Graphs};
use super::{value, variables};
use crate::catalog::{ArgumentKind, DIVIDER_MODULE, Direction, LinkType, Modules, ValueType};
use crate::diagnostic::{self, Diagnostic};
use crate::model::{
    ArgumentValue, At, Block, BlockKind, BoolLimit, BoolWaveform, Check, File, FloatLimit,
    FloatWaveform, Graph, Limit, LoadedScenario, Name, Named, RecordedChannel, Scenario,
    ScenarioSchedule, SchedulePause, ScheduleRole, SignalParts, SignalReference, Stimulus,
    VariableValue, Waveform, WireReference,
};
use crate::reader::{NAME, REFERENCE, SCENARIO, SCHEMA, TYPE};

/// Argument of the modules that take a value from outside with the name of the
/// signal. The names of all of them are unique together.
pub(super) const INPUT_NAME: &str = "name";
/// Module that drives a schedule in simulated time, with the argument for the
/// rate.
pub(super) const SOURCE_MODULE: (&str, &str) = ("sch_sim", "frequency");

/// Type of a signal that a scenario can set, record and check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalType {
    Float,
    Bool,
}

impl SignalType {
    pub(super) const ALL: [Self; 2] = [Self::Float, Self::Bool];

    /// Returns the type of a link; `None` for one that no scenario handles.
    fn of(link_type: LinkType) -> Option<Self> {
        match link_type {
            LinkType::Value(ValueType::Float) => Some(Self::Float),
            LinkType::Value(ValueType::Bool) => Some(Self::Bool),
            LinkType::Value(ValueType::Int)
            | LinkType::Floats(_)
            | LinkType::Arming
            | LinkType::Heartbeat => None,
        }
    }

    /// Returns the module of the simulation that takes a value from outside.
    pub fn input_module(self) -> &'static str {
        match self {
            Self::Float => "sim_in_f",
            Self::Bool => "sim_in_b",
        }
    }

    /// Returns the module of the simulation that records its input.
    pub fn output_module(self) -> &'static str {
        match self {
            Self::Float => "sim_out_f",
            Self::Bool => "sim_out_b",
        }
    }

    /// Returns the type whose values the module takes from outside.
    pub fn of_input_module(module: &str) -> Option<Self> {
        let mut types = Self::ALL.into_iter();
        types.find(|signal_type| signal_type.input_module() == module)
    }

    /// Returns whether the module records its input.
    pub fn is_output_module(module: &str) -> bool {
        let mut types = Self::ALL.into_iter();
        types.any(|signal_type| signal_type.output_module() == module)
    }
}

impl From<SignalType> for LinkType {
    fn from(signal_type: SignalType) -> Self {
        Self::Value(match signal_type {
            SignalType::Float => ValueType::Float,
            SignalType::Bool => ValueType::Bool,
        })
    }
}

impl fmt::Display for SignalType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Float => "float",
            Self::Bool => "bool",
        })
    }
}

/// Scenario whose names all have a meaning.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedScenario<'s> {
    /// Graph that runs.
    pub graph: &'s File<Graph>,
    /// Blocks of the graph that are left out, sorted by name.
    pub cut: Vec<&'s Block>,
    /// Every input, sorted by the name of the signal.
    pub inputs: Vec<ScenarioInput<'s>>,
    /// Signals to record: the checked ones in the order of the checks, then the
    /// others, each once.
    pub outputs: Vec<ScenarioOutput<'s>>,
    /// Every schedule of the graph, in its order.
    pub schedules: Vec<ResolvedSchedule<'s>>,
    /// Values of params, by their names in the graph, sorted.
    pub params: Vec<&'s VariableValue>,
}

/// Input of a scenario with its values.
#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioInput<'s> {
    pub origin: InputOrigin,
    /// Signal, with its place at the stimulus.
    pub signal: &'s At<SignalReference>,
    pub values: InputValues<'s>,
}

/// Values of an input, of the type of its signal.
#[derive(Debug, Clone, PartialEq)]
pub enum InputValues<'s> {
    Float(ValueSource<'s, FloatWaveform>),
    Bool(ValueSource<'s, BoolWaveform>),
}

/// Where the values of an input come from.
#[derive(Debug, Clone, PartialEq)]
pub enum ValueSource<'s, W> {
    Waveform(&'s W),
    Playback(&'s RecordedChannel),
}

impl InputValues<'_> {
    pub fn signal_type(&self) -> SignalType {
        match self {
            Self::Float(_) => SignalType::Float,
            Self::Bool(_) => SignalType::Bool,
        }
    }
}

/// What an input of a scenario feeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputOrigin {
    /// Inport of the graph.
    Inport,
    /// Readers of an output of a block that is left out.
    CutBlock,
    /// Module of the graph that has the name of the signal.
    Module,
}

/// Recorded signal of a scenario.
#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioOutput<'s> {
    pub signal: &'s SignalReference,
    pub origin: OutputOrigin,
    pub limits: SignalLimits<'s>,
}

/// Limits of a signal, of its type, in the order of the check; none for a
/// signal that is recorded only.
#[derive(Debug, Clone, PartialEq)]
pub enum SignalLimits<'s> {
    Float(Vec<&'s FloatLimit>),
    Bool(Vec<&'s BoolLimit>),
}

impl SignalLimits<'_> {
    pub fn signal_type(&self) -> SignalType {
        match self {
            Self::Float(_) => SignalType::Float,
            Self::Bool(_) => SignalType::Bool,
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Self::Float(limits) => limits.is_empty(),
            Self::Bool(limits) => limits.is_empty(),
        }
    }
}

/// Where a recorded signal comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputOrigin {
    Outport,
    /// Output of a block, which can be in an instance.
    Block,
    /// Input of the scenario.
    Input,
}

/// Schedule of the graph of a scenario.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSchedule<'s> {
    pub name: &'s str,
    pub frequency: ScheduleFrequency,
    pub priority: SchedulePriority,
    /// Pauses of the scenario, beside those of the graph.
    pub pauses: &'s [SchedulePause],
}

/// Source of a schedule in a scenario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleFrequency {
    /// A block of the graph drives the schedule.
    Project,
    /// The scenario drives the schedule, which has no source, in Hz.
    Scenario(u32),
    /// The scenario replaces the source of the graph, in Hz.
    Override(u32),
}

/// Priority of a schedule in a scenario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulePriority {
    Project(u8),
    /// The graph has a schedule port, without a priority.
    Scenario(u8),
    Override {
        scenario: u8,
        project: u8,
    },
}

/// What a scenario has to give the graph that runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Needs {
    /// Signals that need a stimulus, sorted by name.
    pub inputs: Vec<NeededInput>,
    /// Every schedule of the graph, in its order.
    pub schedules: Vec<NeededSchedule>,
    /// Results that a scenario can record: the outports of the graph, then the outputs that
    /// blocks in `cut` or blocks for a record (`sim_out_f`, `sim_out_b`) read.
    pub results: Vec<SignalReference>,
    /// Every signal of the graph itself that a scenario can record: its outports, the outputs of
    /// the running blocks, and the inputs.
    pub signals: Vec<SignalReference>,
}

/// Signal that needs a stimulus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeededInput {
    pub signal: SignalReference,
    pub origin: InputOrigin,
    pub signal_type: NeededType,
}

/// Type of a [`NeededInput`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeededType {
    Known(SignalType),
    /// The waveform tells it, since nothing else does.
    Open,
    /// No stimulus can have the type.
    Unsupported(LinkType),
}

/// Schedule with the values that only a scenario can give it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeededSchedule {
    pub name: Name,
    /// No running block is its source.
    pub needs_frequency: bool,
    /// The graph has it as a schedule port.
    pub needs_priority: bool,
}

/// Finds what a scenario has to give the graph that runs, whatever it gives. Fails with the
/// sorted errors that keep the graph from being known: those of the files, of `test` and `cut`,
/// and of the references between graphs.
pub fn needs(loaded: &LoadedScenario) -> Result<Needs, Vec<Diagnostic>> {
    let mut errors = loaded.check();
    let graphs = Graphs::read(loaded.project(), &mut errors);
    let mut needs = Needs::default();
    if let Some(mut resolver) = Resolver::new(loaded, &graphs, &mut errors) {
        resolver.cut();
        let signals = resolver.signals();
        needs.inputs = signals.iter().filter_map(NeededInput::of).collect();
        let schedules = resolver.graph(resolver.test).schedules.iter();
        let schedules = schedules.map(|schedule| NeededSchedule {
            name: schedule.name.value.clone(),
            needs_frequency: !resolver.is_driven(&schedule.name.value),
            needs_priority: matches!(schedule.role, ScheduleRole::Port),
        });
        needs.schedules = schedules.collect();
        needs.results = resolver.results(&signals);
        needs.signals = resolver.own_signals(&signals);
    }
    if errors.is_empty() {
        return Ok(needs);
    }
    diagnostic::sort(&mut errors);
    Err(errors)
}

/// Blocks of the graph that runs, those in `cut` among them. Both lists are sorted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlockSupport {
    /// A simulation can run them.
    pub simulated: Vec<Name>,
    /// No simulation can run them: those of a module that the catalog lacks, those that drive a
    /// schedule by other means than simulated time, and instances of a graph with such a block.
    pub foreign: Vec<Name>,
}

/// Returns which blocks of the graph a simulation can run; none for a graph that is not known,
/// whose errors [`needs`] returns.
pub fn block_support(loaded: &LoadedScenario) -> BlockSupport {
    let mut ignored = Vec::new();
    let graphs = Graphs::read(loaded.project(), &mut ignored);
    let Some(resolver) = Resolver::new(loaded, &graphs, &mut ignored) else {
        return BlockSupport::default();
    };
    let mut known = BTreeMap::new();
    let mut support = BlockSupport::default();
    for block in &resolver.graph(resolver.test).blocks {
        let is_foreign = resolver.is_foreign(resolver.test, block, &mut known);
        let names = if is_foreign {
            &mut support.foreign
        } else {
            &mut support.simulated
        };
        names.push(block.name.value.clone());
    }
    support.simulated.sort();
    support.foreign.sort();
    support
}

impl NeededInput {
    /// Returns a collected signal; `None` for a name that no scenario can have, which the
    /// rules of its graph report.
    fn of((name, needed): (&String, &Needed)) -> Option<Self> {
        let signal_type = match needed.kind {
            Found::Type(kind) => {
                SignalType::of(kind).map_or(NeededType::Unsupported(kind), NeededType::Known)
            }
            Found::Untyped | Found::Missing => NeededType::Open,
        };
        Some(Self {
            signal: SignalReference::new(name)?,
            origin: needed.origin,
            signal_type,
        })
    }
}

/// Finds what the names of a scenario mean, or returns the sorted errors of the
/// scenario, of the files of its project and of the references between its
/// graphs.
pub fn resolve(loaded: &LoadedScenario) -> Result<ResolvedScenario<'_>, Vec<Diagnostic>> {
    let mut errors = loaded.check();
    let graphs = Graphs::read(loaded.project(), &mut errors);
    let resolved = find(loaded, &graphs, &mut errors);
    diagnostic::sort(&mut errors);
    match resolved {
        Some(resolved) if errors.is_empty() => Ok(resolved),
        _ => Err(errors),
    }
}

/// Resolves the parts of a scenario. Every `None` comes with an error.
fn find<'s>(
    loaded: &'s LoadedScenario,
    graphs: &Graphs<'s>,
    errors: &mut Vec<Diagnostic>,
) -> Option<ResolvedScenario<'s>> {
    let mut resolver = Resolver::new(loaded, graphs, errors)?;
    let graph = match resolver.test {
        Graphs::TOP => loaded.project().top(),
        test => graphs.source(test).file(),
    };
    let cut = resolver.cut();
    let signals = resolver.signals();
    let inputs = resolver.inputs(&signals);
    let outputs = resolver.outputs(&signals);
    let schedules = resolver.schedules();
    let params = resolver.params();
    Some(ResolvedScenario {
        graph,
        cut,
        inputs,
        outputs,
        schedules,
        params,
    })
}

struct Resolver<'a, 's> {
    file: &'s File<Scenario>,
    scenario: &'s Scenario,
    graphs: &'a Graphs<'s>,
    modules: &'s Modules,
    /// Graph that runs.
    test: GraphId,
    /// Blocks of the graph that are left out.
    cut: BTreeSet<&'s str>,
    /// Whether a block has a module that the catalog lacks: it can be the source
    /// of a schedule.
    has_unknown_module: bool,
    errors: &'a mut Vec<Diagnostic>,
}

/// Signal that needs a stimulus.
#[derive(Debug, Clone, Copy)]
struct Needed {
    origin: InputOrigin,
    kind: Found,
}

/// Result of looking up a signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Found {
    Type(LinkType),
    /// The catalog lacks the module, or nothing reads the inport.
    Untyped,
    Missing,
}

/// The signal has a type that no scenario handles, which is reported.
struct Unsupported;

/// Result of looking up an instance.
#[derive(Debug, Clone, Copy)]
enum Instance {
    Graph(GraphId),
    /// The reference has an error of its own.
    Faulty,
    Missing,
}

type Signals = BTreeMap<String, Needed>;

impl<'a, 's> Resolver<'a, 's> {
    /// Returns the signals that leave the running blocks and have a type that a scenario can
    /// record.
    fn results(&self, signals: &Signals) -> Vec<SignalReference> {
        let graph = self.graph(self.test);
        let outports = graph
            .outports
            .iter()
            .map(|port| port.name.value.to_string());
        // The input of a block for a record is a result of the graph. A scenario cannot name the
        // channel of that block, only the output that it reads.
        let is_output = |block: &Block| match &block.kind {
            BlockKind::Module(module) => SignalType::is_output_module(&module.value),
            BlockKind::Graph { .. } => false,
        };
        let readers = graph
            .blocks
            .iter()
            .filter(|block| self.cut.contains(block.name()) || is_output(block));
        let read = readers.flat_map(|block| &block.inputs).filter_map(|input| {
            match graph.direct(&input.source.wire()?.value) {
                WireReference::Output { block, .. } if self.is_cut(self.test, block) => None,
                wire @ WireReference::Output { .. } => Some(wire.to_string()),
                WireReference::Inport(_) => None,
            }
        });
        self.recordable(outports.chain(read), signals)
    }

    /// Returns the signals of the graph itself that a scenario can record. Those inside of
    /// instances are not there.
    fn own_signals(&self, signals: &Signals) -> Vec<SignalReference> {
        let graph = self.graph(self.test);
        let outports = graph
            .outports
            .iter()
            .map(|port| port.name.value.to_string());
        let outputs = self.blocks(self.test).flat_map(|block| {
            let outputs: Vec<&str> = match &block.kind {
                BlockKind::Module(module) => {
                    let module = self.modules.get(&module.value).into_iter();
                    let outputs = module.flat_map(|module| &module.outputs);
                    outputs.map(|output| output.name.as_str()).collect()
                }
                BlockKind::Graph { .. } => {
                    let target = self.graphs.target(self.test, block.name()).into_iter();
                    let ports = target.flat_map(|target| &self.graph(target).outports);
                    ports.map(|port| port.name()).collect()
                }
            };
            let outputs = outputs.into_iter();
            outputs.map(move |output| format!("{}.{output}", block.name.value))
        });
        let names = outports.chain(outputs).chain(signals.keys().cloned());
        self.recordable(names, signals)
    }

    /// Returns the signals among `names` that have a type which a scenario can record, each once.
    fn recordable(
        &self,
        names: impl Iterator<Item = String>,
        signals: &Signals,
    ) -> Vec<SignalReference> {
        let mut results = Vec::new();
        for name in names {
            let Some(signal) = SignalReference::new(&name) else {
                continue;
            };
            let (_, kind) = self.output(&signal, signals);
            let is_recordable = match kind {
                Found::Type(kind) => SignalType::of(kind).is_some(),
                Found::Untyped => true,
                Found::Missing => false,
            };
            if is_recordable && !results.contains(&signal) {
                results.push(signal);
            }
        }
        results
    }

    /// Finds the graph that runs; `None` with an error when there is none that can be read.
    fn new(
        loaded: &'s LoadedScenario,
        graphs: &'a Graphs<'s>,
        errors: &'a mut Vec<Diagnostic>,
    ) -> Option<Self> {
        let file = loaded.scenario();
        let scenario = file.content();
        let test = match &scenario.test {
            None => Graphs::TOP,
            Some(test) => {
                let Some(id) = graphs.get(&test.value) else {
                    let headline = format!("Unknown graph {}", test.value);
                    errors.push(file.error(test.span, REFERENCE, headline));
                    return None;
                };
                id
            }
        };
        (!graphs.is_oversized(test)).then(|| Self {
            file,
            scenario,
            graphs,
            modules: &loaded.project().catalog().modules,
            test,
            cut: BTreeSet::new(),
            has_unknown_module: false,
            errors,
        })
    }

    /// Returns whether no simulation can run a block. `known` has the graphs with the answer.
    fn is_foreign(
        &self,
        graph: GraphId,
        block: &Block,
        known: &mut BTreeMap<GraphId, bool>,
    ) -> bool {
        let BlockKind::Module(module) = &block.kind else {
            let Some(target) = self.graphs.target(graph, &block.name.value) else {
                return false;
            };
            if let Some(is_foreign) = known.get(&target) {
                return *is_foreign;
            }
            // A graph comes after those that it instantiates, so the search ends.
            let mut blocks = self.graph(target).blocks.iter();
            let is_foreign = blocks.any(|block| self.is_foreign(target, block, known));
            known.insert(target, is_foreign);
            return is_foreign;
        };
        let name = module.value.as_str();
        let Some(module) = self.modules.get(name) else {
            return true;
        };
        let mut arguments = module.arguments.iter();
        let is_source = arguments.any(|argument| argument.kind.direction() == Some(Direction::Out));
        is_source && ![SOURCE_MODULE.0, DIVIDER_MODULE].contains(&name)
    }

    fn error(&mut self, span: Option<Span>, code: &'static str, headline: String) {
        self.errors.push(self.file.error(span, code, headline));
    }

    fn header_error(&mut self, code: &'static str, headline: String) {
        self.error(self.file.header().span, code, headline);
    }

    fn graph(&self, id: GraphId) -> &'s Graph {
        self.graphs.source(id).content()
    }

    /// Returns the blocks of a graph that run. Only the graph of the scenario
    /// has blocks that are left out.
    fn blocks(&self, id: GraphId) -> impl Iterator<Item = &'s Block> + use<'_, 's> {
        let blocks = self.graph(id).blocks.iter();
        blocks.filter(move |block| !self.is_cut(id, &block.name.value))
    }

    fn is_cut(&self, graph: GraphId, block: &str) -> bool {
        graph == self.test && self.cut.contains(block)
    }

    /// Finds the blocks that are left out.
    fn cut(&mut self) -> Vec<&'s Block> {
        let mut blocks = Vec::new();
        for name in &self.scenario.cut {
            match self.graph(self.test).blocks.get(&name.value) {
                Some(block) => {
                    self.cut.insert(block.name.value.as_str());
                    blocks.push(block);
                }
                None => self.error(
                    name.span,
                    REFERENCE,
                    format!("Unknown block {}", name.value),
                ),
            }
        }
        blocks
    }

    /// Collects the signals that need a stimulus, and reports the modules that
    /// the catalog lacks.
    fn signals(&mut self) -> Signals {
        let mut signals = Signals::new();
        let graph = self.graph(self.test);
        for port in &graph.inports {
            let name = &port.name.value;
            let kind = self.inport_type(self.test, name);
            let origin = InputOrigin::Inport;
            signals.insert(name.to_string(), Needed { origin, kind });
        }
        for At { value: wire, span } in self.wires(self.test) {
            let WireReference::Output { block, output } = wire else {
                continue;
            };
            if !self.is_cut(self.test, block) {
                continue;
            }
            let mut kind = self.output_type(self.test, block, output);
            if kind == Found::Missing {
                let source = self.graphs.source(self.test);
                let headline = format!("Unknown source {wire}");
                self.errors.push(source.error(*span, REFERENCE, headline));
                continue;
            }
            if kind == Found::Untyped {
                kind = self.read_type(self.test, |other| other == wire);
            }
            let origin = InputOrigin::CutBlock;
            signals.insert(wire.to_string(), Needed { origin, kind });
        }
        // The size limit of the graph bounds the number of instances.
        let mut pending = vec![(self.test, String::new())];
        while let Some((id, prefix)) = pending.pop() {
            let blocks: Vec<_> = self.blocks(id).collect();
            for block in blocks {
                let name = format!("{prefix}{}", block.name.value);
                match &block.kind {
                    BlockKind::Graph { .. } => {
                        if let Some(target) = self.graphs.target(id, &block.name.value) {
                            pending.push((target, format!("{name}/")));
                        }
                    }
                    BlockKind::Module(module) => {
                        if self.modules.get(&module.value).is_none() {
                            self.has_unknown_module = true;
                            let headline =
                                format!("Unknown module {} of block {name}", module.value);
                            let source = self.graphs.source(id);
                            self.errors
                                .push(source.error(module.span, REFERENCE, headline));
                        } else if let Some(kind) = SignalType::of_input_module(&module.value) {
                            self.input_module(id, block, kind, &mut signals);
                        }
                    }
                }
            }
        }
        signals
    }

    /// Adds the signal of a module that takes its output from outside.
    fn input_module(
        &mut self,
        graph: GraphId,
        block: &Block,
        signal_type: SignalType,
        signals: &mut Signals,
    ) {
        let Some(argument) = block.arguments.get(INPUT_NAME) else {
            // The argument is missing, which the compiler reports.
            return;
        };
        let ArgumentValue::Text(name) = &argument.value.value else {
            return;
        };
        let source = self.graphs.source(graph);
        let span = argument.value.span;
        if SignalReference::new(name).is_none() {
            let headline = format!("Invalid signal {}", Shown(name));
            self.errors.push(source.error(span, SCHEMA, headline));
        } else if signals.contains_key(name) {
            let headline = format!("Duplicate signal {name}");
            self.errors.push(source.error(span, NAME, headline));
        } else {
            let origin = InputOrigin::Module;
            let kind = Found::Type(signal_type.into());
            signals.insert(name.clone(), Needed { origin, kind });
        }
    }

    /// Returns the sources that the running blocks of a graph and its outports
    /// read. That of a label is there once, with its place at the label.
    fn wires(&self, graph: GraphId) -> Vec<&'s At<WireReference>> {
        let inputs = self.blocks(graph).flat_map(|block| &block.inputs);
        let wires = inputs.filter_map(|input| input.source.wire());
        let content = self.graph(graph);
        let outports = content
            .outports
            .iter()
            .filter_map(|port| port.from.as_ref());
        let mut labels = BTreeSet::new();
        let mut sources = Vec::new();
        for from in wires.chain(outports) {
            let label = content.label_of(&from.value);
            match label.and_then(|label| Some((label.name(), label.source.as_ref()?))) {
                Some((name, source)) if labels.insert(name) => sources.push(&source.from),
                Some(_) => {}
                None => sources.push(from),
            }
        }
        sources
    }

    /// Returns the type of the output of a block, or of the outport of an
    /// instance.
    fn output_type(&self, graph: GraphId, block: &str, output: &str) -> Found {
        let (mut graph, mut block, mut output) = (graph, block, output);
        // A graph comes after those that it instantiates, so the search ends.
        loop {
            let Some(found) = self.graph(graph).blocks.get(block) else {
                return Found::Missing;
            };
            if let BlockKind::Module(module) = &found.kind {
                let Some(module) = self.modules.get(&module.value) else {
                    return Found::Untyped;
                };
                let mut outputs = module.outputs.iter();
                let output = outputs.find(|other| other.name == output);
                return output.map_or(Found::Missing, |output| {
                    Found::Type(output.signal.link_type())
                });
            }
            let Some(target) = self.graphs.target(graph, block) else {
                return Found::Untyped;
            };
            let content = self.graph(target);
            let Some(port) = content.outports.get(output) else {
                return Found::Missing;
            };
            // The rules of the graph file report an outport without a source.
            let Some(from) = &port.from else {
                return Found::Untyped;
            };
            match content.direct(&from.value) {
                // An outport follows a block, which the compiler checks.
                WireReference::Inport(_) => return Found::Untyped,
                WireReference::Output {
                    block: inner,
                    output: name,
                } => (graph, block, output) = (target, inner, name),
            }
        }
    }

    fn inport_type(&self, graph: GraphId, inport: &str) -> Found {
        self.read_type(
            graph,
            |wire| matches!(wire, WireReference::Inport(name) if name == inport),
        )
    }

    /// Returns the type of the first input that reads the source `is_read` and
    /// has a known type.
    fn read_type(&self, graph: GraphId, is_read: impl Fn(&WireReference) -> bool) -> Found {
        let mut pending: Vec<(GraphId, &Block, &str)> = Vec::new();
        for (block, wire, input) in self.wired_inputs(graph) {
            if is_read(wire) {
                pending.push((graph, block, input));
            }
        }
        // The first one in the file is the last one of the list.
        pending.reverse();
        let mut seen = BTreeSet::new();
        while let Some((graph, block, input)) = pending.pop() {
            match &block.kind {
                BlockKind::Module(module) => {
                    let module = self.modules.get(&module.value);
                    let argument = module.and_then(|module| module.input(input));
                    if let Some(ArgumentKind::Link { signal, .. }) = argument.map(|a| &a.kind) {
                        return Found::Type(signal.link_type());
                    }
                }
                BlockKind::Graph { .. } => {
                    let Some(target) = self.graphs.target(graph, &block.name.value) else {
                        continue;
                    };
                    if !seen.insert((target, input)) {
                        continue;
                    }
                    let readers = self.wired_inputs(target).filter(
                        |(_, wire, _)| matches!(wire, WireReference::Inport(name) if name == input),
                    );
                    let readers: Vec<_> = readers
                        .map(|(block, _, input)| (target, block, input))
                        .collect();
                    pending.extend(readers.into_iter().rev());
                }
            }
        }
        Found::Untyped
    }

    /// Returns the inputs of the running blocks of a graph that have a wire.
    fn wired_inputs(
        &self,
        graph: GraphId,
    ) -> impl Iterator<Item = (&'s Block, &'s WireReference, &'s str)> + use<'_, 's> {
        let content = self.graph(graph);
        self.blocks(graph).flat_map(move |block| {
            block.inputs.iter().filter_map(move |input| {
                let source = content.direct(&input.source.wire()?.value);
                Some((block, source, input.name.value.as_str()))
            })
        })
    }

    /// Finds the input of every stimulus, and the inputs without one.
    fn inputs(&mut self, signals: &Signals) -> Vec<ScenarioInput<'s>> {
        let mut inputs = Vec::new();
        for stimulus in &self.scenario.stimuli {
            let signal = &stimulus.signal;
            let needed = signals.get(signal.value.as_str()).copied();
            let needed = needed.or_else(|| self.unread(&signal.value));
            let Some(needed) = needed.filter(|needed| needed.kind != Found::Missing) else {
                self.error(
                    signal.span,
                    REFERENCE,
                    format!("Unknown signal {}", signal.value),
                );
                continue;
            };
            if let Some(values) = self.values(stimulus, needed.kind) {
                inputs.push(ScenarioInput {
                    origin: needed.origin,
                    signal,
                    values,
                });
            }
        }
        for (name, needed) in signals {
            if self.scenario.stimuli.get(name).is_some() {
                continue;
            }
            // No stimulus gives another type, so a missing one is no advice then.
            if self
                .signal_type(self.file.header().span, name, needed.kind)
                .is_ok()
            {
                self.header_error(SCENARIO, format!("Missing stimulus {name}"));
            }
        }
        inputs.sort_by(|a, b| a.signal.value.cmp(&b.signal.value));
        inputs
    }

    /// Returns an output of a block that is left out and that nothing reads.
    fn unread(&self, signal: &SignalReference) -> Option<Needed> {
        let SignalParts::Output { block, output } = signal.parts() else {
            return None;
        };
        if !self.is_cut(self.test, block) {
            return None;
        }
        let kind = self.output_type(self.test, block, output);
        // Without the module, a wire is the only sign of the output.
        matches!(kind, Found::Type(_)).then_some(Needed {
            origin: InputOrigin::CutBlock,
            kind,
        })
    }

    /// Returns the type of a signal; `None` when it is unknown. Reports a type
    /// that no scenario handles.
    fn signal_type(
        &mut self,
        span: Option<Span>,
        signal: &str,
        found: Found,
    ) -> Result<Option<SignalType>, Unsupported> {
        let Found::Type(kind) = found else {
            return Ok(None);
        };
        let signal_type = SignalType::of(kind);
        if signal_type.is_none() {
            let headline = format!("Expected float or bool for {signal}, found {kind}");
            self.error(span, TYPE, headline);
        }
        signal_type.map(Some).ok_or(Unsupported)
    }

    /// Reports a waveform or limit of another type than its signal.
    fn mismatch(&mut self, signal: &At<SignalReference>, expected: SignalType, found: &str) {
        let headline = format!("Expected {expected} for {}, found {found}", signal.value);
        self.error(signal.span, TYPE, headline);
    }

    /// Returns the values of a stimulus for a signal; `None` with an error when
    /// their types differ. The waveform tells the type of a signal without one.
    fn values(&mut self, stimulus: &'s Stimulus, found: Found) -> Option<InputValues<'s>> {
        let signal = &stimulus.signal;
        let expected = self.signal_type(signal.span, &signal.value, found).ok()?;
        let node = stimulus.waveform.node_name();
        match (&stimulus.waveform, expected) {
            (Waveform::Float(_), Some(expected @ SignalType::Bool)) => {
                self.mismatch(signal, expected, &format!("float of {node}"));
                None
            }
            (Waveform::Bool(_), Some(expected @ SignalType::Float)) => {
                self.mismatch(signal, expected, &format!("bool of {node}"));
                None
            }
            (Waveform::Float(waveform), _) => {
                Some(InputValues::Float(ValueSource::Waveform(waveform)))
            }
            (Waveform::Bool(waveform), _) => {
                Some(InputValues::Bool(ValueSource::Waveform(waveform)))
            }
            (Waveform::Playback(channel), Some(SignalType::Bool)) => {
                Some(InputValues::Bool(ValueSource::Playback(channel)))
            }
            (Waveform::Playback(channel), _) => {
                Some(InputValues::Float(ValueSource::Playback(channel)))
            }
        }
    }

    /// Returns the limits of a check for a signal; reports those of another
    /// type. The first limit tells the type of a signal without one.
    fn limits(&mut self, check: &'s Check, expected: Option<SignalType>) -> SignalLimits<'s> {
        let (mut floats, mut bools) = (Vec::new(), Vec::new());
        for limit in &check.limits {
            match limit {
                Limit::Float(limit) => floats.push(limit),
                Limit::Bool(limit) => bools.push(limit),
            }
        }
        let first = match check.limits.first() {
            Some(Limit::Bool(_)) => SignalType::Bool,
            Some(Limit::Float(_)) | None => SignalType::Float,
        };
        let expected = expected.unwrap_or(first);
        match expected {
            SignalType::Float => {
                for limit in bools {
                    let found = format!("bool of {}", limit.node_name());
                    self.mismatch(&check.signal, expected, &found);
                }
                SignalLimits::Float(floats)
            }
            SignalType::Bool => {
                for limit in floats {
                    let found = format!("float of {}", limit.node_name());
                    self.mismatch(&check.signal, expected, &found);
                }
                SignalLimits::Bool(bools)
            }
        }
    }

    /// Finds the signals to record.
    fn outputs(&mut self, signals: &Signals) -> Vec<ScenarioOutput<'s>> {
        let checks = self.scenario.checks.iter();
        let checks = checks.map(|check| (&check.signal, Some(check)));
        let records = self.scenario.records.iter().map(|signal| (signal, None));
        let mut outputs: Vec<ScenarioOutput<'s>> = Vec::new();
        let mut seen = BTreeSet::new();
        for (item, check) in checks.chain(records) {
            let signal = &item.value;
            if !seen.insert(signal) {
                continue;
            }
            let (origin, kind) = self.output(signal, signals);
            if kind == Found::Missing {
                self.error(item.span, REFERENCE, format!("Unknown signal {signal}"));
                continue;
            }
            let is_unsupported =
                matches!(kind, Found::Type(kind) if SignalType::of(kind).is_none());
            if is_unsupported && origin == OutputOrigin::Input {
                // The error is at its stimulus.
                continue;
            }
            let Ok(signal_type) = self.signal_type(item.span, signal, kind) else {
                continue;
            };
            let limits = match (check, signal_type) {
                (Some(check), signal_type) => self.limits(check, signal_type),
                (None, Some(SignalType::Bool)) => SignalLimits::Bool(Vec::new()),
                (None, _) => SignalLimits::Float(Vec::new()),
            };
            outputs.push(ScenarioOutput {
                signal,
                origin,
                limits,
            });
        }
        outputs
    }

    /// Returns the type of an input. Its stimulus tells the one that nothing else
    /// does.
    fn input_type(&self, signal: &str, signals: &Signals) -> Found {
        let kind = signals
            .get(signal)
            .map_or(Found::Missing, |needed| needed.kind);
        if kind != Found::Untyped {
            return kind;
        }
        match self.scenario.stimuli.get(signal).map(|s| &s.waveform) {
            Some(Waveform::Bool(_)) => Found::Type(SignalType::Bool.into()),
            // A playback has the type of `values`.
            Some(Waveform::Float(_) | Waveform::Playback(_)) => {
                Found::Type(SignalType::Float.into())
            }
            None => Found::Untyped,
        }
    }

    /// Finds a signal to record. An outport comes before an input of its name.
    fn output(&self, signal: &SignalReference, signals: &Signals) -> (OutputOrigin, Found) {
        let input = || {
            let mut kind = self.input_type(signal, signals);
            // An output that nothing reads is an input with its stimulus alone.
            if kind == Found::Missing && self.scenario.stimuli.get(signal).is_some() {
                kind = self.unread(signal).map_or(kind, |needed| needed.kind);
            }
            (OutputOrigin::Input, kind)
        };
        match signal.parts() {
            SignalParts::Port(name) => {
                let graph = self.graph(self.test);
                let Some(port) = graph.outports.get(name) else {
                    return input();
                };
                let from = port.from.as_ref().map(|from| graph.direct(&from.value));
                let kind = match from {
                    None => Found::Untyped,
                    Some(WireReference::Inport(inport)) => self.input_type(inport, signals),
                    Some(WireReference::Output { block, output }) => {
                        self.output_type(self.test, block, output)
                    }
                };
                // The source of an outport that does not exist is an error of
                // the graph, not of the scenario.
                let is_missing = kind == Found::Missing;
                let kind = if is_missing { Found::Untyped } else { kind };
                (OutputOrigin::Outport, kind)
            }
            SignalParts::Output { block, output } => {
                if self.is_cut(self.test, block) {
                    return input();
                }
                let (path, name) = block.rsplit_once('/').unwrap_or(("", block));
                let kind = match self.instance(path) {
                    Instance::Graph(graph) => self.output_type(graph, name, output),
                    Instance::Faulty => Found::Untyped,
                    Instance::Missing => Found::Missing,
                };
                (OutputOrigin::Block, kind)
            }
        }
    }

    /// Finds the instance with a hierarchical name; the empty name stands for
    /// the graph that runs.
    fn instance(&self, path: &str) -> Instance {
        let mut graph = self.test;
        for name in path.split('/').filter(|name| !name.is_empty()) {
            let block = self.graph(graph).blocks.get(name);
            let is_instance =
                block.is_some_and(|block| matches!(block.kind, BlockKind::Graph { .. }));
            if !is_instance || self.is_cut(graph, name) {
                return Instance::Missing;
            }
            match self.graphs.target(graph, name) {
                Some(target) => graph = target,
                None => return Instance::Faulty,
            }
        }
        Instance::Graph(graph)
    }

    /// Finds rate and priority of every schedule.
    fn schedules(&mut self) -> Vec<ResolvedSchedule<'s>> {
        let graph = self.graph(self.test);
        for schedule in &self.scenario.schedules {
            let name = &schedule.name;
            if graph.schedules.get(&name.value).is_none() {
                let headline = format!("Unknown schedule {}", name.value);
                self.error(name.span, REFERENCE, headline);
            }
        }
        let mut resolved = Vec::new();
        for schedule in &graph.schedules {
            let name = schedule.name.value.as_str();
            let given = self.scenario.schedules.get(name);
            let frequency = self.frequency(name, given);
            let priority = self.priority(name, schedule.role, given);
            if let (Some(frequency), Some(priority)) = (frequency, priority) {
                resolved.push(ResolvedSchedule {
                    name,
                    frequency,
                    priority,
                    pauses: given.map_or(&[], |given| &given.pauses),
                });
            }
        }
        resolved
    }

    fn frequency(
        &mut self,
        name: &str,
        given: Option<&ScenarioSchedule>,
    ) -> Option<ScheduleFrequency> {
        let is_driven = self.is_driven(name);
        let value = given.and_then(|given| Some((given, given.frequency()?)));
        match value {
            Some((given, value)) if is_driven => {
                if given.is_override {
                    return Some(ScheduleFrequency::Override(value.value));
                }
                self.needs_override(value.span, "frequency", name);
                None
            }
            Some((_, value)) => Some(ScheduleFrequency::Scenario(value.value)),
            None if is_driven => Some(ScheduleFrequency::Project),
            None => {
                // The unknown module has an error of its own.
                if !self.has_unknown_module {
                    self.missing_rate(given, "frequency", name);
                }
                None
            }
        }
    }

    fn priority(
        &mut self,
        name: &str,
        role: ScheduleRole,
        given: Option<&ScenarioSchedule>,
    ) -> Option<SchedulePriority> {
        let value = given.and_then(|given| Some((given, given.priority()?)));
        match (role, value) {
            (ScheduleRole::Definition { priority }, None) => {
                Some(SchedulePriority::Project(priority.value))
            }
            (ScheduleRole::Definition { priority }, Some((given, value))) => {
                if given.is_override {
                    return Some(SchedulePriority::Override {
                        scenario: value.value,
                        project: priority.value,
                    });
                }
                self.needs_override(value.span, "priority", name);
                None
            }
            (ScheduleRole::Port, Some((_, value))) => Some(SchedulePriority::Scenario(value.value)),
            (ScheduleRole::Port, None) => {
                self.missing_rate(given, "priority", name);
                None
            }
        }
    }

    fn needs_override(&mut self, span: Option<Span>, item: &str, schedule: &str) {
        let headline = format!("Duplicate {item} of schedule {schedule}, expected override=#true");
        self.error(span, SCENARIO, headline);
    }

    fn missing_rate(&mut self, given: Option<&ScenarioSchedule>, item: &str, schedule: &str) {
        let span = match given {
            Some(given) => given.name.span,
            None => self.file.header().span,
        };
        let headline = format!("Missing {item} of schedule {schedule}");
        self.error(span, SCENARIO, headline);
    }

    /// Returns whether a running block is the source of a schedule of the graph
    /// that runs.
    fn is_driven(&self, schedule: &str) -> bool {
        let mut pending = vec![(self.test, schedule)];
        let mut seen: BTreeSet<_> = pending.iter().copied().collect();
        while let Some((graph, schedule)) = pending.pop() {
            for block in self.blocks(graph) {
                let given = block.arguments.iter().filter(|argument| {
                    matches!(&argument.value.value, ArgumentValue::Text(text) if text == schedule)
                });
                for name in given.map(|argument| argument.name.as_str()) {
                    match &block.kind {
                        BlockKind::Graph { .. } => {
                            let target = self.graphs.target(graph, &block.name.value);
                            if let Some(target) = target
                                && seen.insert((target, name))
                            {
                                pending.push((target, name));
                            }
                        }
                        BlockKind::Module(module) if self.is_source(&module.value, name) => {
                            return true;
                        }
                        BlockKind::Module(_) => {}
                    }
                }
            }
        }
        false
    }

    /// Returns whether a module drives the schedule of an argument.
    fn is_source(&self, module: &str, argument: &str) -> bool {
        let module = self.modules.get(module);
        let mut arguments = module.into_iter().flat_map(|module| &module.arguments);
        arguments.any(|other| {
            let is_output = other.kind.direction() == Some(Direction::Out);
            other.name == argument && is_output
        })
    }

    /// Checks the values of the params.
    fn params(&mut self) -> Vec<&'s VariableValue> {
        let mut params = Vec::new();
        for given in &self.scenario.params {
            let name = given.name.value.as_str();
            let (path, own) = name.rsplit_once('/').unwrap_or(("", name));
            let param = match self.instance(path) {
                Instance::Graph(graph) if !self.is_bound(path, own) => {
                    self.graph(graph).params.get(own)
                }
                Instance::Faulty => continue,
                Instance::Graph(_) | Instance::Missing => None,
            };
            let Some(param) = param else {
                self.error(
                    given.name.span,
                    REFERENCE,
                    format!("Unknown parameter {name}"),
                );
                continue;
            };
            // An empty range is an error of the declaration.
            if !variables::has_empty_range(&param.kind)
                && let Err(error) = value::param(name, &param.kind, &given.value.value)
            {
                self.error(given.value.span, error.code, error.headline);
            }
            params.push(given);
        }
        params
    }

    /// Returns whether a param of the instance `path` follows one of the graph
    /// around it, which has the value.
    fn is_bound(&self, path: &str, param: &str) -> bool {
        let (outer, instance) = path.rsplit_once('/').unwrap_or(("", path));
        let Instance::Graph(graph) = self.instance(outer) else {
            return false;
        };
        let block = self.graph(graph).blocks.get(instance);
        block.is_some_and(|block| match &block.kind {
            BlockKind::Graph { bindings, .. } => bindings.get(param).is_some(),
            BlockKind::Module(_) => false,
        })
    }
}
