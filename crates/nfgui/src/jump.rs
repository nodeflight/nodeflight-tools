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

//! The way to an item of the project, from another part of the window.

use std::sync::Arc;

use nf_app::{GraphItem, ParamPlace, Site, Snapshot, Version};
use nf_diagram::{ItemId, Picture, PortId, WireId};

use crate::dock::{Dock, PanelKind};
use crate::document::Document;
use crate::inspector::{Inspector, Section};
use crate::pins::PinPanel;
use crate::tabs::Tabs;

/// Returns an item of a graph with its kind.
pub fn named(item: &GraphItem) -> String {
    match item {
        GraphItem::Graph => "graph".to_owned(),
        GraphItem::Schedule(name) => format!("schedule {name}"),
        GraphItem::Param(name) => format!("param {name}"),
        GraphItem::Inport(name) => format!("inport {name}"),
        GraphItem::Outport(name) => format!("outport {name}"),
        GraphItem::Label(name) => format!("label {name}"),
        GraphItem::Tag { label, tag } => format!("tap {tag} of label {label}"),
        GraphItem::Block(name) => format!("block {name}"),
        GraphItem::Input { block, input } => format!("input {input} of block {block}"),
        GraphItem::Note { .. } => "note".to_owned(),
    }
}

/// Returns what a click on a line about an item does.
pub fn description(site: &Site) -> String {
    match site {
        Site::Graph { graph, item } => match item {
            GraphItem::Graph => format!("Show graph {graph}"),
            item => format!("Show {} in {graph}", named(item)),
        },
        Site::Peripheral(tag) => format!("Show peripheral {tag}"),
        Site::Value(param) => format!("Show param {param}"),
    }
}

fn unknown(item: String) -> String {
    format!("[view error]: Unknown {item}")
}

/// Parts of the window that show an item.
pub struct Parts<'a> {
    pub tabs: &'a mut Tabs,
    pub dock: &'a mut Dock,
    pub inspector: &'a mut Inspector,
    pub pins: &'a mut PinPanel,
}

/// What shows an item of a graph.
enum Spot {
    Drawn(Drawn),
    Listed(Listed),
}

/// Part of the drawing.
enum Drawn {
    Item(ItemId),
    Wire(WireId),
}

/// Part of the inspector while nothing is selected.
enum Listed {
    Graph,
    /// Entry of a list.
    Entry(Section, String),
}

/// What shows items of a graph together.
enum Spots {
    Drawn {
        picture: Arc<Picture>,
        items: Vec<ItemId>,
        wires: Vec<WireId>,
    },
    Listed(Listed),
}

/// Checks that a command was made for the present state of the project.
pub fn check_version(document: &Document, version: Version) -> Result<(), String> {
    if document.shown().map(Snapshot::version) == Some(version) {
        Ok(())
    } else {
        Err("[conflict error]: Changed project, item not shown".to_owned())
    }
}

impl Parts<'_> {
    /// Shows an item of the present state of the project. Fails without a change when the
    /// project does not have it.
    pub fn show(&mut self, document: &mut Document, site: &Site) -> Result<(), String> {
        let project = document.shown().ok_or("[view error]: No open project")?;
        let project = project.clone();
        match site {
            Site::Graph { graph, item } => {
                self.show_items(document, graph, std::slice::from_ref(item))?;
            }
            Site::Peripheral(tag) => {
                let top = project.project().top().path();
                if let Some(block) = project.peripheral_users(tag).first() {
                    self.tabs.open(top);
                    self.select(ItemId::Block((*block).into()));
                } else if project.allocation().peripheral(tag).is_some() {
                    self.dock.open(PanelKind::Pins);
                    self.pins.seek(tag, project.version());
                } else {
                    return Err(unknown(format!("peripheral {tag}")));
                }
            }
            Site::Value(param) => self.show_param(document, param)?,
        }
        Ok(())
    }

    /// Selects items of a graph together, and shows them. One that is part of a list of the
    /// inspector, and the graph itself, has no others beside it. Fails without a change when
    /// the project does not have one of them.
    pub fn show_items(
        &mut self,
        document: &mut Document,
        graph: &str,
        items: &[GraphItem],
    ) -> Result<(), String> {
        let shown = document.graph(graph);
        let shown = shown.ok_or_else(|| unknown(format!("graph {graph}")))?;
        let spots = spots(graph, shown.picture, items)?;
        // A tab that shows the graph below another one keeps the way to it.
        if self.tabs.active().is_none_or(|tab| tab.graph() != graph) {
            self.tabs.open(graph);
        }
        match spots {
            Spots::Drawn {
                picture,
                items,
                wires,
            } => {
                if let Some(tab) = self.tabs.active_mut() {
                    tab.canvas().select_in(&picture, items, wires);
                }
            }
            Spots::Listed(listed) => self.list(graph, listed),
        }
        Ok(())
    }

    /// Shows a param of the netlist by its hierarchical name: one of the top graph among the
    /// params of the graph, any other one at its instance.
    pub fn show_param(&mut self, document: &Document, param: &str) -> Result<(), String> {
        let project = document.shown();
        let place = project.and_then(|project| project.param_place(param));
        let (Some(project), Some(place)) = (project, place) else {
            return Err(unknown(format!("param {param}")));
        };
        let top = project.project().top().path();
        match place {
            ParamPlace::Top { param } => {
                self.tabs.open(top);
                self.list(top, Listed::Entry(Section::Param, param.to_owned()));
            }
            ParamPlace::Instance {
                outer,
                block,
                param,
            } => {
                self.tabs.open_instance(top, &outer);
                self.select(ItemId::Block(block.into()));
                self.inspector.seek_binding(param);
                self.dock.open(PanelKind::Inspector);
            }
        }
        Ok(())
    }

    /// Selects an item of the graph in the active tab.
    fn select(&mut self, item: ItemId) {
        if let Some(tab) = self.tabs.active_mut() {
            tab.canvas().select(item);
        }
    }

    /// Shows a part of the inspector for the graph in the active tab.
    fn list(&mut self, graph: &str, listed: Listed) {
        let Some(tab) = self.tabs.active_mut() else {
            return;
        };
        tab.canvas().deselect();
        if let Listed::Entry(section, name) = listed {
            self.inspector.seek_entry(graph, section, &name);
        }
        self.dock.open(PanelKind::Inspector);
    }
}

/// Finds what shows the items of a graph; without items, the graph itself.
fn spots(graph: &str, picture: Arc<Picture>, wanted: &[GraphItem]) -> Result<Spots, String> {
    let (mut items, mut wires) = (Vec::new(), Vec::new());
    for item in wanted {
        let spot = spot(&picture, item);
        match spot.ok_or_else(|| unknown(format!("{} in {graph}", named(item))))? {
            Spot::Drawn(Drawn::Item(item)) => items.push(item),
            Spot::Drawn(Drawn::Wire(wire)) => wires.push(wire),
            Spot::Listed(listed) if wanted.len() == 1 => return Ok(Spots::Listed(listed)),
            Spot::Listed(_) => {
                let item = named(item);
                return Err(format!(
                    "[view error]: Cannot select {item} beside other items"
                ));
            }
        }
    }
    if items.is_empty() && wires.is_empty() {
        return Ok(Spots::Listed(Listed::Graph));
    }
    Ok(Spots::Drawn {
        picture,
        items,
        wires,
    })
}

/// Returns what shows an item of a graph; `None` when the graph does not have it.
fn spot(picture: &Picture, item: &GraphItem) -> Option<Spot> {
    let graph = picture.graph()?;
    let entry = |section, name: &str| Spot::Listed(Listed::Entry(section, name.to_owned()));
    let item = match item {
        GraphItem::Graph => return Some(Spot::Listed(Listed::Graph)),
        GraphItem::Schedule(name) => {
            let schedule = graph.schedules.get(name);
            return schedule.map(|_| entry(Section::Schedule, name));
        }
        GraphItem::Param(name) => {
            let param = graph.params.get(name);
            return param.map(|_| entry(Section::Param, name));
        }
        GraphItem::Input { block, input } => {
            let block = ItemId::Block(block.as_str().into());
            let wire = WireId::new(block.clone(), PortId::Input(input.as_str().into()));
            // An input with a param has no wire, and one with an unknown source shows none.
            if picture.is_drawn(&wire) {
                return Some(Spot::Drawn(Drawn::Wire(wire)));
            }
            block
        }
        GraphItem::Inport(name) => ItemId::Inport(name.as_str().into()),
        GraphItem::Outport(name) => ItemId::Outport(name.as_str().into()),
        GraphItem::Label(name) => ItemId::Label(name.as_str().into()),
        GraphItem::Tag { label, tag } => ItemId::Tag {
            label: label.as_str().into(),
            tag: tag.as_str().into(),
        },
        GraphItem::Block(name) => ItemId::Block(name.as_str().into()),
        GraphItem::Note { text, position } => {
            let mut notes = graph.notes.iter();
            ItemId::Note(notes.position(|n| n.text == *text && n.position == *position)?)
        }
    };
    picture.has(&item).then_some(Spot::Drawn(Drawn::Item(item)))
}
