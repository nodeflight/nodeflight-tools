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

//! Modules that the catalog of the simulation lacks. The blocks that are left
//! out may have them, and still take part in the execution order.

use std::collections::BTreeMap;

use super::Builder;
use crate::catalog::{
    self, ArgumentKind, Bounds, LinkType, Measure, Module, Numeric, Presence, Quantity,
    SchedulePort, Signal, ValueType,
};
use crate::compile::scenario::ScheduleFrequency;
use crate::model::{ArgumentValue, Block, BlockKind, Graph, Name, Named, Source, WireReference};

impl Builder<'_, '_> {
    /// Describes the modules that the catalog lacks by their blocks: the
    /// arguments and outputs that these use. The order of the blocks needs no
    /// more.
    pub(super) fn unknown_modules(&self) -> Vec<Module> {
        let modules = &self.loaded.project().catalog().modules;
        let mut found: BTreeMap<&str, Module> = BTreeMap::new();
        for id in self.reached(true) {
            let source = self.graphs.source(id);
            let graph = source.content();
            let types = Types { graph, modules };
            for block in &graph.blocks {
                let BlockKind::Module(name) = &block.kind else {
                    continue;
                };
                if modules.get(&name.value).is_some() {
                    continue;
                }
                let location = source.file().location(name.span);
                let module = found.entry(name.value.as_str()).or_insert_with(|| Module {
                    name: name.value.to_string(),
                    doc: String::new(),
                    class: None,
                    warning: None,
                    symbols: None,
                    arguments: Vec::new(),
                    outputs: Vec::new(),
                    location: location.clone(),
                });
                let mut argument = |name: &str, kind| {
                    if !module.arguments.iter().any(|other| other.name == name) {
                        module.arguments.push(catalog::Argument {
                            name: name.to_owned(),
                            doc: String::new(),
                            kind,
                            location: location.clone(),
                        });
                    }
                };
                for given in &block.arguments {
                    if let ArgumentValue::Text(text) = &given.value.value
                        && graph.schedules.get(text).is_some()
                    {
                        let is_source = id == self.test && self.is_only_source(block, text);
                        let port = if is_source {
                            SchedulePort::Out { rate: None }
                        } else {
                            SchedulePort::In { any_stage: false }
                        };
                        let optional = true;
                        argument(
                            given.name.as_str(),
                            ArgumentKind::Schedule { port, optional },
                        );
                    }
                }
                for input in &block.inputs {
                    let signal = signal(types.of_source(&input.source));
                    let kind = ArgumentKind::Link {
                        signal,
                        downsample: false,
                        presence: Presence::Optional,
                    };
                    argument(input.name(), kind);
                }
                for (output, link_type) in types.outputs(block.name()) {
                    if !module.outputs.iter().any(|other| other.name == **output) {
                        module.outputs.push(catalog::Output {
                            name: output.to_string(),
                            doc: String::new(),
                            signal: signal(link_type),
                            location: location.clone(),
                        });
                    }
                }
            }
        }
        // The blocks do not tell the order of the arguments, so it is that of the
        // names, whichever blocks there are.
        for module in found.values_mut() {
            module.arguments.sort_by(|a, b| a.name.cmp(&b.name));
        }
        found.into_values().collect()
    }

    /// Returns whether a block of an unknown module is the only one that can be
    /// the source of a schedule: the scenario drives the schedule, no other block
    /// that is left out names it, and the block reads nothing.
    fn is_only_source(&self, block: &Block, schedule: &str) -> bool {
        let mut resolved = self.resolved.schedules.iter();
        let is_free = resolved.any(|resolved| {
            resolved.name == schedule
                && matches!(resolved.frequency, ScheduleFrequency::Scenario(_))
        });
        let names = |block: &Block| {
            let mut arguments = block.arguments.iter();
            arguments.any(
                |given| matches!(&given.value.value, ArgumentValue::Text(text) if text == schedule),
            )
        };
        let mut others = self.resolved.cut.iter();
        let has_other = others
            .any(|other| other.name() != block.name() && other.inputs.is_empty() && names(other));
        is_free && block.inputs.is_empty() && !has_other
    }
}

/// Type of a wire that no known module tells.
const DEFAULT: LinkType = LinkType::Value(ValueType::Float);

/// Types of the wires of a graph with blocks of unknown modules, as far as the
/// known module at the other end tells them.
struct Types<'a> {
    graph: &'a Graph,
    modules: &'a catalog::Modules,
}

impl<'a> Types<'a> {
    fn module(&self, block: &str) -> Option<&'a Module> {
        match &self.graph.blocks.get(block)?.kind {
            BlockKind::Module(name) => self.modules.get(&name.value),
            BlockKind::Graph { .. } => None,
        }
    }

    fn of_source(&self, source: &Source) -> LinkType {
        let found = match source.wire().map(|from| self.graph.direct(&from.value)) {
            Some(WireReference::Output { block, output }) => {
                self.module(block).and_then(|module| {
                    let mut outputs = module.outputs.iter();
                    outputs.find(|other| **output == *other.name)
                })
            }
            Some(WireReference::Inport(_)) | None => None,
        };
        found.map_or(DEFAULT, |output| output.signal.link_type())
    }

    /// Returns the outputs of a block that the graph reads, with a type each.
    fn outputs(&self, block: &str) -> BTreeMap<&'a Name, LinkType> {
        let of_block = |wire: &'a WireReference| match wire {
            WireReference::Output {
                block: other,
                output,
            } if **other == *block => Some(output),
            _ => None,
        };
        let mut found = BTreeMap::new();
        for from in self
            .graph
            .outports
            .iter()
            .filter_map(|port| port.from.as_ref())
        {
            if let Some(output) = of_block(self.graph.direct(&from.value)) {
                found.insert(output, DEFAULT);
            }
        }
        for reader in &self.graph.blocks {
            for input in &reader.inputs {
                let Some(from) = input.source.wire() else {
                    continue;
                };
                let Some(output) = of_block(self.graph.direct(&from.value)) else {
                    continue;
                };
                let module = self.module(reader.name());
                let argument = module.and_then(|module| module.input(input.name()));
                let known = argument.and_then(|argument| match &argument.kind {
                    ArgumentKind::Link { signal, .. } => Some(signal.link_type()),
                    _ => None,
                });
                let link_type = found.entry(output).or_insert(DEFAULT);
                *link_type = known.unwrap_or(*link_type);
            }
        }
        found
    }
}

/// Returns a signal of a type without quantity and limits.
fn signal(link_type: LinkType) -> Signal {
    let quantity = Quantity::parse("1").expect("1 is a quantity");
    match link_type {
        LinkType::Value(ValueType::Float) => Signal::Float(unlimited(Measure::Quantity(quantity))),
        LinkType::Floats(size) => Signal::Floats {
            size,
            quantity: Measure::Quantity(quantity),
        },
        LinkType::Value(ValueType::Int) => Signal::Int(unlimited(quantity)),
        LinkType::Value(ValueType::Bool) => Signal::Bool,
        LinkType::Arming => Signal::Arming,
        LinkType::Heartbeat => Signal::Heartbeat,
    }
}

fn unlimited<T, Q>(quantity: Q) -> Numeric<T, Q> {
    let range = Bounds {
        min: None,
        max: None,
    };
    Numeric { quantity, range }
}
