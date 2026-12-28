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

//! Structural types of the ports of blocks.

use nf_core::catalog::{ArgumentKind, LinkType};
use nf_core::model::{Block, Graph, Source, WireReference};

use crate::contents::{Content, Contents};
use crate::snapshot::Snapshot;

/// Graphs to follow at most to the module at the end of a wire. A graph that contains
/// itself has no end.
const MAX_DEPTH: usize = 32;

impl Snapshot {
    /// Returns the type of an output of a block of the graph at `path`, or of an outport of
    /// its graph; `None` when no known module gives it.
    pub fn output_type(&self, path: &str, block: &str, output: &str) -> Option<LinkType> {
        let (_, graph) = self.graph(path)?;
        of_output(self, path, graph, block, output, MAX_DEPTH)
    }

    /// Returns the type of an input of a block of the graph at `path`, or of an inport of
    /// its graph, under the same condition.
    pub fn input_type(&self, path: &str, block: &str, input: &str) -> Option<LinkType> {
        let (_, graph) = self.graph(path)?;
        of_input(self, path, graph.blocks.get(block)?, input, MAX_DEPTH)
    }

    /// Returns the type of an inport of the graph at `path`, which a block that reads it
    /// gives. All have the same type in a valid project.
    pub fn inport_type(&self, path: &str, inport: &str) -> Option<LinkType> {
        let (_, graph) = self.graph(path)?;
        of_inport(self, path, graph, inport, MAX_DEPTH)
    }
}

/// Returns the type of what a wire of the graph at `path`, which is `graph`, starts at.
pub(crate) fn of_source(
    contents: &dyn Contents,
    path: &str,
    graph: &Graph,
    source: &WireReference,
) -> Option<LinkType> {
    of_reference(contents, path, graph, source, MAX_DEPTH)
}

fn of_reference(
    contents: &dyn Contents,
    path: &str,
    graph: &Graph,
    source: &WireReference,
    depth: usize,
) -> Option<LinkType> {
    match graph.direct(source) {
        WireReference::Output { block, output } => {
            of_output(contents, path, graph, block, output, depth)
        }
        WireReference::Inport(name) => of_inport(contents, path, graph, name, depth),
    }
}

fn of_output(
    contents: &dyn Contents,
    path: &str,
    graph: &Graph,
    block: &str,
    output: &str,
    depth: usize,
) -> Option<LinkType> {
    let depth = depth.checked_sub(1)?;
    match contents.content(path, graph.blocks.get(block)?)? {
        Content::Module(module, _) => {
            let output = module.outputs.iter().find(|own| own.name == output)?;
            Some(output.signal.link_type())
        }
        Content::Graph(path, graph) => {
            let source = &graph.outports.get(output)?.from.value;
            of_reference(contents, path, graph, source, depth)
        }
    }
}

fn of_input(
    contents: &dyn Contents,
    path: &str,
    block: &Block,
    input: &str,
    depth: usize,
) -> Option<LinkType> {
    let depth = depth.checked_sub(1)?;
    match contents.content(path, block)? {
        Content::Module(module, _) => {
            let argument = module.arguments.iter().find(|own| own.name == input)?;
            match &argument.kind {
                ArgumentKind::Link { signal, .. } => Some(signal.link_type()),
                _ => None,
            }
        }
        Content::Graph(path, graph) => of_inport(contents, path, graph, input, depth),
    }
}

fn of_inport(
    contents: &dyn Contents,
    path: &str,
    graph: &Graph,
    inport: &str,
    depth: usize,
) -> Option<LinkType> {
    let is_read = |source: &Source| match source {
        Source::Wire { from, .. } => {
            matches!(graph.direct(&from.value), WireReference::Inport(name) if name.as_str() == inport)
        }
        Source::Param(_) => false,
    };
    graph.blocks.iter().find_map(|block| {
        let input = block.inputs.iter().find(|own| is_read(&own.source))?;
        of_input(contents, path, block, &input.name.value, depth)
    })
}
