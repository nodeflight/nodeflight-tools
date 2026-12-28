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

//! Entries of the context menus.

use egui_flowgraph::geom::Hit;
use egui_flowgraph::{Action as Verb, Selection};
use nf_core::model::Side;

use crate::act::Act;
use crate::edit::{Action, shown, shown_end};
use crate::picture::{ItemId, Picture, PortId, WireId};

/// Part of a context menu.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Line {
    Entry(Entry),
    /// Alignment and distribution, behind one line.
    Arrange(Vec<Entry>),
}

/// Line of a context menu that does something.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entry {
    pub(crate) label: String,
    /// Key that does the same without the menu.
    pub(crate) key: Option<String>,
    pub(crate) choice: Choice,
}

/// What a line of a context menu does. It names its items, so it stays the same
/// whatever is selected later.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Choice {
    /// Same as an action of the widget.
    Do(Action),
    /// Action on the items that were selected when the menu was opened.
    Items(Act, Vec<ItemId>),
    /// Opens a field for the name or the text of an item.
    Rename(ItemId),
    /// Gives a block the size of its ports.
    DefaultSize(String),
    /// Puts a port on a side of its block, given for a block that faces right.
    Side {
        port: WireId,
        side: Side,
        is_present: bool,
    },
    /// Shows the graph of an instance.
    Open(String),
    Fit,
    /// Adds a note at the place of the menu.
    Note,
    /// Shows the list of modules and graphs.
    Catalog,
}

/// Returns the entries for what is under the pointer. The widget has selected it.
pub(crate) fn lines(
    picture: &Picture,
    target: Option<&Hit<ItemId, PortId, WireId>>,
    selection: &Selection<ItemId, WireId>,
) -> Vec<Line> {
    let entries = match target {
        None => vec![
            entry("Add block from catalog", None, Choice::Catalog),
            entry("Add note", None, Choice::Note),
            of_items(Act::Paste, &[]),
            entry("Fit graph", Some("Home"), Choice::Fit),
        ],
        Some(Hit::Block(id) | Hit::ResizeCorner { block: id, .. }) => {
            return of_item(picture, id, selection);
        }
        Some(Hit::Wire { wire, .. }) => of_wire(picture, wire),
        Some(Hit::Port(port)) => of_port(picture, port),
    };
    entries.into_iter().map(Line::Entry).collect()
}

fn entry(label: impl Into<String>, key: Option<&'static str>, choice: Choice) -> Entry {
    Entry {
        label: label.into(),
        key: key.map(str::to_owned),
        choice,
    }
}

fn of_item(picture: &Picture, id: &ItemId, selection: &Selection<ItemId, WireId>) -> Vec<Line> {
    let act = |label: &str, key, verb: Verb| {
        let action = verb.event(picture, selection)?;
        Some(entry(label, Some(key), Choice::Do(action)))
    };
    let mut entries = Vec::new();
    // These are about one item, whatever else is selected.
    match id {
        ItemId::Note(_) => entries.push(entry("Edit text", Some("F2"), Choice::Rename(id.clone()))),
        ItemId::Inport(_) | ItemId::Block(_) | ItemId::Outport(_) => {
            entries.push(entry("Rename", Some("F2"), Choice::Rename(id.clone())));
        }
    }
    if let ItemId::Block(name) = id {
        if picture.project().target(picture.path(), name).is_some() {
            entries.insert(0, entry("Open graph", None, Choice::Open(name.to_string())));
        }
        let block = picture.graph().and_then(|graph| graph.blocks.get(name));
        let is_sized = block.is_some_and(|block| block.size.is_some());
        if is_sized && picture.symbol(name).is_none() {
            let choice = Choice::DefaultSize(name.to_string());
            entries.push(entry("Default size", None, choice));
        }
        entries.extend(act("Rotate", "R", Verb::Rotate));
        entries.extend(act("Flip", "F", Verb::Flip));
    }
    let mut items: Vec<ItemId> = selection.blocks().cloned().collect();
    items.sort_unstable();
    let acts = Act::ALL.into_iter().filter(|act| *act != Act::Paste);
    let acts = acts.filter(|act| act.missing(&items).is_none());
    let (arrange, acts): (Vec<Act>, Vec<Act>) = acts.partition(|act| act.is_arrangement());
    entries.extend(acts.into_iter().map(|act| of_items(act, &items)));
    let mut lines: Vec<Line> = entries.into_iter().map(Line::Entry).collect();
    if !arrange.is_empty() {
        let arrange = arrange.into_iter().map(|act| of_items(act, &items));
        lines.push(Line::Arrange(arrange.collect()));
    }
    let count = selection.blocks().len() + selection.wires().len();
    let label = match count {
        0 | 1 => format!("Delete {}", shown(std::slice::from_ref(id))),
        count => format!("Delete {count} items"),
    };
    lines.extend(act(&label, "Delete", Verb::Delete).map(Line::Entry));
    lines
}

fn of_items(act: Act, items: &[ItemId]) -> Entry {
    Entry {
        label: act.label().to_owned(),
        key: act.key(),
        choice: Choice::Items(act, items.to_vec()),
    }
}

fn of_wire(picture: &Picture, wire: &WireId) -> Vec<Entry> {
    let mut entries = Vec::new();
    let bends = picture.wire(wire).map(|(_, bends)| bends);
    if bends.is_some_and(|bends| !bends.is_empty()) {
        let action = Action::ClearRoute { wire: wire.clone() };
        entries.push(entry("Route automatically", None, Choice::Do(action)));
    }
    entries.push(disconnect(wire));
    entries
}

fn disconnect(wire: &WireId) -> Entry {
    let action = Action::Disconnect { wire: wire.clone() };
    let label = format!("Disconnect {}", shown_end(wire));
    entry(label, None, Choice::Do(action))
}

/// Returns the sides of a port, as the user sees them, and the end of its wire.
/// An input without a wire has no side of its own in the file.
fn of_port(picture: &Picture, port: &WireId) -> Vec<Entry> {
    let mut entries = Vec::new();
    let has_wire = picture.wire(port).is_some();
    if let ItemId::Block(name) = &port.block
        && let Some(block) = picture.graph().and_then(|graph| graph.blocks.get(name))
    {
        let present = match &port.port {
            PortId::Input(input) => block
                .inputs
                .get(input)
                .and_then(|input| match &input.source {
                    nf_core::model::Source::Wire { side, .. } => Some(*side),
                    nf_core::model::Source::Param(_) => None,
                }),
            PortId::Output(output) => Some(block.output_side(output)),
        };
        if let Some(present) = present {
            let of = |shown: Side| {
                Side::ALL
                    .into_iter()
                    .find(|s| s.turned(block.orientation) == shown)
            };
            for shown in Side::ALL {
                let Some(side) = of(shown) else {
                    continue;
                };
                let choice = Choice::Side {
                    port: port.clone(),
                    side,
                    is_present: side == present,
                };
                entries.push(entry(format!("Port on side {shown}"), None, choice));
            }
        }
    }
    if has_wire {
        entries.push(disconnect(port));
    }
    entries
}
