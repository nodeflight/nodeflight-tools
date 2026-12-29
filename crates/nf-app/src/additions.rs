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

//! Blocks of modules with a warning that a batch adds.
//!
//! The projects before and after the batch are compared, not its commands, so a command
//! cannot add such a block unnoticed. The commands tell only which block after the batch
//! is one from before it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use nf_core::Shown;
use nf_core::model::{BlockKind, GraphReference, LoadedProject, Name};

use crate::command::{Command, graph_reference};
use crate::snapshot::{GraphOwner, Snapshot};

/// Block of a module with a warning that a batch adds to a graph of the project, by
/// itself or in an instance of a graph.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Addition {
    /// Project path of the graph that has the first block of `path`.
    pub graph: String,
    /// Names of the instances from the graph down, then the name of the block.
    pub path: Vec<Name>,
    pub module: String,
    pub warning: String,
}

/// Additions of a batch, at least one, sorted by graph and block. `Display` writes the
/// headline of a refusal, without what the user can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Additions {
    first: Addition,
    others: Vec<Addition>,
}

/// Agreement of the user to a list of additions, for
/// [`Workspace::apply_confirmed`](crate::Workspace::apply_confirmed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirmation(Additions);

impl Additions {
    fn new(additions: impl IntoIterator<Item = Addition>) -> Option<Self> {
        let mut additions = additions.into_iter();
        Some(Self {
            first: additions.next()?,
            others: additions.collect(),
        })
    }

    pub fn iter(&self) -> impl Iterator<Item = &Addition> {
        [&self.first].into_iter().chain(&self.others)
    }

    /// Returns the agreement to exactly this list, for the answer of a user who has
    /// seen it.
    pub fn confirm(self) -> Confirmation {
        Confirmation(self)
    }
}

impl Confirmation {
    pub(crate) fn covers(&self, additions: &Additions) -> bool {
        self.0 == *additions
    }
}

impl fmt::Display for Additions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let first = &self.first;
        let path: Vec<_> = first.path.iter().map(Name::as_str).collect();
        let (path, graph) = (path.join("/"), Shown(&first.graph));
        write!(f, "Unconfirmed {} in block {path} of {graph}", first.module)?;
        if !self.others.is_empty() {
            write!(f, " and {} more", self.others.len())?;
        }
        Ok(())
    }
}

/// Path of a graph file and name of a block in it.
type Place = (String, String);

/// Way in which a graph of the project has a block of a module with a warning.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Site {
    /// Block of the graph that is the block, or an instance with it at any depth.
    outer: Place,
    inner: Place,
    module: String,
}

/// Returns what `after` has and `before` has not, where `commands` lead from one to the
/// other.
pub(crate) fn additions(
    before: &Snapshot,
    after: &Snapshot,
    commands: &[Command],
) -> Option<Additions> {
    let mut found = sites(after);
    if found.is_empty() {
        return None;
    }
    // Another top graph places other blocks, so nothing counts as present.
    if before.project().top().path() == after.project().top().path() {
        let old = sites(before);
        let origins = Origins::new(after.project(), commands);
        found.retain(|site, _| {
            let outer = origins.of(&site.outer);
            let inner = origins.of(&site.inner);
            let mut pairs = outer
                .iter()
                .flat_map(|outer| inner.iter().map(move |inner| (outer, inner)));
            !pairs.any(|(outer, inner)| {
                old.contains_key(&Site {
                    outer: outer.clone(),
                    inner: inner.clone(),
                    module: site.module.clone(),
                })
            })
        });
    }
    Additions::new(found.into_values())
}

/// Returns the sites in the graphs of a project, also in those that nothing
/// instantiates. A block in a graph file counts once per block that leads to it, not once
/// per path, so the number is limited also for a graph that contains itself.
fn sites(project: &Snapshot) -> BTreeMap<Site, Addition> {
    let modules = &project.project().catalog().modules;
    let mut sites = BTreeMap::new();
    let mut flagged = BTreeMap::new();
    for file in project.graphs() {
        // A graph of a library counts where the project instantiates it.
        if matches!(file.owner, GraphOwner::Library { .. }) {
            continue;
        }
        let graph = project.graph(file.path).into_iter();
        for block in graph.flat_map(|(_, graph)| &graph.blocks) {
            let name = &block.name.value;
            let outer: Place = (file.path.to_owned(), name.to_string());
            let mut add = |inner: Place, path: Vec<Name>, module: &str, warning: &str| {
                let site = Site {
                    outer: outer.clone(),
                    inner,
                    module: module.to_owned(),
                };
                let addition = Addition {
                    graph: file.path.to_owned(),
                    path,
                    module: module.to_owned(),
                    warning: warning.to_owned(),
                };
                sites.insert(site, addition);
            };
            match &block.kind {
                BlockKind::Module(module) => {
                    let module = modules.get(&module.value);
                    if let Some((module, warning)) =
                        module.and_then(|m| Some((m, m.warning.as_ref()?)))
                    {
                        add(outer.clone(), vec![name.clone()], &module.name, warning);
                    }
                }
                BlockKind::Graph { .. } => {
                    let Some(target) = project.target(file.path, name) else {
                        continue;
                    };
                    let blocks = flagged
                        .entry(target)
                        .or_insert_with(|| project.flagged_blocks(target));
                    for block in blocks {
                        if let Some(warning) = &block.module.warning
                            && let Some(last) = block.path.last()
                        {
                            let inner = (block.graph.to_owned(), last.to_string());
                            let path = [name].into_iter().chain(block.path.iter().copied());
                            add(inner, path.cloned().collect(), &block.module.name, warning);
                        }
                    }
                }
            }
        }
    }
    sites
}

/// Places before a batch of the blocks after it.
struct Origins<'p> {
    /// Project after the batch. No command removes or renames a graph, so it has every
    /// graph that a command names.
    project: &'p LoadedProject,
    /// By the present place, the former ones: none for a new block, several for the
    /// instance of a new subsystem, which stands for the blocks that moved into it. A
    /// block that is not listed has its place.
    changed: BTreeMap<Place, BTreeSet<Place>>,
}

impl<'p> Origins<'p> {
    fn new(project: &'p LoadedProject, commands: &[Command]) -> Self {
        let mut origins = Self {
            project,
            changed: BTreeMap::new(),
        };
        for command in commands {
            origins.follow(command);
        }
        origins
    }

    fn of(&self, place: &Place) -> BTreeSet<Place> {
        let changed = self.changed.get(place).cloned();
        changed.unwrap_or_else(|| [place.clone()].into())
    }

    /// Takes over what a command does with the identity of blocks.
    fn follow(&mut self, command: &Command) {
        match command {
            Command::AddBlock(block) => {
                self.take(&block.graph, &block.name);
            }
            Command::RemoveBlock { graph, name } => {
                self.take(graph, name);
            }
            Command::RenameBlock { graph, name, to } => {
                let origins = self.take(graph, name);
                self.put(graph, to, origins);
            }
            Command::CreateSubsystem {
                graph,
                blocks,
                name,
                new_graph,
                ..
            } => {
                let mut moved = BTreeSet::new();
                for block in blocks {
                    let origins = self.take(graph, block);
                    moved.extend(origins.iter().cloned());
                    self.put(new_graph, block, origins);
                }
                self.put(graph, name, moved);
            }
            // No other command adds a block or gives it a name. One that removes blocks
            // leaves names that only the commands above use again.
            _ => {}
        }
    }

    /// Returns the origins of a block and leaves its name to a block without any.
    fn take(&mut self, graph: &str, name: &str) -> BTreeSet<Place> {
        let Some(path) = self.path(graph) else {
            return BTreeSet::new();
        };
        let place = (path, name.to_owned());
        let origins = self.of(&place);
        self.changed.insert(place, BTreeSet::new());
        origins
    }

    fn put(&mut self, graph: &str, name: &str, origins: BTreeSet<Place>) {
        if let Some(path) = self.path(graph) {
            self.changed.insert((path, name.to_owned()), origins);
        }
    }

    /// Returns the path of the graph that a command names, by its path or by its name.
    fn path(&self, graph: &str) -> Option<String> {
        let mut paths = self.project.graphs().map(|(_, file)| file.path());
        if graph == self.project.top().path() || paths.any(|path| path == graph) {
            return Some(graph.to_owned());
        }
        let Some(GraphReference::Own(name)) = graph_reference(graph) else {
            return None;
        };
        let mut graphs = self.project.graphs();
        let (_, file) = graphs.find(|(own, _)| **own == name)?;
        Some(file.path().to_owned())
    }
}

#[cfg(test)]
#[path = "../../nf-core/tests/common/mod.rs"]
mod common;

/// Changes of a project that no command makes.
#[cfg(test)]
mod tests {
    use super::common::projects::{self, Files};
    use super::common::{arming, flat};
    use super::{Additions, additions};
    use crate::{Snapshot, Workspace};

    const BLOCK: &str = "block own module=arming_always { at 0 0; arg schedule=fast; }\n";

    fn snapshot(files: &Files) -> Snapshot {
        let workspace = Workspace::open(files.clone(), flat::NAME).expect("project is readable");
        workspace.snapshot().expect("project loads")
    }

    fn compared(before: &Files, after: &Files) -> Vec<String> {
        let found = additions(&snapshot(before), &snapshot(after), &[]);
        let all = found.iter().flat_map(Additions::iter);
        all.map(|found| format!("{}:{:?}", found.graph, found.path))
            .collect()
    }

    #[test]
    fn a_block_of_another_top_graph_is_an_addition() {
        let before = arming::project(BLOCK, &[]);
        assert!(compared(&before, &before).is_empty());
        let mut after = before.clone();
        let top = after["top.nfgraph"].clone();
        after.insert("other.nfgraph".to_owned(), top);
        projects::edit(&mut after, flat::NAME, "top.nfgraph", "other.nfgraph");
        assert_eq!(compared(&before, &after).len(), 1);
        // The graph exists before, and nothing places it.
        let part = "block n module=notice { at 0 0; }\n";
        let before = arming::project("", &[("part", part)]);
        let mut after = before.clone();
        projects::edit(&mut after, flat::NAME, "graph part \"part.nfgraph\";", "");
        projects::edit(&mut after, flat::NAME, "top.nfgraph", "part.nfgraph");
        assert_eq!(compared(&before, &after).len(), 1);
    }

    #[test]
    fn another_module_of_a_present_block_is_an_addition() {
        let before = arming::project(BLOCK, &[]);
        let mut after = before.clone();
        projects::edit(&mut after, "top.nfgraph", "=arming_always", "=notice");
        assert_eq!(compared(&before, &after).len(), 1);
    }

    #[test]
    fn a_warning_of_a_present_module_is_an_addition() {
        let before = arming::project("block e module=experiment { at 0 0; }\n", &[]);
        let mut after = before.clone();
        let class = "    class dangerous\n}";
        let warning = "    class dangerous\n    warning \"Test.\"\n}";
        projects::edit(&mut after, arming::PATH, class, warning);
        assert_eq!(compared(&before, &after).len(), 1);
        assert!(compared(&after, &before).is_empty());
    }
}
