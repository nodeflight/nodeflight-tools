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

//! Resolves the names of each graph against the catalog, the hardware, the
//! graph itself and the interfaces of the graphs that it instantiates.
//!
//! Each graph is resolved once, however many instances it has, so an error in
//! a graph is reported once. [`flatten`](super::flatten) instantiates the
//! result.

use std::collections::{BTreeMap, BTreeSet};

use nf_kdl::Span;

use super::graphs::{GraphId, Graphs, Source as GraphSource};
use super::hardware::{Peripherals, TagError};
use super::value::{self, Constant, INTEGERS, Rejection, type_error};
use super::variables;
use crate::catalog::{
    self, ArgumentKind, Bounds, Constant as ConstantKind, Export, Least, LinkType, Module, Modules,
    Number, Omission, Operand,
};
use crate::diagnostic::{Detail, Diagnostic, Severity};
use crate::model::{
    self, ArgumentValue, Binding, BlockKind, Input, Named, ParamKind, ScheduleRole, Source,
    WireReference,
};
use crate::reader::{
    ARGUMENT, GRAPH, LABEL_INFO, MODULE_WARNING, RANGE, REFERENCE, SHOW_INFO, SYMBOL_INFO, TYPE,
    show,
};
use crate::schema::field::Field;

/// Graph whose names are resolved within the graph.
pub(super) struct Unit<'p> {
    pub(super) source: GraphSource<'p>,
    /// One per block, sorted by name.
    pub(super) members: Vec<Member<'p>>,
    /// Index in `members` by the name of the block.
    indices: BTreeMap<&'p str, usize>,
}

/// Block of a [`Unit`].
pub(super) struct Member<'p> {
    pub(super) item: &'p model::Block,
    pub(super) kind: MemberKind<'p>,
}

pub(super) enum MemberKind<'p> {
    Module {
        module: &'p Module,
        /// One per argument of the module; `None` for one with an error.
        arguments: Vec<Option<Value<'p>>>,
    },
    Instance(Interconnection<'p>),
    /// Unknown module, or a graph that cannot be instantiated.
    Unknown,
}

/// Connections of an instance of a graph, without those that have an error.
pub(super) struct Interconnection<'p> {
    pub(super) graph: GraphId,
    /// Index of the inport in its graph, and what feeds it.
    pub(super) inputs: Vec<(usize, &'p Input)>,
    /// Index of the param in its graph, and what it is bound to.
    pub(super) bindings: Vec<(usize, &'p Binding)>,
}

/// Value of an argument by the names of the graph.
#[derive(Debug, Clone, Copy)]
pub(super) enum Value<'p> {
    LeftOut,
    /// Argument with the name of a schedule of the graph.
    Schedule(&'p model::Argument),
    /// Tag of a peripheral.
    Peripheral(&'p str),
    Constant(Constant),
    Text(&'p str),
    /// Index in the members of the unit of the block that the argument names.
    Block(usize),
    Input(&'p Input),
}

/// Structural types of the ports of a graph.
#[derive(Default)]
struct Interface {
    /// `None` for an inport that takes any type.
    inports: Vec<Option<LinkType>>,
    outports: Vec<Outlet>,
}

/// What drives an outport.
#[derive(Clone, Copy)]
enum Outlet {
    Typed(LinkType),
    /// Inport of the same graph, by index.
    Inport(usize),
    /// The outport has an error.
    Unknown,
}

/// Start of a wire after the instances that it passes through.
struct Start {
    /// Type of the output, the param or an inport on the way; `None` when none
    /// of them has one.
    link_type: Option<LinkType>,
    /// Inport of the graph where the wire starts, by index.
    inport: Option<usize>,
}

impl<'p> Unit<'p> {
    /// Returns the index of the block `name`.
    pub(super) fn member(&self, name: &str) -> Option<usize> {
        self.indices.get(name).copied()
    }
}

/// Resolves every graph and reports its errors, and each block whose module has a
/// warning or whose size its symbol fixes, and each label that nothing reads, once
/// however many instances the graph has. The result has the order of the indices of
/// the graphs.
///
/// Of a library graph that the project does not use, only the errors that do
/// not depend on the catalog are reported.
pub(super) fn resolve<'p>(
    graphs: &Graphs<'p>,
    catalog: &'p Export,
    peripherals: &Peripherals<'p>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<Unit<'p>> {
    let mut interfaces: Vec<Interface> = Vec::new();
    interfaces.resize_with(graphs.len(), Interface::default);
    let mut units = BTreeMap::new();
    let foreign = graphs.foreign();
    // A graph needs the interfaces of the graphs that it instantiates.
    for id in graphs.order() {
        let source = graphs.source(*id);
        let blocks = &source.content().blocks;
        levels(source, diagnostics);
        for param in &source.content().params {
            variables::declaration(source, param, diagnostics);
        }
        let mut dropped = Vec::new();
        let diagnostics = if foreign.contains(id) {
            &mut dropped
        } else {
            &mut *diagnostics
        };
        variables::quantity_names(source, &catalog.units, diagnostics);
        unused_labels(source, diagnostics);

        let targets = blocks.iter().map(|item| match &item.kind {
            BlockKind::Module(name) => {
                let module = catalog.modules.get(&name.value);
                if module.is_none() {
                    let headline = format!("Unknown module {}", name.value);
                    diagnostics.push(source.error(name.span, REFERENCE, headline));
                }
                if let Some(headline) = module.and_then(|m| m.finding(&item.name.value)) {
                    let (span, severity) = (item.name.span, Severity::Warning);
                    diagnostics.push(Diagnostic {
                        detail: Detail::ModuleWarning,
                        ..source.diagnostic(span, severity, MODULE_WARNING, headline)
                    });
                }
                if let Some(size) = &item.size
                    && catalog.symbol_of(item).is_some()
                {
                    let (name, module) = (&item.name.value, &name.value);
                    let headline = format!("Unused size of {name}, fixed by symbol of {module}");
                    let info = source.diagnostic(size.span, Severity::Info, SYMBOL_INFO, headline);
                    diagnostics.push(info);
                }
                if let Some(module) = module {
                    unused_shown(
                        source,
                        item,
                        |name| {
                            module
                                .showable(item.input_names())
                                .any(|own| own.name == name)
                        },
                        diagnostics,
                    );
                }
                module.map_or(Target::Unknown, Target::Module)
            }
            BlockKind::Graph { bindings, .. } => {
                let graph = graphs.target(*id, &item.name.value);
                if let Some(graph) = graph {
                    let graph = graphs.source(graph).content();
                    unused_shown(
                        source,
                        item,
                        |name| graph.showable().any(|own| own == name),
                        diagnostics,
                    );
                }
                graph.map_or(Target::Unknown, |graph| Target::Graph {
                    graph,
                    content: graphs.source(graph).content(),
                    bindings,
                })
            }
        });
        let targets: Vec<_> = targets.collect();
        let names = blocks.iter().map(|item| item.name.value.as_str());
        let resolver = Resolver {
            source,
            indices: names.zip(0..).collect(),
            targets,
            interfaces: &interfaces,
            peripherals,
        };
        let mut types = vec![None; source.content().inports.len()];
        let members = blocks.iter().zip(&resolver.targets);
        let members = members
            .map(|(item, target)| resolver.member(item, target, &mut types, diagnostics))
            .collect();
        resolver.labels(diagnostics);
        resolver.unnamed(&catalog.modules, diagnostics);
        let outports = resolver.outports(diagnostics);
        resolver.loops(diagnostics);
        let indices = resolver.indices;
        interfaces[id.0] = Interface {
            inports: types,
            outports,
        };
        let unit = Unit {
            source,
            members,
            indices,
        };
        units.insert(*id, unit);
    }
    units.into_values().collect()
}

/// Reports the nodes of the interface that a graph of its level never holds.
fn levels(source: GraphSource<'_>, diagnostics: &mut Vec<Diagnostic>) {
    let graph = source.content();
    if !source.is_top() {
        for schedule in &graph.schedules {
            if let ScheduleRole::Definition { priority } = &schedule.role {
                let name = &schedule.name.value;
                let headline = format!("Invalid priority of schedule {name} in control loop");
                diagnostics.push(source.error(priority.span, GRAPH, headline));
            }
        }
        return;
    }
    let ports = graph.schedules.iter();
    let ports = ports.filter(|schedule| schedule.role == ScheduleRole::Port);
    let ports = ports.map(|schedule| ("schedule", &schedule.name));
    let inports = graph.inports.iter().map(|port| ("inport", &port.name));
    let outports = graph.outports.iter().map(|port| ("outport", &port.name));
    for (node, name) in ports.chain(inports).chain(outports) {
        let headline = format!("Invalid {node} {} in hardware patch", name.value);
        diagnostics.push(source.error(name.span, GRAPH, headline));
    }
}

/// What a block instantiates.
enum Target<'p> {
    Module(&'p Module),
    Graph {
        graph: GraphId,
        content: &'p model::Graph,
        bindings: &'p model::Items<Binding>,
    },
    Unknown,
}

/// Resolves the blocks of one graph.
struct Resolver<'a, 'p> {
    source: GraphSource<'p>,
    /// Index of each block by name.
    indices: BTreeMap<&'p str, usize>,
    /// One per block.
    targets: Vec<Target<'p>>,
    /// Of the graphs that this one instantiates, by index of the graph.
    interfaces: &'a [Interface],
    peripherals: &'a Peripherals<'p>,
}

impl<'p> Resolver<'_, 'p> {
    /// Resolves a block. `types` takes the types of the inports that it reads.
    fn member(
        &self,
        item: &'p model::Block,
        target: &Target<'p>,
        types: &mut [Option<LinkType>],
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Member<'p> {
        let kind = match target {
            Target::Module(module) => MemberKind::Module {
                module,
                arguments: if self.is_misplaced(item, module, diagnostics) {
                    vec![None; module.operands(item.input_names()).count()]
                } else {
                    let has = |name: &str| module.outputs.iter().any(|o| o.name == name);
                    self.unknown_outputs(item, has, diagnostics);
                    self.block(item, module, types, diagnostics)
                },
            },
            Target::Graph {
                graph,
                content,
                bindings,
            } => {
                let connected = self.instance(item, *graph, content, types, diagnostics);
                let bindings = self.bindings(content, bindings, diagnostics);
                MemberKind::Instance(Interconnection {
                    graph: *graph,
                    inputs: connected,
                    bindings,
                })
            }
            Target::Unknown => MemberKind::Unknown,
        };
        Member { item, kind }
    }

    /// Reports a block that a control loop never holds.
    fn is_misplaced(
        &self,
        item: &model::Block,
        module: &Module,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> bool {
        if self.source.is_top() {
            return false;
        }
        let roles = module.top_roles();
        let is_misplaced = !roles.is_empty();
        for role in roles {
            let headline = format!("Invalid {role} {} in control loop", item.name.value);
            diagnostics.push(self.error(item.name.span, GRAPH, headline));
        }
        is_misplaced
    }

    /// Reports the blocks that do nothing until another block of the graph names them, as a
    /// recorder without values.
    fn unnamed(&self, modules: &Modules, diagnostics: &mut Vec<Diagnostic>) {
        let blocks = || self.source.content().blocks.iter().zip(&self.targets);
        // A name of the wrong module has an error of its own, and one with an unknown module
        // can be the one that is missing.
        if blocks().any(|(_, target)| matches!(target, Target::Unknown)) {
            return;
        }
        let mut named = BTreeSet::new();
        for (item, target) in blocks() {
            let Target::Module(module) = target else {
                continue;
            };
            for argument in &module.arguments {
                if let ArgumentKind::Instance { .. } = argument.kind
                    && let Some(given) = item.arguments.get(&argument.name)
                    && let ArgumentValue::Text(name) = &given.value.value
                {
                    named.insert(name.as_str());
                }
            }
        }
        for (item, target) in blocks() {
            let name = &item.name.value;
            let Target::Module(module) = target else {
                continue;
            };
            let users: Vec<_> = modules
                .naming(&module.name)
                .map(|user| &*user.name)
                .collect();
            if !users.is_empty() && !named.contains(name.as_str()) {
                let headline = format!(
                    "Missing block for {} {name}, expected {}",
                    module.name,
                    users.join(", ")
                );
                diagnostics.push(self.error(item.name.span, GRAPH, headline));
            }
        }
    }

    fn block(
        &self,
        item: &'p model::Block,
        module: &'p Module,
        types: &mut [Option<LinkType>],
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Vec<Option<Value<'p>>> {
        // A name that is not known may be a missing one, misspelled.
        let has_unknown = self.unknown_names(item, module, diagnostics);
        if let Some(list) = module.list()
            && list.kind.least() == Some(Least::One)
            && !module
                .operands(item.input_names())
                .any(|own| own.argument == list)
        {
            diagnostics.extend((!has_unknown).then(|| self.missing(item, list)));
        }
        let arguments = module
            .operands(item.input_names())
            .map(|Operand { name, argument }| {
                let value = match &argument.kind {
                    ArgumentKind::Link { signal, .. } => match item.inputs.get(name) {
                        Some(input) => self
                            .input(input, Some(signal.link_type()), types)
                            .map(|()| Some(Value::Input(input))),
                        None => Ok(None),
                    },
                    _ => self.argument(item, argument),
                };
                match value {
                    Ok(Some(value)) => Some(value),
                    Ok(None) => match self.left_out(item, argument) {
                        Ok(value) => Some(value),
                        Err(error) => {
                            diagnostics.extend(error.filter(|_| !has_unknown));
                            None
                        }
                    },
                    Err(error) => {
                        diagnostics.extend(error);
                        None
                    }
                }
            });
        arguments.collect()
    }

    /// Checks the schedule ports and the inports of an instance. Returns the
    /// valid inputs.
    fn instance(
        &self,
        item: &'p model::Block,
        graph: GraphId,
        content: &'p model::Graph,
        types: &mut [Option<LinkType>],
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Vec<(usize, &'p Input)> {
        let block = &item.name.value;
        let count = diagnostics.len();
        for argument in &item.arguments {
            let name = argument.name.as_str();
            if content.schedules.get(name).is_none() {
                let headline = format!("Unknown argument {name} of {block}");
                diagnostics.push(self.error(argument.value.span, REFERENCE, headline));
            }
        }
        for input in &item.inputs {
            let name = &input.name.value;
            if content.inports.get(name).is_none() {
                let headline = format!("Unknown input {name} of {block}");
                diagnostics.push(self.error(input.name.span, REFERENCE, headline));
            }
        }
        // As for modules.
        let has_unknown = diagnostics.len() > count;
        let has = |name: &str| content.outports.get(name).is_some();
        self.unknown_outputs(item, has, diagnostics);
        let missing = |kind, name: &model::Name, diagnostics: &mut Vec<Diagnostic>| {
            if !has_unknown {
                let headline = format!("Missing {kind} {name} of {block}");
                diagnostics.push(self.error(item.node.span, ARGUMENT, headline));
            }
        };
        for schedule in &content.schedules {
            let name = &schedule.name.value;
            match item.arguments.get(name).map(|argument| &argument.value) {
                // The rules of the graph file report an unknown schedule.
                Some(given) if matches!(given.value, ArgumentValue::Text(_)) => {}
                Some(given) => {
                    let error = type_error("name", name, &given.value);
                    diagnostics.extend(self.rejected(given.span, error));
                }
                None => missing("argument", name, diagnostics),
            }
        }
        let mut inputs = Vec::new();
        for (index, port) in content.inports.iter().enumerate() {
            let name = &port.name.value;
            let Some(input) = item.inputs.get(name) else {
                missing("input", name, diagnostics);
                continue;
            };
            let expected = self.interfaces[graph.0].inports[index];
            match self.input(input, expected, types) {
                Ok(()) => inputs.push((index, input)),
                Err(error) => diagnostics.extend(error),
            }
        }
        inputs
    }

    /// Checks the bindings of the params of an instance. Returns the valid
    /// ones, in the order of the params.
    fn bindings(
        &self,
        content: &'p model::Graph,
        bindings: &'p model::Items<Binding>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Vec<(usize, &'p Binding)> {
        let mut valid = Vec::new();
        for binding in bindings {
            let name = &binding.name.value;
            let mut params = content.params.iter().enumerate();
            let Some((index, inner)) = params.find(|(_, param)| param.name.value == *name) else {
                let headline = format!("Unknown parameter {name}");
                diagnostics.push(self.error(binding.name.span, REFERENCE, headline));
                continue;
            };
            let from = &binding.from;
            // The rules of the graph file report an unknown name.
            let Some(outer) = self.source.content().params.get(&from.value) else {
                continue;
            };
            let range = match (&inner.kind, &outer.kind) {
                (ParamKind::Float(inner), ParamKind::Float(outer)) => {
                    let limits = Bounds {
                        min: Some(f32::MIN),
                        max: Some(f32::MAX),
                    };
                    outside(&inner.bounds(), &outer.bounds(), &limits)
                }
                (ParamKind::Int(inner), ParamKind::Int(outer)) => {
                    outside(&inner.bounds(), &outer.bounds(), &INTEGERS)
                }
                (ParamKind::Bool { .. }, ParamKind::Bool { .. }) => None,
                (inner, outer) => {
                    let source = &from.value;
                    let headline =
                        format!("Expected {inner} for {name}, found {outer} of {source}");
                    diagnostics.push(self.error(from.span, TYPE, headline));
                    continue;
                }
            };
            if let Some(range) = range {
                let headline = format!("Invalid range {range} of {}", from.value);
                diagnostics.push(self.error(from.span, RANGE, headline));
            }
            valid.push((index, binding));
        }
        valid.sort_by_key(|(index, _)| *index);
        valid
    }

    /// Reports the labels whose source is an output that its block does not have.
    fn labels(&self, diagnostics: &mut Vec<Diagnostic>) {
        for from in self.source.content().label_references() {
            if self.start(&from.value).is_err() {
                let headline = format!("Unknown source {}", from.value);
                diagnostics.push(self.error(from.span, REFERENCE, headline));
            }
        }
    }

    /// Resolves the outports.
    fn outports(&self, diagnostics: &mut Vec<Diagnostic>) -> Vec<Outlet> {
        let ports = self.source.content().outports.iter();
        let ports = ports.map(|port| {
            // The rules of the graph file report an outport without a source.
            let Some(from) = &port.from else {
                return Outlet::Unknown;
            };
            match self.start(&from.value) {
                Ok(Start {
                    inport: Some(inport),
                    ..
                }) => Outlet::Inport(inport),
                Ok(Start { link_type, .. }) => link_type.map_or(Outlet::Unknown, Outlet::Typed),
                Err(UnknownOutput) => {
                    let headline = format!("Unknown source {}", from.value);
                    diagnostics.push(self.error(from.span, REFERENCE, headline));
                    Outlet::Unknown
                }
            }
        });
        ports.collect()
    }

    /// Returns the input that feeds an outport of an instance through the
    /// graph of the instance, as the index of the block and of the inport.
    fn passed(&self, reference: &WireReference) -> Option<(usize, usize)> {
        let reference = self.source.content().direct(reference);
        let WireReference::Output { block, output } = reference else {
            return None;
        };
        let index = *self.indices.get(block.as_str())?;
        let Target::Graph { graph, content, .. } = &self.targets[index] else {
            return None;
        };
        let mut ports = content.outports.iter();
        let port = ports.position(|port| port.name.value == *output)?;
        match self.interfaces[graph.0].outports[port] {
            Outlet::Inport(inport) => Some((index, inport)),
            Outlet::Typed(_) | Outlet::Unknown => None,
        }
    }

    /// Returns the node of an input of an instance.
    fn fed_by(&self, (block, inport): (usize, usize)) -> Option<&'p Input> {
        let Target::Graph { content, .. } = &self.targets[block] else {
            return None;
        };
        let name = &content.inports.as_slice().get(inport)?.name.value;
        let item = self.source.content().blocks.as_slice().get(block)?;
        item.inputs.get(name)
    }

    /// Reports the wires that only pass through instances and lead back to
    /// themselves, one error per loop: no module drives them.
    fn loops(&self, diagnostics: &mut Vec<Diagnostic>) {
        let next = |input| self.passed(&self.fed_by(input)?.source.wire()?.value);
        let mut done = BTreeSet::new();
        for (block, target) in self.targets.iter().enumerate() {
            let Target::Graph { content, .. } = target else {
                continue;
            };
            for inport in 0..content.inports.len() {
                let mut path = Vec::new();
                let mut on_path = BTreeSet::new();
                let mut at = Some((block, inport));
                while let Some(input) = at.filter(|input| !done.contains(input)) {
                    if !on_path.insert(input) {
                        // The first input in the order of the blocks stands
                        // for the loop.
                        let start = path.iter().position(|other| *other == input);
                        let first = path[start.unwrap_or(0)..].iter().min();
                        if let Some(Source::Wire { from, .. }) = first
                            .and_then(|first| self.fed_by(*first))
                            .map(|input| &input.source)
                        {
                            let source = self.source.content().direct(&from.value);
                            let headline = format!("Recursive wire {source}");
                            diagnostics.push(self.error(from.span, GRAPH, headline));
                        }
                        break;
                    }
                    path.push(input);
                    at = next(input);
                }
                done.extend(path);
            }
        }
    }

    /// Follows a wire to its start. The error is an output or outport that its
    /// block does not have.
    fn start(&self, reference: &WireReference) -> Result<Start, UnknownOutput> {
        let nowhere = Start {
            link_type: None,
            inport: None,
        };
        let content = self.source.content();
        let mut link_type = None;
        // A label has the error of its source.
        let mut is_first = content.label_of(reference).is_none();
        let mut reference = content.direct(reference);
        let mut seen = BTreeSet::new();
        loop {
            // The input at fault has the error of a wire further up.
            let unknown = if is_first { Err(UnknownOutput) } else { Ok(()) };
            is_first = false;
            let (block, output) = match reference {
                WireReference::Inport(name) => {
                    let mut ports = content.inports.iter();
                    let inport = ports.position(|port| port.name.value == *name);
                    return Ok(Start { link_type, inport });
                }
                WireReference::Output { block, output } => (block, output),
            };
            // The rules of the graph file report a block that does not exist.
            let Some(index) = self.indices.get(block.as_str()) else {
                return Ok(nowhere);
            };
            match &self.targets[*index] {
                Target::Unknown => return Ok(nowhere),
                Target::Module(module) => {
                    let mut outputs = module.outputs.iter();
                    let Some(found) = outputs.find(|o| *output == o.name.as_str()) else {
                        unknown?;
                        return Ok(nowhere);
                    };
                    return Ok(Start {
                        link_type: link_type.or(Some(found.signal.link_type())),
                        inport: None,
                    });
                }
                Target::Graph {
                    graph,
                    content: inner,
                    ..
                } => {
                    let mut ports = inner.outports.iter();
                    let Some(port) = ports.position(|port| port.name.value == *output) else {
                        unknown?;
                        return Ok(nowhere);
                    };
                    let interface = &self.interfaces[graph.0];
                    let inport = match interface.outports[port] {
                        Outlet::Typed(found) => {
                            return Ok(Start {
                                link_type: link_type.or(Some(found)),
                                inport: None,
                            });
                        }
                        Outlet::Unknown => return Ok(nowhere),
                        Outlet::Inport(inport) => inport,
                    };
                    link_type = link_type.or(interface.inports[inport]);
                    let input = (*index, inport);
                    match self.fed_by(input).map(|input| &input.source) {
                        // A loop has an error of its own.
                        Some(Source::Wire { from, .. }) if seen.insert(input) => {
                            reference = content.direct(&from.value);
                        }
                        Some(Source::Param(name)) => {
                            let param = content.params.get(&name.value);
                            let found = param.map(|param| param.kind.value_type().into());
                            return Ok(Start {
                                link_type: link_type.or(found),
                                inport: None,
                            });
                        }
                        _ => {
                            return Ok(Start {
                                link_type,
                                inport: None,
                            });
                        }
                    }
                }
            }
        }
    }

    /// Checks the source of an input against its type, `None` for any. The
    /// first input that reads an inport of this graph gives its type.
    fn input(
        &self,
        input: &Input,
        expected: Option<LinkType>,
        types: &mut [Option<LinkType>],
    ) -> Resolved<()> {
        let name = &input.name.value;
        let (span, source): (_, &dyn std::fmt::Display) = match &input.source {
            Source::Wire { from, .. } => {
                let source = self.source.content().direct(&from.value);
                (from.span, source)
            }
            Source::Param(param) => (param.span, &param.value),
            // The rules of the graph file report it.
            Source::Open => return Ok(()),
        };
        let found = match &input.source {
            Source::Wire { from, .. } => {
                let start = self.start(&from.value).map_err(|UnknownOutput| {
                    let headline = format!("Unknown source {}", from.value);
                    Some(self.error(from.span, REFERENCE, headline))
                })?;
                match (start.link_type, start.inport) {
                    (None, Some(inport)) => {
                        let own = &mut types[inport];
                        *own = own.or(expected);
                        *own
                    }
                    (found, _) => found,
                }
            }
            Source::Param(param) => {
                let param = self.source.content().params.get(&param.value);
                // The rules of the graph file report an unknown name.
                Some(param.ok_or(None)?.kind.value_type().into())
            }
            Source::Open => None,
        };
        match (expected, found) {
            (Some(expected), Some(found)) if expected != found => {
                let mut headline =
                    format!("Expected {expected} for {name}, found {found} of {source}");
                if let Some(module) = expected.converter(found) {
                    headline += &format!(", expected {module} between");
                }
                Err(Some(self.error(span, TYPE, headline)))
            }
            _ => Ok(()),
        }
    }

    fn error(&self, span: Option<Span>, code: &'static str, headline: String) -> Diagnostic {
        self.source.error(span, code, headline)
    }

    fn rejected(&self, span: Option<Span>, rejection: Rejection) -> Option<Diagnostic> {
        Some(self.error(span, rejection.code, rejection.headline))
    }

    /// Reports the properties of `arg` and the `input` nodes that the module
    /// does not have. Returns whether there are any.
    fn unknown_names(
        &self,
        item: &model::Block,
        module: &Module,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> bool {
        let count = diagnostics.len();
        let has_argument = |name: &str| {
            let mut arguments = module.arguments.iter();
            arguments.any(|argument| {
                argument.name == name && !matches!(argument.kind, ArgumentKind::Link { .. })
            })
        };
        let mut unknown = |span, kind, name: &str| {
            let headline = format!("Unknown {kind} {name} of {}", item.name.value);
            diagnostics.push(self.error(span, REFERENCE, headline));
        };
        for argument in &item.arguments {
            let name = argument.name.as_str();
            if !has_argument(name) {
                unknown(argument.value.span, "argument", name);
            }
        }
        for input in &item.inputs {
            if module.input(&input.name.value).is_none() {
                unknown(input.name.span, "input", &input.name.value);
            }
        }
        diagnostics.len() > count
    }

    /// Reports the outputs on a side of their own that the block does not have.
    fn unknown_outputs(
        &self,
        item: &model::Block,
        has: impl Fn(&str) -> bool,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        for output in &item.moved_outputs {
            let name = &output.name.value;
            if !has(name) {
                let headline = format!("Unknown output {name} of {}", item.name.value);
                diagnostics.push(self.error(output.name.span, REFERENCE, headline));
            }
        }
    }

    /// Returns the value of an argument that the block does not give.
    fn left_out(&self, item: &model::Block, argument: &catalog::Argument) -> Resolved<Value<'p>> {
        let name = &argument.name;
        let default = match &argument.kind {
            ArgumentKind::Const(ConstantKind::Float {
                omission: Omission::Default(value),
                ..
            }) => Some(Constant::Float(*value)),
            ArgumentKind::Const(ConstantKind::Int {
                omission: Omission::Default(value),
                ..
            }) => {
                let shown = model::Literal::from(*value);
                let checked = value::int(name, Some(*value), &shown, &value::INTEGERS);
                Some(checked.map_err(|error| self.rejected(item.node.span, error))?)
            }
            ArgumentKind::Const(ConstantKind::Bool {
                omission: Omission::Default(value),
            }) => Some(Constant::Bool(*value)),
            _ => None,
        };
        match default {
            Some(value) => Ok(Value::Constant(value)),
            None if argument.kind.is_optional() => Ok(Value::LeftOut),
            None => Err(Some(self.missing(item, argument))),
        }
    }

    fn missing(&self, item: &model::Block, argument: &catalog::Argument) -> Diagnostic {
        let kind = match argument.kind {
            ArgumentKind::Link { .. } => "input",
            _ => "argument",
        };
        let headline = format!("Missing {kind} {} of {}", argument.name, item.name.value);
        self.error(item.node.span, ARGUMENT, headline)
    }

    /// Resolves an argument other than an input; `None` when the block does
    /// not give it.
    fn argument(
        &self,
        item: &'p model::Block,
        argument: &'p catalog::Argument,
    ) -> Resolved<Option<Value<'p>>> {
        let name = &argument.name;
        let Some(given) = item.arguments.get(name) else {
            return Ok(None);
        };
        let (span, value) = (given.value.span, &given.value.value);
        let text = |expected| match value {
            ArgumentValue::Text(text) => Ok(text.as_str()),
            _ => Err(self.rejected(span, type_error(expected, name, value))),
        };
        let number = match value {
            ArgumentValue::Number(number) => Some(number),
            _ => None,
        };
        let shown = || show(&value.to_value());
        let unknown = |kind| {
            let headline = format!("Unknown {kind} {}", shown());
            Err(Some(self.error(span, REFERENCE, headline)))
        };
        let value = match &argument.kind {
            ArgumentKind::Schedule { .. } => {
                let text = text("name")?;
                if self.source.content().schedules.get(text).is_none() {
                    return unknown("schedule");
                }
                Value::Schedule(given)
            }
            ArgumentKind::Peripheral { request, .. } => {
                let accepts = request.filter();
                let tag = text("name")?;
                match self.peripherals.check(tag, accepts) {
                    Ok(()) => Value::Peripheral(tag),
                    Err(TagError::Unknown) => return unknown("peripheral"),
                    Err(TagError::Type(found)) => {
                        let headline = format!(
                            "Expected peripheral type {accepts} for {name}, found {found} of {tag}"
                        );
                        return Err(Some(self.error(span, TYPE, headline)));
                    }
                }
            }
            ArgumentKind::Const(constant) => {
                let checked = match constant {
                    ConstantKind::Float { numeric, .. } => {
                        let number = number.and_then(model::Literal::to_f32);
                        value::float(name, number, value, &numeric.range)
                    }
                    ConstantKind::Int { numeric, .. } => {
                        let number = number.and_then(model::Literal::to_i32);
                        value::int(name, number, value, &numeric.range)
                    }
                    ConstantKind::Bool { .. } => match value {
                        ArgumentValue::Bool(value) => Ok(Constant::Bool(*value)),
                        _ => Err(type_error("bool", name, value)),
                    },
                };
                Value::Constant(checked.map_err(|error| self.rejected(span, error))?)
            }
            ArgumentKind::Instance { module } => {
                let text = text("name")?;
                let Some(index) = self.indices.get(text).copied() else {
                    return unknown("block");
                };
                let found = match &self.targets[index] {
                    Target::Module(found) if found.name == *module => {
                        return Ok(Some(Value::Block(index)));
                    }
                    Target::Module(found) => found.name.as_str(),
                    Target::Graph { .. } => "graph",
                    // The block has the error.
                    Target::Unknown => return Err(None),
                };
                let headline = format!("Expected {module} for {name}, found {found} of {text}");
                return Err(Some(self.error(span, TYPE, headline)));
            }
            ArgumentKind::Text { .. } => {
                let text = text("string")?;
                // `-` stands for a left-out argument. The other characters
                // have no spelling in a netlist.
                let is_printable = |c: char| matches!(c, ' '..='~') && c != '"';
                if text == "-" || !text.chars().all(is_printable) {
                    let headline = format!("Invalid string {} for {name}", shown());
                    return Err(Some(self.error(span, ARGUMENT, headline)));
                }
                Value::Text(text)
            }
            ArgumentKind::Link { .. } => return Ok(None),
        };
        Ok(Some(value))
    }
}

/// Reports the names in the `show` of a block that `is_showable` does not know.
fn unused_shown(
    source: GraphSource<'_>,
    block: &model::Block,
    is_showable: impl Fn(&str) -> bool,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let unused = block.shown.iter().filter(|name| !is_showable(&name.value));
    diagnostics.extend(unused.map(|name| {
        let headline = format!("Unused {} in show of {}", name.value, block.name.value);
        source.diagnostic(name.span, Severity::Info, SHOW_INFO, headline)
    }));
}

/// Reports the labels that nothing reads.
fn unused_labels(source: GraphSource<'_>, diagnostics: &mut Vec<Diagnostic>) {
    let graph = source.content();
    // A label that another one names has the error of that one.
    let read = graph.read_references().chain(graph.label_references());
    let read = read.filter_map(|from| graph.label_of(&from.value));
    let read: BTreeSet<&str> = read.map(Named::name).collect();
    let unused = graph.labels.iter().filter(|l| !read.contains(l.name()));
    diagnostics.extend(unused.map(|label| {
        let headline = format!("Unused label {}", label.name.value);
        source.diagnostic(label.name.span, Severity::Info, LABEL_INFO, headline)
    }));
}

/// A block does not have the output that a wire names.
struct UnknownOutput;

/// Returns the range of the outer param of a binding when it is not within the
/// one of the inner param. `limits` stands for a limit that is not given. An
/// empty range has an error of its own.
fn outside<T: Number>(inner: &Bounds<T>, outer: &Bounds<T>, limits: &Bounds<T>) -> Option<String> {
    if inner.is_empty() || outer.is_empty() {
        return None;
    }
    let is_within = |limit: Option<T>| limit.is_none_or(|limit| inner.contains(limit));
    let is_valid = is_within(outer.min.or(limits.min)) && is_within(outer.max.or(limits.max));
    (!is_valid).then(|| outer.to_string())
}

/// Result of resolving an item. The error is `None` when the item depends on
/// one that has an error of its own.
type Resolved<T> = Result<T, Option<Diagnostic>>;
