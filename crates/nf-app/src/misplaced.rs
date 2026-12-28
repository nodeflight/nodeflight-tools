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

//! Blocks that only the top graph can have.
//!
//! [`Module::top_roles`](nf_core::catalog::Module::top_roles) has the rule, which the
//! compiler applies to every graph below the top graph. The commands add such a block
//! anywhere. An editor asks here first.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use nf_core::catalog::TopRole;
use nf_core::model::{BlockKind, Graph, GraphReference};

use crate::command::NewBlockKind;
use crate::snapshot::{GraphOwner, Snapshot};

/// Module of a block that the compiler refuses in a graph. `Display` writes what the
/// block is, with the name of the module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misplaced {
    pub module: String,
    /// At least one.
    pub roles: Vec<TopRole>,
    pub place: Place,
}

/// Graph that would have the block of a [`Misplaced`] module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// Graph below the top graph.
    ControlLoop,
    /// File of the top graph that a library lists as well, and that has instances. The
    /// compiler takes it as a control loop there.
    InstantiatedTop,
    /// Graph with this reference, or one of its instances at any depth.
    Within(GraphReference),
}

/// What the rule needs to know about the graphs of a project.
#[derive(Debug)]
pub(crate) struct TopOnly {
    /// Module for the top graph in each graph that has one at any depth, by the path.
    modules: BTreeMap<String, (String, Vec<TopRole>)>,
    has_top_instances: bool,
}

impl Misplaced {
    /// Returns why the graph cannot have the block, for a list that names the module or
    /// the graph already.
    pub fn reason(&self) -> String {
        match self.place {
            Place::ControlLoop => format!("{}, top graph only", self.role()),
            Place::InstantiatedTop => format!("{}, top graph has instances", self.role()),
            Place::Within(_) => format!("contains {} {}, top graph only", self.role(), self.module),
        }
    }

    /// Returns the end of the headline that refuses blocks; `None` when none is misplaced.
    pub fn headline(all: &[Self]) -> Option<String> {
        let is_in_top = all.iter().any(|own| own.place == Place::InstantiatedTop);
        let rule = match is_in_top {
            true => "top graph has instances",
            false => "top graph only",
        };
        let names: BTreeSet<String> = all.iter().map(ToString::to_string).collect();
        let names: Vec<String> = names.into_iter().collect();
        (!names.is_empty()).then(|| format!("{rule}: {}", names.join(", ")))
    }

    fn role(&self) -> String {
        let roles: Vec<String> = self.roles.iter().map(ToString::to_string).collect();
        roles.join(" and ")
    }
}

impl fmt::Display for Misplaced {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.role(), self.module)?;
        match &self.place {
            Place::Within(graph) => write!(f, " in graph {graph}"),
            Place::ControlLoop | Place::InstantiatedTop => Ok(()),
        }
    }
}

impl TopOnly {
    pub(crate) fn of(project: &Snapshot) -> Self {
        let mut modules = BTreeMap::new();
        for file in project.graphs() {
            let blocks = project.graph(file.path).into_iter();
            let mut blocks = blocks.flat_map(|(_, graph)| &graph.blocks);
            let found = blocks.find_map(|block| match &block.kind {
                BlockKind::Module(module) => {
                    let roles = top_roles(project, &module.value)?;
                    Some((module.value.to_string(), roles))
                }
                BlockKind::Graph { .. } => None,
            });
            let Some(found) = found else {
                continue;
            };
            // The own module of a graph comes before those of its instances.
            modules.insert(file.path.to_owned(), found.clone());
            for holder in project.containers(file.path) {
                let entry = modules.entry(holder.to_owned());
                entry.or_insert_with(|| found.clone());
            }
        }
        Self {
            modules,
            has_top_instances: has_top_instances(project),
        }
    }
}

/// Returns the roles of a module for the top graph; `None` for a module that every graph
/// can have, and for an unknown one.
fn top_roles(project: &Snapshot, module: &str) -> Option<Vec<TopRole>> {
    let module = project.project().catalog().modules.get(module)?;
    Some(module.top_roles()).filter(|roles| !roles.is_empty())
}

/// Returns whether the project uses the file of its top graph as a graph of a library too.
/// The compiler leaves out a library graph that no graph of the project leads to.
fn has_top_instances(project: &Snapshot) -> bool {
    let top = project.project().top();
    let holders = project.containers(top.path());
    let is_own = |path: &&str| {
        let owner = project.graph(path).map(|(file, _)| file.owner);
        matches!(owner, Some(GraphOwner::Project { .. }))
    };
    let blocks = top.content().blocks.iter();
    let mut targets =
        blocks.filter_map(|block| project.target(top.path(), block.name.value.as_str()));
    holders.iter().any(is_own) || targets.any(|path| holders.contains(path))
}

impl Snapshot {
    /// Returns why the compiler refuses a block of `kind` in the graph at `path`, or in
    /// the graph that the block instantiates, at any depth. `None` for a block that the
    /// graph can have, and for one of an unknown module or graph.
    pub fn misplaced(&self, path: &str, kind: &NewBlockKind) -> Option<Misplaced> {
        let (module, roles, place) = match kind {
            NewBlockKind::Module(module) => {
                let roles = top_roles(self, module)?;
                let place = if self.project().top().path() != path {
                    Place::ControlLoop
                } else if self.top_only().has_top_instances {
                    Place::InstantiatedTop
                } else {
                    return None;
                };
                (module.to_string(), roles, place)
            }
            NewBlockKind::Graph { reference, .. } => {
                let target = self.part_path(path, kind)?;
                let (module, roles) = self.top_only().modules.get(target)?.clone();
                (module, roles, Place::Within(reference.clone()))
            }
        };
        Some(Misplaced {
            module,
            roles,
            place,
        })
    }

    /// Lists the misplaced modules of the blocks of `content` in the graph at `path`.
    pub(crate) fn misplaced_blocks(&self, path: &str, content: &Graph) -> Vec<Misplaced> {
        let kinds = content.blocks.iter().map(|block| match &block.kind {
            BlockKind::Module(module) => NewBlockKind::Module(module.value.clone()),
            BlockKind::Graph { reference, .. } => NewBlockKind::Graph {
                reference: reference.value.clone(),
                params: BTreeMap::new(),
            },
        });
        kinds
            .filter_map(|kind| self.misplaced(path, &kind))
            .collect()
    }
}
