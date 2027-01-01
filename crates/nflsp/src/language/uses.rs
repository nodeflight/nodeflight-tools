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

//! Computed values of a graph file in every place where projects use it.

use std::sync::Arc;

use nf_core::catalog::Quantity;
use nf_core::compile::{Computed, Instance, Placement, Span};
use nf_core::format::{FileKind, Format};
use nf_core::model::HierarchicalName;

use super::analysis::Analysis;
use super::path;
use super::project::ProjectView;
use super::snapshot::Snapshot;

/// Projects that contain a graph file and can be loaded.
pub struct Uses {
    path: String,
    /// Workspace folder, from which the projects have their names.
    folder: String,
    projects: Vec<(Arc<ProjectView>, Arc<Analysis>)>,
}

/// One use of a graph: the top graph of a project, or an instance.
#[derive(Clone, Copy)]
pub struct Use<'u> {
    project: &'u ProjectView,
    computed: &'u Computed,
    /// `None` for the top graph.
    instance: Option<&'u Instance>,
}

/// Values of one item in all uses of its graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Values {
    /// No use has a value.
    None,
    /// Every use has the same.
    Common(String),
    /// Name of each use with its value, where it has one.
    Differing(Vec<(String, Option<String>)>),
}

impl Uses {
    /// Finds the uses of the graph file at `path`; none for another file.
    pub fn of(snapshot: &Snapshot, path: &str) -> Self {
        let mut projects = Vec::new();
        if FileKind::of_path(path) == Some(FileKind::Kdl(Format::Graph)) {
            for project in snapshot.projects_of(path).iter() {
                let analysis = snapshot.analysis(&project.path);
                if analysis.computed().is_some() {
                    projects.push((Arc::clone(project), analysis));
                }
            }
        }
        Self {
            path: path.to_owned(),
            folder: snapshot.folder(path).unwrap_or("/").to_owned(),
            projects,
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = Use<'_>> {
        let projects = self.projects.iter();
        let projects = projects.filter_map(|(project, analysis)| {
            let project: &ProjectView = project;
            Some((project, analysis.computed()?))
        });
        projects.flat_map(|(project, computed)| {
            let is_top = project.top.as_ref() == Some(&self.path);
            let graphs = computed.instances.iter();
            let own = graphs
                .filter(|(path, _)| path::join(&project.directory, path) == self.path)
                .flat_map(|(_, instances)| instances.iter().map(Some));
            let instances = is_top.then_some(None).into_iter().chain(own);
            instances.map(move |instance| Use {
                project,
                computed,
                instance,
            })
        })
    }

    /// Returns the value that every use has; `None` when one has another or
    /// none.
    pub fn common<'u, T: PartialEq>(&'u self, value: impl Fn(Use<'u>) -> Option<T>) -> Option<T> {
        let mut uses = self.iter();
        let first = value(uses.next()?)?;
        uses.all(|other| value(other).as_ref() == Some(&first))
            .then_some(first)
    }

    /// Returns the values of all uses.
    pub fn values<'u>(&'u self, value: impl Fn(Use<'u>) -> Option<String>) -> Values {
        if let Some(value) = self.common(&value) {
            return Values::Common(value);
        }
        let values: Vec<_> = self.iter().map(|of| (self.name(of), value(of))).collect();
        if values.iter().all(|(_, value)| value.is_none()) {
            return Values::None;
        }
        Values::Differing(values)
    }

    /// Names a use: by its instance, and by its project where there are
    /// several.
    fn name(&self, of: Use<'_>) -> String {
        let project = path::relative(&self.folder, &of.project.path);
        match of.instance {
            None => format!("`{project}`"),
            Some(instance) if self.projects.len() == 1 => format!("`{}`", instance.name),
            Some(instance) => format!("`{}` of `{project}`", instance.name),
        }
    }
}

impl<'u> Use<'u> {
    /// Returns the name of a block in the netlist; `None` when it is too long.
    fn block(self, name: &str) -> Option<HierarchicalName> {
        match self.instance {
            None => HierarchicalName::new(name),
            Some(instance) => HierarchicalName::new(&format!("{}/{name}", instance.name)),
        }
    }

    /// Returns the place of a block in the execution order.
    pub fn place(self, block: &str) -> Option<&'u Placement> {
        self.computed.places.get(&self.block(block)?)
    }

    /// Returns the quantity of an input of a block.
    pub fn input(self, block: &str, input: &str) -> Option<&'u Quantity> {
        let key = (self.block(block)?, input.to_owned());
        self.computed.quantities.get(&key)
    }

    /// Returns the range of the values of an input of a block.
    pub fn range(self, block: &str, input: &str) -> Option<Span> {
        let key = (self.block(block)?, input.to_owned());
        self.computed.ranges.get(&key).copied()
    }

    /// Returns the range of the values that an inport gets.
    pub fn inport_range(self, name: &str) -> Option<Span> {
        let key = (self.instance?.name.clone(), name.to_owned());
        self.computed.ranges.get(&key).copied()
    }

    /// Returns the quantity that an inport gets.
    pub fn inport(self, name: &str) -> Option<&'u Quantity> {
        let key = (self.instance?.name.clone(), name.to_owned());
        self.computed.quantities.get(&key)
    }

    /// Returns the rate in Hz of a schedule; `None` when it is not known.
    pub fn rate(self, schedule: &str) -> Option<&'u str> {
        let schedule = match self.instance {
            None => schedule,
            Some(instance) => instance.schedules.get(schedule)?,
        };
        self.computed.rates.get(schedule).map(String::as_str)
    }

    /// Returns the schedule of the top graph that a schedule port gets.
    pub fn schedule(self, port: &str) -> Option<&'u str> {
        self.instance?.schedules.get(port).map(|name| &**name)
    }

    /// Returns the param of the project that a param of an instance stands
    /// for, with its value.
    pub fn param(self, name: &str) -> Option<(&'u HierarchicalName, &'u str)> {
        let param = self.instance?.params.get(name)?;
        Some((param, self.computed.values.get(param)?))
    }

    /// Returns whether a param of the project belongs to this use of the
    /// graph, in place of a graph around it.
    pub fn owns(self, param: &HierarchicalName, name: &str) -> bool {
        self.block(name).as_ref() == Some(param)
    }
}
