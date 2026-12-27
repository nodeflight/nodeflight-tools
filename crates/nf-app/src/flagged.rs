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

//! Blocks whose modules a user has to know about before using them.

use std::collections::{BTreeSet, VecDeque};

use nf_core::catalog::Module;
use nf_core::model::{BlockKind, Name};

use crate::snapshot::Snapshot;

/// Block of a module with a warning or a class.
#[derive(Debug, Clone, PartialEq)]
pub struct FlaggedBlock<'a> {
    /// Project path of the graph file that has the block.
    pub graph: &'a str,
    /// Has the class and the warning, of which at least one is given.
    pub module: &'a Module,
    /// Names of the instances from the graph down, then the name of the block.
    pub path: Vec<&'a Name>,
}

impl Snapshot {
    /// Returns the blocks of the graph at `path` whose modules have a warning or a
    /// class, with those of the graphs that it instantiates at any depth. The list is
    /// empty for a path that is no graph.
    ///
    /// A block of a graph file is there once, however many instances the file has, at the
    /// shortest path to it. The list therefore ends for a graph that contains itself,
    /// and its length is limited by the blocks in the files. It is sorted by the number of
    /// instances around the block, then by the order of the files.
    pub fn flagged_blocks(&self, path: &str) -> Vec<FlaggedBlock<'_>> {
        let modules = &self.project().catalog().modules;
        let mut found = Vec::new();
        let mut seen = BTreeSet::new();
        let mut open = VecDeque::new();
        if let Some((file, _)) = self.graph(path) {
            seen.insert(file.path);
            open.push_back((file.path, Vec::new()));
        }
        while let Some((path, above)) = open.pop_front() {
            let blocks = self.graph(path).into_iter();
            for block in blocks.flat_map(|(_, graph)| &graph.blocks) {
                let own = || {
                    let mut names = above.clone();
                    names.push(&block.name.value);
                    names
                };
                match &block.kind {
                    BlockKind::Module(name) => {
                        let module = modules.get(&name.value);
                        let is_flagged = |m: &&Module| m.class.is_some() || m.warning.is_some();
                        found.extend(module.filter(is_flagged).map(|module| FlaggedBlock {
                            graph: path,
                            module,
                            path: own(),
                        }));
                    }
                    BlockKind::Graph { .. } => {
                        if let Some(target) = self.target(path, &block.name.value)
                            && seen.insert(target)
                        {
                            open.push_back((target, own()));
                        }
                    }
                }
            }
        }
        found
    }
}
