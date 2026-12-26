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

//! Resolves the names of the graphs of a project against the catalog, the
//! hardware and the graph itself.

use std::collections::BTreeMap;

use nf_kdl::Span;

use super::design::{Argument, Block, BlockId, Draft, Link, Origin, Param, ParamId, Schedule};
use super::design::{Design, ScheduleId};
use super::device::{Definition, Internal};
use super::hardware::Peripherals;
use super::value::{self, Constant, Rejection, type_error};
use crate::catalog::{self, ArgumentKind, Constant as ConstantKind, Module, Omission, Signal};
use crate::diagnostic::Diagnostic;
use crate::model::{
    self, ArgumentValue, BlockKind, HierarchicalName, LoadedProject, ScheduleRole, Source,
    WireReference,
};
use crate::reader::{ARGUMENT, COMPILE, GRAPH, NAME, REFERENCE, TYPE, show};
use crate::schema::field::Field;

/// Resolves the top graph. Instances of graphs are not supported, and an error
/// each.
pub(super) fn resolve<'p>(
    project: &'p LoadedProject,
    params: Vec<Param<'p>>,
    peripherals: &Peripherals<'p>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Draft<'p> {
    let top = project.top();
    let graph = top.content();
    levels(project, diagnostics);

    let mut schedules = Vec::new();
    for schedule in &graph.schedules {
        if let ScheduleRole::Definition { priority } = &schedule.role {
            schedules.push(Schedule {
                graph: top,
                name: &schedule.name,
                priority: priority.value,
            });
        }
    }
    let modules = modules(project, diagnostics);
    let ids = modules.iter().enumerate();
    let resolver = Resolver {
        origin: Origin {
            graph: top,
            instance: None,
        },
        blocks: ids
            .map(|(id, (item, module))| (item.name.value.as_str(), (BlockId(id), *module)))
            .collect(),
        params: &params,
        schedules: &schedules,
        peripherals,
    };
    let blocks = modules
        .iter()
        .map(|(item, module)| resolver.block(item, module, diagnostics))
        .collect();
    Design {
        blocks,
        schedules,
        params,
    }
}

/// Reports the nodes that a hardware patch never holds.
fn levels(project: &LoadedProject, diagnostics: &mut Vec<Diagnostic>) {
    let top = project.top();
    let graph = top.content();
    let ports = graph.schedules.iter();
    let ports = ports.filter(|schedule| schedule.role == ScheduleRole::Port);
    let ports = ports.map(|schedule| ("schedule", &schedule.name));
    let inports = graph.inports.iter().map(|port| ("inport", &port.name));
    let outports = graph.outports.iter().map(|port| ("outport", &port.name));
    for (node, name) in ports.chain(inports).chain(outports) {
        let headline = format!("Invalid {node} {} in hardware patch", name.value);
        diagnostics.push(top.error(name.span, GRAPH, headline));
    }
}

/// Returns the blocks of known modules, sorted by name.
fn modules<'p>(
    project: &'p LoadedProject,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<(&'p model::Block, &'p Module)> {
    let top = project.top();
    let mut modules = Vec::new();
    for block in &top.content().blocks {
        match &block.kind {
            BlockKind::Module(name) => match project.catalog().modules.get(&name.value) {
                Some(module) => modules.push((block, module)),
                None => {
                    let headline = format!("Unknown module {}", name.value);
                    diagnostics.push(top.error(name.span, REFERENCE, headline));
                }
            },
            BlockKind::Graph { reference, .. } => {
                let headline = format!("Unsupported graph instance {}", block.name.value);
                diagnostics.push(top.error(reference.span, COMPILE, headline));
            }
        }
    }
    modules
}

/// Reports the names of schedules, params and blocks that the `/int` files of
/// the catalog define.
pub(super) fn name_clashes(
    project: &LoadedProject,
    internal: &Internal<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let top = project.top();
    let graph = top.content();
    let schedules = graph.schedules.iter().map(|item| &item.name);
    let params = graph.params.iter().map(|item| &item.name);
    let blocks = graph.blocks.iter().map(|item| &item.name);
    let names = schedules
        .map(|name| (Definition::Schedule, "schedule", name))
        .chain(params.map(|name| (Definition::Param, "param", name)))
        .chain(blocks.map(|name| (Definition::Block, "block", name)));
    for (kind, node, name) in names {
        if let Some(path) = internal.definition(kind, &name.value) {
            let headline = format!("Duplicate {node} {}, also {path}", name.value);
            diagnostics.push(top.error(name.span, NAME, headline));
        }
    }
}

/// Resolves the blocks of one graph.
struct Resolver<'a, 'p> {
    origin: Origin<'p>,
    /// Blocks of known modules, by the name in the graph.
    blocks: BTreeMap<&'p str, (BlockId, &'p Module)>,
    params: &'a [Param<'p>],
    schedules: &'a [Schedule<'p>],
    peripherals: &'a Peripherals<'p>,
}

impl<'p> Resolver<'_, 'p> {
    fn block(
        &self,
        item: &'p model::Block,
        module: &'p Module,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Block<'p, Option<Argument<'p>>> {
        // A name that is not known may be a missing one, misspelled.
        let has_unknown = self.unknown_names(item, module, diagnostics);
        let arguments = module.arguments.iter().map(|argument| {
            let value = match argument.kind {
                ArgumentKind::Link { .. } => self.input(item, argument),
                _ => self.argument(item, argument),
            };
            match value {
                Ok(Some(value)) => Some(value),
                Ok(None) => {
                    let missing = self.left_out(item, module, argument);
                    match missing {
                        Ok(value) => Some(value),
                        Err(error) => {
                            diagnostics.extend(error.filter(|_| !has_unknown));
                            None
                        }
                    }
                }
                Err(error) => {
                    diagnostics.extend(error);
                    None
                }
            }
        });
        Block {
            arguments: arguments.collect(),
            name: HierarchicalName::from(item.name.value.clone()),
            origin: self.origin.clone(),
            item,
            module,
        }
    }

    fn error(&self, span: Option<Span>, code: &'static str, headline: String) -> Diagnostic {
        self.origin.graph.error(span, code, headline)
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
        let has = |name: &str, is_link: bool| {
            let mut arguments = module.arguments.iter();
            arguments.any(|argument| {
                argument.name == name
                    && matches!(argument.kind, ArgumentKind::Link { .. }) == is_link
            })
        };
        let mut unknown = |span, kind, name: &str| {
            let headline = format!("Unknown {kind} {name} of {}", module.name);
            diagnostics.push(self.error(span, REFERENCE, headline));
        };
        for argument in &item.arguments {
            let name = argument.name.as_str();
            if !has(name, false) {
                unknown(argument.value.span, "argument", name);
            }
        }
        for input in &item.inputs {
            if !has(&input.name.value, true) {
                unknown(input.name.span, "input", &input.name.value);
            }
        }
        diagnostics.len() > count
    }

    /// Returns the value of an argument that the block does not give.
    fn left_out(
        &self,
        item: &model::Block,
        module: &Module,
        argument: &catalog::Argument,
    ) -> Resolved<Argument<'p>> {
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
            Some(value) => Ok(Argument::Constant(value)),
            None if argument.kind.is_optional() => Ok(Argument::LeftOut),
            None => {
                let kind = match argument.kind {
                    ArgumentKind::Link { .. } => "input",
                    _ => "argument",
                };
                let headline = format!("Missing {kind} {name} of {}", module.name);
                Err(Some(self.error(item.node.span, ARGUMENT, headline)))
            }
        }
    }

    /// Resolves an argument other than an input; `None` when the block does
    /// not give it.
    fn argument(
        &self,
        item: &'p model::Block,
        argument: &'p catalog::Argument,
    ) -> Resolved<Option<Argument<'p>>> {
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
                let mut schedules = self.schedules.iter();
                if let Some(id) = schedules.position(|schedule| schedule.name.value == *text) {
                    Argument::Schedule(ScheduleId(id))
                } else if self.origin.graph.content().schedules.get(text).is_some() {
                    // The port has an error of its own.
                    return Err(None);
                } else {
                    return unknown("schedule");
                }
            }
            ArgumentKind::Peripheral { accepts, .. } => {
                let tag = text("name")?;
                if !self.peripherals.contains(tag) {
                    return unknown("peripheral");
                }
                if let Some(found) = self.peripherals.interface(tag)
                    && !accepts.accepts(found)
                {
                    let headline = format!(
                        "Expected peripheral type {accepts} for {name}, found {found} of {tag}"
                    );
                    return Err(Some(self.error(span, TYPE, headline)));
                }
                Argument::Peripheral(tag)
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
                Argument::Constant(checked.map_err(|error| self.rejected(span, error))?)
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
                Argument::Text(text)
            }
            ArgumentKind::Link { .. } => return Ok(None),
        };
        Ok(Some(value))
    }

    /// Resolves an input; `None` when the block does not have its node.
    fn input(
        &self,
        item: &model::Block,
        argument: &catalog::Argument,
    ) -> Resolved<Option<Argument<'p>>> {
        let (Some(input), ArgumentKind::Link { signal, .. }) =
            (item.inputs.get(&argument.name), &argument.kind)
        else {
            return Ok(None);
        };
        let link = match &input.source {
            Source::Wire { from, .. } => {
                let (link, found) = self.output(&from.value).map_err(|is_known| {
                    let headline = format!("Unknown source {}", from.value);
                    (!is_known).then(|| self.error(from.span, REFERENCE, headline))
                })?;
                self.check_types(argument, signal, found, from.span, &from.value)?;
                link
            }
            Source::Param(name) => {
                let mut params = self.params.iter();
                let id = params.position(|param| param.name.as_str() == name.value.as_str());
                let Some(id) = id else {
                    // The rules of the graph file report the name.
                    return Err(None);
                };
                let kind = self.params[id].kind();
                self.check_types(argument, signal, kind, name.span, &name.value)?;
                Link::Param(ParamId(id))
            }
        };
        Ok(Some(Argument::Link(link)))
    }

    /// Finds the output that a wire reads. The error is whether the reference
    /// has or hides an error of its own.
    fn output(&self, reference: &WireReference) -> Result<(Link, catalog::ValueType), bool> {
        let WireReference::Output { block, output } = reference else {
            // An inport has an error in a hardware patch, and the rules of the
            // graph file report a name that is none.
            return Err(true);
        };
        // The rules of the graph file report a block that does not exist, and
        // the outputs of an unknown module are not known.
        let (id, module) = *self.blocks.get(block.as_str()).ok_or(true)?;
        let mut outputs = module.outputs.iter();
        let index = outputs.position(|o| *output == o.name.as_str());
        let index = index.ok_or(false)?;
        let link = Link::Output {
            block: id,
            output: index,
        };
        Ok((link, module.outputs[index].signal.value_type()))
    }

    fn check_types(
        &self,
        argument: &catalog::Argument,
        expected: &Signal,
        found: impl std::fmt::Display,
        span: Option<Span>,
        source: &dyn std::fmt::Display,
    ) -> Resolved<()> {
        let expected = expected.value_type().to_string();
        let found = found.to_string();
        if expected == found {
            return Ok(());
        }
        let name = &argument.name;
        let headline = format!("Expected {expected} for {name}, found {found} of {source}");
        Err(Some(self.error(span, TYPE, headline)))
    }
}

/// Result of resolving an item. The error is `None` when the item depends on
/// one that has an error of its own.
type Resolved<T> = Result<T, Option<Diagnostic>>;
