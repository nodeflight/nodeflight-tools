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

//! New graphs, empty or with blocks that move into them.
//!
//! The interface of a graph with blocks follows from what crosses its border:
//!
//! - A schedule port per schedule that the blocks use, with its name.
//! - A param per param that the blocks read, with its name and declaration.
//!   The instance binds it, so that the param of the project stays the same.
//! - An inport per outside source, whatever number of inputs reads it.
//! - An outport per output that something outside reads.
//!
//! A label that is read on one side goes to that side. One with its source or readers on
//! both sides is there on each side that reads it, and its port has its name.

use std::collections::{BTreeMap, BTreeSet};

use nf_core::catalog::{ArgumentKind, TopRole};
use nf_core::compile::WireTarget;
use nf_core::format::Format;
use nf_core::model::{
    ArgumentValue, Block, BlockKind, Graph, GraphReference, InnerPath, Label, Literal, Name,
    Orientation, Point, ProjectPath, Source as Feed, WireReference,
};
use nf_kdl::{Document, Node};

use super::block::{include_position, orient};
use super::function::Part;
use super::label::{label_node, tag_node};
use super::names::{Item, Symbol};
use super::source::Kind;
use super::tree::{self, Slot};
use super::{Draft, Outcome, interface};
use crate::command::{LabelWire, NewLabel, NewTag, wire_reference};
use crate::error::{Error, NameKind};
use crate::labels::{readers, reference};

/// Parts of the command.
pub struct Request<'a> {
    pub graph: ProjectPath,
    pub blocks: &'a [Name],
    pub name: &'a Name,
    pub new_graph: &'a Name,
    pub path: Option<&'a InnerPath>,
    pub at: Option<Point>,
}

/// Distance between ports.
const PORT_STEP: i32 = 40;
/// Distance from a port to the blocks.
const PORT_MARGIN: i32 = 120;
/// Place of a label from the corner of its inport.
const LABEL_OFFSET: Point = Point { x: 50, y: 10 };

/// What crosses the border of the new graph.
struct Border {
    schedules: Vec<Name>,
    params: Vec<Name>,
    /// In the order of the ports.
    inports: Vec<Entry>,
    /// Outputs with their outport.
    outports: Vec<(WireReference, Name)>,
    /// Labels that do not stay as they are.
    labels: Vec<Split>,
}

/// Inport of the new graph.
struct Entry {
    /// Outside source; `None` for the one that a label lacks.
    source: Option<WireReference>,
    /// Reference that the instance reads: the source, or a tag of a label.
    from: WireReference,
    name: Name,
}

/// Label that moves, or that is on both sides afterwards.
struct Split {
    name: Name,
    inner: Option<InnerLabel>,
    /// Tags of the label outside; `None` for a label that leaves the graph.
    outer: Option<BTreeSet<Name>>,
}

struct InnerLabel {
    feed: InnerFeed,
    tags: BTreeSet<Name>,
}

enum InnerFeed {
    /// The source that the label has.
    Own,
    /// Inport of the new graph.
    Inport(Name),
}

/// Tags with a reader, by label.
type ReadTags = BTreeMap<Name, BTreeSet<Name>>;

fn port<'p>(ports: &'p [(WireReference, Name)], source: &WireReference) -> Option<&'p Name> {
    let mut ports = ports.iter();
    ports.find(|(from, _)| from == source).map(|(_, name)| name)
}

/// Names the ports for `sources`: by the block, with the output when several
/// outputs of the block have a port, and numbered when the name is one of `taken`.
fn name_ports(
    sources: Vec<WireReference>,
    mut taken: BTreeSet<Name>,
    fallback: &str,
) -> Vec<(WireReference, Name)> {
    let mut outputs: BTreeMap<Name, usize> = BTreeMap::new();
    for source in &sources {
        if let WireReference::Output { block, .. } = source {
            *outputs.entry(block.clone()).or_default() += 1;
        }
    }
    let mut ports = Vec::new();
    for source in sources {
        let base = match &source {
            WireReference::Inport(name) => name.to_string(),
            WireReference::Output { block, output } if outputs.get(block) > Some(&1) => {
                format!("{block}_{output}")
            }
            WireReference::Output { block, .. } => block.to_string(),
        };
        // One name more than there are taken ones is free. A name with a
        // number can exceed the length of a name, a short one cannot.
        let count = taken.len() + 1;
        let numbered = (2..).map(|number: usize| format!("{base}_{number}"));
        let short = (1..).map(|number: usize| format!("{fallback}{number}"));
        let names = [base.clone()].into_iter();
        let names = names.chain(numbered.take(count)).chain(short.take(count));
        let mut names = names.filter_map(|name| Name::new(&name));
        if let Some(name) = names.find(|name| !taken.contains(name)) {
            taken.insert(name.clone());
            ports.push((source, name));
        }
    }
    ports
}

fn port_at(x: i32, top: i32, index: usize) -> Point {
    let index = i32::try_from(index).unwrap_or(i32::MAX);
    Point {
        x,
        y: top.saturating_add(index.saturating_mul(PORT_STEP)),
    }
}

/// Returns the tags that the moved blocks read, and those that anything else reads.
fn read_tags(graph: &Graph, moved: &BTreeSet<Name>) -> (ReadTags, ReadTags) {
    let (mut inside, mut outside) = (ReadTags::new(), ReadTags::new());
    for (reader, from) in readers(graph) {
        let (Some(label), WireReference::Output { output, .. }) = (graph.label_of(from), from)
        else {
            continue;
        };
        let is_inside = matches!(&reader, WireTarget::Input { block, .. } if moved.contains(block));
        let tags = if is_inside { &mut inside } else { &mut outside };
        let tags = tags.entry(label.name.value.clone()).or_default();
        tags.insert(output.clone());
    }
    (inside, outside)
}

/// Decides on the labels, and returns the ports that they need.
fn split_labels(
    graph: &Graph,
    moved: &BTreeSet<Name>,
) -> (Vec<Split>, Vec<Entry>, Vec<(WireReference, Name)>) {
    let (inside, outside) = read_tags(graph, moved);
    let (mut splits, mut inports, mut outports) = (Vec::new(), Vec::<Entry>::new(), Vec::new());
    for label in &graph.labels {
        let name = &label.name.value;
        let source = label.source.as_ref().map(|source| &source.from.value);
        let is_moved =
            matches!(source, Some(WireReference::Output { block, .. }) if moved.contains(block));
        let (inner, outer) = (inside.get(name), outside.get(name));
        let all = label.tags.iter().map(|tag| &tag.name.value);
        // The tags that nothing outside needs any more go.
        let left = |entry: Option<&Name>| -> BTreeSet<Name> {
            let is_left = |tag: &&Name| {
                let is_inner = inner.is_some_and(|tags| tags.contains(*tag));
                let is_outer = outer.is_some_and(|tags| tags.contains(*tag));
                is_outer || !is_inner || entry == Some(*tag)
            };
            all.clone().filter(is_left).cloned().collect()
        };
        let own = |tags: BTreeSet<Name>| InnerLabel {
            feed: InnerFeed::Own,
            tags,
        };
        let (inner, outer) = match (source.filter(|_| is_moved), inner, outer) {
            // Nothing outside reads the label.
            (Some(_), _, None) => (Some(own(all.cloned().collect())), None),
            (Some(from), inner, Some(_)) => {
                if port(&outports, from).is_none() {
                    outports.push((from.clone(), name.clone()));
                }
                (inner.cloned().map(own), Some(left(None)))
            }
            (None, None, _) => continue,
            (None, Some(tags), outer) => {
                let mut entries = inports.iter();
                let present = entries.find(|e| source.is_some() && e.source.as_ref() == source);
                let present = present.map(|entry| entry.name.clone());
                // By the order of the file.
                let first = all.clone().find(|tag| tags.contains(*tag));
                let is_new = present.is_none();
                if let Some(tag) = first.filter(|_| is_new) {
                    inports.push(Entry {
                        source: source.cloned(),
                        from: reference(name, tag),
                        name: name.clone(),
                    });
                }
                let inner = InnerLabel {
                    feed: InnerFeed::Inport(present.unwrap_or_else(|| name.clone())),
                    tags: tags.clone(),
                };
                let is_needed = is_new || outer.is_some();
                let entry = first.filter(|_| is_new);
                (Some(inner), is_needed.then(|| left(entry)))
            }
        };
        splits.push(Split {
            name: name.clone(),
            inner,
            outer,
        });
    }
    (splits, inports, outports)
}

/// Builds the label of the new graph from the `node` of the old one. `wire` has the new
/// source with the place; `None` for a label that keeps both.
///
/// A comment stays at the one place that a label or a tag has afterwards, and outside
/// when there are two.
fn inner_label(
    label: &Label,
    node: &Node,
    split: &Split,
    tags: &BTreeSet<Name>,
    wire: Option<(WireReference, Point)>,
) -> Outcome<Node> {
    let Some(outer) = &split.outer else {
        let mut node = node.clone();
        node.children_mut().retain(|child| {
            let is_inner = |name: String| tags.iter().any(|tag| **tag == *name);
            tree::kind(child) != "tag" || tree::label(child).is_some_and(is_inner)
        });
        if let Some((from, at)) = wire {
            node.set_prop(tree::word("from")?, tree::quoted(&from.to_string()));
            tree::set_via(&mut node, &[])?;
            tree::set_at(&mut node, at)?;
            orient(&mut node, Orientation::default())?;
        }
        return Ok(node);
    };
    let (source, at, to) = match wire {
        Some((from, at)) => {
            let source = LabelWire {
                from,
                via: Vec::new(),
            };
            (Some(source), at, Orientation::default())
        }
        None => {
            let source = label.source.as_ref().map(|source| LabelWire {
                from: source.from.value.clone(),
                via: source.via.clone(),
            });
            (source, label.position, label.orientation)
        }
    };
    let mut inner = label_node(&NewLabel {
        graph: String::new(),
        name: label.name.value.clone(),
        source,
        at,
        orient: to,
        doc: label.doc.clone(),
        tags: BTreeMap::new(),
    })?;
    for tag in label
        .tags
        .iter()
        .filter(|tag| tags.contains(&tag.name.value))
    {
        let name = &tag.name.value;
        let present = tree::position(node.children(), "tag", name);
        let tag = match present.filter(|_| !outer.contains(name)) {
            Some(at) => node.children()[at].clone(),
            None => {
                let place = NewTag {
                    at: tag.position,
                    orient: tag.orientation,
                };
                tag_node(name, &place)?
            }
        };
        inner.children_mut().push(tag);
    }
    Ok(inner)
}

/// Returns the name of a `block` node.
fn block_name(node: &Node) -> Option<Name> {
    let name = tree::label(node).filter(|_| tree::kind(node) == "block");
    name.and_then(|name| Name::new(&name))
}

fn is_moved_node(node: &Node, moved: &BTreeSet<Name>) -> bool {
    block_name(node).is_some_and(|name| moved.contains(&name))
}

/// Returns a graph file that has only its header.
fn empty_graph() -> Outcome<Document> {
    let mut header = tree::node(Format::Graph.node())?;
    header.set_prop(tree::word("version")?, tree::number(&Literal::from(1))?);
    let mut document = Document::default();
    document.nodes_mut().push(header);
    Ok(document)
}

/// Adds a graph to the project file.
fn list_graph(document: &mut Document, name: &Name, path: &ProjectPath) -> Outcome {
    let mut node = tree::named("graph", name)?;
    node.push_arg(tree::quoted(path));
    tree::insert(document.nodes_mut(), tree::PROJECT, node, Slot::Sorted)
}

impl Draft<'_> {
    pub(super) fn create_subsystem(&mut self, request: &Request<'_>) -> Outcome {
        let path = self.new_graph_path(request.new_graph, request.path)?;
        let graph = self.graph(&request.graph)?;
        let moved = self.moved_blocks(graph, request)?;
        let border = self.border(graph, &moved)?;
        let is_gone = |split: &Split| split.name == *request.name && split.outer.is_none();
        let is_label = graph.labels.get(request.name).is_some();
        if is_label && !border.labels.iter().any(is_gone) {
            let (name, block) = (request.name, NameKind::Block);
            return Err(Error::name_taken(
                block,
                name,
                &request.graph,
                NameKind::Label,
            ));
        }
        let blocks = moved.iter().filter_map(|name| graph.blocks.get(name));
        let positions: Vec<Point> = blocks.map(|block| block.position).collect();
        let corner = Point {
            x: positions.iter().map(|at| at.x).min().unwrap_or(0),
            y: positions.iter().map(|at| at.y).min().unwrap_or(0),
        };
        let document = self.inner(graph, &request.graph, &moved, &border, corner)?;
        let mut instance = instance(request, &border)?;
        tree::set_at(&mut instance, request.at.unwrap_or(corner))?;

        let before = self.function(&|_, text| text.to_owned()).ok();
        let values = self.moved_values(request, &moved);
        self.create(&path, Kind::Graph, &document)?;
        self.replace_blocks(request, &moved, &border, instance)?;
        self.include_instance(request, &moved, &path)?;
        for (path, document) in values {
            self.edit(&path, |old| {
                *old = document;
                Ok(())
            })?;
        }

        let Some(before) = before else {
            return Ok(());
        };
        let item = Item {
            symbol: Symbol::Block,
            scope: &request.graph,
            name: request.name,
        };
        let after = self.function(&|part, text| {
            let is_param = match part {
                Part::Block => false,
                Part::Param => true,
                Part::Schedule | Part::Peripheral => return text.to_owned(),
            };
            let border = self.segments(&item, text, is_param);
            let segments = text.split('/').enumerate();
            let inner = segments.filter(|(index, _)| !border.contains(index));
            inner.map(|(_, name)| name).collect::<Vec<_>>().join("/")
        });
        let action = format!("create graph {}", request.new_graph);
        self.expect_same(&before, after, &action)
    }

    /// Adds a graph without content.
    pub(super) fn add_graph(&mut self, name: &Name, path: Option<&InnerPath>) -> Outcome {
        let path = self.new_graph_path(name, path)?;
        self.create(&path, Kind::Graph, &empty_graph()?)?;
        let project = self.project.clone();
        self.edit(&project, |document| list_graph(document, name, &path))
    }

    /// Checks the name and the path of a new graph.
    fn new_graph_path(&self, name: &Name, path: Option<&InnerPath>) -> Outcome<ProjectPath> {
        if self.project().graphs.get(name).is_some() {
            let headline = format!("Duplicate graph {name}");
            return Err(Error::edit(headline));
        }
        let default = format!("{name}.nfgraph");
        let path = path.map_or(default.as_str(), |path| path.as_str());
        let error = || Error::edit(format!("Invalid path {path}"));
        let project_path = ProjectPath::new(path).ok_or_else(error)?;
        if !path.ends_with(".nfgraph") {
            let headline = format!("Expected suffix nfgraph, found {path}");
            return Err(Error::edit(headline));
        }
        self.policy.check_create(&project_path, self.storage)?;
        if self.is_below(&project_path, &self.project().catalog.path.value)? {
            let headline = format!("Invalid path {path}, in catalog directory");
            return Err(Error::edit(headline));
        }
        Ok(project_path)
    }

    /// Checks the blocks to move.
    fn moved_blocks(&self, graph: &Graph, request: &Request<'_>) -> Outcome<BTreeSet<Name>> {
        let mut moved = BTreeSet::new();
        for name in request.blocks {
            let block = self.block(graph, name)?;
            if !moved.insert(name.clone()) {
                return Err(Error::edit(format!("Duplicate block {name} in blocks")));
            }
            let BlockKind::Module(module) = &block.kind else {
                continue;
            };
            let Some(module) = self.base.catalog().modules.get(&module.value) else {
                let module = &module.value;
                let headline = format!("Cannot move block {name}, unknown module {module}");
                return Err(Error::edit(headline));
            };
            for argument in &module.arguments {
                let reason = match argument.kind.top_role() {
                    Some(TopRole::Hardware) => "hardware block",
                    Some(TopRole::ScheduleSource) => "source of schedule",
                    None => continue,
                };
                let headline = format!("Cannot move block {name}, {reason}");
                return Err(Error::edit(headline));
            }
        }
        if moved.is_empty() {
            return Err(Error::edit("Missing block in blocks".to_owned()));
        }
        if graph.blocks.get(request.name).is_some() && !moved.contains(request.name) {
            let (name, block) = (request.name, NameKind::Block);
            return Err(Error::name_taken(block, name, &request.graph, block));
        }
        if self.is_top(&request.graph) {
            let stages: BTreeSet<_> = moved.iter().map(|block| self.stage_of(block)).collect();
            if stages.len() > 1 {
                let headline = "Cannot move blocks of several stages".to_owned();
                return Err(Error::edit(headline));
            }
        }
        Ok(moved)
    }

    /// Returns the stage that includes a block of the top graph; `None` for
    /// the first one, which names no block.
    pub(super) fn stage_of(&self, block: &Name) -> Option<&Name> {
        let mut stages = self.project().output.stages.iter();
        let stage = stages.find(|stage| {
            let include = stage.include.as_ref();
            include.is_some_and(|include| include.blocks.iter().any(|b| b.value == *block))
        });
        stage.map(|stage| &stage.name.value)
    }

    fn border(&self, graph: &Graph, moved: &BTreeSet<Name>) -> Outcome<Border> {
        let is_moved = |from: &WireReference| match from {
            WireReference::Inport(_) => false,
            WireReference::Output { block, .. } => moved.contains(block),
        };
        fn add(sources: &mut Vec<WireReference>, from: &WireReference) {
            if !sources.contains(from) {
                sources.push(from.clone());
            }
        }
        let (labels, mut inports, mut outports) = split_labels(graph, moved);
        let mut sources = Vec::new();
        let mut outputs = Vec::new();
        let mut params = BTreeSet::new();
        let mut schedules = BTreeSet::new();
        for block in &graph.blocks {
            let is_inside = moved.contains(&block.name.value);
            for input in &block.inputs {
                match &input.source {
                    // The label has the port.
                    Feed::Wire { from, .. } if graph.label_of(&from.value).is_some() => {}
                    Feed::Wire { from, .. } => match (is_inside, is_moved(&from.value)) {
                        (true, false) => add(&mut sources, &from.value),
                        (false, true) => add(&mut outputs, &from.value),
                        _ => {}
                    },
                    Feed::Param(param) if is_inside => {
                        params.insert(&param.value);
                    }
                    Feed::Param(_) | Feed::Open => {}
                }
            }
            if !is_inside {
                continue;
            }
            if let BlockKind::Graph { bindings, .. } = &block.kind {
                params.extend(bindings.iter().map(|binding| &binding.from.value));
            }
            schedules.extend(self.schedules_of(block));
        }
        for from in graph.outports.iter().filter_map(|port| port.from.as_ref()) {
            if is_moved(&from.value) {
                add(&mut outputs, &from.value);
            }
        }
        sources.retain(|from| !inports.iter().any(|e| e.source.as_ref() == Some(from)));
        outputs.retain(|from| port(&outports, from).is_none());
        let taken = inports.iter().map(|entry| entry.name.clone()).collect();
        let entries = name_ports(sources, taken, "in").into_iter();
        inports.extend(entries.map(|(from, name)| Entry {
            source: Some(from.clone()),
            from,
            name,
        }));
        let taken = outports.iter().map(|(_, name)| name.clone()).collect();
        outports.extend(name_ports(outputs, taken, "out"));
        if let Some(param) = params.iter().find(|p| graph.params.get(p).is_none()) {
            return Err(Error::edit(format!("Unknown param {param}")));
        }
        if let Some(name) = schedules.iter().find(|s| graph.schedules.get(s).is_none()) {
            return Err(Error::edit(format!("Unknown schedule {name}")));
        }
        let in_order = graph.schedules.iter().map(|item| &item.name.value);
        let schedules = in_order.filter(|name| schedules.contains(*name));
        let in_order = graph.params.iter().map(|item| &item.name.value);
        let params = in_order.filter(|name| params.contains(name));
        Ok(Border {
            schedules: schedules.cloned().collect(),
            params: params.cloned().collect(),
            inports,
            outports,
            labels,
        })
    }

    /// Returns the schedules that a block uses.
    fn schedules_of(&self, block: &Block) -> Vec<Name> {
        let module = match &block.kind {
            BlockKind::Graph { .. } => None,
            BlockKind::Module(module) => self.base.catalog().modules.get(&module.value),
        };
        let arguments = block.arguments.iter().filter(|argument| {
            module.is_none_or(|module| {
                let mut declared = module.arguments.iter();
                let declared = declared.find(|d| d.name == argument.name.as_str());
                declared.is_some_and(|d| matches!(d.kind, ArgumentKind::Schedule { .. }))
            })
        });
        let values = arguments.filter_map(|argument| match &argument.value.value {
            ArgumentValue::Text(text) => Name::new(text),
            _ => None,
        });
        values.collect()
    }

    /// Builds the new graph.
    fn inner(
        &self,
        graph: &Graph,
        path: &ProjectPath,
        moved: &BTreeSet<Name>,
        border: &Border,
        corner: Point,
    ) -> Outcome<Document> {
        let mut document = empty_graph()?;
        let nodes = document.nodes_mut();
        for name in &border.schedules {
            nodes.push(tree::named("schedule", name)?);
        }
        for param in &graph.params {
            if !border.params.contains(&param.name.value) {
                continue;
            }
            let mut node = tree::named("param", &param.name.value)?;
            interface::set_kind(&mut node, &param.kind)?;
            if param.doc.is_some() {
                tree::set_doc(node.children_mut(), tree::ITEM, param.doc.as_deref())?;
            }
            nodes.push(node);
        }
        let left = corner.x.saturating_sub(PORT_MARGIN);
        for (index, entry) in border.inports.iter().enumerate() {
            let mut node = tree::named("inport", &entry.name)?;
            tree::set_at(&mut node, port_at(left, corner.y, index))?;
            nodes.push(node);
        }
        let blocks = moved.iter().filter_map(|name| graph.blocks.get(name));
        let right = blocks.map(|block| {
            // The default width depends on the ports; 120 is the least one.
            let width = block.size.map_or(120, |size| size.value.width());
            block.position.x.saturating_add(width)
        });
        let right = right.max().unwrap_or(corner.x).saturating_add(PORT_MARGIN);
        for (index, (from, name)) in border.outports.iter().enumerate() {
            let mut node = tree::named("outport", name)?;
            node.set_prop(tree::word("from")?, tree::quoted(&from.to_string()));
            tree::set_at(&mut node, port_at(right, corner.y, index))?;
            nodes.push(node);
        }
        let source = self.sources.get(path);
        let source = source.map_or(&[][..], |source| source.document.nodes());
        let mut fed: Vec<&Name> = Vec::new();
        for split in &border.labels {
            let (Some(inner), Some(label)) = (&split.inner, graph.labels.get(&split.name)) else {
                continue;
            };
            let Some(at) = tree::position(source, "label", &split.name) else {
                continue;
            };
            let wire = match &inner.feed {
                InnerFeed::Own => None,
                InnerFeed::Inport(port) => {
                    let index = border.inports.iter().position(|entry| entry.name == *port);
                    let at = port_at(left, corner.y, index.unwrap_or_default());
                    let before = fed.iter().filter(|other| **other == port).count();
                    fed.push(port);
                    let before = i32::try_from(before).unwrap_or(0);
                    let at = Point {
                        x: at.x.saturating_add(LABEL_OFFSET.x),
                        y: at
                            .y
                            .saturating_add(LABEL_OFFSET.y)
                            .saturating_add(10 * before),
                    };
                    Some((WireReference::Inport(port.clone()), at))
                }
            };
            nodes.push(inner_label(label, &source[at], split, &inner.tags, wire)?);
        }
        for block in source.iter().filter(|node| is_moved_node(node, moved)) {
            let mut block = block.clone();
            if !block.children().is_empty() {
                for child in block.children_mut() {
                    rewire(child, |from| {
                        // A label moves with its name.
                        if graph.label_of(from).is_some() {
                            return None;
                        }
                        let mut entries = border.inports.iter();
                        let entry = entries.find(|entry| entry.source.as_ref() == Some(from))?;
                        Some(WireReference::Inport(entry.name.clone()))
                    })?;
                }
            }
            nodes.push(block);
        }
        Ok(document)
    }

    /// Replaces the moved blocks by the instance.
    fn replace_blocks(
        &mut self,
        request: &Request<'_>,
        moved: &BTreeSet<Name>,
        border: &Border,
        instance: Node,
    ) -> Outcome {
        self.edit(&request.graph, |document| {
            let nodes = document.nodes_mut();
            nodes.retain(|node| !is_moved_node(node, moved));
            for split in &border.labels {
                let Some(at) = tree::position(nodes, "label", &split.name) else {
                    continue;
                };
                let Some(tags) = &split.outer else {
                    nodes.remove(at);
                    continue;
                };
                nodes[at].children_mut().retain(|node| {
                    let is_kept = |name: String| tags.iter().any(|tag| **tag == *name);
                    tree::kind(node) != "tag" || tree::label(node).is_some_and(is_kept)
                });
            }
            let outside = |from: &WireReference| {
                let output = port(&border.outports, from)?;
                Some(WireReference::Output {
                    block: request.name.clone(),
                    output: output.clone(),
                })
            };
            for node in nodes.iter_mut() {
                rewire(node, outside)?;
                if tree::kind(node) == "block" && !node.children().is_empty() {
                    for child in node.children_mut() {
                        rewire(child, outside)?;
                    }
                }
            }
            tree::insert(nodes, tree::GRAPH, instance, Slot::Sorted)
        })
    }

    /// Adds the new graph to the project file, and the instance to the stage
    /// of the blocks.
    fn include_instance(
        &mut self,
        request: &Request<'_>,
        moved: &BTreeSet<Name>,
        path: &ProjectPath,
    ) -> Outcome {
        let is_top = self.is_top(&request.graph);
        let project = self.project.clone();
        self.edit(&project, |document| {
            list_graph(document, request.new_graph, path)?;
            let output = tree::child(document.nodes_mut(), "output").filter(|_| is_top);
            let Some(output) = output.filter(|output| !output.children().is_empty()) else {
                return Ok(());
            };
            for stage in output.children_mut() {
                if stage.children().is_empty() {
                    continue;
                }
                let Some(include) = tree::child(stage.children_mut(), "include") else {
                    continue;
                };
                let mut has_moved = false;
                for block in moved {
                    while let Some(at) = include_position(include, block) {
                        include.remove_arg(at);
                        has_moved = true;
                    }
                }
                if has_moved {
                    include.push_arg(tree::bare(request.name));
                }
            }
            Ok(())
        })
    }

    /// Returns the variables files with the names that the params of the moved
    /// blocks get.
    fn moved_values(
        &self,
        request: &Request<'_>,
        moved: &BTreeSet<Name>,
    ) -> Vec<(ProjectPath, Document)> {
        let mut files = Vec::new();
        for (path, source) in &self.sources {
            if source.kind() != Kind::Variables {
                continue;
            }
            let mut document = source.document.clone();
            for node in document.nodes_mut() {
                let name = tree::label(node).filter(|_| tree::kind(node) == "value");
                let Some(name) = name else { continue };
                let mut places = moved.iter().flat_map(|block| {
                    let item = Item {
                        symbol: Symbol::Block,
                        scope: &request.graph,
                        name: block,
                    };
                    self.segments(&item, &name, true)
                });
                if let Some(place) = places.next() {
                    let mut segments: Vec<&str> = name.split('/').collect();
                    segments.insert(place, request.name);
                    tree::respell_argument(node, 0, &segments.join("/"));
                }
            }
            if document != source.document {
                files.push((path.clone(), document));
            }
        }
        files
    }
}

/// Gives a wire that crosses the border its new source, and removes its bends,
/// which led to the old one.
fn rewire(node: &mut Node, new: impl Fn(&WireReference) -> Option<WireReference>) -> Outcome {
    if !matches!(tree::kind(node), "input" | "label" | "outport") {
        return Ok(());
    }
    let from = tree::text(node, "from").and_then(|from| wire_reference(&from));
    let Some(from) = from.and_then(|from| new(&from)) else {
        return Ok(());
    };
    tree::respell_property(node, "from", &from.to_string())?;
    tree::set_via(node, &[])
}

/// Builds the instance without its place.
fn instance(request: &Request<'_>, border: &Border) -> Outcome<Node> {
    let mut node = tree::named("block", request.name)?;
    let reference = GraphReference::Own(request.new_graph.clone());
    node.set_prop(tree::word("graph")?, tree::quoted(&reference.to_string()));
    let children = node.children_mut();
    if !border.schedules.is_empty() {
        let mut arguments = tree::node("arg")?;
        for schedule in &border.schedules {
            arguments.set_prop(tree::word(schedule)?, tree::bare(schedule));
        }
        children.push(arguments);
    }
    for param in &border.params {
        let mut binding = tree::named("param", param)?;
        binding.set_prop(tree::word("from")?, tree::bare(param));
        children.push(binding);
    }
    for entry in &border.inports {
        let mut input = tree::named("input", &entry.name)?;
        input.set_prop(tree::word("from")?, tree::quoted(&entry.from.to_string()));
        children.push(input);
    }
    Ok(node)
}
