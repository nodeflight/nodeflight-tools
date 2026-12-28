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

use nf_app::{GraphItem, ParamPlace, Site};
use nf_diagram::{ItemId, PortId, WireId};

use crate::dock::{Dock, PanelKind};
use crate::document::{Document, ShownGraph};
use crate::inspector::{Inspector, Section};
use crate::pins::PinPanel;
use crate::tabs::Tabs;

/// Returns an item of a graph with its kind.
fn named(item: &GraphItem) -> String {
    match item {
        GraphItem::Graph => "graph".to_owned(),
        GraphItem::Schedule(name) => format!("schedule {name}"),
        GraphItem::Param(name) => format!("param {name}"),
        GraphItem::Inport(name) => format!("inport {name}"),
        GraphItem::Outport(name) => format!("outport {name}"),
        GraphItem::Label(name) => format!("label {name}"),
        GraphItem::Tag { label, tag } => format!("tag {tag} of label {label}"),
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
    /// Nothing is selected, so the inspector shows the graph.
    Graph,
    /// Entry of a list of the inspector.
    Entry(Section, String),
    Item(ItemId),
    Wire(WireId),
}

impl Parts<'_> {
    /// Shows an item of the present state of the project. Fails without a change when the
    /// project does not have it.
    pub fn show(&mut self, document: &mut Document, site: &Site) -> Result<(), String> {
        let project = document.shown().ok_or("[view error]: No open project")?;
        let project = project.clone();
        match site {
            Site::Graph { graph, item } => {
                let shown = document.graph(graph);
                let shown = shown.ok_or_else(|| unknown(format!("graph {graph}")))?;
                let spot = spot(&shown, item);
                let spot = spot.ok_or_else(|| unknown(format!("{} in {graph}", named(item))))?;
                // A tab that shows the graph below another one keeps the way to it.
                if self.tabs.active().is_none_or(|tab| tab.graph() != graph) {
                    self.tabs.open(graph);
                }
                self.point(graph, spot);
            }
            Site::Peripheral(tag) => {
                let top = project.project().top().path();
                if let Some(block) = project.peripheral_users(tag).first() {
                    self.tabs.open(top);
                    self.point(top, Spot::Item(ItemId::Block((*block).into())));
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
                self.point(top, Spot::Entry(Section::Param, param.to_owned()));
            }
            ParamPlace::Instance {
                outer,
                block,
                param,
            } => {
                self.tabs.open_instance(top, &outer);
                self.point(top, Spot::Item(ItemId::Block(block.into())));
                self.inspector.seek_binding(param);
                self.dock.open(PanelKind::Inspector);
            }
        }
        Ok(())
    }

    /// Shows a spot of the graph in the active tab.
    fn point(&mut self, graph: &str, spot: Spot) {
        let Some(tab) = self.tabs.active_mut() else {
            return;
        };
        let canvas = tab.canvas();
        match spot {
            Spot::Item(item) => return canvas.select(item),
            Spot::Wire(wire) => return canvas.select_wire(wire),
            Spot::Graph => {}
            Spot::Entry(section, name) => self.inspector.seek_entry(graph, section, &name),
        }
        canvas.deselect();
        self.dock.open(PanelKind::Inspector);
    }
}

/// Returns what shows an item of a graph; `None` when the graph does not have it.
fn spot(shown: &ShownGraph, item: &GraphItem) -> Option<Spot> {
    let picture = &shown.picture;
    let graph = picture.graph()?;
    let entry = |section, name: &str| Spot::Entry(section, name.to_owned());
    let item = match item {
        GraphItem::Graph => return Some(Spot::Graph),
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
                return Some(Spot::Wire(wire));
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
    picture.has(&item).then_some(Spot::Item(item))
}
