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

//! Translation of what the user does on a canvas into commands.
//!
//! The functions change nothing and need no window. They read the picture that the
//! user acted in, and its state of the project.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;

use egui_flowgraph::Event;
use egui_flowgraph::geom::{
    self, DEFAULT_STUB, Diagram as _, Point, Rect, RouteChange, Scene, Vec2,
};
use nf_app::command::{Command, NewBlockKind, Setting};
use nf_app::{
    Copying, GraphCopy, Part, PeripheralEdit, Revisions, Selection, SlotChange, Snapshot,
    UnsetValue,
};
use nf_core::Shown;
use nf_core::model::{self, At, HierarchicalName, Name, Orientation, Side, Size, WireReference};

use crate::act::{Act, Copied, Missing, Pasted, is_copied};
use crate::canvas::GRID;
use crate::picture::{ItemId, Picture, PortId, WireId};

/// Action of the user on the widget.
pub(crate) type Action = Event<ItemId, PortId, WireId>;

/// Commands of one action of the user, which are one step of the history.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    /// Description of the step.
    pub label: String,
    pub commands: Vec<Command>,
    /// Files that the user saw. The commands are meant for this state only.
    pub revisions: Revisions,
    /// Items that are selected afterwards; an empty list leaves the selection.
    pub select: Vec<ItemId>,
    /// Values that params lose with the edit or do not get, for a message.
    pub unset: Vec<UnsetValue>,
    /// Resources that slots of peripherals lose with the edit, for a message.
    pub slots: Vec<SlotChange>,
}

impl Edit {
    /// Returns the edit of something beside the graphs, which leaves the selection.
    pub fn new(label: String, commands: Vec<Command>, revisions: Revisions) -> Self {
        Self {
            label,
            commands,
            revisions,
            select: Vec::new(),
            unset: Vec::new(),
            slots: Vec::new(),
        }
    }
}

/// Reason why an action has no commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The file has no outport without a source.
    OutportSource(String),
    /// The file has no bends for the wire of an outport.
    OutportRoute(String),
    /// The file has no orientation for the items.
    Orientation,
    Name(String),
    /// The canvas shows another graph than the one that the part was taken for.
    OtherGraph,
    /// The project has no such part.
    Part(String),
    /// The graph of the part contains the graph that would take it.
    Recursive(String),
    /// The action needs something else to be selected.
    Selection(Missing),
    /// The project cannot give or take the copy.
    Copy(nf_app::Error),
}

impl From<nf_app::Error> for Refusal {
    fn from(error: nf_app::Error) -> Self {
        Self::Copy(error)
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutportSource(name) => write!(
                f,
                "[edit error]: Cannot disconnect outport {name}, source required"
            ),
            Self::OutportRoute(name) => write!(
                f,
                "[edit error]: Cannot route wire of outport {name}, automatic only"
            ),
            Self::Orientation => f.write_str("[edit error]: Cannot turn selection, expected block"),
            Self::Name(name) => write!(f, "[edit error]: Invalid name {}", Shown(name)),
            Self::OtherGraph => {
                f.write_str("[conflict error]: Cannot add block, other graph shown")
            }
            Self::Part(name) => write!(f, "[edit error]: Unknown module or graph {name}"),
            Self::Recursive(name) => {
                write!(f, "[edit error]: Cannot add block, recursive graph {name}")
            }
            Self::Selection(expected) => {
                write!(f, "[edit error]: Expected {expected} in selection")
            }
            Self::Copy(error) => error.fmt(f),
        }
    }
}

/// Result of a translation; `None` for an action that changes nothing.
pub type Translated = Result<Option<Edit>, Refusal>;

/// Returns whether an action changes the graph.
pub(crate) fn is_change(action: &Action) -> bool {
    match action {
        Event::Move { .. }
        | Event::Resize { .. }
        | Event::Rotate { .. }
        | Event::Flip { .. }
        | Event::Delete { .. }
        | Event::Connect { .. }
        | Event::Reconnect { .. }
        | Event::Disconnect { .. }
        | Event::SetRoute { .. }
        | Event::ClearRoute { .. } => true,
        Event::SelectionChanged
        | Event::Open { .. }
        | Event::ContextMenu { .. }
        | Event::Copy { .. }
        | Event::Cut { .. }
        | Event::Duplicate { .. }
        | Event::Paste { .. } => false,
    }
}

/// Translates an action of the widget in a picture.
pub(crate) fn translate(picture: &Picture, action: &Action) -> Translated {
    let writer = Writer(picture);
    match action {
        Event::Move {
            blocks,
            offset,
            routes,
        } => Ok(writer.move_items(blocks, *offset, routes)),
        Event::Resize {
            block,
            rect,
            routes,
        } => Ok(writer.resize(block, rect, routes)),
        Event::Rotate { blocks } => writer.turn(blocks, Turn::Rotate),
        Event::Flip { blocks } => writer.turn(blocks, Turn::Flip),
        Event::Delete { blocks, wires } => writer.delete(blocks, wires),
        Event::Connect { source, target } => Ok(writer.connect(source, target)),
        Event::Reconnect {
            wire,
            source,
            target,
        } => writer.reconnect(wire, source, target),
        Event::Disconnect { wire } => writer.disconnect(wire),
        Event::SetRoute { wire, bends } => writer.route(wire, bends),
        Event::ClearRoute { wire } => writer.route(wire, &[]),
        Event::SelectionChanged
        | Event::Open { .. }
        | Event::ContextMenu { .. }
        | Event::Copy { .. }
        | Event::Cut { .. }
        | Event::Duplicate { .. }
        | Event::Paste { .. } => Ok(None),
    }
}

/// Edits that a form beside the canvas makes.
impl Picture {
    /// Returns commands for the graph as an edit of what the picture shows. For
    /// commands that leave the ports of the blocks where they are.
    pub fn edit(&self, label: impl Into<String>, commands: Vec<Command>) -> Edit {
        Writer(self).edit(label.into(), commands)
    }

    /// Gives an item another name, or a note another text.
    pub fn rename(&self, item: &ItemId, to: &str) -> Translated {
        Writer(self).rename(item, to)
    }

    /// Lets an input read a param of the graph in place of its present source, or
    /// takes the source away.
    pub fn bind_input(&self, block: &str, input: &str, param: Option<&str>) -> Option<Edit> {
        Writer(self).bind_input(block, input, param)
    }

    /// Removes the binding of a param of an instance. The param keeps its value.
    pub fn unbind(&self, block: &Name, param: &Name) -> Edit {
        let unbinding = self.project().unbind(self.path(), block, param);
        let label = format!("Unbind {block}/{param}");
        let mut edit = Writer(self).edit(label, unbinding.commands);
        edit.revisions.extend(unbinding.revisions);
        edit.unset = unbinding.unset;
        edit
    }

    /// Returns the edit of a peripheral; `None` when it changes nothing.
    pub fn edit_peripheral(&self, label: String, change: PeripheralEdit) -> Option<Edit> {
        if change.commands.is_empty() {
            return None;
        }
        let mut edit = Writer(self).edit(label, change.commands);
        edit.revisions.extend(change.revisions);
        edit.slots = change.changes;
        Some(edit)
    }

    /// Adds an inport at a free place, with a free name.
    pub fn add_inport(&self) -> Option<Edit> {
        Writer(self).add_inport()
    }

    /// Adds an outport with the source `from` at a free place, with a free name.
    pub fn add_outport(&self, from: WireReference) -> Option<Edit> {
        Writer(self).add_outport(from)
    }

    /// Adds a note at the nearest free place to `near`, or below the graph.
    pub fn add_note(&self, near: Option<Point>) -> Option<Edit> {
        Writer(self).add_note(near)
    }
}

/// Returns `base` or a numbered form of it that is not in use.
pub fn free_name(base: &str, is_used: impl Fn(&str) -> bool) -> Option<Name> {
    let numbered = (2..).map(|number| format!("{base}_{number}"));
    let mut names = std::iter::once(base.to_owned()).chain(numbered);
    names
        .find(|name| !is_used(name))
        .and_then(|name| Name::new(&name))
}

/// Gives a block the size of its ports.
pub(crate) fn default_size(picture: &Picture, block: &str) -> Option<Edit> {
    Writer(picture).default_size(block)
}

/// Puts a port on a side of its block, given for a block that faces right.
pub(crate) fn set_side(picture: &Picture, port: &WireId, side: Side) -> Option<Edit> {
    Writer(picture).set_side(port, side)
}

/// Aligns or distributes items.
pub(crate) fn arrange(picture: &Picture, items: &[ItemId], act: Act) -> Option<Edit> {
    Writer(picture).arrange(items, act)
}

/// Copies the blocks and the notes among the items.
pub(crate) fn copy(picture: &Picture, items: &[ItemId]) -> Result<Copied, Refusal> {
    Ok(copied(Writer(picture).copy(items, Snapshot::copy)?, items))
}

/// [`Snapshot::copy`] or [`Snapshot::cut`].
type CopyItems = fn(&Snapshot, &str, &Selection<'_>) -> Result<Copying, nf_app::Error>;

fn copied(copying: Copying, items: &[ItemId]) -> Copied {
    Copied {
        text: copying.copy.to_text(),
        count: copying.copy.count(),
        ports: items.iter().filter(|item| !is_copied(item)).count(),
        omitted: copying.omitted,
    }
}

/// Copies the blocks and the notes among the items, and removes them with their
/// wires. The other items stay, since the copy does not have them.
pub(crate) fn cut(picture: &Picture, items: &[ItemId]) -> Result<(Edit, Copied), Refusal> {
    let copying = Writer(picture).copy(items, Snapshot::cut)?;
    // The removal takes the values along, so these have to be the ones in the text.
    let sources = copying.revisions.clone();
    let copied = copied(copying, items);
    let items: Vec<ItemId> = items.iter().filter(|i| is_copied(i)).cloned().collect();
    let edit = Writer(picture).delete(&items, &[])?;
    let label = format!("Cut {}", shown(&items));
    let mut edit = edit.ok_or(Refusal::Selection(Missing::Content))?;
    edit.revisions.extend(sources);
    Ok((Edit { label, ..edit }, copied))
}

/// Adds the items of a text around `near`.
pub(crate) fn paste(picture: &Picture, text: &str, near: Point) -> Result<(Edit, Pasted), Refusal> {
    Writer(picture).paste("Paste", &GraphCopy::parse(text)?, near)
}

/// Adds a copy of items beside them.
pub(crate) fn duplicate(picture: &Picture, items: &[ItemId]) -> Result<(Edit, Pasted), Refusal> {
    let writer = Writer(picture);
    let copying = writer.copy(items, Snapshot::copy)?;
    let copied = items.iter().filter(|item| is_copied(item));
    let rects = copied.filter_map(|item| Some(picture.block(item)?.rect));
    let around = rects.reduce(|all, rect| all.union(&rect));
    let near = around.map_or(Point::new(0.0, 0.0), |rect| rect.center());
    let (edit, pasted) = writer.paste("Duplicate", &copying.copy, near)?;
    // A param of the graph is the same one for the new blocks.
    let is_inner = |name: &HierarchicalName| name.contains('/');
    let omitted = copying.omitted.into_iter().filter(is_inner).collect();
    Ok((edit, Pasted { omitted, ..pasted }))
}

/// Moves blocks into the new graph `name`.
pub(crate) fn subsystem(picture: &Picture, blocks: &[Name], name: &Name) -> Edit {
    let command = Command::CreateSubsystem {
        graph: picture.path().to_owned(),
        blocks: blocks.to_vec(),
        name: name.clone(),
        new_graph: name.clone(),
        path: None,
        at: None,
    };
    let edit = picture.edit(format!("Create subsystem {name}"), vec![command]);
    let select = vec![ItemId::Block(name.as_str().into())];
    Edit { select, ..edit }
}

/// Adds the empty graph `name` to a project.
pub(crate) fn new_graph(project: &Snapshot, name: Name) -> Edit {
    Edit {
        label: format!("Add graph {name}"),
        commands: vec![Command::AddGraph { name, path: None }],
        revisions: project.own_revisions(),
        select: Vec::new(),
        unset: Vec::new(),
        slots: Vec::new(),
    }
}

/// Module or graph that the user takes from a list to a canvas, with the files
/// that the user saw then.
#[derive(Debug, Clone, PartialEq)]
pub struct Addition {
    kind: NewBlockKind,
    name: String,
    /// Project path of the graph that takes the block.
    graph: String,
    revisions: Revisions,
}

impl Addition {
    /// Takes `part` for the graph of `picture`.
    pub fn new(picture: &Picture, part: &Part<'_>) -> Self {
        let mut revisions = picture.revisions().clone();
        let file = picture.project().part_revision(picture.path(), &part.kind);
        revisions.extend(file);
        Self {
            kind: part.kind.clone(),
            name: part.name.to_owned(),
            graph: picture.path().to_owned(),
            revisions,
        }
    }

    /// Returns the block with its rectangle, centred at `center` or at the nearest
    /// place without another item.
    pub(crate) fn place(
        &self,
        picture: &Picture,
        center: Point,
        grid: f32,
    ) -> Result<(Edit, Rect), Refusal> {
        if picture.path() != self.graph {
            return Err(Refusal::OtherGraph);
        }
        let origin = model::Point { x: 0, y: 0 };
        let project = picture.project();
        let part = project.part_path(&self.graph, &self.kind);
        if part.is_some_and(|part| project.containers(&self.graph).contains(part)) {
            return Err(Refusal::Recursive(self.name.clone()));
        }
        let new = project.new_block(&self.graph, self.kind.clone(), origin);
        let (mut block, size) = new.ok_or_else(|| Refusal::Part(self.name.clone()))?;
        let size = Vec2::new(size.width() as f32, size.height() as f32);
        let snapped = |place: f32| (place / grid).round() * grid;
        let corner = Point::new(
            snapped(center.x - size.x / 2.0),
            snapped(center.y - size.y / 2.0),
        );
        let rect = Rect::from_min_size(corner, size);
        let offset = Scene::new(picture).free_offset(&[rect], center, CLEARANCE, Some(grid));
        let rect = rect.translated(offset);
        block.at = whole(rect.min());
        let edit = Edit {
            label: format!("Add {}", block.name),
            select: vec![ItemId::Block(block.name.as_str().into())],
            commands: vec![Command::AddBlock(block)],
            revisions: self.revisions.clone(),
            unset: Vec::new(),
            slots: Vec::new(),
        };
        Ok((edit, rect))
    }
}

/// Distance of a new block from the others, for the wires between them.
const CLEARANCE: f32 = 20.0;
/// Distance of a new port or note from the items beside it.
const BESIDE: f32 = 100.0;
/// Text of a new note.
const NEW_NOTE: &str = "Note";

/// Returns the place for a port after the last one of its kind.
fn below(last: model::Point) -> Point {
    // Positions in diagrams are far below the limit of exact integers.
    #[allow(clippy::cast_precision_loss)]
    Point::new(last.x as f32, last.y as f32 + 60.0)
}

/// Step of the orientation of a block.
#[derive(Clone, Copy)]
enum Turn {
    /// About the centre, to the next orientation.
    Rotate,
    /// To the opposite orientation.
    Flip,
}

/// Writes the commands for a picture.
struct Writer<'a>(&'a Picture);

impl Writer<'_> {
    fn graph(&self) -> String {
        self.0.path().to_owned()
    }

    fn edit(&self, label: String, commands: Vec<Command>) -> Edit {
        Edit {
            label,
            commands,
            revisions: self.0.revisions().clone(),
            select: Vec::new(),
            unset: Vec::new(),
            slots: Vec::new(),
        }
    }

    /// Adds the removal of the bends that the commands make obsolete, because they
    /// move ports of `blocks`.
    fn with_routes(&self, edit: Edit, blocks: &BTreeSet<&str>) -> Edit {
        self.with_routes_of(edit, |item| {
            block_name(item).is_some_and(|name| blocks.contains(name))
        })
    }

    /// Does the same for ports of the items that `is_changed` names.
    fn with_routes_of(&self, mut edit: Edit, is_changed: impl Fn(&ItemId) -> bool) -> Edit {
        let is_moved = |end: &WireId| is_changed(&end.block);
        let mut wires = self.0.wires();
        let has_bends = |id| self.0.wire(id).is_some_and(|(_, bends)| !bends.is_empty());
        if !wires.any(|(id, source)| (is_moved(id) || is_moved(source)) && has_bends(id)) {
            return edit;
        }
        let (project, path) = (self.0.project(), self.0.path());
        // Commands that do not apply have an error of their own.
        let Some(graph) = project.preview(path, &edit.commands) else {
            return edit;
        };
        let diagrams = project.diagram(path).zip(project.diagram_of(path, &graph));
        if let Some((before, after)) = diagrams {
            let routes = Scene::new(&after).simplified_routes(&Scene::new(&before), DEFAULT_STUB);
            let routes = routes.iter().filter_map(|route| {
                let nf_layout::NodeId::Block(block) = route.wire.block else {
                    return None;
                };
                self.set_via(block, route.wire.port.name(), &route.bends)
            });
            // A wire that the commands route already has moved as a whole. Its bends
            // look new to the scene before.
            let routed: Vec<(Name, Name)> = edit.commands.iter().filter_map(routed).collect();
            let is_open = |route: &Command| {
                let wire = self::routed(route);
                wire.is_none_or(|wire| !routed.contains(&wire))
            };
            let routes: Vec<Command> = routes.filter(is_open).collect();
            edit.commands.extend(routes);
        }
        edit
    }

    fn set_via(&self, block: &str, input: &str, bends: &[Point]) -> Option<Command> {
        Some(Command::SetVia {
            graph: self.graph(),
            block: Name::new(block)?,
            input: Name::new(input)?,
            via: bends.iter().copied().map(whole).collect(),
        })
    }

    /// Returns the commands for the bends that the widget gives.
    fn routes(&self, routes: &[RouteChange<WireId>]) -> impl Iterator<Item = Command> {
        routes.iter().filter_map(|route| {
            // The file has no bends for the wire of an outport.
            let (block, input) = input(&route.wire)?;
            self.set_via(block, input, &route.bends)
        })
    }

    /// Translates the end of a drag of items.
    ///
    /// Every item gets the same whole movement, so that their distances stay.
    /// `None` when an item is not in the picture, or when nothing moves by a whole
    /// unit.
    fn move_items(
        &self,
        items: &[ItemId],
        offset: Vec2,
        routes: &[RouteChange<WireId>],
    ) -> Option<Edit> {
        let offset = whole(Point::new(offset.x, offset.y));
        if offset == (model::Point { x: 0, y: 0 }) {
            return None;
        }
        let mut commands = Vec::with_capacity(items.len() + routes.len());
        for id in items {
            let block = self.0.block(id)?;
            commands.push(self.place(id, &block.name, shifted(block.position, offset))?);
        }
        commands.extend(self.routes(routes));
        Some(self.edit(format!("Move {}", shown(items)), commands))
    }

    /// Aligns or distributes items. `None` when they have their places already.
    fn arrange(&self, items: &[ItemId], act: Act) -> Option<Edit> {
        let scene = Scene::new(self.0);
        let moves = match act {
            Act::Align(alignment) => scene.align(items, alignment),
            Act::Distribute(axis) => scene.distribute(items, axis),
            Act::Copy | Act::Cut | Act::Paste | Act::Duplicate | Act::Subsystem => return None,
        };
        let moves = moves.iter().map(|moved| {
            let offset = Point::new(moved.offset.x, moved.offset.y);
            (&moved.block, whole(offset))
        });
        let moves: BTreeMap<&ItemId, model::Point> = moves
            .filter(|(_, offset)| *offset != model::Point { x: 0, y: 0 })
            .collect();
        let mut commands = Vec::with_capacity(moves.len());
        for (id, offset) in &moves {
            let block = self.0.block(id)?;
            commands.push(self.place(id, &block.name, shifted(block.position, *offset))?);
        }
        if commands.is_empty() {
            return None;
        }
        // The bends of a wire go with its two ends.
        let carried = self.0.wires().filter_map(|(id, source)| {
            let offset = moves.get(&id.block)?;
            let (_, bends) = self.0.wire(id).filter(|(_, bends)| !bends.is_empty())?;
            if moves.get(&source.block) != Some(offset) {
                return None;
            }
            let (block, input) = input(id)?;
            Some(Command::SetVia {
                graph: self.graph(),
                block: Name::new(block)?,
                input: Name::new(input)?,
                via: bends.iter().map(|b| shifted(whole(*b), *offset)).collect(),
            })
        });
        commands.extend(carried);
        let label = format!("{} of {}", act.label(), shown(items));
        let edit = self.edit(label, commands);
        Some(self.with_routes_of(edit, |item| moves.contains_key(item)))
    }

    /// Copies the blocks and the notes among the items with `copy`.
    fn copy(&self, items: &[ItemId], copy: CopyItems) -> Result<Copying, Refusal> {
        let notes = items.iter().filter_map(|item| match item {
            ItemId::Note(note) => Some(*note),
            ItemId::Inport(_) | ItemId::Block(_) | ItemId::Outport(_) => None,
        });
        let selection = Selection {
            blocks: items.iter().filter_map(block_name).collect(),
            notes: notes.collect(),
            ..Selection::default()
        };
        Ok(copy(self.0.project(), self.0.path(), &selection)?)
    }

    /// Adds the items of a copy around `near`, or at the nearest place where none of
    /// them is on another item. `verb` begins the label.
    fn paste(&self, verb: &str, copy: &GraphCopy, near: Point) -> Result<(Edit, Pasted), Refusal> {
        let (project, path) = (self.0.project(), self.0.path());
        let origin = model::Point { x: 0, y: 0 };
        let first = project.paste(path, copy, origin)?;
        let blocks = first.blocks.iter();
        let blocks = blocks.map(|name| ItemId::Block(name.as_str().into()));
        let items: Vec<ItemId> = first
            .notes
            .clone()
            .map(ItemId::Note)
            .chain(blocks)
            .collect();
        // The size of a block depends on the graph that takes it. Commands that do
        // not apply have an error of their own.
        let is_value = |command: &&Command| matches!(command, Command::SetValue { .. });
        let commands = first.commands.iter().filter(|command| !is_value(command));
        let commands: Vec<Command> = commands.cloned().collect();
        let graph = project.preview(path, &commands);
        let diagram = graph
            .as_ref()
            .and_then(|graph| project.diagram_of(path, graph));
        let new: HashSet<&ItemId> = items.iter().collect();
        let blocks = diagram.iter().flat_map(|diagram| diagram.blocks());
        let rects = blocks.filter(|block| ItemId::of(block.id).is_some_and(|id| new.contains(&id)));
        let rects: Vec<Rect> = rects.map(|block| block.rect).collect();
        let offset = Scene::new(self.0).free_offset(&rects, near, CLEARANCE, Some(GRID));
        let offset = whole(Point::new(offset.x, offset.y));
        let paste = project.paste(path, copy, offset)?;
        // The picture has no labels and tags.
        let count = items.len() + paste.labels.len() + paste.tags.len();
        let shown = match count == items.len() {
            true => shown(&items),
            false => format!("{count} items"),
        };
        let pasted = Pasted {
            count,
            params: paste.params,
            open: paste.open,
            omitted: Vec::new(),
            kept: paste.kept,
            cut: paste.cut,
        };
        let edit = Edit {
            label: format!("{verb} {shown}"),
            commands: paste.commands,
            revisions: paste.revisions,
            select: items,
            unset: paste.unset,
            slots: Vec::new(),
        };
        Ok((edit, pasted))
    }

    /// Returns the command that puts an item to `at`. A note has no name, so the
    /// command names its text.
    fn place(&self, id: &ItemId, name: &str, at: model::Point) -> Option<Command> {
        let graph = self.graph();
        Some(match id {
            ItemId::Note(note) => Command::ChangeNote {
                graph,
                note: *note,
                expect: name.to_owned(),
                text: None,
                at: Some(at),
            },
            ItemId::Block(name) => Command::MoveBlock {
                graph,
                name: Name::new(name)?,
                at,
            },
            ItemId::Inport(name) => Command::ChangeInport {
                graph,
                name: Name::new(name)?,
                quantity: Setting::Keep,
                at: Some(at),
                doc: Setting::Keep,
                index: None,
            },
            ItemId::Outport(name) => Command::ChangeOutport {
                graph,
                name: Name::new(name)?,
                from: None,
                at: Some(at),
                doc: Setting::Keep,
                index: None,
            },
        })
    }

    fn resize(&self, id: &ItemId, rect: &Rect, routes: &[RouteChange<WireId>]) -> Option<Edit> {
        let block = self.0.block(id)?;
        let ItemId::Block(name) = id else {
            return None;
        };
        let (at, end) = (whole(rect.min()), whole(rect.max()));
        let size = Size::new(end.x.checked_sub(at.x)?, end.y.checked_sub(at.y)?)?;
        let mut commands = Vec::new();
        if at != block.position {
            commands.push(self.place(id, &block.name, at)?);
        }
        commands.push(Command::ResizeBlock {
            graph: self.graph(),
            name: Name::new(name)?,
            size: Some(size),
        });
        commands.extend(self.routes(routes));
        Some(self.edit(format!("Resize {name}"), commands))
    }

    fn default_size(&self, name: &str) -> Option<Edit> {
        let resize = Command::ResizeBlock {
            graph: self.graph(),
            name: Name::new(name)?,
            size: None,
        };
        let edit = self.edit(format!("Resize {name}"), vec![resize]);
        Some(self.with_routes(edit, &BTreeSet::from([name])))
    }

    /// Turns the blocks among the items, each at its place.
    fn turn(&self, items: &[ItemId], turn: Turn) -> Translated {
        let mut names: Vec<&str> = items.iter().filter_map(block_name).collect();
        names.sort_unstable();
        if names.is_empty() {
            return Err(Refusal::Orientation);
        }
        let commands = names.iter().filter_map(|name| self.turn_block(name, turn));
        let commands: Vec<Command> = commands.flatten().collect();
        let verb = match turn {
            Turn::Rotate => "Rotate",
            Turn::Flip => "Flip",
        };
        let label = match names.as_slice() {
            [name] => format!("{verb} {name}"),
            names => format!("{verb} {} blocks", names.len()),
        };
        let edit = self.edit(label, commands);
        Ok(Some(self.with_routes(edit, &names.into_iter().collect())))
    }

    fn turn_block(&self, name: &str, turn: Turn) -> Option<Vec<Command>> {
        let id = ItemId::Block(name.into());
        let drawn = self.0.block(&id)?;
        let block = self.0.graph()?.blocks.get(name)?;
        let orientation = geom_orientation(block.orientation);
        let orient = |orientation| Command::OrientBlock {
            graph: self.graph(),
            name: block.name.value.clone(),
            orient: model_orientation(orientation),
        };
        let mut commands = Vec::new();
        match turn {
            Turn::Flip => commands.push(orient(orientation.flipped())),
            Turn::Rotate => {
                let at = whole(drawn.rect.rotated().min());
                if at != block.position {
                    commands.push(self.place(&id, name, at)?);
                }
                commands.push(orient(orientation.rotated()));
                // The default size and the one of a symbol follow the orientation, a
                // stored one does not.
                let size = block.size.filter(|_| drawn.figure().is_none());
                if let Some(At { value: size, .. }) = size {
                    commands.push(Command::ResizeBlock {
                        graph: self.graph(),
                        name: block.name.value.clone(),
                        size: Some(Size::new(size.height(), size.width())?),
                    });
                }
            }
        }
        Some(commands)
    }

    /// Returns the command that takes the wire of an input away.
    fn disconnect_input(&self, wire: &WireId) -> Option<Command> {
        let (block, input) = input(wire)?;
        Some(Command::Disconnect {
            graph: self.graph(),
            block: Name::new(block)?,
            input: Name::new(input)?,
        })
    }

    /// Deletes items with their wires, and single wires.
    fn delete(&self, items: &[ItemId], wires: &[WireId]) -> Translated {
        let is_deleted = |id: &ItemId| items.contains(id);
        let mut single: Vec<&WireId> = wires.iter().filter(|w| !is_deleted(&w.block)).collect();
        single.sort_unstable_by_key(|wire| (&wire.block, &wire.port));
        if let Some(name) = single.iter().find_map(|wire| outport(wire)) {
            return Err(Refusal::OutportSource(name.to_owned()));
        }
        // A block takes the wires that start at it along, an inport is only
        // removed without them.
        let of_inport = self.0.wires().filter(|(id, source)| {
            matches!(source.block, ItemId::Inport(_))
                && is_deleted(&source.block)
                && !is_deleted(&id.block)
                && !single.contains(id)
        });
        let of_inport: Vec<&WireId> = of_inport.map(|(id, _)| id).collect();
        let cut = single.iter().chain(&of_inport).copied();
        let cut: Vec<Command> = cut.filter_map(|wire| self.disconnect_input(wire)).collect();

        let mut sorted: Vec<&ItemId> = items.iter().collect();
        sorted.sort_unstable();
        // The items that read others go first. A note is named by its index, which
        // the removal of an earlier one changes.
        let kind = |wanted: fn(&ItemId) -> bool| {
            let sorted = sorted.iter().rev().copied();
            sorted
                .filter(move |id| wanted(id))
                .filter_map(|id| self.remove(id))
        };
        let outports = kind(|id| matches!(id, ItemId::Outport(_)));
        let blocks = kind(|id| matches!(id, ItemId::Block(_)));
        let inports = kind(|id| matches!(id, ItemId::Inport(_)));
        let notes = kind(|id| matches!(id, ItemId::Note(_)));
        let commands = outports
            .chain(cut)
            .chain(blocks)
            .chain(inports)
            .chain(notes);
        let commands: Vec<Command> = commands.collect();
        if commands.is_empty() {
            return Ok(None);
        }

        let label = match (items, single.as_slice()) {
            ([], [wire]) => format!("Disconnect {}", shown_end(wire)),
            ([], wires) => format!("Disconnect {} wires", wires.len()),
            (items, _) => format!("Delete {}", shown(items)),
        };
        let lost = self
            .0
            .wires()
            .filter(|(id, source)| wires.contains(id) || is_deleted(&source.block));
        let readers = lost.filter_map(|(id, _)| block_name(&id.block)).collect();
        Ok(Some(self.with_routes(self.edit(label, commands), &readers)))
    }

    fn remove(&self, id: &ItemId) -> Option<Command> {
        let graph = self.graph();
        Some(match id {
            ItemId::Note(note) => Command::RemoveNote {
                graph,
                note: *note,
                expect: self.0.block(id)?.name.clone(),
            },
            ItemId::Block(name) => Command::RemoveBlock {
                graph,
                name: Name::new(name)?,
            },
            ItemId::Inport(name) => Command::RemoveInport {
                graph,
                name: Name::new(name)?,
            },
            ItemId::Outport(name) => Command::RemoveOutport {
                graph,
                name: Name::new(name)?,
            },
        })
    }

    /// Returns the command that wires `target`, in place of its present wire.
    fn wire(&self, source: &WireId, target: &WireId) -> Option<Command> {
        let from = reference(source)?;
        let graph = self.graph();
        if let Some(name) = outport(target) {
            return Some(Command::ChangeOutport {
                graph,
                name: Name::new(name)?,
                from: Some(from),
                at: None,
                doc: Setting::Keep,
                index: None,
            });
        }
        let (block, input) = input(target)?;
        // A present wire keeps its side.
        let side = match self.0.wire(target) {
            Some(_) => None,
            None => self
                .0
                .symbol(block)
                .and_then(|symbol| symbol.port(input)?.side()),
        };
        Some(Command::Connect {
            graph,
            block: Name::new(block)?,
            input: Name::new(input)?,
            from,
            side,
            via: Vec::new(),
        })
    }

    /// Wires a port. `None` when it has this wire already.
    fn connect(&self, source: &WireId, target: &WireId) -> Option<Edit> {
        let present = self.0.wire(target).map(|(source, _)| source);
        if present == Some(source) {
            return None;
        }
        let label = format!("Connect {} to {}", shown_end(source), shown_end(target));
        Some(self.edit(label, vec![self.wire(source, target)?]))
    }

    fn reconnect(&self, wire: &WireId, source: &WireId, target: &WireId) -> Translated {
        if wire == target {
            return Ok(self.connect(source, target));
        }
        let mut edit = self.disconnect(wire)?;
        if let Some((edit, wire)) = edit.as_mut().zip(self.wire(source, target)) {
            edit.label = format!("Connect {} to {}", shown_end(source), shown_end(target));
            edit.commands.push(wire);
        }
        Ok(edit)
    }

    fn disconnect(&self, wire: &WireId) -> Translated {
        if let Some(name) = outport(wire) {
            return Err(Refusal::OutportSource(name.to_owned()));
        }
        let edit = self.disconnect_input(wire).map(|command| {
            let edit = self.edit(format!("Disconnect {}", shown_end(wire)), vec![command]);
            // The port goes back to the default side.
            self.with_routes(edit, &block_name(&wire.block).into_iter().collect())
        });
        Ok(edit)
    }

    fn route(&self, wire: &WireId, bends: &[Point]) -> Translated {
        if let Some(name) = outport(wire) {
            return Err(Refusal::OutportRoute(name.to_owned()));
        }
        let via = input(wire).and_then(|(block, input)| self.set_via(block, input, bends));
        Ok(via.map(|via| self.edit(format!("Route wire to {}", shown_end(wire)), vec![via])))
    }

    fn set_side(&self, port: &WireId, side: Side) -> Option<Edit> {
        let name = block_name(&port.block)?;
        let (graph, block) = (self.graph(), Name::new(name)?);
        let command = match &port.port {
            PortId::Input(input) => Command::SetInputSide {
                graph,
                block,
                input: Name::new(input)?,
                side,
            },
            PortId::Output(output) => Command::SetOutputSide {
                graph,
                block,
                output: Name::new(output)?,
                side,
            },
        };
        let edit = self.edit(format!("Move port {}", shown_end(port)), vec![command]);
        Some(self.with_routes(edit, &BTreeSet::from([name])))
    }

    fn bind_input(&self, name: &str, port: &str, param: Option<&str>) -> Option<Edit> {
        let (graph, block, input) = (self.graph(), Name::new(name)?, Name::new(port)?);
        let (label, command) = match param {
            Some(param) => {
                let param = Name::new(param)?;
                let label = format!("Bind {name}.{port} to {param}");
                let command = Command::BindInput {
                    graph,
                    block,
                    input,
                    param,
                };
                (label, command)
            }
            None => {
                let command = Command::Disconnect {
                    graph,
                    block,
                    input,
                };
                (format!("Disconnect {name}.{port}"), command)
            }
        };
        // A bound input has no port, so the others move.
        let edit = self.edit(label, vec![command]);
        Some(self.with_routes(edit, &BTreeSet::from([name])))
    }

    /// Returns the smallest rectangle with every item; `None` for an empty graph.
    fn extent(&self) -> Option<Rect> {
        let rects = self.0.rects();
        rects.reduce(|all, rect| all.union(&rect))
    }

    /// Returns the edit that `make` gives for a free place near `near`. The item
    /// `id` has the same size at every place.
    fn placed(
        &self,
        label: String,
        id: ItemId,
        near: Point,
        make: impl Fn(model::Point) -> Command,
    ) -> Option<Edit> {
        let snapped = |place: f32| (place / GRID).round() * GRID;
        let start = whole(Point::new(snapped(near.x), snapped(near.y)));
        let (project, path) = (self.0.project(), self.0.path());
        let command = make(start);
        // Commands that do not apply have an error of their own.
        let graph = project.preview(path, std::slice::from_ref(&command));
        let diagram = graph
            .as_ref()
            .and_then(|graph| project.diagram_of(path, graph));
        let rect = diagram.and_then(|diagram| {
            let mut blocks = diagram.blocks();
            let block = blocks.find(|block| ItemId::of(block.id).as_ref() == Some(&id))?;
            Some(block.rect)
        });
        let command = match rect {
            Some(rect) => {
                let scene = Scene::new(self.0);
                let offset = scene.free_offset(&[rect], rect.center(), CLEARANCE, Some(GRID));
                make(shifted(start, whole(Point::new(offset.x, offset.y))))
            }
            None => command,
        };
        let edit = self.edit(label, vec![command]);
        let select = vec![id];
        Some(Edit { select, ..edit })
    }

    fn add_inport(&self) -> Option<Edit> {
        let inports = &self.0.graph()?.inports;
        let name = free_name("in", |name| inports.get(name).is_some())?;
        let near = match (inports.as_slice().last(), self.extent()) {
            (Some(last), _) => below(last.position),
            (None, Some(extent)) => Point::new(extent.min().x - BESIDE, extent.min().y),
            (None, None) => Point::new(0.0, 0.0),
        };
        let id = ItemId::Inport(name.as_str().into());
        self.placed(format!("Add {name}"), id, near, |at| Command::AddInport {
            graph: self.graph(),
            name: name.clone(),
            quantity: None,
            at,
            doc: None,
            index: None,
        })
    }

    fn add_outport(&self, from: WireReference) -> Option<Edit> {
        let outports = &self.0.graph()?.outports;
        let name = free_name("out", |name| outports.get(name).is_some())?;
        let near = match (outports.as_slice().last(), self.extent()) {
            (Some(last), _) => below(last.position),
            (None, Some(extent)) => Point::new(extent.max().x + BESIDE, extent.min().y),
            (None, None) => Point::new(0.0, 0.0),
        };
        let id = ItemId::Outport(name.as_str().into());
        self.placed(format!("Add {name}"), id, near, |at| Command::AddOutport {
            graph: self.graph(),
            name: name.clone(),
            from: from.clone(),
            at,
            doc: None,
            index: None,
        })
    }

    fn add_note(&self, near: Option<Point>) -> Option<Edit> {
        let id = ItemId::Note(self.0.graph()?.notes.len());
        let near = near.unwrap_or_else(|| match self.extent() {
            Some(extent) => Point::new(extent.min().x, extent.max().y + BESIDE),
            None => Point::new(0.0, 0.0),
        });
        self.placed("Add note".to_owned(), id, near, |at| Command::AddNote {
            graph: self.graph(),
            text: NEW_NOTE.to_owned(),
            at,
            index: None,
        })
    }

    fn rename(&self, item: &ItemId, to: &str) -> Translated {
        let graph = self.graph();
        let new = || Name::new(to).ok_or_else(|| Refusal::Name(to.to_owned()));
        let old = |name: &str| Name::new(name).ok_or_else(|| Refusal::Name(name.to_owned()));
        let (command, select) = match item {
            ItemId::Note(note) => {
                let Some(present) = self.0.block(item) else {
                    return Ok(None);
                };
                if present.name == to {
                    return Ok(None);
                }
                let change = Command::ChangeNote {
                    graph,
                    note: *note,
                    expect: present.name.clone(),
                    text: Some(to.to_owned()),
                    at: None,
                };
                let edit = self.edit("Edit note".to_owned(), vec![change]);
                let select = vec![item.clone()];
                return Ok(Some(Edit { select, ..edit }));
            }
            ItemId::Inport(name) | ItemId::Block(name) | ItemId::Outport(name) if **name == *to => {
                return Ok(None);
            }
            ItemId::Inport(name) => (
                Command::RenameInport {
                    graph,
                    name: old(name)?,
                    to: new()?,
                },
                ItemId::Inport(to.into()),
            ),
            ItemId::Block(name) => (
                Command::RenameBlock {
                    graph,
                    name: old(name)?,
                    to: new()?,
                },
                ItemId::Block(to.into()),
            ),
            ItemId::Outport(name) => (
                Command::RenameOutport {
                    graph,
                    name: old(name)?,
                    to: new()?,
                },
                ItemId::Outport(to.into()),
            ),
        };
        let label = format!("Rename {} to {to}", shown(std::slice::from_ref(item)));
        let edit = self.edit(label, vec![command]);
        let select = vec![select];
        Ok(Some(Edit { select, ..edit }))
    }
}

/// Returns the name of an item, or the number of several ones.
pub(crate) fn shown(items: &[ItemId]) -> String {
    match items {
        [ItemId::Note(_)] => "note".to_owned(),
        [ItemId::Block(name) | ItemId::Inport(name) | ItemId::Outport(name)] => name.to_string(),
        items => format!("{} items", items.len()),
    }
}

/// Returns the name of a port, as a reference in the file has it.
pub(crate) fn shown_end(end: &WireId) -> String {
    let (PortId::Input(port) | PortId::Output(port)) = &end.port;
    match &end.block {
        ItemId::Block(block) => format!("{block}.{port}"),
        ItemId::Note(_) | ItemId::Inport(_) | ItemId::Outport(_) => port.to_string(),
    }
}

fn block_name(id: &ItemId) -> Option<&str> {
    match id {
        ItemId::Block(name) => Some(name),
        ItemId::Note(_) | ItemId::Inport(_) | ItemId::Outport(_) => None,
    }
}

/// Returns the block and the input whose wire a command routes.
fn routed(command: &Command) -> Option<(Name, Name)> {
    match command {
        Command::SetVia { block, input, .. } => Some((block.clone(), input.clone())),
        _ => None,
    }
}

/// Returns the block and the input that a wire feeds; `None` for an outport.
fn input(wire: &WireId) -> Option<(&str, &str)> {
    match (&wire.block, &wire.port) {
        (ItemId::Block(block), PortId::Input(input)) => Some((block, input)),
        _ => None,
    }
}

fn outport(wire: &WireId) -> Option<&str> {
    match &wire.block {
        ItemId::Outport(name) => Some(name),
        ItemId::Note(_) | ItemId::Inport(_) | ItemId::Block(_) => None,
    }
}

/// Returns the start of a wire as the file names it.
pub(crate) fn reference(source: &WireId) -> Option<WireReference> {
    match (&source.block, &source.port) {
        (ItemId::Inport(name), _) => Some(WireReference::Inport(Name::new(name)?)),
        (ItemId::Block(block), PortId::Output(output)) => Some(WireReference::Output {
            block: Name::new(block)?,
            output: Name::new(output)?,
        }),
        _ => None,
    }
}

fn geom_orientation(orientation: Orientation) -> geom::Orientation {
    match orientation {
        Orientation::Right => geom::Orientation::Right,
        Orientation::Left => geom::Orientation::Left,
        Orientation::Up => geom::Orientation::Up,
        Orientation::Down => geom::Orientation::Down,
    }
}

fn model_orientation(orientation: geom::Orientation) -> Orientation {
    match orientation {
        geom::Orientation::Right => Orientation::Right,
        geom::Orientation::Left => Orientation::Left,
        geom::Orientation::Up => Orientation::Up,
        geom::Orientation::Down => Orientation::Down,
    }
}

fn shifted(point: model::Point, offset: model::Point) -> model::Point {
    model::Point {
        x: point.x.saturating_add(offset.x),
        y: point.y.saturating_add(offset.y),
    }
}

/// Rounds to whole units, halves up, so that a movement by a whole distance does
/// not change what a coordinate rounds to.
fn whole(point: Point) -> model::Point {
    let round = |value: f32| (value + 0.5).floor() as i32;
    model::Point {
        x: round(point.x),
        y: round(point.y),
    }
}

#[cfg(test)]
mod tests;
