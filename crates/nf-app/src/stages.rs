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

//! Stages of the netlist with their blocks, as the commands see them.

use std::collections::BTreeSet;

use nf_core::model::Name;

use crate::command::Command;
use crate::edit;
use crate::error::Error;
use crate::revision::Revisions;
use crate::snapshot::Snapshot;

/// Stage of the netlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage<'a> {
    pub name: &'a Name,
    /// Blocks of the top graph, in its order. A block that two stages name, which is an
    /// error, is in both.
    pub blocks: Vec<&'a Name>,
}

impl Snapshot {
    /// Returns the stages in the order of loading, at least one: without a `stage` node,
    /// the one with the name of the project.
    pub fn stages(&self) -> Vec<Stage<'_>> {
        let project = self.project().project().content();
        let nodes = project.output.stages.as_slice();
        let blocks = &self.project().top().content().blocks;
        let blocks: Vec<&Name> = blocks.iter().map(|block| &block.name.value).collect();
        if nodes.is_empty() {
            let name = &project.name.value;
            return vec![Stage { name, blocks }];
        }
        let includes = nodes.iter().map(|stage| {
            let include = stage.include.iter().flat_map(|include| &include.blocks);
            include.map(|block| &block.value).collect()
        });
        let includes: Vec<BTreeSet<&Name>> = includes.collect();
        let stages = nodes.iter().enumerate().map(|(index, stage)| {
            let is_own = |block: &&Name| {
                let is_free = || !includes.iter().any(|include| include.contains(block));
                includes[index].contains(block) || index == 0 && is_free()
            };
            Stage {
                name: &stage.name.value,
                blocks: blocks.iter().copied().filter(is_own).collect(),
            }
        });
        stages.collect()
    }

    /// Returns the revisions of the files that tell the stages: the project file and the
    /// top graph.
    pub fn stage_revisions(&self) -> Revisions {
        let project = self.project();
        let paths = [project.project().path(), project.top().path()];
        let revision = |path: &str| Some((path.to_owned(), self.revision(path)?));
        paths.into_iter().filter_map(revision).collect()
    }

    /// Returns the reason why one of the commands is refused, under the limits of
    /// [`preview`](Self::preview).
    pub fn refusal(&self, commands: &[Command]) -> Option<Error> {
        edit::refusal(self.project(), commands)
    }
}
