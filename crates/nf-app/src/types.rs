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
use nf_core::model::{BlockKind, Source, WireReference};

use crate::snapshot::Snapshot;

/// Graphs to follow at most to the module at the end of a wire. A graph that contains
/// itself has no end.
const MAX_DEPTH: usize = 32;

impl Snapshot {
    /// Returns the type of an output of a block of the graph at `path`, or of an outport of
    /// its graph; `None` when no known module gives it.
    pub fn output_type(&self, path: &str, block: &str, output: &str) -> Option<LinkType> {
        self.type_of_output(path, block, output, MAX_DEPTH)
    }

    /// Returns the type of an input of a block of the graph at `path`, or of an inport of
    /// its graph, under the same condition.
    pub fn input_type(&self, path: &str, block: &str, input: &str) -> Option<LinkType> {
        self.type_of_input(path, block, input, MAX_DEPTH)
    }

    /// Returns the type of an inport of the graph at `path`, which a block that reads it
    /// gives. All have the same type in a valid project.
    pub fn inport_type(&self, path: &str, inport: &str) -> Option<LinkType> {
        self.type_of_inport(path, inport, MAX_DEPTH)
    }

    fn type_of_output(
        &self,
        path: &str,
        block: &str,
        output: &str,
        depth: usize,
    ) -> Option<LinkType> {
        let depth = depth.checked_sub(1)?;
        let (_, graph) = self.graph(path)?;
        match &graph.blocks.get(block)?.kind {
            BlockKind::Module(module) => {
                let module = self.project().catalog().modules.get(&module.value)?;
                let output = module.outputs.iter().find(|own| own.name == output)?;
                Some(output.signal.link_type())
            }
            BlockKind::Graph { .. } => {
                let path = self.target(path, block)?;
                let (_, graph) = self.graph(path)?;
                match &graph.outports.get(output)?.from.value {
                    WireReference::Output { block, output } => {
                        self.type_of_output(path, block, output, depth)
                    }
                    WireReference::Inport(name) => self.type_of_inport(path, name, depth),
                }
            }
        }
    }

    fn type_of_input(
        &self,
        path: &str,
        block: &str,
        input: &str,
        depth: usize,
    ) -> Option<LinkType> {
        let depth = depth.checked_sub(1)?;
        let (_, graph) = self.graph(path)?;
        match &graph.blocks.get(block)?.kind {
            BlockKind::Module(module) => {
                let module = self.project().catalog().modules.get(&module.value)?;
                let argument = module.arguments.iter().find(|own| own.name == input)?;
                match &argument.kind {
                    ArgumentKind::Link { signal, .. } => Some(signal.link_type()),
                    _ => None,
                }
            }
            BlockKind::Graph { .. } => self.type_of_inport(self.target(path, block)?, input, depth),
        }
    }

    fn type_of_inport(&self, path: &str, inport: &str, depth: usize) -> Option<LinkType> {
        let (_, graph) = self.graph(path)?;
        let is_read = |source: &Source| match source {
            Source::Wire { from, .. } => {
                matches!(&from.value, WireReference::Inport(name) if name.as_str() == inport)
            }
            Source::Param(_) => false,
        };
        graph.blocks.iter().find_map(|block| {
            let input = block.inputs.iter().find(|own| is_read(&own.source))?;
            self.type_of_input(path, &block.name.value, &input.name.value, depth)
        })
    }
}
