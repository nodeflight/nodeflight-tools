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

//! What an AI client learns about the window, and shows in it.

use nf_app::{GraphItem, Snapshot};
use nf_core::Shown;
use nf_core::model::{Graph, Name};
use nf_diagram::{ItemId, PortId, WireId};
use nf_mcp::{ActiveGraph, Item, OpenGraph, OpenInstance, Panel, Sight, Target};

use crate::client::Project;
use crate::command::ViewCommand;
use crate::dock::{Dock, PanelKind};
use crate::document::Document;
use crate::tabs::{Tab, Tabs};

impl From<Panel> for PanelKind {
    fn from(panel: Panel) -> Self {
        match panel {
            Panel::Project => Self::Project,
            Panel::Catalog => Self::Catalog,
            Panel::Stages => Self::Stages,
            Panel::Pins => Self::Pins,
            Panel::Inspector => Self::Inspector,
            Panel::Problems => Self::Problems,
            Panel::Variables => Self::Variables,
            Panel::Changes => Self::Changes,
        }
    }
}

/// Returns the panel as clients know it; `None` for those of the device and of the native
/// firmware, of which they learn nothing.
fn known(kind: PanelKind) -> Option<Panel> {
    Some(match kind {
        PanelKind::Project => Panel::Project,
        PanelKind::Catalog => Panel::Catalog,
        PanelKind::Stages => Panel::Stages,
        PanelKind::Pins => Panel::Pins,
        PanelKind::Inspector => Panel::Inspector,
        PanelKind::Problems => Panel::Problems,
        PanelKind::Variables => Panel::Variables,
        PanelKind::Device | PanelKind::Log | PanelKind::Plot | PanelKind::Simulation => {
            return None;
        }
        PanelKind::Changes => Panel::Changes,
    })
}

/// Returns what the window shows of the present project.
pub fn of(document: &mut Document, tabs: &mut Tabs, dock: &Dock) -> Sight {
    let open = tabs.iter().map(open_graph).collect();
    let active = tabs.active().map(Tab::id);
    let active = active.and_then(|id| tabs.iter().position(|tab| tab.id() == id));
    let active = active.map(|open| ActiveGraph {
        open,
        selection: selection(document, tabs),
    });
    let kinds = PanelKind::ALL.into_iter();
    let panels = kinds.filter(|kind| dock.is_open(*kind)).filter_map(known);
    Sight {
        open,
        active,
        panel: panels.collect(),
    }
}

fn open_graph(tab: &Tab) -> OpenGraph {
    let instances: Vec<&str> = tab.instances().collect();
    OpenGraph {
        path: tab.graph().to_owned(),
        instance: (!instances.is_empty()).then(|| OpenInstance {
            root: tab.root().to_owned(),
            instance: instances.join("/"),
        }),
    }
}

/// Returns the selected items of the active tab.
pub fn selection(document: &mut Document, tabs: &mut Tabs) -> Vec<Item> {
    let Some(tab) = tabs.active_mut() else {
        return Vec::new();
    };
    let Some(shown) = document.graph(tab.graph()) else {
        return Vec::new();
    };
    let picture = shown.picture;
    let canvas = tab.canvas();
    let mut items: Vec<Item> = { canvas.selected_in(&picture).into_iter() }
        .map(|item| named(&item))
        .collect();
    let wires = canvas.selected_wires().into_iter();
    let wires = wires.filter(|wire| picture.source(wire).is_some());
    items.extend(wires.map(ended));
    items
}

fn named(item: &ItemId) -> Item {
    match item {
        ItemId::Note(index) => Item::Note(*index),
        ItemId::Inport(name) => Item::Inport(name.to_string()),
        ItemId::Outport(name) => Item::Outport(name.to_string()),
        ItemId::Label(name) => Item::Label(name.to_string()),
        ItemId::Tag { label, tag } => Item::Tag {
            label: label.to_string(),
            tag: tag.to_string(),
        },
        ItemId::Block(name) => Item::Block(name.to_string()),
    }
}

/// Returns the item at which a wire ends.
fn ended(wire: &WireId) -> Item {
    match (&wire.block, &wire.port) {
        (ItemId::Block(block), PortId::Input(input)) => Item::Input {
            block: block.to_string(),
            input: input.to_string(),
        },
        (item, _) => named(item),
    }
}

/// Returns the command that shows items of a project, or the reason why there is none.
pub fn command(project: &Project, target: Target) -> Result<ViewCommand, String> {
    let project = project.snapshot().ok_or("[view error]: No open project")?;
    let Target { graph, items } = target;
    let (_, content) = { project.graph(&graph) }
        .ok_or_else(|| format!("[view error]: Unknown graph {}", Shown(&graph)))?;
    let items: Result<_, _> = items.iter().map(|item| found(content, item)).collect();
    Ok(ViewCommand::ShowItems {
        version: Snapshot::version(&project),
        items: items?,
        graph,
    })
}

/// Returns an item as the window names it.
fn found(graph: &Graph, item: &Item) -> Result<GraphItem, String> {
    let name = |name: &str| {
        let error = || format!("[argument error]: Invalid name {}", Shown(name));
        Name::new(name).ok_or_else(error)
    };
    Ok(match item {
        Item::Block(block) => GraphItem::Block(name(block)?),
        Item::Input { block, input } => GraphItem::Input {
            block: name(block)?,
            input: name(input)?,
        },
        Item::Inport(port) => GraphItem::Inport(name(port)?),
        Item::Outport(port) => GraphItem::Outport(name(port)?),
        Item::Label(label) => GraphItem::Label(name(label)?),
        Item::Tag { label, tag } => GraphItem::Tag {
            label: name(label)?,
            tag: name(tag)?,
        },
        Item::Note(index) => {
            let note = graph.notes.get(*index);
            let note = note.ok_or_else(|| format!("[view error]: Unknown note {index}"))?;
            GraphItem::Note {
                text: note.text.clone(),
                position: note.position,
            }
        }
        Item::Param(param) => GraphItem::Param(name(param)?),
        Item::Schedule(schedule) => GraphItem::Schedule(name(schedule)?),
    })
}
