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

//! Blocks that have another name and are the same otherwise.

use std::collections::{BTreeMap, BTreeSet};

use super::graph::definition;
use super::{Edit, by_name};
use crate::model::{Block, Graph, Named, Source, WireReference};

/// Blocks of the old version with their new names.
#[derive(Debug, Default)]
pub(super) struct Renames<'a> {
    /// Old and new name. No name is in two pairs.
    pairs: BTreeSet<(&'a str, &'a str)>,
}

impl<'a> Renames<'a> {
    /// Returns whether two versions of a wire start at the same output.
    pub(super) fn is_same_wire(&self, old: &'a WireReference, new: &'a WireReference) -> bool {
        match (old, new) {
            (
                WireReference::Output { block: a, output },
                WireReference::Output {
                    block: b,
                    output: other,
                },
            ) => output == other && (a == b || self.pairs.contains(&(a.as_str(), b.as_str()))),
            _ => old == new,
        }
    }

    /// Returns whether two versions of an input read the same. The way of the
    /// wire does not count.
    pub(super) fn is_same_source(&self, old: &'a Source, new: &'a Source) -> bool {
        match (old, new) {
            (Source::Wire { from: old, .. }, Source::Wire { from: new, .. }) => {
                self.is_same_wire(&old.value, &new.value)
            }
            (Source::Param(old), Source::Param(new)) => old == new,
            _ => false,
        }
    }

    /// Returns the versions of every block, sorted by the new name, for a
    /// removed block by its old one.
    pub(super) fn blocks(&self, [old, new]: [&'a [Block]; 2]) -> Vec<(&'a str, Edit<&'a Block>)> {
        let names: BTreeMap<&str, &str> = self.pairs.iter().copied().collect();
        let is_kept = |block: &&Block| !names.contains_key(block.name());
        let previous: BTreeMap<&str, &Block> = old
            .iter()
            .filter_map(|block| Some((*names.get(block.name())?, block)))
            .collect();
        let mut blocks = by_name(old.iter().filter(is_kept), new);
        for (name, versions) in &mut blocks {
            if let (Edit::Added(new), Some(old)) = (*versions, previous.get(name)) {
                *versions = Edit::Changed { old, new };
            }
        }
        blocks
    }

    /// Returns whether every input of the block `new` reads the same as that
    /// of `old`.
    fn has_same_inputs(&self, old: &'a Block, new: &'a Block) -> bool {
        let inputs = by_name(&old.inputs, &new.inputs);
        inputs.into_iter().all(|(_, versions)| match versions {
            Edit::Changed { old, new } => self.is_same_source(&old.source, &new.source),
            _ => false,
        })
    }

    /// Removes the pairs whose inputs read different blocks, by the pairs that
    /// are left, until none is.
    fn retain_consistent(&mut self, old: &'a Graph, new: &'a Graph) {
        loop {
            let count = self.pairs.len();
            let mut kept = self.pairs.clone();
            kept.retain(|(a, b)| match (old.blocks.get(a), new.blocks.get(b)) {
                (Some(a), Some(b)) => self.has_same_inputs(a, b),
                _ => false,
            });
            self.pairs = kept;
            if self.pairs.len() == count {
                return;
            }
        }
    }
}

/// Finds the blocks of `old` that `new` has under another name.
///
/// A pair of a removed and an added block fits when module or graph,
/// arguments and bindings are equal, when their inputs read the same sources,
/// apart from the names of blocks that fit as well, and when every input and
/// outport of both versions that reads one of the two reads the other as
/// well. A block with several fitting partners has none, and neither has a
/// block that reads such a block.
pub(super) fn find<'a>(old: &'a Graph, new: &'a Graph) -> Renames<'a> {
    let only_in = |blocks: &'a Graph, other: &Graph| -> Vec<&'a Block> {
        let blocks = blocks.blocks.iter();
        blocks
            .filter(|block| other.blocks.get(block.name()).is_none())
            .collect()
    };
    let (removed, added) = (only_in(old, new), only_in(new, old));
    let readers = Readers::new(old, new);
    let mut fitting = Renames::default();
    for a in removed {
        for b in &added {
            if definition(a, b).is_empty()
                && has_same_input_names(a, b)
                && readers.agree(a.name(), b.name())
            {
                fitting.pairs.insert((a.name(), b.name()));
            }
        }
    }
    fitting.retain_consistent(old, new);

    let mut counts: [BTreeMap<&str, usize>; 2] = Default::default();
    for (a, b) in &fitting.pairs {
        *counts[0].entry(a).or_default() += 1;
        *counts[1].entry(b).or_default() += 1;
    }
    let is_only = |(a, b): &(&str, &str)| counts[0][a] == 1 && counts[1][b] == 1;
    fitting.pairs.retain(is_only);
    // A block that reads an ambiguous one is not certain either.
    fitting.retain_consistent(old, new);
    fitting
}

fn has_same_input_names(a: &Block, b: &Block) -> bool {
    let inputs = by_name(&a.inputs, &b.inputs);
    let mut inputs = inputs.into_iter();
    inputs.all(|(_, versions)| matches!(versions, Edit::Changed { .. }))
}

/// Inputs and outports that both versions have, with the output that each
/// version reads; `None` for a param or an inport.
struct Readers<'a> {
    outputs: Vec<[Option<(&'a str, &'a str)>; 2]>,
}

impl<'a> Readers<'a> {
    fn new(old: &'a Graph, new: &'a Graph) -> Self {
        let mut outputs = Vec::new();
        for (_, versions) in by_name(&old.outports, &new.outports) {
            if let Edit::Changed { old, new } = versions {
                outputs.push([output(&old.from.value), output(&new.from.value)]);
            }
        }
        for (_, versions) in by_name(&old.blocks, &new.blocks) {
            let Edit::Changed { old, new } = versions else {
                continue;
            };
            for (_, versions) in by_name(&old.inputs, &new.inputs) {
                if let Edit::Changed { old, new } = versions {
                    outputs.push([read(&old.source), read(&new.source)]);
                }
            }
        }
        Self { outputs }
    }

    /// Returns whether each reader of the old block `a` reads the same output
    /// of the new block `b`, and the reverse.
    fn agree(&self, a: &str, b: &str) -> bool {
        self.outputs.iter().all(|[old, new]| {
            let old = old.and_then(|(block, output)| (block == a).then_some(output));
            let new = new.and_then(|(block, output)| (block == b).then_some(output));
            old == new
        })
    }
}

fn read(source: &Source) -> Option<(&str, &str)> {
    match source {
        Source::Wire { from, .. } => output(&from.value),
        Source::Param(_) => None,
    }
}

fn output(wire: &WireReference) -> Option<(&str, &str)> {
    match wire {
        WireReference::Inport(_) => None,
        WireReference::Output { block, output } => Some((block, output)),
    }
}
