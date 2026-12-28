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

use std::collections::BTreeSet;

use nf_core::catalog::{ArgumentKind, LinkType};
use nf_core::model::{Block, Graph, Source, WireReference};

use crate::contents::{Content, Contents};
use crate::snapshot::Snapshot;

impl Snapshot {
    /// Returns the type of an output of a block of the graph at `path`, or of an outport of
    /// its graph; `None` when no known module gives it.
    pub fn output_type(&self, path: &str, block: &str, output: &str) -> Option<LinkType> {
        let (_, graph) = self.graph(path)?;
        Search::new(self).of_output(path, graph, block, output)
    }

    /// Returns the type of an input of a block of the graph at `path`, or of an inport of
    /// its graph, under the same condition.
    pub fn input_type(&self, path: &str, block: &str, input: &str) -> Option<LinkType> {
        let (_, graph) = self.graph(path)?;
        Search::new(self).of_input(path, graph.blocks.get(block)?, input)
    }

    /// Returns the type of an inport of the graph at `path`, which a block that reads it
    /// gives. All have the same type in a valid project.
    pub fn inport_type(&self, path: &str, inport: &str) -> Option<LinkType> {
        let (_, graph) = self.graph(path)?;
        Search::new(self).of_inport(path, graph, inport)
    }
}

/// Returns the type of what a wire of the graph at `path`, which is `graph`, starts at.
pub(crate) fn of_source(
    contents: &dyn Contents,
    path: &str,
    graph: &Graph,
    source: &WireReference,
) -> Option<LinkType> {
    Search::new(contents).of_reference(path, graph, source)
}

/// Search for the module at the end of a wire.
struct Search<'c> {
    contents: &'c dyn Contents,
    /// Path of the graph of each inport and output that the search has reached. None of
    /// them gave a type, and a graph that contains itself leads back to them.
    seen: BTreeSet<(String, WireReference)>,
}

impl<'c> Search<'c> {
    fn new(contents: &'c dyn Contents) -> Self {
        Self {
            contents,
            seen: BTreeSet::new(),
        }
    }

    fn of_reference(
        &mut self,
        path: &str,
        graph: &Graph,
        source: &WireReference,
    ) -> Option<LinkType> {
        let source = graph.direct(source);
        if !self.seen.insert((path.to_owned(), source.clone())) {
            return None;
        }
        match source {
            WireReference::Output { block, output } => self.of_output(path, graph, block, output),
            WireReference::Inport(name) => self.of_inport(path, graph, name),
        }
    }

    fn of_output(
        &mut self,
        path: &str,
        graph: &Graph,
        block: &str,
        output: &str,
    ) -> Option<LinkType> {
        match self.contents.content(path, graph.blocks.get(block)?)? {
            Content::Module(module, _) => {
                let output = module.outputs.iter().find(|own| own.name == output)?;
                Some(output.signal.link_type())
            }
            Content::Graph(path, graph) => {
                let source = &graph.outports.get(output)?.from.value;
                self.of_reference(path, graph, source)
            }
        }
    }

    fn of_input(&mut self, path: &str, block: &Block, input: &str) -> Option<LinkType> {
        match self.contents.content(path, block)? {
            Content::Module(module, _) => {
                let argument = module.arguments.iter().find(|own| own.name == input)?;
                match &argument.kind {
                    ArgumentKind::Link { signal, .. } => Some(signal.link_type()),
                    _ => None,
                }
            }
            Content::Graph(path, graph) => {
                let inport = graph.inports.get(input)?.name.value.clone();
                self.of_reference(path, graph, &WireReference::Inport(inport))
            }
        }
    }

    fn of_inport(&mut self, path: &str, graph: &Graph, inport: &str) -> Option<LinkType> {
        let is_read = |source: &Source| match source {
            Source::Wire { from, .. } => {
                matches!(graph.direct(&from.value), WireReference::Inport(name) if name.as_str() == inport)
            }
            Source::Param(_) => false,
        };
        graph.blocks.iter().find_map(|block| {
            let input = block.inputs.iter().find(|own| is_read(&own.source))?;
            self.of_input(path, block, &input.name.value)
        })
    }
}
