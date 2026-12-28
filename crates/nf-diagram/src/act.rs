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

use egui_flowgraph::geom::{Alignment, Axis};
use nf_app::{GraphOwner, KeptValue, PastedCut, PastedParam, Snapshot};
use nf_core::model::{HierarchicalName, Name};

use crate::edit::{self, Edit, Refusal};
use crate::picture::{ItemId, Picture};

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
    /// Block or note, the items that a copy has.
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
            Self::Content => "block or note",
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
        ItemId::Block(_) | ItemId::Note(_) => true,
        ItemId::Inport(_) | ItemId::Outport(_) => false,
    }
}

/// Text for the clipboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copied {
    pub text: String,
    /// Number of blocks and notes in the text.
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
    /// Number of new blocks and notes.
    pub count: usize,
    /// Params that the graph gets.
    pub params: Vec<PastedParam>,
    /// Inputs and params of the new blocks without a source, as `<block>.<input>`.
    pub open: Vec<String>,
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
            ItemId::Note(_) | ItemId::Inport(_) | ItemId::Outport(_) => None,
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

    /// Returns a name that neither a graph of the project nor a block has.
    pub fn free_name(&self) -> String {
        let project = self.picture.project().project();
        let graph = self.picture.graph();
        let is_used = |name: &str| {
            project.graphs().any(|(own, _)| **own == *name)
                || graph.is_some_and(|graph| graph.blocks.get(name).is_some())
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
