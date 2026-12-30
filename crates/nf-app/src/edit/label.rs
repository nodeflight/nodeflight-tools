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

//! Labels and their tags.
//!
//! What reads a removed label or tag stays in its place without a source.

use std::collections::BTreeMap;

use nf_core::compile::WireTarget;
use nf_core::model::{
    Block, Graph, Label, Name, Orientation, Point, ProjectPath, Side, WireReference,
};
use nf_kdl::{Document, Node};
use nf_layout::{Port, Shape};

use super::block::{open, orient};
use super::names::{Symbol, expect_free};
use super::tree::{self, Slot};
use super::{Draft, Outcome, Pending, Target};
use crate::command::{
    ChangedLabel, LabelWire, NewLabel, NewTag, Setting, WireChange, wire_reference,
};
use crate::error::{Error, NameKind};
use crate::labels::{free_tags, names_label, readers, reference};

/// Distance of a new label from its source, and of a new tag from its reader.
const GAP: i32 = 20;

/// Parts of the command `add_tag`.
pub struct TagRequest<'a> {
    pub graph: &'a str,
    pub label: &'a Name,
    pub name: Option<&'a Name>,
    pub at: Option<Point>,
    pub orient: Option<Orientation>,
    pub readers: &'a [WireTarget],
}

/// Parts of the command `wires_to_label`.
pub struct LabelRequest<'a> {
    pub graph: &'a str,
    pub from: &'a WireReference,
    pub name: &'a Name,
    pub at: Option<Point>,
    /// `None` for every reader of the source.
    pub readers: Option<&'a [WireTarget]>,
}

/// Returns the direction of a wire that leaves a block at a side.
fn away(side: Side) -> Orientation {
    match side {
        Side::Left => Orientation::Left,
        Side::Right => Orientation::Right,
        Side::Top => Orientation::Up,
        Side::Bottom => Orientation::Down,
    }
}

/// Returns the direction of a wire that enters a block at a side.
fn into(side: Side) -> Orientation {
    match side {
        Side::Left => Orientation::Right,
        Side::Right => Orientation::Left,
        Side::Top => Orientation::Down,
        Side::Bottom => Orientation::Up,
    }
}

/// Returns the place outside a port.
fn beside(port: &Port) -> Point {
    let Point { x, y } = port.position;
    match port.side {
        Side::Left => Point {
            x: x.saturating_sub(GAP),
            y,
        },
        Side::Right => Point {
            x: x.saturating_add(GAP),
            y,
        },
        Side::Top => Point {
            x,
            y: y.saturating_sub(GAP),
        },
        Side::Bottom => Point {
            x,
            y: y.saturating_add(GAP),
        },
    }
}

fn unknown_label(name: &Name) -> Error {
    Error::edit(format!("Unknown label {name}"))
}

fn duplicate_reader(reader: &WireTarget) -> Error {
    Error::edit(format!("Duplicate reader {reader}"))
}

/// Visits each node of a wire to an input or an outport, with the reader.
fn visit_readers(
    document: &mut Document,
    mut visit: impl FnMut(&mut Node, &WireTarget) -> Outcome,
) -> Outcome {
    for node in document.nodes_mut() {
        let Some(name) = tree::label(node).and_then(|name| Name::new(&name)) else {
            continue;
        };
        match tree::kind(node) {
            "outport" => visit(node, &WireTarget::Outport(name))?,
            "block" if !node.children().is_empty() => {
                for child in node.children_mut() {
                    let input = tree::label(child).filter(|_| tree::kind(child) == "input");
                    if let Some(input) = input.and_then(|input| Name::new(&input)) {
                        let block = name.clone();
                        visit(child, &WireTarget::Input { block, input })?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Gives a reader another source. The bends led to the old one.
fn set_reader(node: &mut Node, from: &WireReference) -> Outcome {
    tree::respell_property(node, "from", &from.to_string())?;
    tree::set_via(node, &[])
}

/// Takes the wire from each input, outport and label whose source is one for which
/// `is_read` holds. The reader stays, so that the lost wire is an error of the graph: a
/// list without the input would compile and compute something else.
pub fn open_readers(nodes: &mut [Node], is_read: &dyn Fn(&WireReference) -> bool) -> Outcome {
    let is_fed = |node: &Node| {
        let from = tree::text(node, "from").and_then(|from| wire_reference(&from));
        from.is_some_and(|from| is_read(&from))
    };
    for node in nodes {
        match tree::kind(node) {
            "outport" | "label" if is_fed(node) => open(node)?,
            // `children_mut` adds an empty list of children to a node without one.
            "block" if !node.children().is_empty() => {
                for child in node.children_mut() {
                    if tree::kind(child) == "input" && is_fed(child) {
                        open(child)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Sets the source of a `label` node with its bends.
fn set_wire(node: &mut Node, wire: Option<&LabelWire>) -> Outcome {
    let Some(LabelWire { from, via }) = wire else {
        node.remove_prop("from");
        return tree::set_via(node, &[]);
    };
    node.set_prop(tree::word("from")?, tree::quoted(&from.to_string()));
    tree::set_via(node, via)
}

pub fn tag_node(name: &Name, tag: &NewTag) -> Outcome<Node> {
    let mut node = tree::named("tag", name)?;
    tree::set_at(&mut node, tag.at)?;
    orient(&mut node, tag.orient)?;
    Ok(node)
}

pub fn label_node(new: &NewLabel) -> Outcome<Node> {
    let mut node = tree::named("label", &new.name)?;
    tree::set_at(&mut node, new.at)?;
    orient(&mut node, new.orient)?;
    if new.doc.is_some() {
        tree::set_doc(node.children_mut(), tree::LABEL, new.doc.as_deref())?;
    }
    if new.source.is_some() {
        set_wire(&mut node, new.source.as_ref())?;
    }
    for (name, tag) in &new.tags {
        node.children_mut().push(tag_node(name, tag)?);
    }
    Ok(node)
}

impl Draft<'_> {
    fn label<'g>(&self, graph: &'g Graph, name: &Name) -> Outcome<&'g Label> {
        graph.labels.get(name).ok_or_else(|| unknown_label(name))
    }

    fn expect_tag(&self, graph: &Graph, label: &Name, name: &Name) -> Outcome {
        match self.label(graph, label)?.tags.get(name) {
            Some(_) => Ok(()),
            None => Err(Error::edit(format!("Unknown tag {name} of label {label}"))),
        }
    }

    /// Changes the node of a label.
    fn edit_label(
        &mut self,
        path: &ProjectPath,
        name: &Name,
        change: impl FnOnce(&mut Node) -> Outcome,
    ) -> Outcome {
        self.edit(path, |document| {
            match tree::find(document.nodes_mut(), "label", name) {
                Some(node) => change(node),
                None => Err(unknown_label(name)),
            }
        })
    }

    pub(super) fn add_label(&mut self, new: &NewLabel) -> Outcome {
        let path = self.graph_path(&new.graph)?;
        expect_free(self.graph(&path)?, &path, NameKind::Label, &new.name)?;
        if let Some(wire) = &new.source {
            let (label, from) = (new.name.clone(), wire.from.clone());
            self.expect(path.clone(), Pending::LabelSource { label, from });
        }
        let node = label_node(new)?;
        self.edit(&path, |document| {
            tree::insert(document.nodes_mut(), tree::GRAPH, node, Slot::Sorted)
        })
    }

    pub(super) fn change_label(&mut self, change: &ChangedLabel) -> Outcome {
        let path = self.graph_path(&change.graph)?;
        let graph = self.graph(&path)?;
        let name = &change.name;
        let label = self.label(graph, name)?;
        match &change.wire {
            WireChange::Keep | WireChange::Clear => {}
            WireChange::Route(_) if label.source.is_some() => {}
            WireChange::Route(_) => {
                let headline = format!("Unexpected via on label {name}, missing source");
                return Err(Error::edit(headline));
            }
            WireChange::Replace(wire) => {
                let (label, from) = (name.clone(), wire.from.clone());
                self.expect(path.clone(), Pending::LabelSource { label, from });
            }
        }
        self.edit_label(&path, name, |node| {
            match &change.wire {
                WireChange::Keep => {}
                WireChange::Route(via) => tree::set_via(node, via)?,
                WireChange::Clear => set_wire(node, None)?,
                WireChange::Replace(wire) => set_wire(node, Some(wire))?,
            }
            place(node, change.at, change.orient)?;
            match &change.doc {
                Setting::Keep => Ok(()),
                Setting::Clear => tree::set_doc(node.children_mut(), tree::LABEL, None),
                Setting::Set(doc) => tree::set_doc(node.children_mut(), tree::LABEL, Some(doc)),
            }
        })
    }

    pub(super) fn remove_label(&mut self, graph: &str, name: &Name) -> Outcome {
        let path = self.graph_path(graph)?;
        let graph = self.graph(&path)?.clone();
        self.label(&graph, name)?;
        let is_read = |from: &WireReference| names_label(&graph, name, from);
        self.edit(&path, |document| {
            let nodes = document.nodes_mut();
            if let Some(at) = tree::position(nodes, "label", name) {
                nodes.remove(at);
            }
            open_readers(nodes, &is_read)
        })
    }

    pub(super) fn add_tag(&mut self, new: &TagRequest<'_>) -> Outcome {
        let path = self.graph_path(new.graph)?;
        let graph = self.graph(&path)?;
        let label = self.label(graph, new.label)?;
        let name = match new.name {
            Some(name) if label.tags.get(name).is_some() => {
                let headline = format!("Duplicate tag {name} of label {}", new.label);
                return Err(Error::edit(headline));
            }
            Some(name) => name.clone(),
            None => free_tags(graph, new.label).next().ok_or_else(|| {
                Error::edit(format!("Missing name for tag of label {}", new.label))
            })?,
        };
        for (index, reader) in new.readers.iter().enumerate() {
            if new.readers[..index].contains(reader) {
                return Err(duplicate_reader(reader));
            }
        }
        let port = match new.readers.first() {
            Some(reader) => Some(self.reader_port(graph, reader)?),
            None => None,
        };
        let at = new.at.or_else(|| port.as_ref().map(beside));
        let tag = NewTag {
            at: at.ok_or_else(|| {
                Error::edit(format!("Missing place of tag in label {}", new.label))
            })?,
            orient: new
                .orient
                .or_else(|| port.map(|port| into(port.side)))
                .unwrap_or_default(),
        };
        let node = tag_node(&name, &tag)?;
        self.edit_label(&path, new.label, |label| {
            tree::insert(label.children_mut(), tree::LABEL, node, Slot::Last)
        })?;
        let from = reference(new.label, &name);
        for reader in new.readers {
            match reader {
                WireTarget::Input { block, input } => {
                    self.connect(&path, block, input, &from, None, &[])?;
                }
                WireTarget::Outport(port) => {
                    let keep = &Setting::Keep;
                    self.change_item(&path, Symbol::Outport, port, keep, None, |node| {
                        tree::respell_property(node, "from", &from.to_string())
                    })?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn change_tag(
        &mut self,
        graph: &str,
        label: &Name,
        name: &Name,
        at: Option<Point>,
        orient: Option<Orientation>,
    ) -> Outcome {
        let path = self.graph_path(graph)?;
        self.expect_tag(self.graph(&path)?, label, name)?;
        self.edit_label(&path, label, |node| {
            match tree::find(node.children_mut(), "tag", name) {
                Some(tag) => place(tag, at, orient),
                None => Ok(()),
            }
        })
    }

    pub(super) fn remove_tag(&mut self, graph: &str, label: &Name, name: &Name) -> Outcome {
        let path = self.graph_path(graph)?;
        let graph = self.graph(&path)?;
        self.expect_tag(graph, label, name)?;
        let tag = reference(label, name);
        let is_read = |from: &WireReference| *from == tag;
        self.edit(&path, |document| {
            let nodes = document.nodes_mut();
            if let Some(node) = tree::find(nodes, "label", label) {
                let children = node.children_mut();
                if let Some(at) = tree::position(children, "tag", name) {
                    children.remove(at);
                }
            }
            open_readers(nodes, &is_read)
        })
    }

    pub(super) fn wires_to_label(&mut self, request: &LabelRequest<'_>) -> Outcome {
        let path = self.graph_path(request.graph)?;
        let graph = self.graph(&path)?;
        let LabelRequest { from, name, .. } = *request;
        expect_free(graph, &path, NameKind::Label, name)?;
        if graph.label_of(from).is_some() {
            return Err(names_a_label(from, name));
        }
        if let Some(holder) = graph.label_from(from) {
            let holder = &holder.name.value;
            return Err(Error::signal_named(name, from, &path, holder));
        }
        if !self.has_source(graph, from) {
            return Err(Error::edit(format!("Unknown source {from}")));
        }
        let wired = readers(graph).filter(|(_, own)| *own == from);
        let mut wired: Vec<WireTarget> = wired.map(|(reader, _)| reader).collect();
        if let Some(wanted) = request.readers {
            for (index, reader) in wanted.iter().enumerate() {
                if wanted[..index].contains(reader) {
                    return Err(duplicate_reader(reader));
                }
                if !wired.contains(reader) {
                    let headline = format!("Unexpected reader {reader}, not wired to {from}");
                    return Err(Error::edit(headline));
                }
            }
            wired.retain(|reader| wanted.contains(reader));
        }
        if wired.is_empty() {
            return Err(Error::edit(format!("Missing wire of {from}")));
        }

        let source = self.source_port(graph, from)?;
        let new = NewLabel {
            graph: path.to_string(),
            name: name.clone(),
            source: Some(LabelWire {
                from: from.clone(),
                via: Vec::new(),
            }),
            at: request.at.unwrap_or_else(|| beside(&source)),
            orient: away(source.side),
            doc: None,
            tags: BTreeMap::new(),
        };
        // By the order of the readers, which the map of a new label does not keep.
        let mut tags = Vec::new();
        for (reader, tag) in wired.into_iter().zip(free_tags(graph, name)) {
            let port = self.reader_port(graph, &reader)?;
            let place = NewTag {
                at: beside(&port),
                orient: into(port.side),
            };
            tags.push((reader, tag, place));
        }
        let mut node = label_node(&new)?;
        for (_, name, tag) in &tags {
            node.children_mut().push(tag_node(name, tag)?);
        }
        self.edit(&path, |document| {
            visit_readers(document, |node, reader| {
                match tags.iter().find(|(own, ..)| own == reader) {
                    Some((_, tag, _)) => set_reader(node, &reference(name, tag)),
                    None => Ok(()),
                }
            })?;
            tree::insert(document.nodes_mut(), tree::GRAPH, node, Slot::Sorted)
        })
    }

    pub(super) fn label_to_wires(&mut self, graph: &str, name: &Name) -> Outcome {
        let path = self.graph_path(graph)?;
        let graph = self.graph(&path)?;
        let Some(source) = &self.label(graph, name)?.source else {
            let headline = format!("Cannot replace label {name} by wires, missing source");
            return Err(Error::edit(headline));
        };
        let from = source.from.value.clone();
        let own = readers(graph).filter(|(_, from)| {
            let label = graph.label_of(from);
            label.is_some_and(|label| label.name.value == *name)
        });
        let own: Vec<WireTarget> = own.map(|(reader, _)| reader).collect();
        self.edit(&path, |document| {
            visit_readers(document, |node, reader| {
                if own.contains(reader) {
                    set_reader(node, &from)?;
                }
                Ok(())
            })?;
            let nodes = document.nodes_mut();
            if let Some(at) = tree::position(nodes, "label", name) {
                nodes.remove(at);
            }
            Ok(())
        })
    }

    /// Returns the shape of a block with the ports of what it instantiates, or with
    /// those that the graph shows when they are unknown.
    fn shape(&self, graph: &Graph, block: &Block) -> Shape {
        let interface = match self.addressed_target(block) {
            Some(Target::Module(module)) => {
                nf_layout::Interface::Module(module, self.base.catalog().symbol_of(block))
            }
            Some(Target::Own(_, content) | Target::Library(_, content)) => {
                nf_layout::Interface::Graph(content)
            }
            None => nf_layout::Interface::Unknown(graph),
        };
        Shape::of_block(block, interface)
    }

    /// Returns the port that a wire leaves.
    fn source_port(&self, graph: &Graph, from: &WireReference) -> Outcome<Port> {
        let (shape, name) = match from {
            WireReference::Inport(name) => {
                let port = graph.inports.get(name);
                (port.map(Shape::of_inport), name)
            }
            WireReference::Output { block, output } => {
                let block = graph.blocks.get(block);
                (block.map(|block| self.shape(graph, block)), output)
            }
        };
        let shape = shape.ok_or_else(|| Error::edit(format!("Unknown source {from}")))?;
        Ok(port(&shape, &shape.outputs, name, Side::OUTPUT))
    }

    /// Returns the port that a wire enters.
    fn reader_port(&self, graph: &Graph, reader: &WireTarget) -> Outcome<Port> {
        let (shape, name) = match reader {
            WireTarget::Input { block, input } => {
                (self.shape(graph, self.block(graph, block)?), input)
            }
            WireTarget::Outport(name) => {
                let port = graph.outports.get(name);
                let error = || Error::edit(format!("Unknown outport {name}"));
                (Shape::of_outport(port.ok_or_else(error)?), name)
            }
        };
        Ok(port(&shape, &shape.inputs, name, Side::INPUT))
    }
}

/// Finds a port of a shape. One that the shape does not have, such as the input of a
/// block that reads a param, is at the corner of the block.
fn port(shape: &Shape, ports: &[Port], name: &Name, side: Side) -> Port {
    let found = ports.iter().find(|port| port.name == **name);
    found.cloned().unwrap_or_else(|| {
        let position = shape.rectangle.position;
        Port {
            name: name.to_string(),
            side,
            position: match side {
                Side::Right => Point {
                    x: shape.rectangle.right(),
                    ..position
                },
                _ => position,
            },
        }
    })
}

fn place(node: &mut Node, at: Option<Point>, to: Option<Orientation>) -> Outcome {
    if let Some(at) = at {
        tree::set_at(node, at)?;
    }
    to.map_or(Ok(()), |to| orient(node, to))
}

/// Returns the error of a label that has the source `from` by a command: the source is a
/// tag, or another label names its signal. A later command can have changed the label.
pub fn misnamed(
    graph: &Graph,
    path: &ProjectPath,
    label: &Name,
    from: &WireReference,
) -> Option<Error> {
    let has_source = |own: &&Label| {
        let source = own.source.as_ref();
        source.is_some_and(|source| source.from.value == *from)
    };
    graph.labels.get(label).filter(has_source)?;
    if graph.label_of(from).is_some() {
        return Some(names_a_label(from, label));
    }
    let mut others = graph.labels.iter().filter(has_source);
    let holder = others.find(|own| own.name.value != *label)?;
    Some(Error::signal_named(label, from, path, &holder.name.value))
}

/// Refuses a tag as the source of a label.
fn names_a_label(from: &WireReference, label: &Name) -> Error {
    Error::edit(format!(
        "Invalid source {from} of label {label}, names label"
    ))
}
