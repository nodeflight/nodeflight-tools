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

//! What the compiler finds out about a project that may not compile yet, for
//! tools that show or write projects.

use std::collections::{BTreeMap, BTreeSet};

use super::design::Link;
use super::flatten::{Flat, WireNode};
use super::ranges::Ranges;
use super::signals::Sources;
use super::stages::Stages;
use super::{Recorder, Resolution, Span, order, quantity, recorders, timing};
use crate::catalog::Quantity;
use crate::model::{HierarchicalName, LoadedProject, Name, ParamKind, QuantityText};

/// Values of a project that no file stores.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Computed {
    /// Rate in Hz, as in the output, of the schedules whose rate is known.
    pub rates: BTreeMap<Name, String>,
    /// Quantities of the inputs that read a number, by block and argument, or
    /// by instance and inport. An input whose quantity the wires leave open is
    /// not there.
    pub quantities: BTreeMap<(HierarchicalName, String), Quantity>,
    /// Quantities of the outports that carry a number, by instance and outport, under
    /// the same condition. They are those of the sources, which need no other reader.
    pub outport_quantities: BTreeMap<(HierarchicalName, String), Quantity>,
    /// Place of each block of a module among those of its schedule, over all
    /// stages. Empty when a block cannot be resolved.
    pub places: BTreeMap<HierarchicalName, Placement>,
    /// Ranges of the numbers that wires and params give to inputs, by block and argument, or by
    /// instance and inport. One without a known limit is not there. Empty when a block cannot
    /// be resolved.
    pub ranges: BTreeMap<InputName, Span>,
    /// Ranges of the outports, by instance and outport, under the same conditions.
    pub outport_ranges: BTreeMap<InputName, Span>,
    /// Inputs that read a value of another run or of another schedule, by block
    /// and argument. Empty when a block cannot be resolved.
    pub transfers: BTreeMap<InputName, Transfer>,
    /// Inputs in `transfers` that read a source outside of an instance and have a rate
    /// warning, by the instance, at any depth around them, and its inport.
    pub lowered: BTreeMap<InputName, BTreeSet<InputName>>,
    /// Instances of each graph below the top graph, sorted by name, by the
    /// project path of the graph file.
    pub instances: BTreeMap<String, Vec<Instance>>,
    /// Values of the params, as in the output.
    pub values: BTreeMap<HierarchicalName, String>,
    /// Recorders, sorted by name. One with an error in its arguments is not there, and neither
    /// is any of a catalog that does not tell which blocks give the values.
    pub recorders: Vec<Recorder>,
}

/// Block and argument, or instance and inport.
pub type InputName = (HierarchicalName, String);

/// Instance of a graph, with what the names of its interface stand for. A name
/// with an error is not there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    pub name: HierarchicalName,
    /// Schedule of the top graph, by schedule port.
    pub schedules: BTreeMap<Name, Name>,
    /// Param of the project, by param of the graph. A bound param stands for
    /// the one that it is bound to.
    pub params: BTreeMap<Name, HierarchicalName>,
}

/// Place of a block in the execution order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub schedule: Name,
    /// Counts from 1.
    pub place: usize,
}

/// How the value of an output reaches an input that does not read it in the run
/// that computes it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Transfer {
    /// The input takes the delay of a feedback: it reads the previous run.
    Delay,
    /// Rate transition between two schedules of the top graph.
    Rate { producer: Name, consumer: Name },
}

/// Computes what is known of a project, which may have errors.
pub fn computed(project: &LoadedProject) -> Computed {
    let resolution = Resolution::read(project, &mut Vec::new());
    let flat = resolution.flat(project, &mut Vec::new());
    let draft = &flat.draft;
    let mut rates = BTreeMap::new();
    for (schedule, rate) in draft.schedules.iter().zip(timing::rates(draft)) {
        if let Some(rate) = rate {
            rates.insert(schedule.name.value.clone(), rate.to_string());
        }
    }
    let quantities = quantity::of_ports(&flat, &project.catalog().units);
    let mut instances: BTreeMap<String, Vec<Instance>> = BTreeMap::new();
    for (path, instance) in flat.instances() {
        instances.entry(path.to_owned()).or_default().push(instance);
    }
    for instances in instances.values_mut() {
        instances.sort_by(|a, b| a.name.cmp(&b.name));
    }
    let values = draft.params.iter();
    let values = values.map(|param| (param.name.clone(), param.value.to_string()));
    let values = values.collect();
    let recorders = recorders::read(draft, &project.catalog().modules);
    let Execution {
        places,
        ranges,
        outport_ranges,
        transfers,
        lowered,
    } = execution(project, flat).unwrap_or_default();
    Computed {
        rates,
        quantities: quantities.inputs,
        outport_quantities: quantities.outports,
        instances,
        values,
        recorders,
        places,
        ranges,
        outport_ranges,
        transfers,
        lowered,
    }
}

/// Values that follow from the execution order, as in [`Computed`].
#[derive(Default)]
struct Execution {
    places: BTreeMap<HierarchicalName, Placement>,
    ranges: BTreeMap<InputName, Span>,
    outport_ranges: BTreeMap<InputName, Span>,
    transfers: BTreeMap<InputName, Transfer>,
    lowered: BTreeMap<InputName, BTreeSet<InputName>>,
}

/// Returns what follows from the execution order; `None` when a block cannot be
/// resolved.
fn execution(project: &LoadedProject, flat: Flat<'_, '_>) -> Option<Execution> {
    let sources = Sources::new(&flat);
    let inputs = flat.wires.iter().filter_map(|wire| {
        let WireNode::Input(input) = wire.node else {
            return None;
        };
        let name = (flat.reader(wire)?.clone(), input.name.value.to_string());
        Some((name, sources.link(wire.source)?))
    });
    let inputs: Vec<_> = inputs.collect();
    let outports = flat.outports().filter_map(|(instance, port, end)| {
        Some(((instance.clone(), port.to_string()), sources.link(end)?))
    });
    let outports: Vec<_> = outports.collect();
    // The blocks and the params keep their places.
    let (design, tree) = flat.complete()?;
    // A schedule runs the blocks of its stages in the order of loading.
    let mut counts: BTreeMap<_, usize> = BTreeMap::new();
    let mut places = BTreeMap::new();
    let executions = order::order(&design, &Stages::read(project), &project.order);
    for group in executions.iter().flat_map(|stage| &stage.groups) {
        let count = counts.entry(group.schedule).or_default();
        for block in &group.blocks {
            *count += 1;
            let placement = Placement {
                schedule: design.schedule(group.schedule).name.value.clone(),
                place: *count,
            };
            places.insert(design.block(*block).name.clone(), placement);
        }
    }
    let timing = timing::Timing::new(&design, &executions);
    let name = |schedule| design.schedule(schedule).name.value.clone();
    let mut transfers = BTreeMap::new();
    let mut lowered: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
    for (id, block) in design.blocks() {
        for (operand, link) in block.links() {
            let input = || (block.name.clone(), operand.name.to_owned());
            let transfer = if timing.is_delayed(id, link) {
                Transfer::Delay
            } else if let Some(transition) = timing.transition(id, link) {
                if timing.needs_low_pass(operand.argument, transition) {
                    for (instance, inport) in tree.inports(block, operand) {
                        let inport = (instance.clone(), inport.to_string());
                        lowered.entry(inport).or_default().insert(input());
                    }
                }
                Transfer::Rate {
                    producer: name(transition.producer),
                    consumer: name(transition.consumer),
                }
            } else {
                continue;
            };
            transfers.insert(input(), transfer);
        }
    }
    let ranges = Ranges::new(&design, &executions, &timing);
    let spans = |links: Vec<(InputName, Link)>| {
        let spans = links.into_iter();
        spans
            .filter_map(|(name, link)| Some((name, ranges.of(link)?)))
            .collect()
    };
    Some(Execution {
        places,
        ranges: spans(inputs),
        outport_ranges: spans(outports),
        transfers,
        lowered,
    })
}

/// Returns a quantity for every param of the project that is a number, by
/// name: the one of the inputs that read it, whatever its declaration says.
/// A param that an instance binds is the one that it is bound to.
///
/// A quantity that the inputs leave open is `1` where that is possible. Of
/// inputs that disagree, a part counts.
pub fn param_quantities(project: &LoadedProject) -> BTreeMap<HierarchicalName, QuantityText> {
    let resolution = Resolution::read(project, &mut Vec::new());
    let flat = resolution.flat(project, &mut Vec::new());
    let quantities = quantity::infer(&flat, &project.catalog().units);
    let params = flat.draft.params.iter().zip(quantities);
    let numbers = params.filter(|(param, _)| !matches!(param.kind(), ParamKind::Bool { .. }));
    let texts = numbers.filter_map(|(param, quantity)| {
        Some((
            param.name.clone(),
            QuantityText::new(&quantity.to_string())?,
        ))
    });
    texts.collect()
}

/// Returns the blocks in the order of their `mod` lines, those of an earlier
/// stage first, or `None` for a project whose blocks cannot be resolved.
///
/// The quantities do not matter: a project whose only errors are quantity
/// errors has an order.
pub fn execution_order(project: &LoadedProject) -> Option<Vec<HierarchicalName>> {
    let resolution = Resolution::read(project, &mut Vec::new());
    let (design, _) = resolution.flat(project, &mut Vec::new()).complete()?;
    let executions = order::order(&design, &Stages::read(project), &project.order);
    let blocks = executions.iter().flat_map(order::Execution::blocks);
    Some(blocks.map(|id| design.block(id).name.clone()).collect())
}
