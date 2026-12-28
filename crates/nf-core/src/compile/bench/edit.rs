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

//! Changes of the graphs of a test bench: names, blocks, wires and outports.

use std::collections::{BTreeMap, BTreeSet};

use nf_kdl::Span;

use super::{INPUT_OUTPUT, SCHEDULE};
use crate::catalog::{Direction, Modules};
use crate::model::{
    Argument, ArgumentValue, At, Block, BlockKind, Graph, GraphReference, Input, Items, Key,
    LoadedProject, MAX_NAME_BYTES, Name, Orientation, Outport, Place, Point, Side, Source,
    WireReference,
};

/// Names of blocks in use.
pub(super) struct Names(BTreeSet<String>);

impl Names {
    pub(super) fn new(names: impl IntoIterator<Item = String>) -> Self {
        Self(names.into_iter().collect())
    }

    /// Makes the name of a removed block free.
    pub(super) fn remove(&mut self, name: &str) {
        self.0.remove(name);
    }

    /// Returns a name that no block has: `base`, else with a number.
    pub(super) fn add(&mut self, base: &str) -> Name {
        let name = unique(base, &self.0);
        self.0.insert(name.clone());
        Name::new(&name).expect("name with a number is a name")
    }
}

/// Returns `base`, or a name with a number that is not in `taken`. The name has
/// at most the bytes of a name.
pub(super) fn unique(base: &str, taken: &BTreeSet<String>) -> String {
    let numbers = (2_usize..).map(|number| format!("_{number}"));
    let mut names = std::iter::once(String::new()).chain(numbers).map(|end| {
        let length = base.len().min(MAX_NAME_BYTES - end.len());
        format!("{}{end}", &base[..length])
    });
    let free = names.find(|name| !taken.contains(name));
    free.expect("numbers do not end")
}

/// Returns whether a block of the top graph is the source of a schedule.
pub(super) fn drives(block: &Block, schedule: &str, modules: &Modules) -> bool {
    let BlockKind::Module(module) = &block.kind else {
        return false;
    };
    let arguments = modules.get(&module.value).into_iter();
    let mut arguments = arguments.flat_map(|module| &module.arguments);
    arguments.any(|argument| {
        let is_source = argument.kind.direction() == Some(Direction::Out);
        let given = block.arguments.get(&argument.name);
        let given = given.map(|given| &given.value.value);
        is_source && matches!(given, Some(ArgumentValue::Text(text)) if text == schedule)
    })
}

/// Replaces blocks in the lists of the stages, and removes a stage that has none
/// left.
pub(super) fn replace_in_stages(project: &mut LoadedProject, replaced: &BTreeMap<&str, Vec<Name>>) {
    let stages = &mut project.project.content_mut().output.stages;
    for stage in stages.iter_mut() {
        let Some(include) = &mut stage.include else {
            continue;
        };
        let blocks = std::mem::take(&mut include.blocks);
        for block in blocks {
            let Some(names) = replaced.get(block.value.as_str()) else {
                include.blocks.push(block);
                continue;
            };
            include.blocks.extend(names.iter().map(|name| At {
                value: name.clone(),
                span: block.span,
            }));
        }
    }
    stages.retain(|stage| {
        let include = stage.include.as_ref();
        include.is_none_or(|include| !include.blocks.is_empty())
    });
}

/// Puts an added block into the stage with an index. The first stage has the blocks
/// that no other one lists.
pub(super) fn include(project: &mut LoadedProject, stage: usize, block: Name, span: Option<Span>) {
    let stages = &mut project.project.content_mut().output.stages;
    let stage = stages.iter_mut().nth(stage);
    if let Some(include) = stage.and_then(|stage| stage.include.as_mut()) {
        include.blocks.push(At { value: block, span });
    }
}

/// Returns the wire that reads a `sim_in_f` or `sim_in_b`.
pub(super) fn output_of(block: Name) -> WireReference {
    let output = Name::new(INPUT_OUTPUT).expect("output has a name");
    WireReference::Output { block, output }
}

/// Returns the sources of the wires of a graph.
pub(super) fn wires(graph: &mut Graph) -> impl Iterator<Item = &mut WireReference> {
    let blocks = graph.blocks.iter_mut();
    let inputs = blocks.flat_map(|block| block.inputs.iter_mut());
    inputs.filter_map(|input| match &mut input.source {
        Source::Wire { from, .. } => Some(&mut from.value),
        Source::Param(_) => None,
    })
}

/// Returns a block of a module of the simulation with the place of an item.
pub(super) fn block(
    name: &Name,
    module: &str,
    span: Option<Span>,
    arguments: Vec<(&str, ArgumentValue)>,
    input: Option<(&str, WireReference)>,
) -> Block {
    let name_at = |text: &str| At {
        value: Name::new(text).expect("description has names"),
        span,
    };
    let place = Place { value: (), span };
    let arguments = arguments.into_iter().map(|(name, value)| Argument {
        name: Key::new(name).expect("description has names"),
        value: At { value, span },
    });
    let input = input.map(|(input, from)| Input {
        node: place,
        name: name_at(input),
        source: Source::Wire {
            from: At { value: from, span },
            side: Side::INPUT,
            via: Vec::new(),
        },
    });
    let unique = "names of a module differ";
    Block {
        node: place,
        name: At {
            value: name.clone(),
            span,
        },
        kind: BlockKind::Module(name_at(module)),
        arguments: Items::new(arguments.collect()).expect(unique),
        shown: Vec::new(),
        inputs: Items::new(input.into_iter().collect()).expect(unique),
        moved_outputs: Items::default(),
        position: Point { x: 0, y: 0 },
        orientation: Orientation::default(),
        size: None,
        doc: None,
    }
}

/// Adds a block with a new name at its place in the order.
pub(super) fn add(graph: &mut Graph, block: Block) {
    let mut blocks = std::mem::take(&mut graph.blocks).into_vec();
    let place = blocks.partition_point(|other| other.name.value < block.name.value);
    blocks.insert(place, block);
    graph.blocks = Items::new(blocks).expect("name of block is new");
}

/// Sets the schedule of an added block.
pub(super) fn set_schedule(graph: &mut Graph, block: &str, schedule: &Name) {
    let block = graph.blocks.get_mut(block);
    if let Some(argument) = block.and_then(|block| block.arguments.get_mut(SCHEDULE)) {
        argument.value.value = ArgumentValue::Text(schedule.to_string());
    }
}

/// Returns the graphs of a project and of its libraries.
pub(super) fn graphs_mut(project: &mut LoadedProject) -> impl Iterator<Item = &mut Graph> {
    let libraries = project.libraries.iter_mut();
    let of_libraries = libraries.flat_map(|library| library.graphs.values_mut());
    let graphs = std::iter::once(&mut project.top).chain(project.graphs.values_mut());
    graphs.chain(of_libraries).map(|file| file.content_mut())
}

pub(super) fn graph_mut<'p>(
    project: &'p mut LoadedProject,
    reference: &GraphReference,
) -> Option<&'p mut Graph> {
    let file = match reference {
        GraphReference::Own(name) => project.graphs.get_mut(name)?,
        GraphReference::Library { library, graph } => {
            let library = project.libraries.get_mut(library)?;
            library.graphs.get_mut(graph)?
        }
    };
    Some(file.content_mut())
}

/// Returns the outport of a graph that a wire drives. Adds one if there is none.
pub(super) fn outport(graph: &mut Graph, wire: &WireReference) -> Name {
    if let Some(port) = graph.outports.iter().find(|port| port.from.value == *wire) {
        return port.name.value.clone();
    }
    let span = match wire {
        WireReference::Output { block, .. } => graph.blocks.get(block).and_then(|b| b.name.span),
        WireReference::Inport(_) => None,
    };
    let ports = graph.outports.iter();
    let taken = ports.map(|port| port.name.value.to_string()).collect();
    let base = wire.to_string().replace('.', "_");
    let name = Name::new(&unique(&base, &taken)).expect("name with a number is a name");
    let mut ports = std::mem::take(&mut graph.outports).into_vec();
    ports.push(Outport {
        node: Place { value: (), span },
        name: At {
            value: name.clone(),
            span,
        },
        from: At {
            value: wire.clone(),
            span,
        },
        position: Point { x: 0, y: 0 },
        doc: None,
    });
    graph.outports = Items::new(ports).expect("name of outport is new");
    name
}
