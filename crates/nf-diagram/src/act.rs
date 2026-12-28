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

//! Actions on several items at once: the clipboard, the arrangement, and a new
//! graph from blocks.

use std::fmt;
use std::sync::Arc;

use egui_flowgraph::geom::{Alignment, Axis, Point};
use nf_app::{GraphOwner, KeptValue, PastedCut, PastedParam, Snapshot};
use nf_core::model::{HierarchicalName, Name};

use crate::edit::{self, Edit, Refusal, shown_end};
use crate::picture::{ItemId, Picture, PortId, WireId};

/// Line of a menu that has the actions on the places of items.
pub const ARRANGE: &str = "Arrange";

/// Action on the selected items. [`Act::Paste`] is about those of the clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Copy,
    Cut,
    Paste,
    Duplicate,
    Align(Alignment),
    /// Makes the gaps between the items equal.
    Distribute(Axis),
    /// Moves the blocks into a new graph.
    Subsystem,
}

impl Act {
    pub const ALL: [Self; 13] = [
        Self::Copy,
        Self::Cut,
        Self::Paste,
        Self::Duplicate,
        Self::Subsystem,
        Self::Align(Alignment::Left),
        Self::Align(Alignment::CenterX),
        Self::Align(Alignment::Right),
        Self::Align(Alignment::Top),
        Self::Align(Alignment::CenterY),
        Self::Align(Alignment::Bottom),
        Self::Distribute(Axis::X),
        Self::Distribute(Axis::Y),
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Copy => "Copy",
            Self::Cut => "Cut",
            Self::Paste => "Paste",
            Self::Duplicate => "Duplicate",
            Self::Align(Alignment::Left) => "Align left",
            Self::Align(Alignment::CenterX) => "Align on vertical centre line",
            Self::Align(Alignment::Right) => "Align right",
            Self::Align(Alignment::Top) => "Align top",
            Self::Align(Alignment::CenterY) => "Align on horizontal centre line",
            Self::Align(Alignment::Bottom) => "Align bottom",
            Self::Distribute(Axis::X) => "Distribute across",
            Self::Distribute(Axis::Y) => "Distribute down",
            Self::Subsystem => "Create subsystem",
        }
    }

    /// Returns whether the action only moves items. Menus have these behind one line,
    /// [`ARRANGE`].
    pub fn is_arrangement(self) -> bool {
        matches!(self, Self::Align(_) | Self::Distribute(_))
    }

    /// Returns the letter of the key, which goes with the command key.
    pub fn letter(self) -> Option<char> {
        match self {
            Self::Copy => Some('C'),
            Self::Cut => Some('X'),
            Self::Paste => Some('V'),
            Self::Duplicate => Some('D'),
            Self::Align(_) | Self::Distribute(_) | Self::Subsystem => None,
        }
    }

    /// Returns the key as a menu shows it.
    pub fn key(self) -> Option<String> {
        let command = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        };
        self.letter().map(|letter| format!("{command}+{letter}"))
    }

    /// Returns what the selection `items` lacks for the action; `None` when it lacks
    /// nothing.
    pub fn missing<'i>(self, items: impl IntoIterator<Item = &'i ItemId>) -> Option<Missing> {
        let (mut all, mut blocks, mut copied) = (0, 0, 0);
        for item in items {
            all += 1;
            blocks += usize::from(matches!(item, ItemId::Block(_)));
            copied += usize::from(is_copied(item));
        }
        match self {
            Self::Paste => None,
            Self::Copy | Self::Cut | Self::Duplicate => (copied == 0).then_some(Missing::Content),
            Self::Align(_) => (all < 2).then_some(Missing::Two),
            Self::Distribute(_) => (all < 3).then_some(Missing::Three),
            Self::Subsystem => (blocks == 0).then_some(Missing::Block),
        }
    }
}

/// What a selection lacks for an [`Act`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// Block, label, tag or note, the items that a copy has.
    Content,
    Block,
    /// Second item.
    Two,
    /// Third item.
    Three,
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Content => "block, label or note",
            Self::Block => "block",
            Self::Two => "two items",
            Self::Three => "three items",
        })
    }
}

/// Returns whether a copy takes the item. A port is a part of the interface of its
/// graph and stays.
pub(crate) fn is_copied(item: &ItemId) -> bool {
    match item {
        ItemId::Block(_) | ItemId::Label(_) | ItemId::Tag { .. } | ItemId::Note(_) => true,
        ItemId::Inport(_) | ItemId::Outport(_) => false,
    }
}

/// Text for the clipboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copied {
    pub text: String,
    /// Number of blocks, labels, tags and notes in the text.
    pub count: usize,
    /// Number of selected ports, which are not in the text.
    pub ports: usize,
    /// Params whose values are not in the text, since they differ between the instances
    /// of the graph.
    pub omitted: Vec<HierarchicalName>,
}

/// What a paste changes about the items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pasted {
    /// Number of new blocks, labels, tags and notes.
    pub count: usize,
    /// Params that the graph gets.
    pub params: Vec<PastedParam>,
    /// Inputs and params of the new blocks without a source, as `<block>.<input>`.
    pub open: Vec<String>,
    /// Tags as `<label>.<tag>` that the graph does not get, since it has no label for them.
    pub left_tags: Vec<String>,
    /// Params in the original of a duplicate whose values differ between the instances of
    /// the graph. The new blocks have the defaults.
    pub omitted: Vec<HierarchicalName>,
    /// Params of the graph with another value than in the text.
    pub kept: Vec<KeptValue>,
    /// Cut of the items; `None` for a copy. The edit has neither its wires nor its stages:
    /// only the undo history tells which can come back.
    pub cut: Option<PastedCut>,
}

/// Blocks that become a graph as soon as it has a name. They are those of the picture
/// in which the user chose them.
#[derive(Debug, Clone)]
pub struct Subsystem {
    picture: Arc<Picture>,
    blocks: Vec<Name>,
}

impl PartialEq for Subsystem {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.picture, &other.picture) && self.blocks == other.blocks
    }
}

impl Subsystem {
    pub(crate) fn new(picture: &Arc<Picture>, items: &[ItemId]) -> Self {
        let blocks = items.iter().filter_map(|item| match item {
            ItemId::Block(name) => Name::new(name),
            _ => None,
        });
        Self {
            picture: picture.clone(),
            blocks: blocks.collect(),
        }
    }

    /// Returns the project path of the graph that has the blocks.
    pub fn graph(&self) -> &str {
        self.picture.path()
    }

    pub fn blocks(&self) -> &[Name] {
        &self.blocks
    }

    /// Returns a name that no graph of the project, no block and no label has.
    pub fn free_name(&self) -> String {
        let project = self.picture.project().project();
        let graph = self.picture.graph();
        let is_used = |name: &str| {
            project.graphs().any(|(own, _)| **own == *name)
                || graph.is_some_and(|graph| {
                    graph.blocks.get(name).is_some() || graph.labels.get(name).is_some()
                })
        };
        let name = edit::free_name("subsystem", is_used);
        name.map_or(String::new(), |name| name.to_string())
    }

    /// Returns the edit that moves the blocks into the graph `name`. Its instance has
    /// the same name and is selected.
    pub fn edit(&self, name: &str) -> Result<Edit, Refusal> {
        let name = Name::new(name).ok_or_else(|| Refusal::Name(name.to_owned()))?;
        Ok(edit::subsystem(&self.picture, &self.blocks, &name))
    }
}

/// Label that a graph gets as soon as it has a name. The graph is the one of the picture
/// in which the user asked for the label.
#[derive(Debug, Clone)]
pub struct Labelling {
    picture: Arc<Picture>,
    subject: Labelled,
}

/// What a new label is for.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Labelled {
    /// Nothing yet: a label without a source near a place.
    Place(Point),
    /// Output or inport that feeds the label.
    Output(WireId),
    /// Every direct wire of an output or an inport, which the label replaces.
    Wires(WireId),
    /// One direct wire of `source`.
    Wire { source: WireId, target: WireId },
}

impl PartialEq for Labelling {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.picture, &other.picture) && self.subject == other.subject
    }
}

impl Labelling {
    pub(crate) fn new(picture: &Arc<Picture>, subject: Labelled) -> Self {
        Self {
            picture: picture.clone(),
            subject,
        }
    }

    /// Returns the project path of the graph that gets the label.
    pub fn graph(&self) -> &str {
        self.picture.path()
    }

    /// Returns what the user does, as the title of the question.
    pub fn title(&self) -> &'static str {
        match self.subject {
            Labelled::Place(_) | Labelled::Output(_) => "Add label",
            Labelled::Wires(_) => "Replace wires by label",
            Labelled::Wire { .. } => "Replace wire by label",
        }
    }

    /// Returns what the label is for, as a sentence.
    pub fn description(&self) -> String {
        match &self.subject {
            Labelled::Place(_) => "The label has no source yet.".to_owned(),
            Labelled::Output(source) => format!("The label reads {}.", shown_end(source)),
            Labelled::Wires(source) => format!(
                "The label takes the place of the direct wires from {}.",
                shown_end(source)
            ),
            Labelled::Wire { source, target } => format!(
                "The label takes the place of the wire from {} to {}.",
                shown_end(source),
                shown_end(target)
            ),
        }
    }

    /// Returns a free name after the source of the label.
    pub fn free_name(&self) -> String {
        let source = match &self.subject {
            Labelled::Place(_) => None,
            Labelled::Output(source) | Labelled::Wires(source) => Some(source),
            Labelled::Wire { source, .. } => Some(source),
        };
        let base = source.map_or_else(|| "label".to_owned(), |source| self.name_of(source));
        let (project, path) = (self.picture.project(), self.picture.path());
        let name = project.free_label(path, &base);
        name.map_or(String::new(), |name| name.to_string())
    }

    /// Returns the name of an output, with its block when that has no other output.
    fn name_of(&self, source: &WireId) -> String {
        let (PortId::Input(port) | PortId::Output(port)) = &source.port;
        let block = self.picture.block(&source.block);
        let is_output = |port: &PortId| matches!(port, PortId::Output(_));
        let outputs = block.map_or(0, |block| {
            block.ports.iter().filter(|p| is_output(&p.id)).count()
        });
        match &source.block {
            ItemId::Block(name) if outputs == 1 => format!("{name}_{port}"),
            _ => port.to_string(),
        }
    }

    /// Returns the edit that adds the label `name` and selects it.
    pub fn edit(&self, name: &str) -> Result<Option<Edit>, Refusal> {
        let name = Name::new(name).ok_or_else(|| Refusal::Name(name.to_owned()))?;
        let picture = &self.picture;
        Ok(match &self.subject {
            Labelled::Place(near) => edit::add_label(picture, &name, *near),
            Labelled::Output(source) => edit::label_output(picture, source, &name),
            Labelled::Wires(source) => edit::wires_to_label(picture, source, None, &name),
            Labelled::Wire { source, target } => {
                edit::wires_to_label(picture, source, Some(target), &name)
            }
        })
    }
}

/// Empty graph that a project gets as soon as it has a name. The project is the one
/// that the user saw when the question for the name appeared.
#[derive(Debug, Clone)]
pub struct NewGraph {
    project: Snapshot,
}

impl NewGraph {
    pub fn new(project: Snapshot) -> Self {
        Self { project }
    }

    /// Returns a name that no graph of the project has, neither its file.
    pub fn free_name(&self) -> String {
        let is_used = |name: &str| {
            let file = format!("{name}.nfgraph");
            self.project.graphs().iter().any(|graph| {
                let is_named =
                    matches!(graph.owner, GraphOwner::Project { name: own } if own == name);
                is_named || graph.path.eq_ignore_ascii_case(&file)
            })
        };
        let name = edit::free_name("graph", is_used);
        name.map_or(String::new(), |name| name.to_string())
    }

    /// Returns the edit that adds the graph `name`.
    pub fn edit(&self, name: &str) -> Result<Edit, Refusal> {
        let name = Name::new(name).ok_or_else(|| Refusal::Name(name.to_owned()))?;
        Ok(edit::new_graph(&self.project, name))
    }
}
