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

//! Values of params and peripherals.

use std::collections::BTreeMap;

use nf_core::Shown;
use nf_core::model::{HierarchicalName, Name, ProjectPath};
use nf_kdl::Node;

use super::names::{Item, Symbol};
use super::source::{Content, Kind};
use super::tree::{self, Slot};
use super::{Draft, Outcome, Target, own_files};
use crate::command::Constant;
use crate::error::Refusal;

impl Draft<'_> {
    /// Returns the variables files in the order of the project file.
    fn variables_paths(&self) -> Vec<ProjectPath> {
        let own = own_files(self.project());
        let files = own.filter(|(_, kind)| *kind == Kind::Variables);
        files.map(|(path, _)| path.clone()).collect()
    }

    fn has_value(&self, path: &ProjectPath, name: &str) -> bool {
        match self.sources.get(path).map(|source| &source.content) {
            Some(Content::Variables(file)) => file.values.get(name).is_some(),
            _ => false,
        }
    }

    /// Returns the variables files that a command can mean, without hidden
    /// ones.
    fn candidates(&self, file: Option<&str>) -> Outcome<Vec<ProjectPath>> {
        let mut paths = self.variables_paths();
        paths.retain(|path| !self.is_hidden(path));
        if let Some(file) = file {
            paths.retain(|path| path == file);
            if paths.is_empty() {
                let headline = format!("Unknown variables file {}", Shown(file));
                return Err(Refusal::new(headline));
            }
        }
        // The place of the value depends on all of them.
        paths.iter().for_each(|path| self.address(path));
        Ok(paths)
    }

    /// Records the graphs that the hierarchical name of a param leads through.
    /// A renamed block can give the name to another param.
    fn address_param(&self, name: &HierarchicalName) {
        let top = &self.project().top.value;
        let mut scope = self.graph(top).ok().map(|graph| (top.as_str(), graph));
        for segment in name.split('/') {
            let Some((path, graph)) = scope.filter(|(path, _)| !self.is_hidden(path)) else {
                break;
            };
            self.address(path);
            let block = graph.blocks.get(segment);
            scope = block.and_then(|block| match self.target(block)? {
                Target::Own(path, graph) => Some((path.as_str(), graph)),
                Target::Library(path, graph) => Some((path, graph)),
                Target::Module(_) => None,
            });
        }
    }

    pub(super) fn set_value(
        &mut self,
        file: Option<&str>,
        name: &HierarchicalName,
        value: &Constant,
    ) -> Outcome {
        self.address_param(name);
        let paths = self.candidates(file)?;
        let present = paths.iter().rfind(|path| self.has_value(path, name));
        let Some(path) = present.or(paths.last()).cloned() else {
            return Err(Refusal::new("Missing variables file".to_owned()));
        };
        let value = tree::constant(value)?;
        self.edit(&path, |document| {
            let nodes = document.nodes_mut();
            if let Some(node) = tree::find(nodes, "value", name) {
                node.set_arg(1, value);
                return Ok(());
            }
            let mut node = tree::node("value")?;
            node.push_arg(tree::quoted(name));
            node.push_arg(value);
            tree::insert(nodes, tree::VARIABLES, node, Slot::Sorted)
        })
    }

    pub(super) fn remove_value(&mut self, file: Option<&str>, name: &HierarchicalName) -> Outcome {
        self.address_param(name);
        let paths = self.candidates(file)?;
        let present = paths.iter().rfind(|path| self.has_value(path, name));
        let Some(path) = present.cloned() else {
            return Err(Refusal::new(format!("Unknown value {name}")));
        };
        self.edit(&path, |document| {
            let nodes = document.nodes_mut();
            if let Some(at) = tree::position(nodes, "value", name) {
                nodes.remove(at);
            }
            Ok(())
        })
    }

    /// Removes the values of a param, or of the params of a block.
    pub(super) fn remove_values(
        &mut self,
        scope: &ProjectPath,
        symbol: Symbol,
        name: &Name,
    ) -> Outcome {
        let item = Item {
            symbol,
            scope,
            name,
        };
        for path in self.variables_paths() {
            let (uses, mut document) = self.uses(&path, item, None)?;
            if uses.is_empty() {
                continue;
            }
            document.nodes_mut().retain(|node| {
                let name = tree::label(node).filter(|_| tree::kind(node) == "value");
                name.is_none_or(|name| self.segments(&item, &name, true).is_empty())
            });
            self.edit(&path, |old| {
                *old = document;
                Ok(())
            })?;
        }
        Ok(())
    }

    /// Returns the path of the hardware file.
    pub(super) fn hardware_path(&self) -> Outcome<ProjectPath> {
        let path = self.project().hardware.as_ref().map(|path| &path.value);
        match path.filter(|path| !self.is_hidden(path)) {
            Some(path) => {
                self.address(path);
                Ok(path.clone())
            }
            None => Err(Refusal::new("Missing hardware file".to_owned())),
        }
    }

    pub(super) fn add_peripheral(
        &mut self,
        name: &Name,
        instance: &Name,
        slots: &BTreeMap<Name, Name>,
    ) -> Outcome {
        let path = self.hardware_path()?;
        let item = Item {
            symbol: Symbol::Peripheral,
            scope: &path,
            name,
        };
        if self.is_defined(&item) {
            return Err(Refusal::new(format!("Duplicate peripheral {name}")));
        }
        let mut node = tree::named("peripheral", name)?;
        node.set_prop(tree::word("instance")?, tree::bare(instance));
        for (slot, resource) in slots {
            set_slot(&mut node, slot, Some(resource))?;
        }
        self.edit(&path, |document| {
            tree::insert(document.nodes_mut(), tree::HARDWARE, node, Slot::Sorted)
        })
    }

    pub(super) fn change_peripheral(
        &mut self,
        name: &Name,
        instance: Option<&Name>,
        slots: &BTreeMap<Name, Option<Name>>,
    ) -> Outcome {
        let path = self.hardware_path()?;
        self.expect_defined(&Item {
            symbol: Symbol::Peripheral,
            scope: &path,
            name,
        })?;
        self.edit(&path, |document| {
            let Some(node) = tree::find(document.nodes_mut(), "peripheral", name) else {
                return Ok(());
            };
            if let Some(instance) = instance {
                tree::respell_property(node, "instance", instance)?;
            }
            for (slot, resource) in slots {
                if resource.is_none() && node.prop(slot).is_none() {
                    let headline = format!("Unknown slot {slot} of peripheral {name}");
                    return Err(Refusal::new(headline));
                }
                set_slot(node, slot, resource.as_ref())?;
            }
            Ok(())
        })
    }

    pub(super) fn remove_peripheral(&mut self, name: &Name) -> Outcome {
        let path = self.hardware_path()?;
        self.expect_unused(Item {
            symbol: Symbol::Peripheral,
            scope: &path,
            name,
        })?;
        self.edit(&path, |document| {
            let nodes = document.nodes_mut();
            if let Some(at) = tree::position(nodes, "peripheral", name) {
                nodes.remove(at);
            }
            Ok(())
        })
    }
}

fn set_slot(node: &mut Node, slot: &Name, resource: Option<&Name>) -> Outcome {
    if slot.as_str() == "instance" {
        return Err(Refusal::new("Invalid slot instance".to_owned()));
    }
    match resource {
        Some(resource) => node.set_prop(tree::word(slot)?, tree::bare(resource)),
        None => drop(node.remove_prop(slot)),
    }
    Ok(())
}
