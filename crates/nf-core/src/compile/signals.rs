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

//! Values on the device behind the wires of a project.
//!
//! The compiler adds no block between a source and its reader: a delay and a
//! rate transition are annotations of the `mod` line. So the value of a wire is
//! an output or a param of the netlist, whatever ports and labels it passes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::Resolution;
use super::design::Link;
use super::flatten::{End, Flat, InstanceId};
use super::resolve::{MemberKind, Unit};
use crate::catalog::LinkType;
use crate::model::{HierarchicalName, LoadedProject, Name, Tag, WireReference};

/// Value that the device has a name for. `Display` writes it as an argument of
/// a `mod` line: `<block>.<output>` or `@<param>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    /// Output of a block of a module.
    Output {
        block: HierarchicalName,
        output: String,
        link_type: LinkType,
    },
    /// Param of the project, under the name of its `var` line.
    Param(HierarchicalName),
}

impl fmt::Display for Signal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Output { block, output, .. } => write!(f, "{block}.{output}"),
            Self::Param(name) => write!(f, "@{name}"),
        }
    }
}

/// Signals by the start of the wire in one instance of a graph.
type Starts = BTreeMap<WireReference, Signal>;

/// Signal of each start of a wire, in every instance of every graph.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Signals {
    top: Starts,
    instances: BTreeMap<HierarchicalName, Starts>,
}

impl Signals {
    /// Returns the signal of the wires that start at `start` in the graph of
    /// `instance`, `None` for the top graph. A start that leads to no source, or
    /// that is not known, has none.
    pub fn get(
        &self,
        instance: Option<&HierarchicalName>,
        start: &WireReference,
    ) -> Option<&Signal> {
        self.starts(instance)?.get(start)
    }

    /// Returns the starts that have a signal, sorted; none for an instance that is
    /// not known.
    pub fn iter(
        &self,
        instance: Option<&HierarchicalName>,
    ) -> impl Iterator<Item = (&WireReference, &Signal)> + use<'_> {
        self.starts(instance).into_iter().flatten()
    }

    fn starts(&self, instance: Option<&HierarchicalName>) -> Option<&Starts> {
        match instance {
            None => Some(&self.top),
            Some(name) => self.instances.get(name),
        }
    }
}

/// Finds the signals of a project, which may have errors. The outputs that no
/// wire reads are there as well.
pub fn signals(project: &LoadedProject) -> Signals {
    let resolution = Resolution::read(project, &mut Vec::new());
    let flat = resolution.flat(project, &mut Vec::new());
    let sources = Sources::new(&flat);
    let mut signals = Signals::default();
    for (id, graph, name) in flat.named_instances() {
        let starts = starts(&resolution, &resolution.units[graph.0]).into_iter();
        let starts = starts.filter_map(|start| {
            let signal = sources.signal(id, &start)?;
            Some((start, signal))
        });
        let starts = starts.collect();
        match name {
            None => signals.top = starts,
            Some(name) => drop(signals.instances.insert(name.clone(), starts)),
        }
    }
    signals
}

/// Returns the places where a wire of a graph can start: its inports, the outputs
/// of its blocks and the tags of its labels.
fn starts(resolution: &Resolution<'_>, unit: &Unit<'_>) -> Vec<WireReference> {
    let content = unit.source.content();
    let inports = content.inports.iter();
    let inports = inports.map(|port| WireReference::Inport(port.name.value.clone()));
    let mut starts: Vec<_> = inports.collect();
    for member in &unit.members {
        let outputs: Vec<Name> = match &member.kind {
            MemberKind::Module { module, .. } => {
                let outputs = module.outputs.iter();
                outputs.filter_map(|o| Name::new(&o.name)).collect()
            }
            MemberKind::Instance(connections) => {
                let graph = resolution.graphs.source(connections.graph).content();
                let outports = graph.outports.iter();
                outports.map(|port| port.name.value.clone()).collect()
            }
            MemberKind::Unknown => continue,
        };
        starts.extend(outputs.into_iter().map(|output| WireReference::Output {
            block: member.item.name.value.clone(),
            output,
        }));
    }
    for label in &content.labels {
        let tag = |tag: &Tag| WireReference::Output {
            block: label.name.value.clone(),
            output: tag.name.value.clone(),
        };
        starts.extend(label.tags.iter().map(tag));
    }
    starts
}

/// Flat netlist with what feeds the inports of its instances.
pub(super) struct Sources<'f, 'a, 'p> {
    flat: &'f Flat<'a, 'p>,
    /// By instance and index of the inport. An open inport is not there.
    inports: BTreeMap<(InstanceId, usize), End<'p>>,
}

impl<'f, 'a, 'p> Sources<'f, 'a, 'p> {
    pub(super) fn new(flat: &'f Flat<'a, 'p>) -> Self {
        let inports = flat.wires.iter().filter_map(|wire| match wire.reader {
            End::Inport {
                instance, index, ..
            } => Some(((instance, index), wire.source)),
            _ => None,
        });
        Self {
            flat,
            inports: inports.collect(),
        }
    }

    fn signal(&self, instance: InstanceId, start: &WireReference) -> Option<Signal> {
        let end = self.flat.source_end(instance, start, |_, _| {})?;
        Some(match self.link(end)? {
            Link::Output { block, output } => {
                let block = self.flat.draft.block(block);
                let output = &block.module.outputs[output];
                Signal::Output {
                    block: block.name.clone(),
                    output: output.name.clone(),
                    link_type: output.signal.link_type(),
                }
            }
            Link::Param(id) => Signal::Param(self.flat.draft.param(id).name.clone()),
        })
    }

    /// Returns the output or the param that feeds an end through any inports; `None` when
    /// a wire on the way is missing.
    pub(super) fn link(&self, mut end: End<'p>) -> Option<Link> {
        // Only a wire without a driver returns to an inport.
        let mut seen = BTreeSet::new();
        loop {
            match end {
                End::Output { block, output } => return Some(Link::Output { block, output }),
                End::Param { id, .. } => return Some(Link::Param(id)),
                End::Inport {
                    instance, index, ..
                } => {
                    let inport = (instance, index);
                    end = *self.inports.get(&inport).filter(|_| seen.insert(inport))?;
                }
                // No wire starts at an argument.
                End::Argument { .. } => return None,
            }
        }
    }
}
