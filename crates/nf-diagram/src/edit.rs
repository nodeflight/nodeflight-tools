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
    self, Alignment, Axis, DEFAULT_STUB, Diagram, MazeRouter, Point, Rect, RouteChange, Routes,
    Scene, Vec2,
};
use nf_app::command::{
    ChangedLabel, Command, LabelWire, NewBlockKind, NewLabel, Setting, WireChange,
};
use nf_app::{
    Copying, GraphCopy, Misplaced, Part, PeripheralEdit, Revisions, Selection, SlotChange,
    Snapshot, UnsetValue,
};
use nf_core::Shown;
use nf_core::compile::WireTarget;
use nf_core::model::{
    self, At, HierarchicalName, Name, Named, Orientation, Side, Size, WireReference,
};

use crate::act::{Act, Copied, Missing, Pasted, is_copied};
use crate::canvas::{GRID, GRID_STEP};
use crate::picture::{ItemId, Picture, PortId, WireId, label_end, outport_end, positions, start};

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
    /// Inputs, as `<block>.<input>`, and outports that lose their source because labels or
    /// tags go. Their wires are elsewhere in the drawing, so the user confirms the edit first.
    pub lost: Vec<String>,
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
            lost: Vec::new(),
        }
    }
}

/// Reason why an action has no commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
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
    /// The graph cannot have the module, or a module in the graph of the part.
    Misplaced(Misplaced),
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
            Self::OutportRoute(name) => write!(
                f,
                "[edit error]: Cannot route wire of outport {name}, automatic only"
            ),
            Self::Orientation => {
                f.write_str("[edit error]: Cannot turn selection, expected block or label")
            }
            Self::Name(name) => write!(f, "[edit error]: Invalid name {}", Shown(name)),
            Self::OtherGraph => {
                f.write_str("[conflict error]: Cannot add block, other graph shown")
            }
            Self::Part(name) => write!(f, "[edit error]: Unknown module or graph {name}"),
            Self::Recursive(name) => {
                write!(f, "[edit error]: Cannot add block, recursive graph {name}")
            }
            Self::Misplaced(misplaced) => {
                let rule = Misplaced::headline(std::slice::from_ref(misplaced));
                let rule = rule.unwrap_or_default();
                write!(f, "[edit error]: Cannot add block, {rule}")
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
        Event::Disconnect { wire } => Ok(writer.disconnect(wire)),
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

    /// Returns the outputs and inports whose wire to an input of a block adds no error.
    pub fn input_sources(&self, block: &str, input: &str) -> Vec<WireReference> {
        self.sources_of(&input_end(block, input))
    }

    /// Wires an input of a block to another source, which takes the place of the present
    /// one. The wire gets its automatic route.
    pub fn feed_input(&self, block: &str, input: &str, from: &WireReference) -> Option<Edit> {
        Writer(self).connect(&start(from), &input_end(block, input))
    }

    fn sources_of(&self, target: &WireId) -> Vec<WireReference> {
        let starts = self.starts();
        starts
            .filter(|from| self.can_wire(&start(from), target))
            .collect()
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

    /// Returns the outputs and inports that can feed a label: every reader of the label
    /// takes them.
    pub fn label_sources(&self, label: &str) -> Vec<WireReference> {
        self.sources_of(&label_end(label))
    }

    /// Wires a label to another source, or takes the source away.
    pub fn feed_label(&self, label: &str, from: Option<&WireReference>) -> Translated {
        let target = label_end(label);
        match from {
            Some(from) => Ok(Writer(self).connect(&start(from), &target)),
            None => Ok(Writer(self).disconnect(&target)),
        }
    }

    /// Gives a label a description, or takes it away.
    pub fn describe_label(&self, label: &str, doc: Setting<String>) -> Option<Edit> {
        let writer = Writer(self);
        let change = ChangedLabel {
            doc,
            ..writer.kept_label(label)?
        };
        let text = format!("Set description of label {label}");
        Some(writer.edit(text, vec![Command::ChangeLabel(change)]))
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

/// Returns the name of the action that removes an input without a source.
pub(crate) fn remove_input(end: &WireId) -> String {
    format!("Remove input {}", shown_end(end))
}

fn input_end(block: &str, input: &str) -> WireId {
    WireId::new(ItemId::Block(block.into()), PortId::Input(input.into()))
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

/// Copies the items that a copy can have.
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

/// Copies the items that a copy can have, and removes them with their wires. The other
/// items stay, since the copy does not have them.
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

/// Adds a label without a source at the nearest free place to `near`.
pub(crate) fn add_label(picture: &Picture, name: &Name, near: Point) -> Option<Edit> {
    let writer = Writer(picture);
    let id = ItemId::Label(name.as_str().into());
    writer.placed(format!("Add label {name}"), id, near, |at| {
        Command::AddLabel(NewLabel {
            graph: writer.graph(),
            name: name.clone(),
            source: None,
            at,
            orient: Orientation::Right,
            doc: None,
            tags: BTreeMap::new(),
        })
    })
}

/// Adds a label beside an output or an inport, which feeds it.
pub(crate) fn label_output(picture: &Picture, source: &WireId, name: &Name) -> Option<Edit> {
    let writer = Writer(picture);
    let (at, side) = writer.beside(source)?;
    let command = Command::AddLabel(NewLabel {
        graph: writer.graph(),
        name: name.clone(),
        source: Some(LabelWire {
            from: reference(source)?,
            via: Vec::new(),
        }),
        at,
        orient: model_orientation(facing(side)),
        doc: None,
        tags: BTreeMap::new(),
    });
    Some(writer.with_free_flags(writer.edit(format!("Add label {name}"), vec![command])))
}

/// Replaces wires of an output or an inport by a label: the one to `reader`, or all.
pub(crate) fn wires_to_label(
    picture: &Picture,
    source: &WireId,
    reader: Option<&WireId>,
    name: &Name,
) -> Option<Edit> {
    let writer = Writer(picture);
    let command = Command::WiresToLabel {
        graph: writer.graph(),
        from: reference(source)?,
        name: name.clone(),
        at: None,
        reader: match reader {
            Some(reader) => Some(vec![target(reader)?]),
            None => None,
        },
    };
    let wires = if reader.is_some() { "wire" } else { "wires" };
    let edit = writer.edit(format!("Replace {wires} by label {name}"), vec![command]);
    Some(writer.with_free_flags(edit))
}

/// Replaces wires of an output or an inport that has a label by tags of this label: the
/// one to `reader`, or all direct ones. `None` when nothing has such a wire.
pub(crate) fn wires_to_tags(
    picture: &Picture,
    source: &WireId,
    reader: Option<&WireId>,
) -> Option<Edit> {
    let writer = Writer(picture);
    let label = picture.label_of(source)?;
    let name = Name::new(label)?;
    let is_replaced = |end: &WireId, from: &WireId| {
        from == source && end.block.label().is_none() && reader.is_none_or(|own| own == end)
    };
    let ends = picture.wires().filter(|(end, from)| is_replaced(end, from));
    let tags = ends.map(|(end, _)| {
        let (at, side) = writer.beside(end)?;
        Some(Command::AddTag {
            graph: writer.graph(),
            label: name.clone(),
            name: None,
            at: Some(at),
            orient: Some(model_orientation(facing(side).flipped())),
            reader: vec![target(end)?],
        })
    });
    let tags: Vec<Command> = tags.collect::<Option<_>>()?;
    if tags.is_empty() {
        return None;
    }
    let wires = if reader.is_some() { "wire" } else { "wires" };
    let edit = writer.edit(format!("Replace {wires} by label {label}"), tags);
    Some(writer.with_free_flags(edit))
}

/// Replaces a label by direct wires.
pub(crate) fn label_to_wires(picture: &Picture, label: &str) -> Option<Edit> {
    let command = Command::LabelToWires {
        graph: picture.path().to_owned(),
        name: Name::new(label)?,
    };
    Some(picture.edit(format!("Replace label {label} by wires"), vec![command]))
}

/// Adds a tag of a label beside an input or an outport, which reads it.
pub(crate) fn connect_label(picture: &Picture, label: &str, target: &WireId) -> Option<Edit> {
    Writer(picture).connect_label(label, target)
}

/// Adds a tag without readers at the nearest free place to `near`.
pub(crate) fn add_tag(picture: &Picture, label: &str, near: Point) -> Option<Edit> {
    Writer(picture).add_tag(label, near, Orientation::Right)
}

/// Adds a tag without readers near a label or a tag, for the same label.
pub(crate) fn add_tag_beside(picture: &Picture, flag: &ItemId) -> Option<Edit> {
    let drawn = picture.block(flag)?;
    // On the flag at first, with the point where the point of the flag is. The search for a
    // free place goes to the closest side from there.
    let near = middle(drawn.rect, drawn.orientation.canvas_side(geom::Side::Right));
    let orientation = model_orientation(drawn.orientation);
    Writer(picture).add_tag(flag.label()?, near, orientation)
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
        lost: Vec::new(),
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
        if let Some(misplaced) = project.misplaced(&self.graph, &self.kind) {
            return Err(Refusal::Misplaced(misplaced));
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
            lost: Vec::new(),
        };
        Ok((edit, rect))
    }
}

/// Distance of a new block from the others, for the wires between them.
const CLEARANCE: f32 = 20.0;
/// Distance of a new port or note from the items beside it.
const BESIDE: f32 = 100.0;
/// Distance of a new label or tag from its port.
const FLAG_GAP: f32 = 20.0;
/// Smallest distance of the [`grid_area`] of a flag that moves off another item. Two flags
/// above each other are then 20 apart, two steps of the grid.
const FLAG_CLEARANCE: f32 = 4.0;
/// Steps of the grid that a new tag moves at most to get off the wires of others.
const NEAR_STEPS: i32 = 12;
/// Text of a new note.
const NEW_NOTE: &str = "Note";

/// Returns the place for a port after the last one of its kind.
fn below(last: model::Point) -> Point {
    // Positions in diagrams are far below the limit of exact integers.
    #[allow(clippy::cast_precision_loss)]
    Point::new(last.x as f32, last.y as f32 + 60.0)
}

/// Returns the area that a search on the grid keeps free for an item.
fn searched_area(id: &ItemId, rect: Rect) -> Rect {
    match id.label() {
        Some(_) => grid_area(rect),
        None => rect,
    }
}

/// Returns the area of a flag on the grid. A flag is lower than two steps of the grid, and
/// its port is in the middle of the height. With the area on the grid, the port is on it
/// too.
fn grid_area(rect: Rect) -> Rect {
    let wide = |length: f32| match length % GRID == 0.0 {
        true => length,
        false => (length / (2.0 * GRID)).ceil() * 2.0 * GRID,
    };
    let size = Vec2::new(wide(rect.size().x), wide(rect.size().y));
    Rect::from_min_size(rect.center() + size * -0.5, size)
}

/// Returns the segments of the wires that lead to none of `blocks`.
fn passing_wires<D: Diagram>(scene: &Scene<'_, D>, blocks: &[D::BlockId]) -> Vec<Rect> {
    let mut routes = Routes::new();
    // An automatic wire goes around the flags by itself, and stays out of the result there.
    routes.update(scene, &MazeRouter::default());
    let wires = scene.wires().iter().enumerate();
    let wires = wires.filter(|(_, wire)| {
        !blocks.contains(&wire.source.block) && !blocks.contains(&wire.target.block)
    });
    let paths = wires.filter_map(|(index, _)| routes.path(index));
    let segments = paths.flat_map(|path| path.segments());
    segments
        .map(|(from, to)| Rect::from_corners(from, to))
        .collect()
}

/// Returns the nearest offset on the grid that moves a flag off `wires` and keeps it clear of
/// `items`. The flag stays on its side of the port, which is opposite to `away`. `None`
/// when no such place is near.
fn off_wires(
    rect: Rect,
    away: geom::Orientation,
    items: &[Rect],
    wires: &[Rect],
) -> Option<model::Point> {
    if !wires.iter().any(|wire| wire.overlaps(&rect)) {
        return Some(model::Point { x: 0, y: 0 });
    }
    let steps = || -NEAR_STEPS..=NEAR_STEPS;
    let offsets = steps().flat_map(|x| steps().map(move |y| (x, y)));
    let mut offsets: Vec<(i32, i32)> = offsets
        .filter(|(x, y)| match away {
            geom::Orientation::Right => *x >= 0,
            geom::Orientation::Left => *x <= 0,
            geom::Orientation::Down => *y >= 0,
            geom::Orientation::Up => *y <= 0,
        })
        .collect();
    offsets.sort_by_key(|(x, y)| x * x + y * y);
    let area = grid_area(rect).expanded(FLAG_CLEARANCE);
    let place = |(x, y): (i32, i32)| model::Point {
        x: x * GRID_STEP,
        y: y * GRID_STEP,
    };
    offsets.into_iter().map(place).find(|offset| {
        let area = area.translated(Vec2::new(offset.x as f32, offset.y as f32));
        let mut others = items.iter().chain(wires);
        !others.any(|other| other.overlaps(&area))
    })
}

/// Returns the nearest place on the grid.
fn on_grid(place: model::Point) -> model::Point {
    let round = |value: i32| {
        let below = value.rem_euclid(GRID_STEP);
        let up = if 2 * below >= GRID_STEP { GRID_STEP } else { 0 };
        value.saturating_sub(below).saturating_add(up)
    };
    model::Point {
        x: round(place.x),
        y: round(place.y),
    }
}

/// Moves the place of a flag away from its port onto the grid. Across the signal it stays
/// in line with the port, so that the wire is straight.
fn away_on_grid(place: model::Point, away: geom::Orientation) -> model::Point {
    let model::Point { x, y } = place;
    let below = |value: i32| value.saturating_sub(value.rem_euclid(GRID_STEP));
    let above = |value: i32| match value.rem_euclid(GRID_STEP) {
        0 => value,
        beyond => value.saturating_add(GRID_STEP - beyond),
    };
    match away {
        geom::Orientation::Right => model::Point { x: above(x), y },
        geom::Orientation::Left => model::Point { x: below(x), y },
        geom::Orientation::Down => model::Point { x, y: above(y) },
        geom::Orientation::Up => model::Point { x, y: below(y) },
    }
}

/// Returns the part of an offset on an axis.
fn along(axis: Axis, offset: model::Point) -> model::Point {
    match axis {
        Axis::X => model::Point { y: 0, ..offset },
        Axis::Y => model::Point { x: 0, ..offset },
    }
}

fn distance(from: model::Point, to: model::Point) -> model::Point {
    model::Point {
        x: to.x.saturating_sub(from.x),
        y: to.y.saturating_sub(from.y),
    }
}

/// Prepares the rectangles of a paste for the search on the grid. Returns the offset that
/// puts the item `leading` on the grid, and the rectangles with it, extended to the grid at
/// the left and the top. The search then moves all of them by whole steps, also when
/// another item of the copy is beside the grid.
fn led_onto_grid(rects: &[Rect], leading: usize) -> (Vec2, Vec<Rect>) {
    let Some(leading) = rects.get(leading) else {
        return (Vec2::default(), Vec::new());
    };
    let corner = leading.min();
    let snapped = |place: f32| (place / GRID).round() * GRID;
    let offset = Point::new(snapped(corner.x), snapped(corner.y)) - corner;
    let extended = rects.iter().map(|rect| {
        let rect = rect.translated(offset);
        let below = |place: f32| (place / GRID).floor() * GRID;
        let corner = Point::new(below(rect.min().x), below(rect.min().y));
        Rect::from_corners(corner, rect.max())
    });
    (offset, extended.collect())
}

/// Step of the orientation of an item.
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
            lost: Vec::new(),
        }
    }

    /// Returns the place for a label or a tag of a port, and the side of the port.
    fn beside(&self, port: &WireId) -> Option<(model::Point, geom::Side)> {
        let anchor = Scene::new(self.0).anchor(port).ok()?;
        let at = anchor.position + anchor.normal() * FLAG_GAP;
        Some((whole(at), anchor.side))
    }

    /// Selects the new label or the new tags of an edit, and moves those of them that are
    /// on another item to the nearest free place. A tag also moves off a wire that passes
    /// there, when a free place is near.
    fn with_free_flags(&self, mut edit: Edit) -> Edit {
        let (project, path) = (self.0.project(), self.0.path());
        // Commands that do not apply have an error of their own.
        let Some(graph) = project.preview(path, &edit.commands) else {
            return edit;
        };
        let Some(diagram) = project.diagram_of(path, &graph) else {
            return edit;
        };
        let mut scene = Scene::new(&diagram);
        let blocks = diagram.blocks().zip(positions(&graph));
        let new = blocks.filter_map(|(block, position)| {
            let id = ItemId::from(block.id);
            let is_new = id.label().is_some() && !self.0.has(&id);
            if !is_new {
                return None;
            }
            let away = match id {
                ItemId::Label(_) => block.orientation,
                _ => block.orientation.flipped(),
            };
            let place = away_on_grid(position, away);
            let moved = distance(position, place);
            let rect = block.rect;
            let rect = rect.translated(Vec2::new(moved.x as f32, moved.y as f32));
            Some((block.id, id, rect, position, place, away))
        });
        let new: Vec<_> = new.collect();
        for (node, _, rect, ..) in &new {
            scene.set_rect(node, *rect);
        }
        let nodes: Vec<_> = new.iter().map(|(node, ..)| *node).collect();
        let wires = passing_wires(&scene, &nodes);
        for (node, ..) in &new {
            // The search ignores what is not finite.
            let nowhere = Point::new(f32::NAN, f32::NAN);
            scene.set_rect(node, Rect::from_min_size(nowhere, Vec2::default()));
        }
        // Flags at two ports beside each other touch, and stay there. One that moves keeps
        // a distance.
        let offset = |scene: &Scene<'_, _>, rect: Rect| {
            let covered = scene.free_offset(&[rect], rect.center(), 0.0, None);
            if covered == Vec2::default() {
                return model::Point { x: 0, y: 0 };
            }
            // The port gets on the grid with the area.
            let area = [grid_area(rect)];
            let offset = scene.free_offset(&area, rect.center(), FLAG_CLEARANCE, Some(GRID));
            whole(Point::new(offset.x, offset.y))
        };
        let origin = model::Point { x: 0, y: 0 };
        let (free, covered): (Vec<_>, Vec<_>) = new
            .iter()
            .partition(|(_, _, rect, ..)| offset(&scene, *rect) == origin);
        for (node, id, rect, position, place, away) in free.into_iter().chain(covered) {
            let mut offset = offset(&scene, *rect);
            if matches!(id, ItemId::Tag { .. }) {
                let moved = rect.translated(Vec2::new(offset.x as f32, offset.y as f32));
                let further = off_wires(moved, *away, &scene.obstacles(), &wires);
                offset = further.map_or(offset, |further| shifted(offset, further));
            }
            let place = shifted(*place, offset);
            if place != *position {
                edit.commands.extend(self.place(id, "", place));
            }
            let moved = Vec2::new(offset.x as f32, offset.y as f32);
            scene.set_rect(node, rect.translated(moved));
        }
        let is_label = |id: &ItemId| matches!(id, ItemId::Label(_));
        let has_label = new.iter().any(|(_, id, ..)| is_label(id));
        let new = new.into_iter().map(|(_, id, ..)| id);
        edit.select = new.filter(|id| is_label(id) || !has_label).collect();
        edit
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
                let wire = WireId::new(route.wire.block.into(), route.wire.port.into());
                self.set_via(&wire, &route.bends)
            });
            // A wire that the commands route already has moved as a whole. Its bends
            // look new to the scene before.
            let routed: Vec<WireId> = edit.commands.iter().filter_map(routed).collect();
            let is_open = |route: &Command| {
                let wire = self::routed(route);
                wire.is_none_or(|wire| !routed.contains(&wire))
            };
            let routes: Vec<Command> = routes.filter(is_open).collect();
            edit.commands.extend(routes);
        }
        edit
    }

    /// Returns the command for the bends of a wire. The file has none for the wire of an
    /// outport.
    fn set_via(&self, wire: &WireId, bends: &[Point]) -> Option<Command> {
        let via = bends.iter().copied().map(whole).collect();
        match (&wire.block, &wire.port) {
            (ItemId::Block(block), PortId::Input(input)) => Some(Command::SetVia {
                graph: self.graph(),
                block: Name::new(block)?,
                input: Name::new(input)?,
                via,
            }),
            (ItemId::Label(label), _) => self.change_label(label, WireChange::Route(via)),
            _ => None,
        }
    }

    fn change_label(&self, label: &str, wire: WireChange) -> Option<Command> {
        Some(Command::ChangeLabel(ChangedLabel {
            wire,
            ..self.kept_label(label)?
        }))
    }

    /// Returns the change of a label that keeps everything.
    fn kept_label(&self, label: &str) -> Option<ChangedLabel> {
        Some(ChangedLabel {
            graph: self.graph(),
            name: Name::new(label)?,
            wire: WireChange::Keep,
            at: None,
            orient: None,
            doc: Setting::Keep,
        })
    }

    /// Returns the commands for the bends that the widget gives.
    fn routes(&self, routes: &[RouteChange<WireId>]) -> impl Iterator<Item = Command> {
        let routes = routes.iter();
        routes.filter_map(|route| self.set_via(&route.wire, &route.bends))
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
    ///
    /// The ports of flags go to the grid on the axis of the movement. Flags take part in an
    /// alignment with their [`grid_area`] there, so that one beside the grid does not take
    /// the others off it.
    fn arrange(&self, items: &[ItemId], act: Act) -> Option<Edit> {
        let mut scene = Scene::new(self.0);
        let (axis, moves) = match act {
            Act::Align(alignment) => {
                let axis = match alignment {
                    Alignment::Left | Alignment::CenterX | Alignment::Right => Axis::X,
                    Alignment::Top | Alignment::CenterY | Alignment::Bottom => Axis::Y,
                };
                let flags = items.iter().filter(|item| item.label().is_some());
                let flags: Vec<_> = flags.filter_map(|id| self.0.block(id)).collect();
                let mut moves = BTreeMap::new();
                for flag in flags {
                    let onto_grid = along(axis, distance(flag.position, on_grid(flag.position)));
                    let onto_grid = Vec2::new(onto_grid.x as f32, onto_grid.y as f32);
                    let area = grid_area(flag.rect).translated(onto_grid);
                    scene.set_rect(&flag.id, area);
                    moves.insert(&flag.id, onto_grid);
                }
                let aligned = scene.align(items, alignment);
                for moved in &aligned {
                    let id = &self.0.block(&moved.block)?.id;
                    let offset = moves.entry(id).or_default();
                    *offset = *offset + moved.offset;
                }
                (axis, moves)
            }
            Act::Distribute(axis) => {
                let moves = scene.distribute(items, axis);
                let moves = moves
                    .iter()
                    .map(|moved| Some((&self.0.block(&moved.block)?.id, moved.offset)));
                (axis, moves.collect::<Option<_>>()?)
            }
            Act::Copy | Act::Cut | Act::Paste | Act::Duplicate | Act::Subsystem => return None,
        };
        let moves = moves.into_iter().filter_map(|(id, offset)| {
            let offset = whole(Point::new(offset.x, offset.y));
            if id.label().is_none() {
                return Some((id, offset));
            }
            let present = self.0.block(id)?.position;
            let place = on_grid(shifted(present, offset));
            Some((id, along(axis, distance(present, place))))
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
            let offset = Vec2::new(offset.x as f32, offset.y as f32);
            let bends: Vec<Point> = bends.iter().map(|bend| *bend + offset).collect();
            self.set_via(id, &bends)
        });
        commands.extend(carried);
        let label = format!("{} of {}", act.label(), shown(items));
        let edit = self.edit(label, commands);
        Some(self.with_routes_of(edit, |item| moves.contains_key(item)))
    }

    /// Copies the items that a copy can have with `copy`.
    fn copy(&self, items: &[ItemId], copy: CopyItems) -> Result<Copying, Refusal> {
        let notes = items.iter().filter_map(|item| match item {
            ItemId::Note(note) => Some(*note),
            _ => None,
        });
        let labels = items.iter().filter_map(|item| match item {
            ItemId::Label(label) => Some(&**label),
            _ => None,
        });
        let tags = items.iter().filter_map(|item| match item {
            ItemId::Tag { label, tag } => Some((&**label, &**tag)),
            _ => None,
        });
        let selection = Selection {
            blocks: items.iter().filter_map(block_name).collect(),
            notes: notes.collect(),
            labels: labels.collect(),
            tags: tags.collect(),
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
        let labels = first.labels.iter();
        let labels = labels.map(|name| ItemId::Label(name.as_str().into()));
        let tags = first.tags.iter().map(|(label, tag)| ItemId::Tag {
            label: label.as_str().into(),
            tag: tag.as_str().into(),
        });
        let notes = first.notes.clone().map(ItemId::Note);
        let items = notes.chain(blocks).chain(labels).chain(tags);
        let items: Vec<ItemId> = items.collect();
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
        let rects = blocks.map(|block| (ItemId::from(block.id), block.rect));
        let rects: Vec<_> = rects.filter(|(id, _)| new.contains(id)).collect();
        let areas = rects.iter().map(|(id, rect)| searched_area(id, *rect));
        let areas: Vec<Rect> = areas.collect();
        // What is on the grid stays on it. Without such an item, a block gets on it.
        let leading = (0..areas.len()).min_by_key(|&index| {
            let corner = areas[index].min();
            let is_beside = corner.x % GRID != 0.0 || corner.y % GRID != 0.0;
            let rank = match rects[index].0 {
                ItemId::Block(_) => 0,
                ItemId::Label(_) | ItemId::Tag { .. } => 1,
                ItemId::Note(_) | ItemId::Inport(_) | ItemId::Outport(_) => 2,
            };
            (is_beside, rank)
        });
        let (onto_grid, areas) = led_onto_grid(&areas, leading.unwrap_or_default());
        let offset = Scene::new(self.0).free_offset(&areas, near, CLEARANCE, Some(GRID));
        let offset = onto_grid + offset;
        let offset = whole(Point::new(offset.x, offset.y));
        let paste = project.paste(path, copy, offset)?;
        let pasted = Pasted {
            count: items.len(),
            params: paste.params,
            open: paste.open,
            merged: paste.merged,
            left_tags: paste.left_tags,
            omitted: Vec::new(),
            kept: paste.kept,
            cut: paste.cut,
        };
        let edit = Edit {
            label: format!("{verb} {}", shown(&items)),
            commands: paste.commands,
            revisions: paste.revisions,
            select: items,
            unset: paste.unset,
            slots: Vec::new(),
            lost: Vec::new(),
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
            ItemId::Label(name) => Command::ChangeLabel(ChangedLabel {
                at: Some(at),
                ..self.kept_label(name)?
            }),
            ItemId::Tag { label, tag } => Command::ChangeTag {
                graph,
                label: Name::new(label)?,
                name: Name::new(tag)?,
                at: Some(at),
                orient: None,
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
                from: Setting::Keep,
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

    /// Turns the blocks, labels and tags among the items, each at its place.
    fn turn(&self, items: &[ItemId], turn: Turn) -> Translated {
        let is_turned = |item: &&ItemId| matches!(item, ItemId::Block(_)) || item.label().is_some();
        let mut turned: Vec<ItemId> = items.iter().filter(is_turned).cloned().collect();
        turned.sort_unstable();
        if turned.is_empty() {
            return Err(Refusal::Orientation);
        }
        let commands = turned.iter().filter_map(|item| match item {
            ItemId::Block(name) => self.turn_block(name, turn),
            flag => Some(vec![self.turn_flag(flag, turn)?]),
        });
        let commands: Vec<Command> = commands.flatten().collect();
        let verb = match turn {
            Turn::Rotate => "Rotate",
            Turn::Flip => "Flip",
        };
        let is_block = |item: &ItemId| matches!(item, ItemId::Block(_));
        let label = match turned.as_slice() {
            [item] => format!("{verb} {}", shown(std::slice::from_ref(item))),
            items if items.iter().all(is_block) => format!("{verb} {} blocks", items.len()),
            items => format!("{verb} {} items", items.len()),
        };
        let edit = self.edit(label, commands);
        Ok(Some(
            self.with_routes_of(edit, |item| turned.contains(item)),
        ))
    }

    /// Turns a label or a tag. A rotation goes round the end of its wires, which is its
    /// place in the file, so that the port stays on the grid or in line with another port.
    /// A flip keeps the area and moves the port to the opposite end.
    fn turn_flag(&self, id: &ItemId, turn: Turn) -> Option<Command> {
        let drawn = self.0.block(id)?;
        let (at, orientation) = match turn {
            Turn::Rotate => (None, drawn.orientation.rotated()),
            Turn::Flip => {
                let orientation = drawn.orientation.flipped();
                // The wire of a label enters at the tail, those of a tag leave at the point.
                let side = match id {
                    ItemId::Label(_) => orientation.canvas_side(geom::Side::Left),
                    _ => orientation.canvas_side(geom::Side::Right),
                };
                (Some(whole(middle(drawn.rect, side))), orientation)
            }
        };
        let orient = Some(model_orientation(orientation));
        Some(match id {
            ItemId::Label(name) => Command::ChangeLabel(ChangedLabel {
                at,
                orient,
                ..self.kept_label(name)?
            }),
            ItemId::Tag { label, tag } => Command::ChangeTag {
                graph: self.graph(),
                label: Name::new(label)?,
                name: Name::new(tag)?,
                at,
                orient,
            },
            _ => return None,
        })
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

    /// Returns the command that takes the wire of an input, a label or an outport away. An
    /// input goes with its wire, also one that has none.
    fn disconnect_end(&self, wire: &WireId) -> Option<Command> {
        if let ItemId::Label(label) = &wire.block {
            return self.change_label(label, WireChange::Clear);
        }
        if let Some(name) = outport(wire) {
            return self.feed_outport(name, Setting::Clear);
        }
        let (block, input) = input(wire)?;
        Some(Command::Disconnect {
            graph: self.graph(),
            block: Name::new(block)?,
            input: Name::new(input)?,
        })
    }

    /// Returns the inputs and the outports that lose their source with the removal of
    /// labels and tags, apart from those of deleted items.
    fn lost(&self, items: &[ItemId]) -> Vec<String> {
        let labels: BTreeSet<_> = items.iter().filter_map(ItemId::label).collect();
        let tags = labels.into_iter().flat_map(|label| {
            let is_whole = items.contains(&ItemId::Label(label.clone()));
            let tags = self.0.readers(label).into_iter();
            tags.filter(move |(tag, _)| is_whole || items.contains(tag))
        });
        let lost = tags.flat_map(|(_, readers)| readers).filter(|reader| {
            let end = match reader {
                WireTarget::Input { block, input } => input_end(block, input),
                WireTarget::Outport(name) => outport_end(name),
            };
            !items.contains(&end.block)
        });
        lost.map(|reader| reader.to_string()).collect()
    }

    /// Deletes items with their wires, and single wires. A label takes its tags along.
    fn delete(&self, items: &[ItemId], wires: &[WireId]) -> Translated {
        let is_deleted = |id: &ItemId| {
            items.contains(id)
                || matches!(id, ItemId::Tag { label, .. }
                    if items.contains(&ItemId::Label(label.clone())))
        };
        // What reads a deleted item stays, without a source, also when its wire is selected:
        // a marquee around the item takes the wire along, and an input of a list would go
        // without an error.
        let is_single = |wire: &&WireId| {
            let source = self.0.source(wire);
            !is_deleted(&wire.block) && !source.is_some_and(|source| is_deleted(&source.block))
        };
        let mut single: Vec<&WireId> = wires.iter().filter(is_single).collect();
        single.sort_unstable_by_key(|wire| (&wire.block, &wire.port));
        let cut = single.iter().filter_map(|wire| self.disconnect_end(wire));
        let cut: Vec<Command> = cut.collect();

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
        let is_own = |id: &&ItemId| {
            matches!(id, ItemId::Tag { label, .. }
            if !items.contains(&ItemId::Label(label.clone())))
        };
        let tags = sorted.iter().copied().filter(is_own);
        let tags = tags.filter_map(|id| self.remove(id));
        let labels = kind(|id| matches!(id, ItemId::Label(_)));
        let blocks = kind(|id| matches!(id, ItemId::Block(_)));
        let inports = kind(|id| matches!(id, ItemId::Inport(_)));
        let notes = kind(|id| matches!(id, ItemId::Note(_)));
        let commands = outports
            .chain(cut)
            .chain(tags)
            .chain(labels)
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
        // Commands that do not apply have an error of their own, and need no question.
        let is_possible = || {
            let project = self.0.project();
            project.preview(self.0.path(), &commands).is_some()
        };
        let lost = match self.lost(items) {
            lost if !lost.is_empty() && is_possible() => lost,
            _ => Vec::new(),
        };
        let edit = self.with_routes(self.edit(label, commands), &readers);
        Ok(Some(Edit { lost, ..edit }))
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
            ItemId::Label(name) => Command::RemoveLabel {
                graph,
                name: Name::new(name)?,
            },
            ItemId::Tag { label, tag } => Command::RemoveTag {
                graph,
                label: Name::new(label)?,
                name: Name::new(tag)?,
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

    fn feed_outport(&self, name: &str, from: Setting<WireReference>) -> Option<Command> {
        Some(Command::ChangeOutport {
            graph: self.graph(),
            name: Name::new(name)?,
            from,
            at: None,
            doc: Setting::Keep,
            index: None,
        })
    }

    /// Returns the command that wires `target`, in place of its present wire.
    fn wire(&self, source: &WireId, target: &WireId) -> Option<Command> {
        let from = reference(source)?;
        let graph = self.graph();
        if let Some(name) = outport(target) {
            return self.feed_outport(name, Setting::Set(from));
        }
        if let ItemId::Label(label) = &target.block {
            let via = Vec::new();
            return self.change_label(label, WireChange::Replace(LabelWire { from, via }));
        }
        let (block, input) = input(target)?;
        // A present wire keeps its side.
        let side = match self.0.wire(target) {
            Some(_) => None,
            None => self.0.graph().and_then(|graph| {
                let catalog = self.0.project().project().catalog();
                catalog
                    .symbol_port_of(graph.blocks.get(block)?, input)?
                    .side()
            }),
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
        let edit = self.edit(label, vec![self.wire(source, target)?]);
        // A list gets another free input, so the others move.
        Some(self.with_routes(edit, &block_name(&target.block).into_iter().collect()))
    }

    /// Returns the command for a tag without readers. Without `tag`, the command chooses
    /// the name.
    fn tag_command(
        &self,
        label: &Name,
        tag: Option<&Name>,
        at: model::Point,
        orient: Orientation,
    ) -> Command {
        Command::AddTag {
            graph: self.graph(),
            label: label.clone(),
            name: tag.cloned(),
            at: Some(at),
            orient: Some(orient),
            reader: Vec::new(),
        }
    }

    /// Returns the name that the command chooses for a new tag of a label.
    fn free_tag(&self, label: &Name) -> Option<Name> {
        let at = model::Point { x: 0, y: 0 };
        let add = self.tag_command(label, None, at, Orientation::Right);
        let graph = self.0.project().preview(self.0.path(), &[add])?;
        let mut tags = graph.labels.get(label)?.tags.iter();
        let tag = tags.find(|tag| {
            let id = ItemId::Tag {
                label: label.as_str().into(),
                tag: tag.name().into(),
            };
            !self.0.has(&id)
        })?;
        Some(tag.name.value.clone())
    }

    fn add_tag(&self, label: &str, near: Point, orient: Orientation) -> Option<Edit> {
        let text = format!("Add tap of label {label}");
        let label = Name::new(label)?;
        let tag = self.free_tag(&label)?;
        let id = ItemId::Tag {
            label: label.as_str().into(),
            tag: tag.as_str().into(),
        };
        self.placed(text, id, near, |at| {
            self.tag_command(&label, Some(&tag), at, orient)
        })
    }

    fn connect_label(&self, label: &str, target: &WireId) -> Option<Edit> {
        let (at, side) = self.beside(target)?;
        let name = Name::new(label)?;
        let tag = self.free_tag(&name)?;
        let source = WireId::new(
            ItemId::Tag {
                label: label.into(),
                tag: tag.as_str().into(),
            },
            PortId::Output(tag.as_str().into()),
        );
        // The tag points at the port.
        let orient = model_orientation(facing(side).flipped());
        let commands = vec![
            self.tag_command(&name, Some(&tag), at, orient),
            self.wire(&source, target)?,
        ];
        let label = format!("Connect label {label} to {}", shown_end(target));
        let edit = self.with_free_flags(self.edit(label, commands));
        Some(self.with_routes(edit, &block_name(&target.block).into_iter().collect()))
    }

    fn reconnect(&self, wire: &WireId, source: &WireId, target: &WireId) -> Translated {
        if wire == target {
            return Ok(self.connect(source, target));
        }
        let Some(edit) = self.disconnect(wire) else {
            return Ok(None);
        };
        let commands = self.disconnect_end(wire).zip(self.wire(source, target));
        let Some((disconnect, connect)) = commands else {
            return Ok(Some(edit));
        };
        let label = format!("Connect {} to {}", shown_end(source), shown_end(target));
        let edit = self.edit(label, vec![disconnect, connect]);
        let blocks = [wire, target].map(|end| block_name(&end.block));
        Ok(Some(self.with_routes(
            edit,
            &blocks.into_iter().flatten().collect(),
        )))
    }

    fn disconnect(&self, wire: &WireId) -> Option<Edit> {
        let label = match self.0.is_open_input(wire) {
            true => remove_input(wire),
            false => format!("Disconnect {}", shown_end(wire)),
        };
        let edit = self.edit(label, vec![self.disconnect_end(wire)?]);
        // The port goes back to the default side.
        Some(self.with_routes(edit, &block_name(&wire.block).into_iter().collect()))
    }

    fn route(&self, wire: &WireId, bends: &[Point]) -> Translated {
        if let Some(name) = outport(wire) {
            return Err(Refusal::OutportRoute(name.to_owned()));
        }
        let via = self.set_via(wire, bends);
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
            let block = blocks.find(|block| ItemId::from(block.id) == id)?;
            Some(searched_area(&id, block.rect))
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
            from: Some(from.clone()),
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
            ItemId::Inport(name)
            | ItemId::Block(name)
            | ItemId::Outport(name)
            | ItemId::Label(name)
            | ItemId::Tag { label: name, .. }
                if **name == *to =>
            {
                return Ok(None);
            }
            // A label and its tags have one name.
            ItemId::Label(name) | ItemId::Tag { label: name, .. } => (
                Command::RenameLabel {
                    graph,
                    name: old(name)?,
                    to: new()?,
                },
                match item {
                    ItemId::Tag { tag, .. } => ItemId::Tag {
                        label: to.into(),
                        tag: tag.clone(),
                    },
                    _ => ItemId::Label(to.into()),
                },
            ),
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
        let label = format!("Rename {} to {to}", named(item));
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
        [ItemId::Label(label)] => format!("label {label}"),
        [ItemId::Tag { label, .. }] => format!("tap of label {label}"),
        items => format!("{} items", items.len()),
    }
}

/// Returns what has the name that the user gives an item: for a tag its label.
pub(crate) fn named(item: &ItemId) -> String {
    match item.label() {
        Some(label) => format!("label {label}"),
        None => shown(std::slice::from_ref(item)),
    }
}

/// Returns the name of a port, as a reference in the file has it. A tag stands for its
/// label.
pub(crate) fn shown_end(end: &WireId) -> String {
    let (PortId::Input(port) | PortId::Output(port)) = &end.port;
    match &end.block {
        ItemId::Block(block) => format!("{block}.{port}"),
        ItemId::Label(label) | ItemId::Tag { label, .. } => format!("label {label}"),
        ItemId::Note(_) | ItemId::Inport(_) | ItemId::Outport(_) => port.to_string(),
    }
}

fn block_name(id: &ItemId) -> Option<&str> {
    match id {
        ItemId::Block(name) => Some(name),
        _ => None,
    }
}

/// Returns the wire that a command routes.
fn routed(command: &Command) -> Option<WireId> {
    match command {
        Command::SetVia { block, input, .. } => Some(WireId::new(
            ItemId::Block(block.as_str().into()),
            PortId::Input(input.as_str().into()),
        )),
        Command::ChangeLabel(ChangedLabel {
            name,
            wire: WireChange::Route(_),
            ..
        }) => Some(label_end(name)),
        _ => None,
    }
}

/// Returns the input or the outport that a wire feeds; `None` for a label.
pub(crate) fn target(wire: &WireId) -> Option<WireTarget> {
    if let Some(name) = outport(wire) {
        return Some(WireTarget::Outport(Name::new(name)?));
    }
    let (block, input) = input(wire)?;
    Some(WireTarget::Input {
        block: Name::new(block)?,
        input: Name::new(input)?,
    })
}

/// Returns the block and the input that a wire feeds; `None` for an outport or a label.
fn input(wire: &WireId) -> Option<(&str, &str)> {
    match (&wire.block, &wire.port) {
        (ItemId::Block(block), PortId::Input(input)) => Some((block, input)),
        _ => None,
    }
}

fn outport(wire: &WireId) -> Option<&str> {
    match &wire.block {
        ItemId::Outport(name) => Some(name),
        _ => None,
    }
}

/// Returns the start of a wire as the file names it.
pub(crate) fn reference(source: &WireId) -> Option<WireReference> {
    match (&source.block, &source.port) {
        (ItemId::Inport(name), _) => Some(WireReference::Inport(Name::new(name)?)),
        (ItemId::Block(block) | ItemId::Tag { label: block, .. }, PortId::Output(output)) => {
            Some(WireReference::Output {
                block: Name::new(block)?,
                output: Name::new(output)?,
            })
        }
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

/// Returns the middle of a side of a rectangle.
fn middle(rect: Rect, side: geom::Side) -> Point {
    let (center, half) = (rect.center(), rect.size() * 0.5);
    center
        + match side {
            geom::Side::Left => Vec2::new(-half.x, 0.0),
            geom::Side::Right => Vec2::new(half.x, 0.0),
            geom::Side::Top => Vec2::new(0.0, -half.y),
            geom::Side::Bottom => Vec2::new(0.0, half.y),
        }
}

/// Returns the orientation of a signal that leaves a block at a side.
fn facing(side: geom::Side) -> geom::Orientation {
    match side {
        geom::Side::Right => geom::Orientation::Right,
        geom::Side::Left => geom::Orientation::Left,
        geom::Side::Top => geom::Orientation::Up,
        geom::Side::Bottom => geom::Orientation::Down,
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
mod label_tests;
#[cfg(test)]
mod tests;
