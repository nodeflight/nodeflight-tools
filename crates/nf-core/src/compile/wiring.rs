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

//! Wires that a graph could have.
//!
//! A wire is possible when the project with it has no error that the project
//! without it lacks. Five rules of the compiler depend on the two ends of a
//! wire: the structural types, the quantities, the order of the stages, the one
//! schedule of a [vector](super::vectors), and that a module drives the wire.
//!
//! Types and quantities are equations of one [`Assignment`]. A structural type
//! is a factor of its own there, so two types agree exactly when their quotient
//! is 1, and the type of an inport is a variable like its quantity.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::Resolution;
use super::design::{BlockId, ScheduleId};
use super::flatten::{self, End, Flat, InstanceId, WireNode};
use super::graphs::{GraphId, Graphs};
use super::quantity::{self, Assignment, Product, Variable};
use super::resolve::MemberKind;
use super::stages::{StageId, Stages};
use super::vectors;
use crate::catalog::{ArgumentKind, LinkType, Units};
use crate::model::{Graph, LoadedProject, Name, Tag, WireReference};

/// End of a wire in a graph that reads a value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum WireTarget {
    /// Input of a module, or inport of an instance.
    Input { block: Name, input: Name },
    /// Outport of the graph.
    Outport(Name),
}

/// Writes `<block>.<input>`, or the name of the outport.
impl fmt::Display for WireTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input { block, input } => write!(f, "{block}.{input}"),
            Self::Outport(name) => name.fmt(f),
        }
    }
}

/// Rule of the compiler that a new wire breaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mismatch {
    /// The two ends have different types.
    Type(Difference),
    /// The two ends have different quantities.
    Quantity(Difference),
    /// Instances alone pass the value on, and no module gives it.
    Undriven,
    /// A block reads a value of a later stage.
    LaterStage,
    /// A block reads a vector of another schedule.
    OtherSchedule,
    /// The signal of the source has this label already.
    Named(Name),
}

/// Types or quantities of the ends of a wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    /// Input that expects another value: the target of the wire, or one that gets its
    /// value by it, in the names of the project.
    pub reader: String,
    pub expected: String,
    pub found: String,
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            reader,
            expected,
            found,
        } = self;
        write!(f, "Expected {expected} for {reader}, found {found}")
    }
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Type(difference) | Self::Quantity(difference) => difference.fmt(f),
            Self::Undriven => f.write_str("Missing module as source, wire returns to itself"),
            Self::LaterStage => f.write_str("Invalid read of value from later stage"),
            Self::OtherSchedule => f.write_str("Invalid vector between schedules"),
            Self::Named(label) => write!(f, "Signal has label {label}"),
        }
    }
}

/// Ends of the wires of one graph, with the rules that a new wire has to meet
/// in every instance of the graph.
#[derive(Debug)]
pub struct Wiring {
    /// Starts of wires that the graph offers.
    sources: BTreeSet<WireReference>,
    targets: BTreeSet<WireTarget>,
    /// Readers of the tags of each label.
    labels: BTreeMap<Name, Vec<WireTarget>>,
    /// Labels by the sources whose signals they name.
    named: BTreeMap<WireReference, Name>,
    /// One per flat netlist that has instances of the graph.
    netlists: Vec<Netlist>,
}

/// Flat netlist as the equations of its wires.
#[derive(Debug)]
struct Netlist {
    wires: Vec<Wire>,
    copies: Vec<Copy>,
    /// Stage of each block; empty for a project with one stage.
    stages: BTreeMap<BlockId, StageId>,
    vectors: Vectors,
}

/// Schedules of the ends of vectors, without those that are not known.
#[derive(Debug, Default)]
struct Vectors {
    /// Schedule that each output with a vector belongs to.
    outputs: BTreeMap<(BlockId, usize), ScheduleId>,
    /// Schedule that runs each block; empty without such an output.
    readers: BTreeMap<BlockId, ScheduleId>,
}

#[derive(Debug)]
struct Wire {
    /// Input that reads it, in the names of the project; empty for a binding.
    name: String,
    reader: Port,
    source: Place,
    equations: Vec<Product>,
}

/// Instance of the graph.
#[derive(Debug, Default)]
struct Copy {
    /// An end that an error hides is not there.
    sources: BTreeMap<WireReference, Port>,
    inputs: BTreeMap<WireTarget, Port>,
    /// Wires by the target of the graph whose change moves their source: the
    /// wire of an input, or the wires that leave the instance by an outport.
    wires: BTreeMap<WireTarget, Vec<usize>>,
}

/// End of a wire with what it asks of the other one.
#[derive(Debug, Clone)]
struct Port {
    place: Place,
    link_type: Option<Product>,
    quantity: Option<Product>,
}

/// Place of an end in the netlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    /// Input of a block of a module.
    Block(BlockId),
    /// Output of a block by index.
    Output(BlockId, usize),
    Param,
    /// Inport of an instance by index.
    Inport(InstanceId, usize),
}

/// Wire that a check adds to a [`Netlist`].
#[derive(Clone, Copy)]
struct Added<'a> {
    /// Name of the reader that an outport leads to; `None` when the target of the new
    /// wire is the reader.
    name: Option<&'a str>,
    reader: &'a Port,
    source: &'a Port,
}

impl Wiring {
    /// Reads the graph file at a project path; `None` for a path that is no
    /// graph of the project or of its libraries.
    pub fn of(project: &LoadedProject, path: &str) -> Option<Self> {
        let resolution = Resolution::read(project, &mut Vec::new());
        let graphs = &resolution.graphs;
        let mut ids = (0..graphs.len()).map(GraphId);
        let graph = ids.find(|id| graphs.source(*id).path() == path)?;
        let content = graphs.source(graph).content();

        let inports = content.inports.iter();
        let inports = inports.map(|port| WireReference::Inport(port.name.value.clone()));
        let outports = content.outports.iter();
        let outports = outports.map(|port| WireTarget::Outport(port.name.value.clone()));
        let mut sources: BTreeSet<_> = inports.collect();
        let mut targets: BTreeSet<_> = outports.collect();
        for (block, outputs, inputs) in ports(&resolution, graph) {
            let output = |output| WireReference::Output {
                block: block.clone(),
                output,
            };
            let input = |input| WireTarget::Input {
                block: block.clone(),
                input,
            };
            sources.extend(outputs.into_iter().map(output));
            targets.extend(inputs.into_iter().map(input));
        }
        // A tag takes the place of the source of its label.
        for label in &content.labels {
            let tag = |tag: &Tag| WireReference::Output {
                block: label.name.value.clone(),
                output: tag.name.value.clone(),
            };
            let has_source = label
                .source
                .as_ref()
                .is_some_and(|source| sources.contains(&source.from.value));
            sources.extend(label.tags.iter().filter(|_| has_source).map(tag));
        }

        let mut named = BTreeMap::new();
        for label in &content.labels {
            if let Some(source) = &label.source {
                let name = || label.name.value.clone();
                named.entry(source.from.value.clone()).or_insert_with(name);
            }
        }

        let units = &project.catalog().units;
        let stages = Stages::read(project);
        // The compiler checks a graph without instances by itself.
        let roots = std::iter::once(Graphs::TOP).chain(graphs.unused());
        let roots = roots.filter(|root| !graphs.is_oversized(*root));
        let netlists = roots.filter_map(|root| {
            let flat = flatten::flatten(graphs, &resolution.units, root, &mut Vec::new());
            flat.instances_of(graph).next()?;
            let stages = (root == Graphs::TOP).then_some(&stages);
            Some(Netlist::new(
                &flat, graph, units, stages, &sources, &targets,
            ))
        });
        let netlists = netlists.collect();
        Some(Self {
            labels: label_readers(content),
            named,
            netlists,
            sources,
            targets,
        })
    }

    /// Returns the starts of wires that the graph has, as far as its modules and
    /// graphs are known.
    pub fn all_sources(&self) -> &BTreeSet<WireReference> {
        &self.sources
    }

    /// Returns the ends that take a wire, under the same condition.
    pub fn all_targets(&self) -> &BTreeSet<WireTarget> {
        &self.targets
    }

    /// Returns the inputs and the outports that read a label; `None` for a name that no
    /// label has.
    pub fn label_readers(&self, label: &str) -> Option<&[WireTarget]> {
        self.labels.get(label).map(Vec::as_slice)
    }

    /// Returns the label that names the signal of a source.
    pub fn label_from(&self, source: &WireReference) -> Option<&Name> {
        self.named.get(source)
    }

    /// Returns the targets that a wire from `source` can have. The wire
    /// replaces the one that its target has now, and those of `replaced`.
    pub fn targets(&self, source: &WireReference, replaced: &[WireTarget]) -> BTreeSet<WireTarget> {
        let mut allowed = self.targets.clone();
        for netlist in &self.netlists {
            netlist.retain_targets(&mut allowed, source, replaced);
        }
        allowed
    }

    /// Returns the sources that a wire to `target` can have, under the rules of
    /// [`targets`](Self::targets).
    pub fn sources(&self, target: &WireTarget, replaced: &[WireTarget]) -> BTreeSet<WireReference> {
        self.common_sources(std::slice::from_ref(target), replaced)
    }

    /// Returns the labels that a wire from `source` can feed: every reader of the label
    /// can take the source, all at once. A tag feeds no label. A source that
    /// [has a label](Self::label_from) feeds no other one, which the result does not tell.
    pub fn labels(&self, source: &WireReference, replaced: &[WireTarget]) -> BTreeSet<Name> {
        if self.is_tag(source) {
            return BTreeSet::new();
        }
        let labels = self.labels.iter().filter(|(_, readers)| {
            let mut netlists = self.netlists.iter();
            netlists.all(|netlist| {
                let mut assignment = netlist.assignment(readers.iter().chain(replaced));
                netlist.can_feed(&mut assignment, source, readers)
            })
        });
        labels.map(|(name, _)| name.clone()).collect()
    }

    /// Returns the sources that a wire to a label can have, under the rules of
    /// [`labels`](Self::labels).
    pub fn label_sources(&self, label: &str, replaced: &[WireTarget]) -> BTreeSet<WireReference> {
        let readers = self.label_readers(label).unwrap_or_default();
        let mut allowed = self.common_sources(readers, replaced);
        allowed.retain(|source| !self.is_tag(source));
        allowed
    }

    /// Returns the first rule that wires from `source` to all of `targets` break, under the
    /// rules of [`targets`](Self::targets); `None` when they break none.
    pub fn mismatch(
        &self,
        source: &WireReference,
        targets: &[WireTarget],
        replaced: &[WireTarget],
    ) -> Option<Mismatch> {
        self.netlists.iter().find_map(|netlist| {
            let mut assignment = netlist.assignment(targets.iter().chain(replaced));
            let added = targets.iter().map(|t| (t, netlist.added(source, t)));
            let added: Vec<_> = added.collect();
            let all: Vec<_> = added.iter().flat_map(|(_, added)| added).copied().collect();
            let order = netlist.check_order(&all).err();
            order.or_else(|| {
                let mut wires = added
                    .iter()
                    .flat_map(|(target, added)| added.iter().map(move |wire| (*target, wire)));
                wires.find_map(|(target, wire)| wire.contradiction(target, &mut assignment))
            })
        })
    }

    /// Returns the sources that can feed all of `targets` at once.
    fn common_sources(
        &self,
        targets: &[WireTarget],
        replaced: &[WireTarget],
    ) -> BTreeSet<WireReference> {
        let mut allowed = self.sources.clone();
        for netlist in &self.netlists {
            let mut assignment = netlist.assignment(targets.iter().chain(replaced));
            allowed.retain(|source| netlist.can_feed(&mut assignment, source, targets));
        }
        allowed
    }

    fn is_tag(&self, source: &WireReference) -> bool {
        matches!(source, WireReference::Output { block, .. } if self.labels.contains_key(block))
    }
}

/// Returns the readers of the tags of each label.
fn label_readers(graph: &Graph) -> BTreeMap<Name, Vec<WireTarget>> {
    let labels = graph.labels.iter();
    let mut found: BTreeMap<Name, Vec<WireTarget>> = labels
        .map(|label| (label.name.value.clone(), Vec::new()))
        .collect();
    let mut add = |from: &WireReference, target: &dyn Fn() -> WireTarget| {
        let label = graph.label_of(from);
        if let Some(readers) = label.and_then(|label| found.get_mut(&label.name.value)) {
            readers.push(target());
        }
    };
    for block in &graph.blocks {
        for input in &block.inputs {
            if let Some(from) = input.source.wire() {
                add(&from.value, &|| WireTarget::Input {
                    block: block.name.value.clone(),
                    input: input.name.value.clone(),
                });
            }
        }
    }
    for port in &graph.outports {
        if let Some(from) = &port.from {
            add(&from.value, &|| {
                WireTarget::Outport(port.name.value.clone())
            });
        }
    }
    found
}

/// Returns the names of the outputs and the inputs of each block of a graph, the
/// free input of a list included, whose module or graph is known.
fn ports<'a>(
    resolution: &'a Resolution<'_>,
    graph: GraphId,
) -> impl Iterator<Item = (&'a Name, Vec<Name>, Vec<Name>)> {
    let members = resolution.units[graph.0].members.iter();
    members.filter_map(|member| {
        let (outputs, inputs) = match &member.kind {
            MemberKind::Module { module, .. } => {
                let outputs = module.outputs.iter();
                let own = || member.item.input_names();
                let operands = module.operands(own());
                let inputs = operands.filter(|own| own.is_input()).map(|own| own.name);
                let inputs = inputs.chain(module.free_input(own()));
                (
                    outputs.filter_map(|o| Name::new(&o.name)).collect(),
                    inputs.filter_map(Name::new).collect(),
                )
            }
            MemberKind::Instance(connections) => {
                let content = resolution.graphs.source(connections.graph).content();
                let outputs = content.outports.iter();
                let inputs = content.inports.iter();
                (
                    outputs.map(|port| port.name.value.clone()).collect(),
                    inputs.map(|port| port.name.value.clone()).collect(),
                )
            }
            MemberKind::Unknown => return None,
        };
        Some((&member.item.name.value, outputs, inputs))
    })
}

impl Netlist {
    fn new(
        flat: &Flat<'_, '_>,
        graph: GraphId,
        units: &Units,
        stages: Option<&Stages<'_>>,
        sources: &BTreeSet<WireReference>,
        targets: &BTreeSet<WireTarget>,
    ) -> Self {
        let port = |end| Port::new(flat, units, end);
        // The compiler has no value for an input of the wrong type. Its wire still tells what
        // reads an outport, and comes last, so it contradicts the others and not they it.
        let hidden = flat.hidden_wires();
        let flat_wires: Vec<_> = flat.wires.iter().chain(&hidden).collect();
        let wires = flat_wires.iter().map(|wire| {
            let (reader, source) = (port(wire.reader), port(wire.source));
            let name = flat.reader(wire);
            let name = name.map(|block| format!("{block}.{}", wire.node.name()));
            Wire {
                name: name.unwrap_or_default(),
                equations: equations(&reader, &source),
                source: source.place,
                reader,
            }
        });
        let instances: Vec<_> = flat.instances_of(graph).collect();
        let copies = instances.iter().map(|instance| {
            let sources = sources.iter().filter_map(|source| {
                let end = flat.source_end(*instance, source, |_, _| {})?;
                Some((source.clone(), port(end)))
            });
            let inputs = targets.iter().filter_map(|target| {
                let WireTarget::Input { block, input } = target else {
                    return None;
                };
                let end = flat.input_end(*instance, block, input)?;
                Some((target.clone(), port(end)))
            });
            Copy {
                sources: sources.collect(),
                inputs: inputs.collect(),
                wires: BTreeMap::new(),
            }
        });
        let mut copies: Vec<_> = copies.collect();
        for (index, wire) in flat_wires.iter().enumerate() {
            let WireNode::Input(input) = wire.node else {
                continue;
            };
            let mut add = |instance: InstanceId, target| {
                if let Some(copy) = instances.iter().position(|other| *other == instance) {
                    copies[copy].wires.entry(target).or_default().push(index);
                }
            };
            if let Some(block) = flat.item_name(wire) {
                let input = input.name.value.clone();
                let block = block.clone();
                add(wire.instance, WireTarget::Input { block, input });
            }
            if let Some(from) = input.source.wire() {
                flat.source_end(wire.instance, &from.value, |instance, outport| {
                    add(instance, WireTarget::Outport(outport.clone()));
                });
            }
        }
        let stages = stages.filter(|stages| stages.iter().count() > 1);
        let stages = stages.into_iter().flat_map(|stages| {
            let blocks = flat.draft.blocks();
            blocks.map(|(id, block)| (id, stages.of(&block.name)))
        });
        Self {
            wires: wires.collect(),
            copies,
            stages: stages.collect(),
            vectors: Vectors::new(flat),
        }
    }

    /// Returns the wires that a wire to `target` replaces.
    fn replaced(&self, target: &WireTarget) -> impl Iterator<Item = usize> {
        let wires = self.copies.iter().filter_map(|copy| copy.wires.get(target));
        wires.flatten().copied()
    }

    /// Returns the wires that the netlist gets by a new wire of the graph. An
    /// end that is not known gives none.
    fn added(&self, source: &WireReference, target: &WireTarget) -> Vec<Added<'_>> {
        let mut added = Vec::new();
        for copy in &self.copies {
            let Some(source) = copy.sources.get(source) else {
                continue;
            };
            match target {
                WireTarget::Input { .. } => {
                    added.extend(copy.inputs.get(target).map(|reader| Added {
                        name: None,
                        reader,
                        source,
                    }));
                }
                WireTarget::Outport(_) => {
                    let wires = copy.wires.get(target).into_iter().flatten();
                    added.extend(wires.map(|wire| {
                        let Wire { name, reader, .. } = &self.wires[*wire];
                        Added {
                            name: Some(name),
                            reader,
                            source,
                        }
                    }));
                }
            }
        }
        added
    }

    /// Solves the equations of the wires, without those of `left_out`. A wire
    /// that contradicts the ones before it does not count, and one with another type has no
    /// say about the quantity.
    fn assignment<'t>(&self, left_out: impl IntoIterator<Item = &'t WireTarget>) -> Assignment {
        let replaced = left_out
            .into_iter()
            .flat_map(|target| self.replaced(target));
        let replaced: BTreeSet<_> = replaced.collect();
        let wires = (0..self.wires.len()).filter(|wire| !replaced.contains(wire));
        let mut assignment = Assignment::default();
        self.add(&mut assignment, wires);
        assignment
    }

    fn add(&self, assignment: &mut Assignment, wires: impl IntoIterator<Item = usize>) {
        for wire in wires {
            let equations = self.wires[wire].equations.iter();
            let _ = equations
                .cloned()
                .all(|equation| assignment.try_unify(equation));
        }
    }

    /// Returns whether wires from `source` to all of `targets` can join those of an
    /// assignment.
    fn can_feed(
        &self,
        assignment: &mut Assignment,
        source: &WireReference,
        targets: &[WireTarget],
    ) -> bool {
        let added = targets.iter().flat_map(|target| self.added(source, target));
        let added: Vec<_> = added.collect();
        self.check_order(&added).is_ok() && agrees(assignment, &added)
    }

    /// Removes the targets that a wire from `source` cannot have.
    fn retain_targets(
        &self,
        allowed: &mut BTreeSet<WireTarget>,
        source: &WireReference,
        replaced: &[WireTarget],
    ) {
        let mut assignment = self.assignment(replaced);
        let mut open = Vec::new();
        allowed.retain(|target| {
            let added = self.added(source, target);
            if self.check_order(&added).is_err() {
                return false;
            }
            if !agrees(&mut assignment, &added) {
                // The wire that the target has now can be the obstacle.
                let has_wire = self.replaced(target).next().is_some();
                if !has_wire || replaced.contains(target) {
                    return false;
                }
                open.push(target.clone());
            }
            true
        });
        if open.is_empty() {
            return;
        }
        let mut assignment = self.assignment(open.iter().chain(replaced));
        self.retain_open(allowed, source, &open, &mut assignment);
    }

    /// Checks each target of `open` without the wire that it has now.
    /// `assignment` has the wires of all other targets. Halving the list needs
    /// each wire once per level instead of once per target.
    fn retain_open(
        &self,
        allowed: &mut BTreeSet<WireTarget>,
        source: &WireReference,
        open: &[WireTarget],
        assignment: &mut Assignment,
    ) {
        if let [target] = open {
            if !agrees(assignment, &self.added(source, target)) {
                allowed.remove(target);
            }
            return;
        }
        let (left, right) = open.split_at(open.len() / 2);
        for (checked, others) in [(left, right), (right, left)] {
            let mark = assignment.mark();
            let wires = others.iter().flat_map(|target| self.replaced(target));
            self.add(assignment, wires);
            self.retain_open(allowed, source, checked, assignment);
            assignment.reset(mark);
        }
    }

    /// Checks that a module, a param or a port of the root drives the new wires, and
    /// that no block reads a value of a later stage or a vector of another schedule by
    /// them.
    fn check_order(&self, added: &[Added<'_>]) -> Result<(), Mismatch> {
        // Only an inport of an instance passes a value on.
        let has_rule = |added: &Added<'_>| match added.source.place {
            Place::Inport(..) => true,
            Place::Output(block, output) => self.vectors.outputs.contains_key(&(block, output)),
            Place::Block(_) | Place::Param => false,
        };
        if self.stages.is_empty() && !added.iter().any(has_rule) {
            return Ok(());
        }
        let mut sources = BTreeMap::new();
        let mut readers: BTreeMap<Place, Vec<Place>> = BTreeMap::new();
        for wire in &self.wires {
            if let Place::Inport(..) = wire.reader.place {
                sources.insert(wire.reader.place, wire.source);
            }
            readers
                .entry(wire.source)
                .or_default()
                .push(wire.reader.place);
        }
        for wire in added {
            if let Place::Inport(..) = wire.reader.place {
                sources.insert(wire.reader.place, wire.source.place);
            }
        }
        added.iter().try_for_each(|wire| {
            let mut driver = wire.source.place;
            let mut seen = BTreeSet::new();
            while let Some(source) = sources.get(&driver) {
                if !seen.insert(driver) {
                    return Err(Mismatch::Undriven);
                }
                driver = *source;
            }
            let Place::Output(driver, output) = driver else {
                return Ok(());
            };
            let stage = self.stages.get(&driver);
            let schedule = self.vectors.outputs.get(&(driver, output));
            if stage.is_none() && schedule.is_none() {
                return Ok(());
            }
            let check = |reader: &BlockId| {
                let own = self.vectors.readers.get(reader);
                if stage.is_some() && self.stages.get(reader) < stage {
                    Err(Mismatch::LaterStage)
                } else if own.is_some() && schedule.is_some() && own != schedule {
                    Err(Mismatch::OtherSchedule)
                } else {
                    Ok(())
                }
            };
            let mut open = vec![wire.reader.place];
            let mut seen = BTreeSet::new();
            while let Some(reader) = open.pop() {
                match reader {
                    Place::Block(block) => check(&block)?,
                    Place::Inport(..) if seen.insert(reader) => {
                        open.extend(readers.get(&reader).into_iter().flatten());
                    }
                    _ => {}
                }
            }
            Ok(())
        })
    }
}

impl Vectors {
    fn new(flat: &Flat<'_, '_>) -> Self {
        let draft = &flat.draft;
        let outputs = vectors::outputs(draft).filter_map(|(id, output)| {
            let block = draft.block(id);
            let schedule = block.outputs_belong_to()?;
            let is_known = block.has_known_schedules();
            is_known.then_some(((id, output), schedule))
        });
        let outputs: BTreeMap<_, _> = outputs.collect();
        if outputs.is_empty() {
            return Self::default();
        }
        let readers = draft.blocks().filter_map(|(id, block)| {
            let schedule = block.run_by()?;
            block.has_known_schedules().then_some((id, schedule))
        });
        Self {
            outputs,
            readers: readers.collect(),
        }
    }
}

impl Added<'_> {
    /// Adds the wire to an assignment. Returns how its ends differ, when it cannot join.
    fn contradiction(&self, target: &WireTarget, assignment: &mut Assignment) -> Option<Mismatch> {
        let mut difference = |(reader, source): Pair<'_>| {
            let equation = reader.clone().ratio(source)?;
            if assignment.try_unify(equation) {
                return None;
            }
            Some(Difference {
                reader: self.name.map_or_else(|| target.to_string(), str::to_owned),
                expected: assignment.shown(reader),
                found: assignment.shown(source),
            })
        };
        let (types, quantities) = pairs(self.reader, self.source);
        let found = types.and_then(&mut difference).map(Mismatch::Type);
        found.or_else(|| quantities.and_then(difference).map(Mismatch::Quantity))
    }
}

/// Returns whether wires can join those of an assignment, all at once.
fn agrees(assignment: &mut Assignment, added: &[Added<'_>]) -> bool {
    let mark = assignment.mark();
    let mut equations = added
        .iter()
        .flat_map(|wire| equations(wire.reader, wire.source));
    let is_solved = equations.all(|equation| assignment.try_unify(equation));
    assignment.reset(mark);
    is_solved
}

/// Returns the products that are 1 when a wire has one type and one quantity.
fn equations(reader: &Port, source: &Port) -> Vec<Product> {
    let (types, quantities) = pairs(reader, source);
    let equations = types.into_iter().chain(quantities);
    let equations = equations.filter_map(|(reader, source)| reader.clone().ratio(source));
    equations.collect()
}

/// What the reader and the source of a wire ask for.
type Pair<'a> = (&'a Product, &'a Product);

/// Returns the types and the quantities of the ends of a wire, as far as both ends have
/// one.
fn pairs<'a>(reader: &'a Port, source: &'a Port) -> (Option<Pair<'a>>, Option<Pair<'a>>) {
    let types = reader.link_type.as_ref().zip(source.link_type.as_ref());
    let quantities = reader.quantity.as_ref().zip(source.quantity.as_ref());
    (types, quantities)
}

impl Port {
    fn new(flat: &Flat<'_, '_>, units: &Units, end: End<'_>) -> Self {
        let named = |link_type: LinkType| Product::named(&link_type.to_string());
        let (place, link_type) = match end {
            End::Argument { block, argument } => {
                let link_type = match &argument.kind {
                    ArgumentKind::Link { signal, .. } => Some(named(signal.link_type())),
                    _ => None,
                };
                (Place::Block(block), link_type)
            }
            End::Output { block, output } => {
                let signal = &flat.draft.block(block).module.outputs[output].signal;
                (
                    Place::Output(block, output),
                    Some(named(signal.link_type())),
                )
            }
            End::Param { item, .. } => {
                let value_type = item.kind.value_type();
                (Place::Param, Some(named(value_type.into())))
            }
            End::Inport {
                instance, index, ..
            } => {
                let link_type = Product::of(Variable::Type(instance, index));
                (Place::Inport(instance, index), Some(link_type))
            }
        };
        Self {
            place,
            link_type,
            quantity: quantity::of_end(flat, units, end),
        }
    }
}
