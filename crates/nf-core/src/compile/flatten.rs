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

//! Instantiates the resolved graphs: the flat netlist of the project, with
//! the wires as the graphs have them.
//!
//! Blocks and params get hierarchical names. A wire is followed through the
//! inports and outports to the output that drives it, or to the param.

use std::collections::BTreeSet;

use nf_kdl::Span;

use super::design::{Argument, Block, BlockId, Draft, Link, Origin, Param, ParamId, Schedule};
use super::design::{Design, ScheduleId};
use super::graphs::{GraphId, Graphs, Source as GraphSource};
use super::resolve::{Interconnection, MemberKind, Unit, Value};
use super::variables;
use crate::catalog::{self, Operand};
use crate::diagnostic::Diagnostic;
use crate::model::{
    self, ArgumentValue, Binding, HierarchicalName, Inport, Input, MAX_NAME_BYTES, Name,
    ScheduleRole, Source, WireReference,
};
use crate::reader::NAME;

/// Flat netlist with what the checks need of the graphs.
pub(super) struct Flat<'a, 'p> {
    pub(super) draft: Draft<'p>,
    /// Wires inside an instance come before those of the graph that holds it.
    /// Those of one graph are in the order of the blocks, then of the
    /// bindings, then of the arguments or inports.
    pub(super) wires: Vec<Wire<'p>>,
    /// What an error keeps out of the draft.
    missing: Vec<Missing>,
    tree: Tree<'a, 'p>,
}

/// Part of the netlist that is not known.
enum Missing {
    /// Everything.
    Graph,
    /// The block or the instance of this name with its contents.
    Block(String),
}

/// Index of an instance in a [`Tree`]. The root is an instance as well.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct InstanceId(usize);

/// Instances of graphs.
pub(super) struct Tree<'a, 'p> {
    /// By index of the graph.
    units: &'a [Unit<'p>],
    instances: Vec<Instance<'p>>,
}

struct Instance<'p> {
    graph: GraphId,
    place: Place<'p>,
    /// One per member of the [`Unit`].
    children: Vec<Child>,
    /// One per param of the graph; `None` for one with an error.
    params: Vec<Option<ParamId>>,
}

/// Where an instance is.
enum Place<'p> {
    Root,
    Block {
        name: HierarchicalName,
        parent: InstanceId,
        item: &'p model::Block,
    },
}

/// Block of an instance.
#[derive(Clone, Copy)]
enum Child {
    Module(BlockId),
    Instance(InstanceId),
    Missing,
}

/// Wire or binding as its graph has it, in one instance of the graph.
pub(super) struct Wire<'p> {
    /// Instance whose graph has the node.
    pub(super) instance: InstanceId,
    pub(super) graph: GraphSource<'p>,
    pub(super) node: WireNode<'p>,
    pub(super) reader: End<'p>,
    pub(super) source: End<'p>,
}

/// Node of a graph file that connects two ends.
#[derive(Clone, Copy)]
pub(super) enum WireNode<'p> {
    Input(&'p Input),
    Binding(&'p Binding),
}

/// End of a [`Wire`].
#[derive(Clone, Copy)]
pub(super) enum End<'p> {
    Argument {
        block: BlockId,
        argument: &'p catalog::Argument,
    },
    Output {
        block: BlockId,
        /// Index of the output in the module of the block.
        output: usize,
    },
    Param {
        /// Holds the param by its own name, bound or not.
        instance: InstanceId,
        item: &'p model::Param,
        id: ParamId,
    },
    Inport {
        instance: InstanceId,
        /// Index in the graph.
        index: usize,
        port: &'p Inport,
    },
}

impl WireNode<'_> {
    /// Returns the name of the reading argument, inport or param.
    pub(super) fn name(&self) -> &str {
        match self {
            Self::Input(input) => &input.name.value,
            Self::Binding(binding) => &binding.name.value,
        }
    }

    /// Returns the reference to the source. `graph` has the node.
    pub(super) fn source(&self, graph: &model::Graph) -> String {
        match self {
            Self::Input(Input {
                source: Source::Wire { from, .. },
                ..
            }) => graph.direct(&from.value).to_string(),
            Self::Input(Input {
                source: Source::Param(param),
                ..
            }) => param.value.to_string(),
            // No wire has such a node.
            Self::Input(Input {
                source: Source::Open,
                ..
            }) => String::new(),
            Self::Binding(binding) => binding.from.value.to_string(),
        }
    }

    /// Returns the place of the reference to the source.
    pub(super) fn source_span(&self) -> Option<Span> {
        match self {
            Self::Input(Input {
                source: Source::Wire { from, .. },
                ..
            }) => from.span,
            Self::Input(Input {
                source: Source::Param(param),
                ..
            }) => param.span,
            Self::Input(input) => input.node.span,
            Self::Binding(binding) => binding.from.span,
        }
    }
}

impl<'a, 'p> Flat<'a, 'p> {
    /// Returns the design with its instances; `None` when a block or an argument
    /// has an error.
    pub(super) fn complete(self) -> Option<(Design<'p, Argument<'p>>, Tree<'a, 'p>)> {
        let draft = self.missing.is_empty().then_some(self.draft)?;
        Some((draft.complete()?, self.tree))
    }

    /// Returns whether an item of the name may be in a part that is not known.
    pub(super) fn may_have(&self, name: &str) -> bool {
        self.missing.iter().any(|missing| match missing {
            Missing::Graph => true,
            Missing::Block(block) => name
                .strip_prefix(block.as_str())
                .is_some_and(|rest| rest.starts_with('/')),
        })
    }

    /// Returns the wires that an error at their input or its block, such as another type,
    /// keeps out of [`wires`](Self::wires).
    pub(super) fn hidden_wires(&self) -> Vec<Wire<'p>> {
        let mut wires = Vec::new();
        for id in (0..self.tree.instances.len()).map(InstanceId) {
            self.tree.hidden_wires(id, &mut wires);
        }
        wires
    }

    /// Returns the instances of a graph, the root included.
    pub(super) fn instances_of(&self, graph: GraphId) -> impl Iterator<Item = InstanceId> {
        let instances = self.tree.instances.iter().enumerate();
        let instances = instances.filter(move |(_, instance)| instance.graph == graph);
        instances.map(|(index, _)| InstanceId(index))
    }

    /// Returns every instance with its graph and its name, which is `None` for the root.
    pub(super) fn named_instances(
        &self,
    ) -> impl Iterator<Item = (InstanceId, GraphId, Option<&HierarchicalName>)> {
        let instances = self.tree.instances.iter().enumerate();
        instances.map(|(index, instance)| (InstanceId(index), instance.graph, instance.name()))
    }

    /// Returns the end that an input of a block of `instance` has; `None` when
    /// the block or its input is not known.
    pub(super) fn input_end(
        &self,
        instance: InstanceId,
        block: &str,
        input: &str,
    ) -> Option<End<'p>> {
        let unit = self.tree.unit(instance);
        let member = unit.member(block)?;
        let child = self.tree.instances[instance.0].children[member];
        match (&unit.members[member].kind, child) {
            (MemberKind::Module { module, .. }, Child::Module(block)) => {
                let argument = module.input(input)?;
                Some(End::Argument { block, argument })
            }
            (MemberKind::Instance(_), Child::Instance(child)) => {
                let mut ports = self.tree.unit(child).source.content().inports.iter();
                let index = ports.position(|port| *port.name.value == *input)?;
                Some(self.tree.inport(child, index))
            }
            _ => None,
        }
    }

    /// Returns the end from which a wire of the graph of `instance` starts,
    /// and calls `pass` with each instance on the way and its outport.
    pub(super) fn source_end(
        &self,
        instance: InstanceId,
        reference: &WireReference,
        pass: impl FnMut(InstanceId, &Name),
    ) -> Option<End<'p>> {
        self.tree.wire_end(instance, reference, pass)
    }

    /// Returns the name in its graph of the block or the instance that a wire
    /// enters; `None` for a wire that does not enter one.
    pub(super) fn item_name(&self, wire: &Wire<'p>) -> Option<&'p Name> {
        match wire.reader {
            End::Argument { block, .. } => Some(&self.draft.block(block).item.name.value),
            End::Inport { instance, .. } => match &self.tree.instances[instance.0].place {
                Place::Root => None,
                Place::Block { item, .. } => Some(&item.name.value),
            },
            End::Output { .. } | End::Param { .. } => None,
        }
    }

    /// Returns the name of the block or the instance that a wire enters;
    /// `None` for a wire that does not enter one.
    pub(super) fn reader(&self, wire: &Wire<'p>) -> Option<&HierarchicalName> {
        match wire.reader {
            End::Argument { block, .. } => Some(&self.draft.block(block).name),
            End::Inport { instance, .. } => self.tree.instances[instance.0].name(),
            End::Output { .. } | End::Param { .. } => None,
        }
    }

    /// Returns the name of the instance whose graph has the node of a wire;
    /// `None` for the top graph.
    pub(super) fn holder(&self, wire: &Wire<'p>) -> Option<&HierarchicalName> {
        self.tree.instances[wire.instance.0].name()
    }

    /// Returns the input of the top graph through which a wire reaches an
    /// input of a block.
    pub(super) fn top_input<A>(
        &self,
        block: &Block<'p, A>,
        operand: Operand<'_>,
    ) -> Option<&'p Input> {
        let instance = self.tree.holder(block)?;
        let trace = self.tree.trace(instance, block.input(operand)?);
        trace.top
    }

    /// Returns the place of the argument of the top graph that names the
    /// schedule of an argument of a block.
    pub(super) fn top_schedule<A>(
        &self,
        block: &Block<'p, A>,
        argument: &catalog::Argument,
    ) -> Option<Span> {
        let instance = self.tree.holder(block)?;
        let given = block.item.arguments.get(&argument.name)?;
        self.tree.schedule(instance, given)?.value.span
    }

    /// Returns the outports of the instances below the root, each with the name of its
    /// instance and the end that it gets its value from. One whose source is not known is
    /// left out.
    pub(super) fn outports(&self) -> impl Iterator<Item = (&HierarchicalName, &'p Name, End<'p>)> {
        let instances = self.tree.instances.iter().enumerate();
        let instances = instances.filter_map(|(index, instance)| {
            let content = self.tree.units[instance.graph.0].source.content();
            Some((InstanceId(index), instance.name()?, content))
        });
        instances.flat_map(move |(id, name, content)| {
            content.outports.iter().filter_map(move |port| {
                let end = self.source_end(id, &port.from.as_ref()?.value, |_, _| {})?;
                Some((name, &port.name.value, end))
            })
        })
    }

    /// Returns the instances below the root, each with the path of its graph.
    pub(super) fn instances(&self) -> impl Iterator<Item = (&'p str, super::Instance)> {
        let instances = self.tree.instances.iter();
        instances.filter_map(|instance| {
            let Place::Block { name, parent, item } = &instance.place else {
                return None;
            };
            let source = self.tree.units[instance.graph.0].source;
            let schedules = source.content().schedules.iter().filter_map(|port| {
                let given = item.arguments.get(&port.name.value)?;
                let ArgumentValue::Text(name) = &self.tree.schedule(*parent, given)?.value.value
                else {
                    return None;
                };
                let mut schedules = self.draft.schedules.iter();
                let schedule = schedules.find(|s| s.name.value == **name)?;
                Some((port.name.value.clone(), schedule.name.value.clone()))
            });
            let params = source.content().params.iter().zip(&instance.params);
            let params = params.filter_map(|(param, id)| {
                let name = self.draft.param((*id)?).name.clone();
                Some((param.name.value.clone(), name))
            });
            let instance = super::Instance {
                name: name.clone(),
                schedules: schedules.collect(),
                params: params.collect(),
            };
            Some((source.path(), instance))
        })
    }
}

impl Instance<'_> {
    /// Returns the name; `None` for the root.
    fn name(&self) -> Option<&HierarchicalName> {
        match &self.place {
            Place::Root => None,
            Place::Block { name, .. } => Some(name),
        }
    }
}

/// Result of [`Tree::trace`].
struct Trace<'p> {
    /// `None` when an error hides the source.
    link: Option<Link>,
    /// First input of the root on the way; `None` for a wire inside of an
    /// instance.
    top: Option<&'p Input>,
    /// Instances that hold the input and are entered on the way, innermost
    /// first, each with the index of its inport.
    entered: Vec<(InstanceId, usize)>,
}

impl<'a, 'p> Tree<'a, 'p> {
    /// Returns the inports through which a wire reaches an input of a block, one
    /// per instance that holds the block and not the source, innermost first.
    /// Each has the name of its instance.
    pub(super) fn inports<A>(
        &self,
        block: &Block<'p, A>,
        operand: Operand<'_>,
    ) -> Vec<(&HierarchicalName, &'p Name)> {
        let trace = self
            .holder(block)
            .zip(block.input(operand))
            .map(|(instance, input)| self.trace(instance, input));
        let entered = trace.into_iter().flat_map(|trace| trace.entered);
        let inports = entered.filter_map(|(instance, index)| {
            let ports = self.unit(instance).source.content().inports.as_slice();
            let name = self.instances[instance.0].name()?;
            Some((name, &ports[index].name.value))
        });
        inports.collect()
    }

    fn unit(&self, instance: InstanceId) -> &'a Unit<'p> {
        &self.units[self.instances[instance.0].graph.0]
    }

    /// Returns the instance that holds a block.
    fn holder<A>(&self, block: &Block<'p, A>) -> Option<InstanceId> {
        let holder = block.origin.instance.as_ref();
        let mut instances = self.instances.iter();
        instances
            .position(|instance| instance.name() == holder)
            .map(InstanceId)
    }

    /// Returns the connections of an instance and the instance that holds it;
    /// `None` for the root.
    fn connections(
        &self,
        instance: InstanceId,
    ) -> Option<(InstanceId, &'p model::Block, &'a Interconnection<'p>)> {
        let Place::Block { parent, item, .. } = &self.instances[instance.0].place else {
            return None;
        };
        let unit = self.unit(*parent);
        let member = &unit.members[unit.member(&item.name.value)?];
        match &member.kind {
            MemberKind::Instance(connections) => Some((*parent, *item, connections)),
            MemberKind::Module { .. } | MemberKind::Unknown => None,
        }
    }

    /// Follows an input of a block of `instance` to its source.
    fn trace(&self, instance: InstanceId, input: &'p Input) -> Trace<'p> {
        let mut at = instance;
        let is_root = |id: InstanceId| self.instances[id.0].name().is_none();
        let mut top = is_root(at).then_some(input);
        let mut entered = Vec::new();
        // Innermost instance around the input that the way has not left. A wire
        // may pass through other instances, and return to one that it has left.
        let mut inside = instance;
        let mut source = &input.source;
        // Only a wire without a driver returns to a place.
        let mut seen = BTreeSet::new();
        let link = 'way: loop {
            let mut reference = match source {
                Source::Param(name) => {
                    let mut params = self.unit(at).source.content().params.iter();
                    let index = params.position(|param| param.name.value == name.value);
                    let id = index.and_then(|index| self.instances[at.0].params[index]);
                    break id.map(Link::Param);
                }
                Source::Wire { from, .. } => &from.value,
                Source::Open => break None,
            };
            // Down through the outports of instances.
            let inport = loop {
                match self.driver(at, reference) {
                    Some(Driver::Output(link)) => {
                        break 'way Some(link);
                    }
                    Some(Driver::Outport(instance, from)) => {
                        at = instance;
                        reference = from;
                    }
                    Some(Driver::Inport(_, inport)) => break inport,
                    None => break 'way None,
                }
            };
            // Up to the graph that holds the instance.
            let fed = self.connections(at).and_then(|(parent, _, connections)| {
                let mut inputs = connections.inputs.iter();
                let (_, input) = inputs.find(|(index, _)| *index == inport)?;
                Some((parent, *input))
            });
            let Some((parent, input)) = fed.filter(|_| seen.insert((at, inport))) else {
                break None;
            };
            if at == inside {
                entered.push((at, inport));
                inside = parent;
            }
            at = parent;
            source = &input.source;
            if is_root(at) {
                top = top.or(Some(input));
            }
        };
        Trace { link, top, entered }
    }

    /// Finds what a wire of the graph of `instance` reads; `None` when an error
    /// hides it.
    fn driver(&self, instance: InstanceId, reference: &WireReference) -> Option<Driver<'p>> {
        let unit = self.unit(instance);
        let (block, output) = match unit.source.content().direct(reference) {
            WireReference::Inport(name) => {
                let mut ports = unit.source.content().inports.iter();
                let index = ports.position(|port| port.name.value == *name)?;
                return Some(Driver::Inport(instance, index));
            }
            WireReference::Output { block, output } => (block, output),
        };
        let member = unit.member(block)?;
        match (
            self.instances[instance.0].children[member],
            &unit.members[member].kind,
        ) {
            (Child::Module(block), MemberKind::Module { module, .. }) => {
                let mut outputs = module.outputs.iter();
                let output = outputs.position(|o| *output == o.name.as_str())?;
                Some(Driver::Output(Link::Output { block, output }))
            }
            (Child::Instance(child), _) => {
                let graph = self.unit(child).source.content();
                let from = &graph.outports.get(output)?.from.as_ref()?.value;
                Some(Driver::Outport(child, graph.direct(from)))
            }
            _ => None,
        }
    }

    /// Follows the name of a schedule that an argument of a block of
    /// `instance` gives. Returns the argument of the root.
    fn schedule(
        &self,
        instance: InstanceId,
        given: &'p model::Argument,
    ) -> Option<&'p model::Argument> {
        let mut at = instance;
        let mut given = given;
        while let Some((parent, item, _)) = self.connections(at) {
            let ArgumentValue::Text(name) = &given.value.value else {
                return None;
            };
            given = item.arguments.get(name)?;
            at = parent;
        }
        Some(given)
    }

    /// Returns the end from which a wire of the graph of `instance` starts:
    /// an output, an inport or a param. An inport may be the one of another
    /// instance, which passes it on.
    fn source_end(&self, instance: InstanceId, source: &'p Source) -> Option<End<'p>> {
        match source {
            Source::Param(name) => self.param(instance, &name.value),
            Source::Wire { from, .. } => self.wire_end(instance, &from.value, |_, _| {}),
            Source::Open => None,
        }
    }

    /// Returns the end from which a wire with this reference starts. Calls
    /// `pass` with each instance on the way and the name of its outport.
    fn wire_end(
        &self,
        instance: InstanceId,
        reference: &WireReference,
        mut pass: impl FnMut(InstanceId, &Name),
    ) -> Option<End<'p>> {
        let mut driver = self.driver(instance, reference)?;
        let mut reference = self.unit(instance).source.content().direct(reference);
        loop {
            match driver {
                Driver::Output(Link::Output { block, output }) => {
                    return Some(End::Output { block, output });
                }
                Driver::Output(Link::Param(_)) => return None,
                Driver::Outport(child, from) => {
                    if let WireReference::Output { output, .. } = reference {
                        pass(child, output);
                    }
                    driver = self.driver(child, from)?;
                    reference = from;
                }
                Driver::Inport(at, index) => return Some(self.inport(at, index)),
            }
        }
    }

    fn param(&self, instance: InstanceId, name: &str) -> Option<End<'p>> {
        let mut params = self.unit(instance).source.content().params.iter();
        let index = params.position(|param| param.name.value == *name)?;
        self.param_at(instance, index)
    }

    fn param_at(&self, instance: InstanceId, index: usize) -> Option<End<'p>> {
        Some(End::Param {
            instance,
            item: &self.unit(instance).source.content().params.as_slice()[index],
            id: self.instances[instance.0].params[index]?,
        })
    }

    fn inport(&self, instance: InstanceId, index: usize) -> End<'p> {
        End::Inport {
            instance,
            index,
            port: &self.unit(instance).source.content().inports.as_slice()[index],
        }
    }

    /// Adds the wires of the graph of `instance`.
    fn wires(&self, instance: InstanceId, wires: &mut Vec<Wire<'p>>) {
        let unit = self.unit(instance);
        let mut add = |node, reader, source| {
            if let (Some(reader), Some(source)) = (reader, source) {
                wires.push(Wire {
                    instance,
                    graph: unit.source,
                    node,
                    reader,
                    source,
                });
            }
        };
        let children = &self.instances[instance.0].children;
        for (member, child) in unit.members.iter().zip(children) {
            match (&member.kind, *child) {
                (MemberKind::Module { module, arguments }, Child::Module(block)) => {
                    let operands = module.operands(member.item.input_names()).zip(arguments);
                    for (Operand { argument, .. }, value) in operands {
                        if let Some(Value::Input(input)) = value {
                            let source = self.source_end(instance, &input.source);
                            let reader = End::Argument { block, argument };
                            add(WireNode::Input(input), Some(reader), source);
                        }
                    }
                }
                (MemberKind::Instance(connections), Child::Instance(child)) => {
                    for (index, binding) in &connections.bindings {
                        let reader = self.param_at(child, *index);
                        let source = self.param(instance, &binding.from.value);
                        add(WireNode::Binding(binding), reader, source);
                    }
                    for (index, input) in &connections.inputs {
                        let source = self.source_end(instance, &input.source);
                        let reader = self.inport(child, *index);
                        add(WireNode::Input(input), Some(reader), source);
                    }
                }
                _ => {}
            }
        }
    }

    /// Adds the wires of the graph of `instance` whose inputs have no value.
    fn hidden_wires(&self, instance: InstanceId, wires: &mut Vec<Wire<'p>>) {
        let unit = self.unit(instance);
        let mut add = |input: &'p Input, reader| {
            if let Some(source) = self.source_end(instance, &input.source) {
                wires.push(Wire {
                    instance,
                    graph: unit.source,
                    node: WireNode::Input(input),
                    reader,
                    source,
                });
            }
        };
        let children = &self.instances[instance.0].children;
        for (member, child) in unit.members.iter().zip(children) {
            let given = &member.item.inputs;
            match (&member.kind, *child) {
                (MemberKind::Module { module, arguments }, Child::Module(block)) => {
                    let operands = module.operands(member.item.input_names()).zip(arguments);
                    let faulty = operands.filter(|(_, value)| value.is_none());
                    for (Operand { argument, name }, _) in faulty {
                        if let Some(input) = given.get(name) {
                            add(input, End::Argument { block, argument });
                        }
                    }
                }
                (MemberKind::Instance(connections), Child::Instance(child)) => {
                    let ports = self.unit(child).source.content().inports.iter();
                    for (index, port) in ports.enumerate() {
                        let is_valid = connections.inputs.iter().any(|(own, _)| *own == index);
                        if let Some(input) = given.get(&port.name.value).filter(|_| !is_valid) {
                            add(input, self.inport(child, index));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// What a wire of one graph reads.
enum Driver<'p> {
    Output(Link),
    /// Source of the outport of an instance, a reference in its graph that names
    /// no label.
    Outport(InstanceId, &'p WireReference),
    /// Inport of the graph itself, by index.
    Inport(InstanceId, usize),
}

/// Instantiates the graph `root` with its instances. Reports the names that
/// are too long.
pub(super) fn flatten<'a, 'p>(
    graphs: &Graphs<'p>,
    units: &'a [Unit<'p>],
    root: GraphId,
    diagnostics: &mut Vec<Diagnostic>,
) -> Flat<'a, 'p> {
    let source = graphs.source(root);
    let schedules = source.content().schedules.iter();
    let schedules = schedules.filter_map(|schedule| match &schedule.role {
        ScheduleRole::Definition { priority } => Some(Schedule {
            graph: source,
            name: &schedule.name,
            priority: priority.value,
        }),
        ScheduleRole::Port => None,
    });
    let mut builder = Builder {
        tree: Tree {
            units,
            instances: Vec::new(),
        },
        inner_first: Vec::new(),
        blocks: Vec::new(),
        params: Vec::new(),
        missing: Vec::new(),
        diagnostics,
    };
    if graphs.is_oversized(root) {
        builder.missing.push(Missing::Graph);
    } else {
        builder.instantiate(root, Place::Root);
    }
    builder.finish(schedules.collect())
}

/// Collects blocks and params in the order of the instances.
struct Builder<'a, 'p, 'd> {
    tree: Tree<'a, 'p>,
    /// Instances, each after those that it holds.
    inner_first: Vec<InstanceId>,
    /// Name, instance and index in the graph of each block of a module.
    blocks: Vec<(HierarchicalName, InstanceId, usize)>,
    params: Vec<Param<'p>>,
    missing: Vec<Missing>,
    diagnostics: &'d mut Vec<Diagnostic>,
}

impl<'a, 'p> Builder<'a, 'p, '_> {
    /// Adds an instance with its contents. Names have a bounded length, so the
    /// depth of the recursion has a bound too.
    fn instantiate(&mut self, graph: GraphId, place: Place<'p>) -> InstanceId {
        let id = InstanceId(self.tree.instances.len());
        let unit = &self.tree.units[graph.0];
        self.tree.instances.push(Instance {
            graph,
            place,
            children: Vec::new(),
            params: Vec::new(),
        });
        let params = unit.source.content().params.iter().enumerate();
        let params = params
            .map(|(index, item)| self.param(id, unit, index, item))
            .collect();
        self.tree.instances[id.0].params = params;

        let mut children = Vec::new();
        for (index, member) in unit.members.iter().enumerate() {
            let name = &member.item.name;
            let child = match (&member.kind, self.name(id, unit, name)) {
                (MemberKind::Module { .. }, Some(name)) => {
                    self.blocks.push((name, id, index));
                    Child::Module(BlockId(self.blocks.len() - 1))
                }
                (MemberKind::Instance(connections), Some(name)) => {
                    let place = Place::Block {
                        name,
                        parent: id,
                        item: member.item,
                    };
                    Child::Instance(self.instantiate(connections.graph, place))
                }
                (MemberKind::Unknown, _) | (_, None) => {
                    let name = self.text(id, &name.value);
                    self.missing.push(Missing::Block(name));
                    Child::Missing
                }
            };
            children.push(child);
        }
        self.tree.instances[id.0].children = children;
        self.inner_first.push(id);
        id
    }

    /// Returns the param of the project that a param of an instance stands
    /// for: a new one, or the one that it is bound to.
    fn param(
        &mut self,
        instance: InstanceId,
        unit: &Unit<'p>,
        index: usize,
        item: &'p model::Param,
    ) -> Option<ParamId> {
        if let Some((parent, _, connections)) = self.tree.connections(instance) {
            let mut bindings = connections.bindings.iter();
            if let Some((_, binding)) = bindings.find(|(bound, _)| *bound == index) {
                let mut outer = self.tree.unit(parent).source.content().params.iter();
                let outer = outer.position(|param| param.name.value == binding.from.value)?;
                return self.tree.instances[parent.0].params[outer];
            }
        }
        let name = self.name(instance, unit, &item.name)?;
        self.params.push(Param {
            name,
            origin: self.origin(instance, unit),
            item,
            value: variables::default(&item.kind),
        });
        Some(ParamId(self.params.len() - 1))
    }

    fn origin(&self, instance: InstanceId, unit: &Unit<'p>) -> Origin<'p> {
        Origin {
            graph: unit.source,
            instance: self.tree.instances[instance.0].name().cloned(),
        }
    }

    /// Returns the hierarchical name of an item, or reports that it is too
    /// long.
    fn name(
        &mut self,
        instance: InstanceId,
        unit: &Unit<'p>,
        name: &'p model::At<Name>,
    ) -> Option<HierarchicalName> {
        let text = self.text(instance, &name.value);
        let result = HierarchicalName::new(&text);
        if result.is_none() {
            let headline = format!(
                "Expected at most {MAX_NAME_BYTES} bytes, found {} in {text}",
                text.len()
            );
            let error = unit.source.error(name.span, NAME, headline);
            self.diagnostics.push(error);
        }
        result
    }

    fn text(&self, instance: InstanceId, name: &Name) -> String {
        match self.tree.instances[instance.0].name() {
            Some(instance) => format!("{instance}/{name}"),
            None => name.to_string(),
        }
    }

    /// Sorts the blocks and the params, and resolves the arguments.
    fn finish(mut self, schedules: Vec<Schedule<'p>>) -> Flat<'a, 'p> {
        let block_ids = ranks(&self.blocks, |(name, ..)| name);
        let param_ids = ranks(&self.params, |param| &param.name);
        for instance in &mut self.tree.instances {
            for child in &mut instance.children {
                if let Child::Module(id) = child {
                    id.0 = block_ids[id.0];
                }
            }
            for id in instance.params.iter_mut().flatten() {
                id.0 = param_ids[id.0];
            }
        }
        self.blocks.sort_by(|a, b| a.0.cmp(&b.0));
        self.params.sort_by(|a, b| a.name.cmp(&b.name));

        let tree = &self.tree;
        let mut blocks = Vec::new();
        for (name, instance, index) in &self.blocks {
            let unit = tree.unit(*instance);
            let member = &unit.members[*index];
            let MemberKind::Module { module, arguments } = &member.kind else {
                continue;
            };
            let arguments = arguments.iter().map(|value| {
                Some(match (*value)? {
                    Value::LeftOut => Argument::LeftOut,
                    Value::Peripheral(tag) => Argument::Peripheral(tag),
                    Value::Constant(constant) => Argument::Constant(constant),
                    Value::Text(text) => Argument::Text(text),
                    Value::Block(member) => match tree.instances[instance.0].children[member] {
                        Child::Module(block) => Argument::Block(block),
                        Child::Instance(_) | Child::Missing => return None,
                    },
                    Value::Input(input) => Argument::Link(tree.trace(*instance, input).link?),
                    Value::Schedule(given) => {
                        let given = tree.schedule(*instance, given)?;
                        let ArgumentValue::Text(name) = &given.value.value else {
                            return None;
                        };
                        let mut schedules = schedules.iter();
                        // A port of the top graph has an error of its own.
                        let id = schedules.position(|schedule| schedule.name.value == **name)?;
                        Argument::Schedule(ScheduleId(id))
                    }
                })
            });
            blocks.push(Block {
                arguments: arguments.collect(),
                name: name.clone(),
                origin: self.origin(*instance, unit),
                item: member.item,
                module,
            });
        }
        let mut wires = Vec::new();
        for instance in &self.inner_first {
            tree.wires(*instance, &mut wires);
        }
        Flat {
            draft: Design {
                schedules,
                params: self.params,
                blocks,
            },
            wires,
            missing: self.missing,
            tree: self.tree,
        }
    }
}

/// Returns the index of each item among the items sorted by a unique name.
fn ranks<T>(items: &[T], name: impl Fn(&T) -> &HierarchicalName) -> Vec<usize> {
    let mut sorted: Vec<usize> = (0..items.len()).collect();
    sorted.sort_by(|a, b| name(&items[*a]).cmp(name(&items[*b])));
    let mut ranks = vec![0; items.len()];
    for (rank, index) in sorted.into_iter().enumerate() {
        ranks[index] = rank;
    }
    ranks
}
