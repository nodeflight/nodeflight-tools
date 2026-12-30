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

//! Open graphs.

use nf_app::{GraphOwner, Snapshot};
use nf_diagram::Canvas;

use crate::document::Place;

/// Tab of a graph, for as long as it is open. A closed tab leaves its id unused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TabId(u64);

/// Tabs of the graph area in their order.
#[derive(Debug, Default)]
pub struct Tabs {
    tabs: Vec<Tab>,
    /// Names one of `tabs`, unless there are none.
    active: Option<TabId>,
    opened: u64,
}

/// Graph with the instances that lead to the shown one.
#[derive(Debug)]
pub struct Tab {
    id: TabId,
    root: Level,
    /// From the block in the root graph downwards.
    instances: Vec<Instance>,
}

/// One graph of a [`Tab`]. Each keeps its view while the user is in another one.
#[derive(Debug)]
struct Level {
    /// Project path of the graph file.
    path: String,
    canvas: Canvas,
}

#[derive(Debug)]
struct Instance {
    /// Name of the block in the graph above.
    block: String,
    level: Level,
}

impl Level {
    fn new(path: &str) -> Self {
        Self {
            path: path.to_owned(),
            canvas: Canvas::default(),
        }
    }
}

impl Tab {
    pub fn id(&self) -> TabId {
        self.id
    }

    /// Returns the project path of the shown graph.
    pub fn graph(&self) -> &str {
        let last = self.instances.last();
        &last.map_or(&self.root, |instance| &instance.level).path
    }

    /// Returns the project path of the graph that the tab began with.
    pub fn root(&self) -> &str {
        &self.root.path
    }

    /// Returns the names of the blocks that lead from the root to the shown graph.
    pub fn instances(&self) -> impl ExactSizeIterator<Item = &str> {
        self.instances
            .iter()
            .map(|instance| instance.block.as_str())
    }

    /// Returns the instance whose values the shown graph has.
    pub fn place(&self) -> Place {
        Place {
            root: self.root().to_owned(),
            instance: self.instances().collect::<Vec<_>>().join("/"),
        }
    }

    /// Returns the canvas of the shown graph.
    pub fn canvas(&mut self) -> &mut Canvas {
        let last = self.instances.last_mut();
        &mut last
            .map_or(&mut self.root, |instance| &mut instance.level)
            .canvas
    }
}

impl Tabs {
    pub fn iter(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter()
    }

    pub fn active(&self) -> Option<&Tab> {
        let id = self.active?;
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn active_mut(&mut self) -> Option<&mut Tab> {
        self.get_mut(self.active?)
    }

    /// Returns the canvas of a tab that shows the graph at a project path.
    pub fn canvas_of(&mut self, id: TabId, graph: &str) -> Option<&mut Canvas> {
        self.showing(id, graph).map(Tab::canvas)
    }

    /// Returns a tab that shows the graph at a project path.
    pub fn showing(&mut self, id: TabId, graph: &str) -> Option<&mut Tab> {
        self.get_mut(id).filter(|tab| tab.graph() == graph)
    }

    fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    /// Shows a graph: in the tab that began with it and shows it, else in a new
    /// one.
    pub fn open(&mut self, path: &str) {
        self.open_instance(path, &[]);
    }

    /// Shows the graph below `instances` of the graph at the project path `root`: in the
    /// tab that shows it there, else in a new one. An instance is the name of a block with
    /// the project path of its graph.
    pub fn open_instance(&mut self, root: &str, instances: &[(&str, &str)]) {
        let mut tabs = self.tabs.iter();
        let blocks = || instances.iter().map(|(block, _)| *block);
        let open = tabs.find(|tab| tab.root.path == root && tab.instances().eq(blocks()));
        let id = match open {
            Some(tab) => tab.id,
            None => {
                let id = TabId(self.opened);
                self.opened += 1;
                let instances = instances.iter().map(|(block, path)| Instance {
                    block: (*block).to_owned(),
                    level: Level::new(path),
                });
                self.tabs.push(Tab {
                    id,
                    root: Level::new(root),
                    instances: instances.collect(),
                });
                id
            }
        };
        self.active = Some(id);
    }

    /// Shows a tab. Returns whether it is open.
    pub fn select(&mut self, id: TabId) -> bool {
        let is_open = self.tabs.iter().any(|tab| tab.id == id);
        if is_open {
            self.active = Some(id);
        }
        is_open
    }

    /// Closes a tab. The next one takes the place of the active one, else the one
    /// before. Returns whether it was open.
    pub fn close(&mut self, id: TabId) -> bool {
        let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return false;
        };
        self.tabs.remove(index);
        if self.active == Some(id) {
            let next = self.tabs.get(index).or(self.tabs.last());
            self.active = next.map(|tab| tab.id);
        }
        true
    }

    /// Shows the graph that `block` of the graph at `from` instantiates. Returns
    /// whether the tab shows `from` and the block is an instance.
    pub fn enter(&mut self, project: &Snapshot, id: TabId, from: &str, block: &str) -> bool {
        let Some(tab) = self.get_mut(id).filter(|tab| tab.graph() == from) else {
            return false;
        };
        let Some(path) = project.target(from, block) else {
            return false;
        };
        tab.instances.push(Instance {
            block: block.to_owned(),
            level: Level::new(path),
        });
        true
    }

    /// Goes back to the graph below the first `depth` instances. Returns whether the
    /// tab is as deep.
    pub fn ascend(&mut self, id: TabId, depth: usize) -> bool {
        let Some(tab) = self.get_mut(id) else {
            return false;
        };
        let is_as_deep = depth <= tab.instances.len();
        tab.instances.truncate(depth);
        is_as_deep
    }

    /// Adapts the tabs to a new state of the project: a tab ends above an instance
    /// that is gone or leads elsewhere, and closes without its root graph.
    pub fn follow(&mut self, project: &Snapshot) {
        let gone: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|tab| project.graph(&tab.root.path).is_none())
            .map(|tab| tab.id)
            .collect();
        for id in gone {
            self.close(id);
        }
        for tab in &mut self.tabs {
            let mut path = tab.root.path.as_str();
            let mut depth = 0;
            for instance in &tab.instances {
                if project.target(path, &instance.block) != Some(&instance.level.path) {
                    break;
                }
                path = &instance.level.path;
                depth += 1;
            }
            tab.instances.truncate(depth);
        }
    }
}

/// Returns the name of a graph in the window: the one that references use, or the
/// file name without suffix for the top graph.
pub fn graph_name(project: &Snapshot, path: &str) -> String {
    match project.graph(path).map(|(file, _)| file.owner) {
        Some(GraphOwner::Project { name }) => name.to_owned(),
        Some(GraphOwner::Library { library, name }) => format!("{library}/{name}"),
        Some(GraphOwner::Top) | None => {
            let name = path.rsplit('/').next().unwrap_or(path);
            name.strip_suffix(".nfgraph").unwrap_or(name).to_owned()
        }
    }
}
