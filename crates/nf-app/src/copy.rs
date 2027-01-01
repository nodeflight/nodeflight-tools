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

//! Items of a graph as a text, for the clipboard of an editor and for other
//! programs. `docs/copies.md` has the form of the text.

mod restore;
mod stages;
mod tags;
pub(crate) mod values;
mod wires;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Range;

use nf_core::Shown;
use nf_core::catalog::{ArgumentKind, Module};
use nf_core::model::{
    Argument, ArgumentValue, Block, BlockKind, Graph, GraphReference, HierarchicalName, Items,
    Label, Name, Named, Param, ParamKind, Point, Source, SourceFile, WireReference,
};
use nf_kdl::Node;

pub use restore::{PastedCut, RestoredCut};
pub use stages::LostStage;
use values::Values;
pub use values::{KeptValue, UnsetReason, UnsetValue};
use wires::Cut;
pub use wires::{LeftReason, LeftWire};

use tags::LoneTags;

use crate::command::{
    Command, LabelWire, NewBinding, NewBlock, NewBlockKind, NewInput, NewLabel, NewOutput,
    NewParam, NewTag,
};
use crate::error::{COPY, Error};
use crate::labels::{reference, tags_beside, taken_tags};
use crate::misplaced::Misplaced;
use crate::revision::{Revision, Revisions};
use crate::snapshot::{GraphOwner, Snapshot, target};

/// First node of the text.
const NODE: &str = "nodeflight-copy";
const VERSION: &str = "1";
const MISSING: &str = "Missing blocks, labels and notes";

/// Items of a graph, for [`Snapshot::copy`] and [`Snapshot::cut`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection<'a> {
    pub blocks: BTreeSet<&'a str>,
    /// Places of the notes among the notes of the graph.
    pub notes: BTreeSet<usize>,
    pub labels: BTreeSet<&'a str>,
    /// Tags as label and name. One without its label becomes another tag of that label.
    pub tags: BTreeSet<(&'a str, &'a str)>,
}

/// Blocks, labels and notes of a graph with the params that the blocks read, and with the values
/// that the variables files give to these and to the params of copied instances.
///
/// It holds content and no reference to a state, so it stays the same when the
/// graph changes. Schedules and ports are left out: they are the interface of the
/// graph, and its instances depend on them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphCopy {
    origin: Origin,
    /// Graph without description, schedules and ports. A reference to a graph is
    /// the one of a project, also in the copy of a library graph.
    content: Graph,
    /// Tags of labels that are not in `content`.
    tags: LoneTags,
    values: Values,
    /// `None` for a copy.
    cut: Option<Cut>,
}

/// Result of [`Snapshot::copy`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copying {
    pub copy: GraphCopy,
    /// Names from the graph on of the params whose values the copy does not have, since
    /// they differ between the instances of the graph.
    pub omitted: Vec<HierarchicalName>,
    /// Revisions of the files that the values come from. An edit that removes the copied
    /// blocks removes their values, and depends on them.
    pub revisions: Revisions,
}

/// Graph that the items come from.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Origin {
    /// Name of the project.
    project: String,
    /// Project path of the graph.
    graph: String,
}

/// Commands that add the items of a [`GraphCopy`] to a graph.
#[derive(Debug, Clone, PartialEq)]
pub struct Paste {
    pub commands: Vec<Command>,
    /// Revisions of the files that the commands depend on.
    pub revisions: Revisions,
    /// Names of the new blocks, in the order of the copy.
    pub blocks: Vec<Name>,
    /// Names of the new labels, in the order of the copy.
    pub labels: Vec<Name>,
    /// Labels of the copy that are not among the new ones, since their signal has a label.
    pub merged: Vec<MergedLabel>,
    /// New tags as label and name, those of the new labels first.
    pub tags: Vec<(Name, Name)>,
    /// Places of the new notes among the notes of the graph.
    pub notes: Range<usize>,
    pub params: Vec<PastedParam>,
    /// Inputs and params of the new blocks that have lost their source, as
    /// `<block>.<input>`, and new labels that have, by name.
    pub open: Vec<String>,
    /// Tags of the copy as `<label>.<tag>` whose label the graph does not have, since
    /// it is another one than in the copy or has lost the label.
    pub left_tags: Vec<String>,
    /// Values of the copy that no param gets.
    pub unset: Vec<UnsetValue>,
    /// Params of the graph with another value than in the copy.
    pub kept: Vec<KeptValue>,
    /// Cut of the items; `None` for a copy. [`Workspace::restore_cut`] tells which wires
    /// and stages come back.
    ///
    /// [`Workspace::restore_cut`]: crate::Workspace::restore_cut
    pub cut: Option<PastedCut>,
}

/// Param that a [`Paste`] adds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastedParam {
    /// Name in the copy.
    pub original: Name,
    /// Name in the graph: another one when the graph has a param of the original
    /// name with another declaration.
    pub name: Name,
}

/// Label of a copy whose tags a [`Paste`] adds to another label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedLabel {
    /// Name in the copy.
    pub original: Name,
    /// Label that names the signal in the graph.
    pub label: Name,
}

/// Writes `<original> to <label>`, or the one name that both have.
impl fmt::Display for MergedLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { original, label } = self;
        if original == label {
            label.fmt(f)
        } else {
            write!(f, "{original} to {label}")
        }
    }
}

impl GraphCopy {
    /// Returns the items as a graph, without the tags whose label is not copied.
    pub fn content(&self) -> &Graph {
        &self.content
    }

    /// Returns the number of blocks, notes, labels and tags.
    pub fn count(&self) -> usize {
        let Graph {
            blocks,
            notes,
            labels,
            ..
        } = &self.content;
        let tags: usize = labels.iter().map(|label| label.tags.len()).sum();
        blocks.len() + notes.len() + labels.len() + tags + self.tags.len()
    }

    /// Returns the text, which [`GraphCopy::parse`] reads.
    pub fn to_text(&self) -> String {
        let Origin { project, graph } = &self.origin;
        let content = self.content.to_text();
        let mut nodes = tags::to_text(&self.tags);
        nodes.push_str(&self.values.to_text());
        let mut cut = String::new();
        if let Some(own) = &self.cut {
            nodes.push_str(&own.to_text());
            cut = format!(" cut=\"{}\"", own.revision());
        }
        if !nodes.is_empty() {
            nodes = format!(" {{\n{nodes}}}");
        }
        format!(
            "{NODE} version={VERSION} project=\"{project}\" graph=\"{graph}\"{cut}{nodes}\n{content}"
        )
    }

    /// Reads a text of any origin.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let error = |headline: String| Error::new(COPY, headline);
        let invalid = |reason: &str| error(format!("Invalid copy, {reason}"));
        // Without a look at the rest, which can be a long text of another program.
        if !text.trim_start().starts_with(NODE) {
            return Err(error("Expected copied blocks or notes".to_owned()));
        }
        let mut document = nf_kdl::parse(text).into_result().map_err(|errors| {
            let text = errors.first().map(ToString::to_string).unwrap_or_default();
            // An error of the parser displays as `[<code>]: <headline>`.
            invalid(text.split_once("]: ").map_or("", |(_, headline)| headline))
        })?;
        if document.nodes().is_empty() {
            return Err(invalid("Missing node"));
        }
        let header = document.nodes_mut().remove(0);
        let (origin, revision) = Origin::read(&header).map_err(|reason| invalid(&reason))?;
        let file = SourceFile {
            name: origin.graph.clone(),
            bytes: document.to_source().into_bytes(),
        };
        let content = Graph::parse(&file)
            .map_err(|errors| invalid(errors.first().map_or("", |error| &error.headline)))?;
        let unexpected = [
            ("doc", content.doc.is_some()),
            ("schedule", !content.schedules.is_empty()),
            ("inport", !content.inports.is_empty()),
            ("outport", !content.outports.is_empty()),
        ];
        if let Some((node, _)) = unexpected.iter().find(|(_, is_there)| *is_there) {
            return Err(invalid(&format!("Unexpected node {node}")));
        }
        let (tags, nodes) =
            tags::read(header.children(), &content).map_err(|reason| invalid(&reason))?;
        let is_empty = content.blocks.is_empty() && content.notes.is_empty();
        if is_empty && content.labels.is_empty() && tags.is_empty() {
            return Err(invalid(MISSING));
        }
        let has = |from: &WireReference| match from {
            WireReference::Inport(_) => false,
            WireReference::Output { block, output } => {
                content.blocks.get(block).is_some()
                    || content.label_of(from).is_some()
                    || tags.contains_key(&(block.clone(), output.clone()))
            }
        };
        let (cut, nodes) =
            Cut::read(revision, &nodes, &content, has).map_err(|reason| invalid(&reason))?;
        let values = Values::read(&nodes, &content).map_err(|reason| invalid(&reason))?;
        Ok(Self {
            origin,
            content,
            tags,
            values,
            cut,
        })
    }
}

impl Origin {
    /// Reads the first node of a text, with the revision of the graph before a cut. The
    /// error is a headline.
    fn read(node: &Node) -> Result<(Self, Option<Revision>), String> {
        // The start of the text can also be the one of a longer word.
        let name = node.name().value.to_string();
        if name != NODE {
            return Err(format!("Expected node {NODE}, found {}", Shown(&name)));
        }
        let version = node.prop("version").map(|value| value.value.to_string());
        match version {
            Some(version) if version == VERSION => {}
            Some(version) => {
                let version = Shown(&version).to_string();
                return Err(format!("Unknown version {version}, expected {VERSION}"));
            }
            None => return Err("Missing property version".to_owned()),
        }
        let known = ["version", "project", "graph", "cut"];
        let mut keys = node.props().map(|(key, _)| key.value.to_string());
        if let Some(key) = keys.find(|key| !known.contains(&key.as_str())) {
            return Err(format!("Unknown property {}", Shown(&key)));
        }
        if node.args().next().is_some() {
            return Err(format!("Unexpected content of node {NODE}"));
        }
        let text = |key: &str| match node.prop(key).map(|value| &value.value) {
            Some(value) => value
                .as_text()
                .map(|text| text.into_owned())
                .ok_or_else(|| format!("Expected text for property {key}")),
            None => Err(format!("Missing property {key}")),
        };
        let (project, graph) = (text("project")?, text("graph")?);
        // The text of a copy has them without escapes.
        if Name::new(&project).is_none() {
            return Err(format!("Invalid project {}", Shown(&project)));
        }
        if nf_core::model::ProjectPath::new(&graph).is_none() {
            return Err(format!("Invalid graph {}", Shown(&graph)));
        }
        let cut = node.prop("cut").map(|_| {
            let cut = text("cut")?;
            Revision::parse(&cut).ok_or_else(|| format!("Invalid revision {}", Shown(&cut)))
        });
        Ok((Self { project, graph }, cut.transpose()?))
    }
}

impl Snapshot {
    /// Copies items of the graph at `path`, with the wires of the blocks and labels and
    /// the params that the blocks read, and with the values of the params.
    pub fn copy(&self, path: &str, items: &Selection<'_>) -> Result<Copying, Error> {
        let Selection {
            blocks,
            notes,
            labels,
            tags,
        } = items;
        let error = |headline: String| Error::new(COPY, headline);
        let (file, graph) = self
            .graph(path)
            .ok_or_else(|| error(format!("Unknown graph {}", Shown(path))))?;
        if let Some(name) = blocks.iter().find(|name| graph.blocks.get(name).is_none()) {
            return Err(error(format!("Unknown block {}", Shown(name))));
        }
        if let Some(note) = notes.iter().find(|note| **note >= graph.notes.len()) {
            return Err(error(format!("Unknown note {note}")));
        }
        if let Some(name) = labels.iter().find(|name| graph.labels.get(name).is_none()) {
            return Err(error(format!("Unknown label {}", Shown(name))));
        }
        let mut lone = LoneTags::new();
        for (label, name) in tags {
            let own = graph.labels.get(label);
            let own = own.ok_or_else(|| error(format!("Unknown label {}", Shown(label))))?;
            let tag = own.tags.get(name);
            let tag = tag.ok_or_else(|| {
                error(format!(
                    "Unknown tag {} of label {}",
                    Shown(name),
                    own.name()
                ))
            })?;
            if !labels.contains(label) {
                let key = (own.name.value.clone(), tag.name.value.clone());
                let place = NewTag {
                    at: tag.position,
                    orient: tag.orientation,
                };
                lone.insert(key, place);
            }
        }
        if blocks.is_empty() && notes.is_empty() && labels.is_empty() && tags.is_empty() {
            return Err(error(MISSING.to_owned()));
        }
        let library = match file.owner {
            GraphOwner::Top | GraphOwner::Project { .. } => None,
            GraphOwner::Library { library, .. } => Name::new(library),
        };
        let copied = graph.blocks.iter().filter(|b| blocks.contains(b.name()));
        let copied = copied.cloned().map(|mut block| {
            if let (BlockKind::Graph { reference, .. }, Some(library)) = (&mut block.kind, &library)
                && let GraphReference::Own(graph) = &reference.value
            {
                let (library, graph) = (library.clone(), graph.clone());
                reference.value = GraphReference::Library { library, graph };
            }
            block
        });
        let copied: Vec<Block> = copied.collect();
        let read: BTreeSet<&str> = copied.iter().flat_map(read_params).collect();
        let params = graph.params.iter().filter(|p| read.contains(p.name()));
        let params: Vec<Param> = params.cloned().collect();
        let notes = notes.iter().filter_map(|note| graph.notes.get(*note));
        let copied_labels = graph.labels.iter().filter(|l| labels.contains(l.name()));
        let copied_labels = copied_labels.map(|label| {
            let own = label.tags.iter();
            let own = own.filter(|tag| tags.contains(&(label.name(), tag.name())));
            Label {
                tags: Items::new(own.cloned().collect()).unwrap_or_default(),
                ..label.clone()
            }
        });
        let (values, omitted) = self.copied_values(path, &copied, &params);
        let is_instance = |block: &Block| matches!(block.kind, BlockKind::Graph { .. });
        let revisions = if copied.iter().any(is_instance) {
            self.value_sources(path)
        } else {
            Revisions::new()
        };
        let copy = GraphCopy {
            origin: Origin {
                project: self.project_name().to_owned(),
                graph: path.to_owned(),
            },
            content: Graph {
                // Parts of lists with unique names.
                params: Items::new(params).unwrap_or_default(),
                notes: notes.cloned().collect(),
                blocks: Items::new(copied).unwrap_or_default(),
                doc: None,
                schedules: Items::default(),
                inports: Items::default(),
                outports: Items::default(),
                labels: Items::new(copied_labels.collect()).unwrap_or_default(),
            },
            tags: lone,
            values,
            cut: None,
        };
        Ok(Copying {
            copy,
            omitted,
            revisions,
        })
    }

    /// Copies as [`Snapshot::copy`] does, for an edit that removes the items. The copy
    /// names the wires from the items to other ones, which a paste into the same graph
    /// can restore. A label takes all its tags along.
    pub fn cut(&self, path: &str, items: &Selection<'_>) -> Result<Copying, Error> {
        let mut items = items.clone();
        let labels = self.graph(path).into_iter().flat_map(|(_, g)| &g.labels);
        for label in labels {
            if items.labels.contains(label.name()) {
                let tags = label.tags.iter().map(|tag| (label.name(), tag.name()));
                items.tags.extend(tags);
            }
        }
        let mut copying = self.copy(path, &items)?;
        copying.copy.cut = Cut::of(self, path, &items);
        Ok(copying)
    }

    /// Returns the commands that add the items of a copy to the graph at `path`,
    /// shifted by `offset`.
    ///
    /// Names that the graph has are numbered. A param that the graph declares in the
    /// same way is shared, every other one is added. Fails when the project does not
    /// have a module or a graph that a block instantiates, when such a graph contains
    /// the one at `path`, and when a block is [misplaced](Self::misplaced).
    ///
    /// A signal keeps the label that it has: the tags of a copied one become tags of that
    /// label. A copied label without tags becomes one tag at its place.
    ///
    /// A tag without its label becomes one more tag of the label in the graph of the copy,
    /// and is left out in every other one. Fails when nothing else is in the copy.
    pub fn paste(&self, path: &str, copy: &GraphCopy, offset: Point) -> Result<Paste, Error> {
        let error = Error::edit;
        let (_, graph) = self
            .graph(path)
            .ok_or_else(|| error(format!("Unknown graph {}", Shown(path))))?;
        let unknown = self.unknown_parts(path, &copy.content);
        if !unknown.is_empty() {
            let unknown = unknown.join(", ");
            return Err(error(format!("Cannot paste blocks, unknown {unknown}")));
        }
        let recursive = self.recursive_graphs(path, &copy.content);
        if !recursive.is_empty() {
            let headline = format!("Cannot paste blocks, recursive graph {recursive}");
            return Err(error(headline));
        }
        let misplaced = self.misplaced_blocks(path, &copy.content);
        if let Some(rule) = Misplaced::headline(&misplaced) {
            return Err(error(format!("Cannot paste blocks, {rule}")));
        }
        let origin = Origin {
            project: self.project_name().to_owned(),
            graph: path.to_owned(),
        };
        let is_same = copy.origin == origin;
        let mut names = TagNames::new(graph);
        let tags = if is_same {
            names.of_lone(&copy.tags)
        } else {
            BTreeMap::new()
        };
        let left_tags = copy.tags.keys().filter(|key| !tags.contains_key(key));
        let left_tags: Vec<_> = left_tags.collect();
        if let Some((label, _)) = left_tags.first()
            && left_tags.len() == copy.count()
        {
            let reason = match is_same {
                true => format!("unknown label {label}"),
                false => "other graph".to_owned(),
            };
            return Err(error(format!("Cannot paste tags, {reason}")));
        }
        let (blocks, taken) = self.names_of(path, graph, &copy.content);
        let (params, added) = params_of(graph, &copy.content, self.valued_names(path).params);
        let mut pasting = Pasting {
            project: self,
            path,
            graph,
            copy: &copy.content,
            is_same,
            blocks,
            labels: BTreeMap::new(),
            tags,
            params,
            offset,
        };
        pasting.labels = pasting.places_of_labels(taken, names);
        let mut revisions = self.revisions(path);
        let mut open = Vec::new();
        let mut commands: Vec<Command> = added
            .iter()
            .filter_map(|added| {
                let param = copy.content.params.get(&added.original)?;
                Some(Command::AddParam(NewParam {
                    graph: path.to_owned(),
                    name: added.name.clone(),
                    kind: param.kind.clone(),
                    doc: param.doc.clone(),
                    index: None,
                }))
            })
            .collect();
        for block in &copy.content.blocks {
            let (block, inputs) = pasting.block(block, &mut open);
            revisions.extend(self.part_revision(path, &block.kind));
            let name = block.name.clone();
            commands.push(Command::AddBlock(block));
            let inputs = inputs.into_iter();
            commands.extend(inputs.map(|(input, source)| source.command(path, &name, input)));
        }
        let mut tags = Vec::new();
        let (mut labels, mut merged) = (Vec::new(), Vec::new());
        // Tags of labels that the graph or the paste has, as label, name and place.
        let mut added_tags: Vec<(&Name, &Name, NewTag)> = Vec::new();
        for label in &copy.content.labels {
            match pasting.labels.get(label.name()) {
                Some(PastedLabel::New(name)) => {
                    let new = pasting.label(label, name, &mut open);
                    tags.extend(new.tags.keys().map(|tag| (name.clone(), tag.clone())));
                    labels.push(name.clone());
                    commands.push(Command::AddLabel(new));
                }
                Some(PastedLabel::Merged { label: to, tags }) => {
                    merged.push(MergedLabel {
                        original: label.name.value.clone(),
                        label: to.clone(),
                    });
                    added_tags.extend(tags.iter().map(|(tag, name)| {
                        let tag = tag.as_ref().and_then(|tag| label.tags.get(tag));
                        let place = NewTag {
                            at: tag.map_or(label.position, |tag| tag.position),
                            orient: tag.map_or(label.orientation, |tag| tag.orientation),
                        };
                        (to, name, place)
                    }));
                }
                None => {}
            }
        }
        added_tags.extend(copy.tags.iter().filter_map(|(key, tag)| {
            let place = NewTag {
                at: tag.at,
                orient: tag.orient,
            };
            Some((&key.0, pasting.tags.get(key)?, place))
        }));
        for (label, name, tag) in added_tags {
            tags.push((label.clone(), name.clone()));
            commands.push(Command::AddTag {
                graph: path.to_owned(),
                label: label.clone(),
                name: Some(name.clone()),
                at: Some(shifted(tag.at, offset)),
                orient: Some(tag.orient),
                reader: Vec::new(),
            });
        }
        commands.extend(copy.content.notes.iter().map(|note| Command::AddNote {
            graph: path.to_owned(),
            text: note.text.clone(),
            at: shifted(note.position, offset),
            index: None,
        }));
        // The names of the values lead through the new blocks.
        let values = pasting.values(&copy.values, &added);
        commands.extend(values.commands);
        revisions.extend(values.revisions);
        let first = graph.notes.len();
        let names = copy.content.blocks.iter();
        let names = names.filter_map(|block| pasting.blocks.get(block.name()).cloned());
        let left_tags = left_tags.iter();
        Ok(Paste {
            commands,
            revisions,
            blocks: names.collect(),
            labels,
            merged,
            tags,
            left_tags: left_tags
                .map(|(l, t)| reference(l, t).to_string())
                .collect(),
            notes: first..first + copy.content.notes.len(),
            params: added,
            open,
            unset: values.unset,
            kept: values.kept,
            cut: copy.cut.as_ref().map(|cut| cut.pasted(&pasting)),
        })
    }

    fn project_name(&self) -> &str {
        &self.project().project().content().name.value
    }

    /// Lists the modules and the graphs of the blocks of `content` that a block of
    /// the graph at `path` cannot instantiate.
    fn unknown_parts(&self, path: &str, content: &Graph) -> Vec<String> {
        let kinds = content.blocks.iter().map(|block| &block.kind);
        let unknown = kinds.filter_map(|kind| match kind {
            BlockKind::Module(module) => {
                let is_known = self.module(&module.value).is_some();
                (!is_known).then(|| format!("module {}", module.value))
            }
            BlockKind::Graph { reference, .. } => {
                let is_known = self.referenced(path, &reference.value).is_some();
                (!is_known).then(|| format!("graph {}", reference.value))
            }
        });
        unknown.collect::<BTreeSet<_>>().into_iter().collect()
    }

    /// Lists the graphs of the blocks of `content` that contain the graph at `path`.
    fn recursive_graphs(&self, path: &str, content: &Graph) -> String {
        let containers = self.containers(path);
        let references = content.blocks.iter().filter_map(|block| {
            let BlockKind::Graph { reference, .. } = &block.kind else {
                return None;
            };
            let (holder, _) = self.graph(path)?;
            let (file, _) = target(self.project(), holder.owner, &reference.value)?;
            let is_recursive = containers.contains(file.path);
            is_recursive.then(|| reference.value.to_string())
        });
        let references: Vec<String> = references.collect::<BTreeSet<_>>().into_iter().collect();
        references.join(", ")
    }

    fn module(&self, name: &str) -> Option<&Module> {
        self.project().catalog().modules.get(name)
    }

    fn referenced(&self, path: &str, reference: &GraphReference) -> Option<&Graph> {
        let (holder, _) = self.graph(path)?;
        Some(target(self.project(), holder.owner, reference)?.1)
    }

    /// Returns the names of the blocks of `content` in the graph at `path`, by their names
    /// in the copy, and the names that no new label can have.
    fn names_of<'c>(
        &self,
        path: &str,
        graph: &Graph,
        content: &'c Graph,
    ) -> (BTreeMap<&'c str, Name>, BTreeSet<String>) {
        let mut taken = self.taken_names(path, graph);
        // A wire without a source must not get one by chance.
        let read = graph.read_references().chain(graph.label_references());
        taken.extend(read.filter_map(|from| match &from.value {
            WireReference::Output { block, .. } => Some(block.to_string()),
            WireReference::Inport(_) => None,
        }));
        let names = content.blocks.iter().map(|block| &block.name.value);
        let blocks = distinct(names, taken.clone(), "block");
        taken.extend(blocks.values().map(ToString::to_string));
        (blocks, taken)
    }

    /// Returns whether a block of the graph at `path` has an output, as far as is
    /// known.
    fn has_output(&self, path: &str, block: &Block, output: &str) -> bool {
        match &block.kind {
            BlockKind::Module(module) => self.module(&module.value).is_none_or(|module| {
                let mut outputs = module.outputs.iter();
                outputs.any(|own| own.name == output)
            }),
            BlockKind::Graph { reference, .. } => self
                .referenced(path, &reference.value)
                .is_none_or(|graph| graph.outports.get(output).is_some()),
        }
    }
}

/// Place of a copied label in the graph.
enum PastedLabel {
    New(Name),
    /// The signal has a label.
    Merged {
        label: Name,
        /// New names of the tags by those in the copy. A label without tags has one for
        /// itself, without a name in the copy.
        tags: BTreeMap<Option<Name>, Name>,
    },
}

/// Names of new tags on the labels that take them.
struct TagNames<'a> {
    graph: &'a Graph,
    /// Names by label that no further tag can have.
    taken: BTreeMap<Name, BTreeSet<Name>>,
}

impl<'a> TagNames<'a> {
    fn new(graph: &'a Graph) -> Self {
        let taken = BTreeMap::new();
        Self { graph, taken }
    }

    /// Gives a tag a name on a label: the own one, else the next free one.
    fn give(&mut self, label: &Name, own: Option<&Name>) -> Option<Name> {
        let taken = self.taken.entry(label.clone());
        let taken = taken.or_insert_with(|| taken_tags(self.graph, label));
        let own = own.filter(|name| !taken.contains(*name)).cloned();
        let name = own.or_else(|| tags_beside(taken.clone()).next())?;
        taken.insert(name.clone());
        Some(name)
    }

    /// Returns the names of tags that go to the labels of the graph. A tag whose label the
    /// graph does not have gets none.
    fn of_lone(&mut self, tags: &LoneTags) -> BTreeMap<(Name, Name), Name> {
        let keys = tags.keys();
        let keys = keys.filter(|(label, _)| self.graph.labels.get(label).is_some());
        let keys: Vec<_> = keys.collect();
        let given = keys.into_iter().filter_map(|key| {
            let name = self.give(&key.0, Some(&key.1))?;
            Some((key.clone(), name))
        });
        given.collect()
    }
}

/// Copy on its way into a graph.
struct Pasting<'a> {
    project: &'a Snapshot,
    /// Graph that takes the items.
    path: &'a str,
    graph: &'a Graph,
    copy: &'a Graph,
    /// Whether the items come from this graph.
    is_same: bool,
    /// New names of the blocks.
    blocks: BTreeMap<&'a str, Name>,
    labels: BTreeMap<&'a str, PastedLabel>,
    /// New names of the tags that go to a label of the graph, by label and name in the
    /// copy.
    tags: BTreeMap<(Name, Name), Name>,
    /// Names in the graph of the params that it has or gets.
    params: BTreeMap<&'a str, Name>,
    offset: Point,
}

impl<'a> Pasting<'a> {
    /// Returns the command for a block, and the inputs to add after it in their order.
    /// Inputs and params that lose their source go to `open`; the inputs stay without one.
    fn block(&self, block: &Block, open: &mut Vec<String>) -> (NewBlock, Vec<(Name, NewInput)>) {
        let name = self.blocks.get(block.name());
        let name = name.unwrap_or(&block.name.value).clone();
        let mut inputs = BTreeMap::new();
        // A new block has the inputs of a list in the order of their names.
        let mut later = Vec::new();
        for input in &block.inputs {
            let source = match &input.source {
                Source::Wire { from, side, via } => {
                    self.source(&from.value).map(|(from, is_moved)| {
                        let via = via.iter().filter(|_| is_moved);
                        NewInput::Wire {
                            from,
                            side: *side,
                            via: via.map(|point| shifted(*point, self.offset)).collect(),
                        }
                    })
                }
                Source::Param(param) => self.param(&param.value).map(NewInput::Param),
                Source::Open => Some(NewInput::Open),
            };
            if source.is_none() {
                open.push(format!("{name}.{}", input.name()));
                if !self.has_input(block, input.name()) {
                    continue;
                }
            }
            // Without the input, a list would compute something else and have no error.
            let source = source.unwrap_or(NewInput::Open);
            let name = input.name.value.clone();
            let is_sorted = inputs.last_key_value().is_none_or(|(last, _)| *last < name);
            if self.is_in_list(block, &name) && !(is_sorted && later.is_empty()) {
                later.push((name, source));
            } else {
                inputs.insert(name, source);
            }
        }
        let kind = match &block.kind {
            BlockKind::Module(module) => NewBlockKind::Module(module.value.clone()),
            BlockKind::Graph {
                reference,
                bindings,
            } => {
                let mut params = BTreeMap::new();
                for binding in bindings {
                    match self.param(&binding.from.value) {
                        Some(from) => {
                            params.insert(binding.name.value.clone(), NewBinding { from });
                        }
                        None => open.push(format!("{name}.{}", binding.name())),
                    }
                }
                let reference = reference.value.clone();
                NewBlockKind::Graph { reference, params }
            }
        };
        let arguments = block.arguments.iter().filter_map(|argument| {
            let name = Name::new(argument.name())?;
            let value = self.argument(block, argument);
            Some((name, value))
        });
        let outputs = block.moved_outputs.iter().map(|output| {
            let side = output.side();
            (output.name.value.clone(), NewOutput { side })
        });
        // The project has the module or the graph, and can have another version of it.
        let has = |name: &str| match &block.kind {
            BlockKind::Module(module) => self.project.module(&module.value).is_some_and(|module| {
                let mut names = module.showable(block.input_names());
                names.any(|own| own.name == name)
            }),
            BlockKind::Graph { reference, .. } => self
                .project
                .referenced(self.path, &reference.value)
                .is_some_and(|graph| graph.showable().any(|own| own == name)),
        };
        let shown = block.shown.iter().map(|name| &name.value);
        let block = NewBlock {
            graph: self.path.to_owned(),
            kind,
            at: shifted(block.position, self.offset),
            orient: block.orientation,
            size: block.size.map(|size| size.value),
            doc: block.doc.clone(),
            arguments: arguments.collect(),
            shown: shown.filter(|name| has(name)).cloned().collect(),
            inputs,
            outputs: outputs.collect(),
            name,
        };
        (block, later)
    }

    /// Returns the value of an argument. The name of a copied block follows its new name.
    fn argument(&self, block: &Block, argument: &Argument) -> ArgumentValue {
        let value = &argument.value.value;
        let BlockKind::Module(module) = &block.kind else {
            return value.clone();
        };
        let module = self.project.module(&module.value);
        let mut declared = module.iter().flat_map(|module| &module.arguments);
        let declared = declared.find(|own| own.name == argument.name());
        match (declared.map(|own| &own.kind), value) {
            (Some(ArgumentKind::Instance { .. }), ArgumentValue::Text(name)) => {
                let name = self.blocks.get(name.as_str()).map(ToString::to_string);
                name.map_or_else(|| value.clone(), ArgumentValue::Text)
            }
            _ => value.clone(),
        }
    }

    /// Returns whether the project has an input of a block. It can have another version
    /// of the module or the graph than the one of the copy.
    fn has_input(&self, block: &Block, input: &str) -> bool {
        match &block.kind {
            BlockKind::Module(module) => {
                let module = self.project.module(&module.value);
                module.is_some_and(|module| module.input(input).is_some())
            }
            BlockKind::Graph { reference, .. } => {
                let graph = self.project.referenced(self.path, &reference.value);
                graph.is_some_and(|graph| graph.inports.get(input).is_some())
            }
        }
    }

    /// Returns whether an input of a block is one of a list.
    fn is_in_list(&self, block: &Block, input: &str) -> bool {
        let BlockKind::Module(module) = &block.kind else {
            return false;
        };
        let module = self.project.module(&module.value);
        let argument = module.and_then(|module| module.input(input));
        argument.is_some_and(|argument| argument.kind.least().is_some())
    }

    /// Decides which labels are new. `taken` has the names that they cannot have.
    fn places_of_labels(
        &self,
        taken: BTreeSet<String>,
        mut names: TagNames<'_>,
    ) -> BTreeMap<&'a str, PastedLabel> {
        // The first label of each source among the new ones.
        let mut first: BTreeMap<WireReference, &'a Name> = BTreeMap::new();
        let (mut new, mut present, mut later) = (Vec::new(), Vec::new(), Vec::new());
        for label in &self.copy.labels {
            let name = &label.name.value;
            let source = label.source.as_ref();
            let source = source.and_then(|source| self.label_source(&source.from.value));
            let Some((from, _)) = source else {
                new.push(label);
                continue;
            };
            if let Some(holder) = self.graph.label_from(&from) {
                present.push((label, holder.name.value.clone()));
            } else if let Some(holder) = first.get(&from) {
                later.push((label, *holder));
            } else {
                first.insert(from, name);
                new.push(label);
            }
        }
        let new_names = new.iter().map(|label| &label.name.value);
        let new_names = distinct(new_names, taken, "label");
        for label in new {
            if let Some(name) = new_names.get(label.name()) {
                let own = label.tags.iter().map(|tag| tag.name.value.clone());
                names.taken.insert(name.clone(), own.collect());
            }
        }
        let later = later.into_iter().filter_map(|(label, holder)| {
            let holder = new_names.get(holder.as_str())?;
            Some((label, holder.clone()))
        });
        let mut places = BTreeMap::new();
        for (label, to) in present.into_iter().chain(later) {
            let own = label.tags.iter().map(|tag| Some(tag.name.value.clone()));
            let mut own: Vec<Option<Name>> = own.collect();
            if own.is_empty() {
                own.push(None);
            }
            let tags = own.into_iter().filter_map(|tag| {
                let name = names.give(&to, tag.as_ref())?;
                Some((tag, name))
            });
            let tags = tags.collect();
            places.insert(label.name(), PastedLabel::Merged { label: to, tags });
        }
        let new = new_names.into_iter();
        places.extend(new.map(|(own, name)| (own, PastedLabel::New(name))));
        places
    }

    /// Returns the source of a label in the graph, as [`source`](Self::source) does. A tag
    /// is none.
    fn label_source(&self, from: &WireReference) -> Option<(WireReference, bool)> {
        self.source(from).filter(|_| !self.is_tag(from))
    }

    /// Returns the command for a label that gets `name`. The name goes to `open` when it
    /// loses its source.
    fn label(&self, label: &Label, name: &Name, open: &mut Vec<String>) -> NewLabel {
        let source = label.source.as_ref().and_then(|source| {
            let moved = self.label_source(&source.from.value);
            if moved.is_none() {
                open.push(name.to_string());
            }
            let (from, is_moved) = moved?;
            let via = source.via.iter().filter(|_| is_moved);
            Some(LabelWire {
                from,
                via: via.map(|point| shifted(*point, self.offset)).collect(),
            })
        });
        let tags = label.tags.iter().map(|tag| {
            let place = NewTag {
                at: shifted(tag.position, self.offset),
                orient: tag.orientation,
            };
            (tag.name.value.clone(), place)
        });
        NewLabel {
            graph: self.path.to_owned(),
            source,
            at: shifted(label.position, self.offset),
            orient: label.orientation,
            doc: label.doc.clone(),
            tags: tags.collect(),
            name: name.clone(),
        }
    }

    /// Returns whether a reference of the copy names a tag, which feeds no label.
    fn is_tag(&self, from: &WireReference) -> bool {
        let is_lone = match from {
            WireReference::Inport(_) => false,
            WireReference::Output { block, output } => {
                self.tags.contains_key(&(block.clone(), output.clone()))
            }
        };
        is_lone
            || self.copy.label_of(from).is_some()
            || self.is_same && self.graph.label_of(from).is_some()
    }

    /// Returns the source of a wire in the graph, and whether it moves with the
    /// copy.
    fn source(&self, from: &WireReference) -> Option<(WireReference, bool)> {
        let has_output = |block, output| self.project.has_output(self.path, block, output);
        match from {
            WireReference::Output { block, output } => {
                if let Some(label) = self.copy.label_of(from) {
                    let from = match self.labels.get(label.name())? {
                        PastedLabel::New(name) => reference(name, output),
                        PastedLabel::Merged { label, tags } => {
                            reference(label, tags.get(&Some(output.clone()))?)
                        }
                    };
                    return Some((from, true));
                }
                if let Some(name) = self.tags.get(&(block.clone(), output.clone())) {
                    return Some((reference(block, name), true));
                }
                if let Some(copied) = self.copy.blocks.get(block) {
                    let name = self.blocks.get(block.as_str())?.clone();
                    let output = output.clone();
                    let is_there = has_output(copied, &output);
                    let from = WireReference::Output {
                        block: name,
                        output,
                    };
                    return is_there.then_some((from, true));
                }
                if self.is_same && self.graph.label_of(from).is_some() {
                    return Some((from.clone(), false));
                }
                let block = self.graph.blocks.get(block).filter(|_| self.is_same)?;
                has_output(block, output).then(|| (from.clone(), false))
            }
            WireReference::Inport(inport) => {
                let is_there = self.is_same && self.graph.inports.get(inport).is_some();
                is_there.then(|| (from.clone(), false))
            }
        }
    }

    fn param(&self, name: &Name) -> Option<Name> {
        self.params.get(name.as_str()).cloned()
    }
}

/// Returns the names of the params that a block reads.
fn read_params(block: &Block) -> Vec<&str> {
    let mut read: Vec<&str> = Vec::new();
    for input in &block.inputs {
        if let Source::Param(param) = &input.source {
            read.push(&param.value);
        }
    }
    if let BlockKind::Graph { bindings, .. } = &block.kind {
        read.extend(bindings.iter().map(|binding| binding.from.value.as_str()));
    }
    read
}

/// Returns the names in `graph` of the params that the blocks of `content` read, by
/// their names in the copy, and those among them that the graph does not have yet.
/// These take none of the names in `valued`, whose values belong to other params.
fn params_of<'c>(
    graph: &Graph,
    content: &'c Graph,
    valued: BTreeSet<String>,
) -> (BTreeMap<&'c str, Name>, Vec<PastedParam>) {
    let read: BTreeSet<&str> = content.blocks.iter().flat_map(read_params).collect();
    let is_shared = |param: &Param| {
        let present = graph.params.get(param.name());
        present.is_some_and(|present| is_same_kind(&present.kind, &param.kind))
    };
    let mut names = BTreeMap::new();
    // A param without a declaration in the text is one that the graph has to have.
    for name in &read {
        let declared = content.params.get(name);
        if let Some(present) = graph.params.get(name)
            && declared.is_none_or(is_shared)
        {
            names.insert(*name, present.name.value.clone());
        }
    }
    let missing = content.params.iter();
    let missing = missing.filter(|p| read.contains(p.name()) && !names.contains_key(p.name()));
    let missing: Vec<&Name> = missing.map(|param| &param.name.value).collect();
    let mut taken = valued;
    taken.extend(graph.params.iter().map(|param| param.name().to_owned()));
    // A block that reads a missing param must not get one by chance.
    taken.extend(graph.blocks.iter().flat_map(read_params).map(str::to_owned));
    let added = distinct(missing.iter().copied(), taken, "param");
    let pasted = missing.iter().filter_map(|original| {
        Some(PastedParam {
            original: (*original).clone(),
            name: added.get(original.as_str())?.clone(),
        })
    });
    let pasted = pasted.collect();
    names.extend(added);
    (names, pasted)
}

/// Compares two declarations by their values, whatever the spelling of the
/// numbers. The description and the unit do not count: the blocks get the same values.
fn is_same_kind(a: &ParamKind, b: &ParamKind) -> bool {
    match (a, b) {
        (ParamKind::Float(a), ParamKind::Float(b)) => {
            a.quantity.text() == b.quantity.text()
                && a.default.value.get() == b.default.value.get()
                && a.bounds() == b.bounds()
        }
        (ParamKind::Int(a), ParamKind::Int(b)) => {
            a.quantity == b.quantity && a.default == b.default && a.bounds() == b.bounds()
        }
        (ParamKind::Bool { default: a }, ParamKind::Bool { default: b }) => a == b,
        _ => false,
    }
}

/// Gives each of `names` a name that is neither in `taken` nor given to another
/// one: its own one, else a numbered one.
fn distinct<'n>(
    names: impl Iterator<Item = &'n Name>,
    mut taken: BTreeSet<String>,
    fallback: &str,
) -> BTreeMap<&'n str, Name> {
    let mut given = BTreeMap::new();
    for name in names {
        if let Some(free) = free_name(name, fallback, |name| !taken.contains(name)) {
            taken.insert(free.to_string());
            given.insert(name.as_str(), free);
        }
    }
    given
}

/// Returns `name`, else the next free number of its form `<base>_<number>`. The
/// number can exceed the length of a name, which then starts with `fallback`.
pub(crate) fn free_name(
    name: &str,
    fallback: &str,
    is_free: impl Fn(&str) -> bool,
) -> Option<Name> {
    let numbered = |base: &str, first: u32| {
        let base = base.to_owned();
        (first..=u32::MAX).map_while(move |number| Name::new(&format!("{base}_{number}")))
    };
    let is_number = |digits: &str| !digits.is_empty() && !digits.starts_with('0');
    let suffix = name
        .rsplit_once('_')
        .filter(|(_, digits)| is_number(digits));
    let suffix = suffix.and_then(|(base, digits)| {
        let next = digits.parse::<u32>().ok()?.checked_add(1)?;
        Some((base, next))
    });
    let (base, first) = suffix.unwrap_or((name, 2));
    let names = Name::new(name).into_iter();
    let names = names.chain(numbered(base, first));
    let mut names = names.chain(numbered(fallback, 2));
    names.find(|name| is_free(name))
}

/// Moves a point within the range of the coordinates.
fn shifted(point: Point, offset: Point) -> Point {
    Point {
        x: point.x.saturating_add(offset.x),
        y: point.y.saturating_add(offset.y),
    }
}
