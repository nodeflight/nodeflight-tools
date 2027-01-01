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

use std::sync::Arc;

use egui_flowgraph::geom::{Hit, Point};
use egui_flowgraph::{Action as Verb, Selection};
use nf_core::catalog::{LinkType, ValueType};
use nf_core::model::{Named, Side, WireReference};

use crate::act::{ARRANGE, Act, Labelled};
use crate::edit::{Action, reference, remove_input, shown, shown_end};
use crate::picture::{ItemId, Picture, PortId, WireId, label_end, start};

/// Part of a context menu.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Line {
    Entry(Entry),
    /// Entries behind one line.
    Group {
        label: &'static str,
        entries: Vec<Entry>,
    },
    /// Entry that is not possible now, with the reason.
    Dimmed {
        label: String,
        reason: String,
    },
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
    /// Asks for the name of a new label.
    Label(Labelled),
    /// Adds a tag of a label at the place of the menu.
    Tag(Arc<str>),
    /// Adds a tag near a label or a tag, for the same label.
    TagBeside(ItemId),
    /// Lets an input or an outport read a label.
    Connect {
        label: Arc<str>,
        target: WireId,
    },
    /// Replaces direct wires of an output or an inport by tags of the label that it has: the
    /// one to `reader`, or all.
    Tags {
        source: WireId,
        reader: Option<WireId>,
    },
    /// Replaces a label by direct wires.
    Wires(Arc<str>),
    /// Shows the signal of a wire over time.
    Plot(WireReference),
    /// Records the signal of a wire in a simulation.
    Record(WireReference),
    /// Simulates these blocks.
    Simulate(Vec<Arc<str>>),
    /// Selects an item and brings it into view.
    Show(ItemId),
    /// Shows the list of modules and graphs.
    Catalog,
}

/// Returns the entries for what is under the pointer. The widget has selected it. `at` is
/// the place of the menu.
pub(crate) fn lines(
    picture: &Picture,
    target: Option<&Hit<ItemId, PortId, WireId>>,
    selection: &Selection<ItemId, WireId>,
    at: Point,
) -> Vec<Line> {
    match target {
        None => vec![
            line("Add block from catalog", None, Choice::Catalog),
            line("Add label", None, Choice::Label(Labelled::Place(at))),
            add_tag(picture),
            line("Add note", None, Choice::Note),
            Line::Entry(of_items(Act::Paste, &[])),
            line("Fit graph", Some("Home"), Choice::Fit),
        ],
        Some(Hit::Block(id) | Hit::ResizeCorner { block: id, .. }) => {
            of_item(picture, id, selection)
        }
        Some(Hit::Wire { wire, .. }) => of_wire(picture, wire),
        // The port of a flag is a part of the flag for the user.
        Some(Hit::Port(port)) if port.block.label().is_some() => {
            let own = Selection::new([port.block.clone()], []);
            let is_selected = selection.blocks().any(|id| *id == port.block);
            let selection = if is_selected { selection } else { &own };
            let mut lines = of_item(picture, &port.block, selection);
            if picture.wire(port).is_some() {
                lines.push(Line::Entry(disconnect(port)));
            }
            lines
        }
        Some(Hit::Port(port)) => of_port(picture, port),
    }
}

fn line(label: impl Into<String>, key: Option<&'static str>, choice: Choice) -> Line {
    Line::Entry(entry(label, key, choice))
}

fn dimmed(label: impl Into<String>, reason: impl Into<String>) -> Line {
    Line::Dimmed {
        label: label.into(),
        reason: reason.into(),
    }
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
        Some(line(label, Some(key), Choice::Do(action)))
    };
    let rename = |label| line(label, Some("F2"), Choice::Rename(id.clone()));
    // These are about one item, whatever else is selected.
    let mut lines = match id {
        ItemId::Note(_) => vec![rename("Edit text")],
        ItemId::Outport(_) => vec![rename("Rename")],
        ItemId::Inport(name) => {
            let mut lines = vec![rename("Rename")];
            let port = PortId::Output(name.clone());
            lines.extend(of_source(picture, &WireId::new(id.clone(), port)));
            lines
        }
        ItemId::Block(name) => {
            let mut lines = Vec::new();
            if picture.project().target(picture.path(), name).is_some() {
                lines.push(line("Open graph", None, Choice::Open(name.to_string())));
            }
            lines.push(rename("Rename"));
            let block = picture.graph().and_then(|graph| graph.blocks.get(name));
            let is_sized = block.is_some_and(|block| block.size.is_some());
            if is_sized && picture.symbol(name).is_none() {
                let choice = Choice::DefaultSize(name.to_string());
                lines.push(line("Default size", None, choice));
            }
            lines
        }
        ItemId::Label(name) => {
            vec![
                rename("Rename"),
                line(ADD_TAG, None, Choice::TagBeside(id.clone())),
                readers(picture, name),
                to_wires(picture, name),
            ]
        }
        ItemId::Tag { label, .. } => {
            let show = Choice::Show(ItemId::Label(label.clone()));
            vec![
                line(GO_TO_LABEL, None, show),
                line(ADD_TAG, None, Choice::TagBeside(id.clone())),
                rename(RENAME_LABEL),
            ]
        }
    };
    if matches!(id, ItemId::Block(_)) || id.label().is_some() {
        lines.extend(act("Rotate", "R", Verb::Rotate));
        lines.extend(act("Flip", "F", Verb::Flip));
    }
    let mut items: Vec<ItemId> = selection.blocks().cloned().collect();
    items.sort_unstable();
    let acts = Act::ALL.into_iter().filter(|act| *act != Act::Paste);
    let acts = acts.filter(|act| act.missing(&items).is_none());
    let (arrange, acts): (Vec<Act>, Vec<Act>) = acts.partition(|act| act.is_arrangement());
    let acts = acts.into_iter();
    lines.extend(acts.map(|act| Line::Entry(of_items(act, &items))));
    if !arrange.is_empty() {
        let arrange = arrange.into_iter().map(|act| of_items(act, &items));
        lines.push(Line::Group {
            label: ARRANGE,
            entries: arrange.collect(),
        });
    }
    let blocks = items.iter().filter_map(|item| match item {
        ItemId::Block(name) => Some(name.clone()),
        _ => None,
    });
    let blocks: Vec<_> = blocks.collect();
    if !blocks.is_empty() {
        lines.push(line("Simulate", None, Choice::Simulate(blocks)));
    }
    let count = selection.blocks().len() + selection.wires().len();
    let label = match count {
        0 | 1 => format!("Delete {}", shown(std::slice::from_ref(id))),
        count => format!("Delete {count} items"),
    };
    lines.extend(act(&label, "Delete", Verb::Delete));
    lines
}

/// Entry that adds a tag.
const ADD_TAG: &str = "Add tap";
/// Entries of a tag and of an output for the label.
const GO_TO_LABEL: &str = "Go to label";
const RENAME_LABEL: &str = "Rename label";

/// Returns the lines of an output or an inport for the label of its signal, which has one
/// at most.
fn of_source(picture: &Picture, source: &WireId) -> Vec<Line> {
    let label = picture.label_of(source).map(Arc::<str>::from);
    let mut lines = match &label {
        Some(label) => {
            let item = ItemId::Label(label.clone());
            vec![
                line(GO_TO_LABEL, None, Choice::Show(item.clone())),
                line(ADD_TAG, None, Choice::Tag(label.clone())),
                line(RENAME_LABEL, None, Choice::Rename(item)),
            ]
        }
        None => {
            let choice = Choice::Label(Labelled::Output(source.clone()));
            vec![line("Add label", None, choice)]
        }
    };
    let mut wires = picture.wires();
    let is_direct = wires.any(|(target, from)| from == source && target.block.label().is_none());
    lines.push(match (is_direct, &label) {
        (false, _) => dimmed(REPLACE_WIRES, "No direct wire"),
        (true, Some(_)) => {
            let (source, reader) = (source.clone(), None);
            line(REPLACE_WIRES, None, Choice::Tags { source, reader })
        }
        (true, None) => {
            let choice = Choice::Label(Labelled::Wires(source.clone()));
            line(REPLACE_WIRES, None, choice)
        }
    });
    lines.extend(plot(source, picture.start_type(source)));
    lines
}

/// Returns the lines that show the signal at the start of a wire over time. The type is `None`
/// when it is not known.
fn plot(start: &WireId, link_type: Option<LinkType>) -> Vec<Line> {
    const PLOT: &str = "Plot signal";
    const RECORD: &str = "Record in simulation";
    let Some(start) = reference(start) else {
        return Vec::new();
    };
    let record = match link_type {
        Some(LinkType::Value(ValueType::Float | ValueType::Bool)) | None => {
            line(RECORD, None, Choice::Record(start.clone()))
        }
        Some(_) => dimmed(RECORD, "No float or bool"),
    };
    let plot = match link_type {
        Some(LinkType::Value(_)) | None => line(PLOT, None, Choice::Plot(start)),
        Some(_) => dimmed(PLOT, "Signal without single value"),
    };
    vec![plot, record]
}

/// Returns the line of an empty place with a new tag for each label.
fn add_tag(picture: &Picture) -> Line {
    let labels = picture.graph().into_iter().flat_map(|graph| &graph.labels);
    let mut names: Vec<Arc<str>> = labels.map(|label| label.name().into()).collect();
    if names.is_empty() {
        return dimmed(ADD_TAG, "No label in graph");
    }
    names.sort_unstable();
    let entries = names.into_iter().map(|label| {
        let text = format!("Tap label {label}");
        entry(text, None, Choice::Tag(label))
    });
    Line::Group {
        label: ADD_TAG,
        entries: entries.collect(),
    }
}

/// Returns the line with the readers of a label, which leads to their tags.
fn readers(picture: &Picture, label: &str) -> Line {
    const LABEL: &str = "Readers";
    let tags = picture.readers(label).into_iter();
    let entries = tags.flat_map(|(tag, readers)| {
        let readers = readers.into_iter();
        readers.map(move |reader| entry(reader.to_string(), None, Choice::Show(tag.clone())))
    });
    let entries: Vec<Entry> = entries.collect();
    if entries.is_empty() {
        return dimmed(LABEL, "No reader");
    }
    Line::Group {
        label: LABEL,
        entries,
    }
}

fn to_wires(picture: &Picture, label: &Arc<str>) -> Line {
    const LABEL: &str = "Replace by wires";
    match picture.wire(&label_end(label)) {
        Some(_) => line(LABEL, None, Choice::Wires(label.clone())),
        None => dimmed(LABEL, "Missing source"),
    }
}

/// Returns the line with the labels that an input or an outport can read.
fn connect(picture: &Picture, target: &WireId) -> Line {
    const LABEL: &str = "Connect to label";
    let labels = picture.graph().into_iter().flat_map(|graph| &graph.labels);
    let present = picture
        .source(target)
        .and_then(|source| source.block.label());
    let labels = labels.filter(|label| present.is_none_or(|own| **own != *label.name()));
    let mut is_any = false;
    let fitting = labels.filter(|label| {
        is_any = true;
        match &label.source {
            Some(source) => picture.can_wire(&start(&source.from.value), target),
            // The source comes later.
            None => true,
        }
    });
    let mut names: Vec<Arc<str>> = fitting.map(|label| label.name().into()).collect();
    names.sort_unstable();
    if names.is_empty() {
        let reason = match is_any {
            true => "No label of fitting type",
            false => "No other label in graph",
        };
        return dimmed(LABEL, reason);
    }
    let entries = names.into_iter().map(|label| {
        let choice = Choice::Connect {
            label: label.clone(),
            target: target.clone(),
        };
        entry(&*label, None, choice)
    });
    Line::Group {
        label: LABEL,
        entries: entries.collect(),
    }
}

fn of_items(act: Act, items: &[ItemId]) -> Entry {
    Entry {
        label: act.label().to_owned(),
        key: act.key(),
        choice: Choice::Items(act, items.to_vec()),
    }
}

/// Entry of a wire that puts a label in its place.
const REPLACE_WIRE: &str = "Replace by label";
/// Entry of an output that does the same for its direct wires.
const REPLACE_WIRES: &str = "Replace wires by label";

fn of_wire(picture: &Picture, wire: &WireId) -> Vec<Line> {
    let mut lines = Vec::new();
    let Some((source, bends)) = picture.wire(wire) else {
        return lines;
    };
    if !bends.is_empty() {
        let action = Action::ClearRoute { wire: wire.clone() };
        lines.push(line("Route automatically", None, Choice::Do(action)));
    }
    let label = source.block.label().or(wire.block.label());
    lines.push(match label {
        Some(label) => dimmed(REPLACE_WIRE, format!("Wire of label {label}")),
        None => {
            let (source, target) = (source.clone(), wire.clone());
            let choice = match picture.label_of(&source) {
                Some(_) => Choice::Tags {
                    source,
                    reader: Some(target),
                },
                None => Choice::Label(Labelled::Wire { source, target }),
            };
            line(REPLACE_WIRE, None, choice)
        }
    });
    lines.extend(plot(source, picture.link_type(wire)));
    lines.push(Line::Entry(disconnect(wire)));
    lines
}

fn disconnect(wire: &WireId) -> Entry {
    let action = Action::Disconnect { wire: wire.clone() };
    let label = format!("Disconnect {}", shown_end(wire));
    entry(label, None, Choice::Do(action))
}

/// Returns the labels of a port, its sides, as the user sees them, and the end of its
/// wire. An input without a wire has no side of its own in the file.
fn of_port(picture: &Picture, port: &WireId) -> Vec<Line> {
    let mut lines = Vec::new();
    let has_wire = picture.wire(port).is_some();
    match &port.port {
        PortId::Input(_) => lines.push(connect(picture, port)),
        PortId::Output(_) => lines.extend(of_source(picture, port)),
    }
    if let ItemId::Block(name) = &port.block
        && let Some(block) = picture.graph().and_then(|graph| graph.blocks.get(name))
    {
        let present = match &port.port {
            PortId::Input(input) => block
                .inputs
                .get(input)
                .and_then(|input| match &input.source {
                    nf_core::model::Source::Wire { side, .. } => Some(*side),
                    nf_core::model::Source::Param(_) | nf_core::model::Source::Open => None,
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
                lines.push(line(format!("Port on side {shown}"), None, choice));
            }
        }
    }
    if has_wire {
        lines.push(Line::Entry(disconnect(port)));
    } else if picture.is_open_input(port) {
        let action = Action::Disconnect { wire: port.clone() };
        lines.push(line(remove_input(port), None, Choice::Do(action)));
    }
    lines
}
