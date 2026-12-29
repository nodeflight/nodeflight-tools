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

//! Labels of a graph, which the drawing has and the netlist does not.

use std::collections::{BTreeMap, BTreeSet};

use super::layout::{LayoutChange, Placed};
use super::rename::Renames;
use super::{Edit, Pair, by_name};
use crate::compile::WireTarget;
use crate::model::{
    Graph, Items, Label, LabelSource, Named, Orientation, Point, Source, WireReference,
};

/// Version of a graph for a comparison: what it means, apart from the labels
/// that only draw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphVersion {
    /// Graph with direct wires and without labels.
    direct: Graph,
    labels: Items<Label>,
    /// Reference in the file of each input and outport that reads a label.
    references: BTreeMap<WireTarget, WireReference>,
}

impl From<Graph> for GraphVersion {
    fn from(mut graph: Graph) -> Self {
        let mut references = BTreeMap::new();
        let mut add = |from: &WireReference, target: WireTarget| {
            if graph.label_of(from).is_some() {
                references.insert(target, from.clone());
            }
        };
        for port in &graph.outports {
            if let Some(from) = &port.from {
                add(&from.value, WireTarget::Outport(port.name.value.clone()));
            }
        }
        for block in &graph.blocks {
            for input in &block.inputs {
                if let Source::Wire { from, .. } = &input.source {
                    let target = WireTarget::Input {
                        block: block.name.value.clone(),
                        input: input.name.value.clone(),
                    };
                    add(&from.value, target);
                }
            }
        }
        let labels = graph.labels.clone();
        graph.connect_labels();
        Self {
            direct: graph,
            labels,
            references,
        }
    }
}

impl GraphVersion {
    pub(super) fn direct(&self) -> &Graph {
        &self.direct
    }

    pub(super) fn labels(&self) -> &Items<Label> {
        &self.labels
    }

    /// Returns the reference of a reader in the file, whose direct wire starts at
    /// `direct`.
    fn drawn<'a>(&'a self, target: &WireTarget, direct: &'a WireReference) -> &'a WireReference {
        self.references.get(target).unwrap_or(direct)
    }

    fn reads_label(&self, target: &WireTarget) -> bool {
        self.references.contains_key(target)
    }
}

/// Input or outport that a wire feeds in both versions.
struct Reader<'a> {
    /// Name in the new version.
    target: WireTarget,
    /// References in the files.
    old: &'a WireReference,
    new: &'a WireReference,
    /// Whether a version reads a label.
    reads_label: bool,
}

fn readers<'a>(
    old: &'a GraphVersion,
    new: &'a GraphVersion,
    renames: &Renames<'a>,
) -> Vec<Reader<'a>> {
    let mut readers = Vec::new();
    for (_, versions) in by_name(&old.direct.outports, &new.direct.outports) {
        if let Edit::Changed { old: a, new: b } = versions
            && let (Some(first), Some(second)) = (&a.from, &b.from)
        {
            // Both versions have the name.
            let target = WireTarget::Outport(b.name.value.clone());
            readers.push(Reader {
                old: old.drawn(&target, &first.value),
                new: new.drawn(&target, &second.value),
                reads_label: old.reads_label(&target) || new.reads_label(&target),
                target,
            });
        }
    }
    let blocks = [&old.direct, &new.direct].map(|graph| graph.blocks.as_slice());
    for (_, versions) in renames.blocks(blocks) {
        let Edit::Changed { old: a, new: b } = versions else {
            continue;
        };
        for (_, versions) in by_name(&a.inputs, &b.inputs) {
            let Edit::Changed {
                old: input,
                new: other,
            } = versions
            else {
                continue;
            };
            let (Source::Wire { from: first, .. }, Source::Wire { from: second, .. }) =
                (&input.source, &other.source)
            else {
                continue;
            };
            let [previous, target] = [a, b].map(|block| WireTarget::Input {
                block: block.name.value.clone(),
                input: input.name.value.clone(),
            });
            readers.push(Reader {
                old: old.drawn(&previous, &first.value),
                new: new.drawn(&target, &second.value),
                reads_label: old.reads_label(&previous) || new.reads_label(&target),
                target,
            });
        }
    }
    readers
}

/// Finds the labels of `old` that `new` has under another name, as pairs of the
/// old and the new name.
///
/// A pair of a removed and an added label fits when both have the same source, and
/// when every input and outport of both versions that reads a tag of one of the two
/// reads the tag of that name of the other. A label with several fitting partners
/// has none.
pub(super) fn find<'a>(
    old: &'a GraphVersion,
    new: &'a GraphVersion,
    renames: &Renames<'a>,
) -> BTreeSet<(&'a str, &'a str)> {
    let only_in = |labels: &'a Items<Label>, other: &Items<Label>| -> Vec<&'a Label> {
        let labels = labels.iter();
        labels
            .filter(|label| other.get(label.name()).is_none())
            .collect()
    };
    let removed = only_in(&old.labels, &new.labels);
    let added = only_in(&new.labels, &old.labels);
    let readers = readers(old, new, renames);
    let agree = |a: &Label, b: &Label| {
        readers
            .iter()
            .all(|reader| tag_of(reader.old, a.name()) == tag_of(reader.new, b.name()))
    };
    let mut pairs = BTreeSet::new();
    for a in removed {
        for b in &added {
            let is_same = match (source(a), source(b)) {
                (Some(a), Some(b)) => renames.is_same_wire(a, b),
                (None, None) => true,
                _ => false,
            };
            if is_same && agree(a, b) {
                pairs.insert((a.name(), b.name()));
            }
        }
    }
    let is_only = |(a, b): &(&str, &str)| {
        let partners = pairs.iter().filter(|(c, d)| a == c || b == d);
        partners.count() == 1
    };
    pairs.iter().copied().filter(is_only).collect()
}

/// Returns the tag that a reference names when it reads the label.
fn tag_of<'a>(reference: &'a WireReference, label: &str) -> Option<&'a str> {
    match reference {
        WireReference::Output { block, output } if block.as_str() == label => Some(output),
        _ => None,
    }
}

fn source(label: &Label) -> Option<&WireReference> {
    label.source.as_ref().map(|source| &source.from.value)
}

/// Compares the drawing of the labels, then the references of the inputs and the
/// outports that read one in a version.
pub(super) fn compare<'a>(
    old: &'a GraphVersion,
    new: &'a GraphVersion,
    renames: &Renames<'a>,
    changes: &mut Vec<LayoutChange<'a>>,
) {
    let labels = [&old.labels, &new.labels].map(Items::as_slice);
    for (name, versions) in renames.labels(labels) {
        match versions {
            Edit::Added(new) => changes.push(LayoutChange::Label {
                name,
                change: LabelChange::Added(source(new)),
            }),
            Edit::Removed(old) => changes.push(LayoutChange::Label {
                name,
                change: LabelChange::Removed(source(old)),
            }),
            Edit::Changed { old, new } => label(name, old, new, renames, changes),
        }
    }
    for reader in readers(old, new, renames) {
        if reader.reads_label && !renames.is_same_wire(reader.old, reader.new) {
            changes.push(LayoutChange::Reference {
                target: reader.target,
                change: Pair {
                    old: reader.old,
                    new: reader.new,
                },
            });
        }
    }
}

/// Compares two versions of a label with their tags.
fn label<'a>(
    name: &'a str,
    old: &'a Label,
    new: &'a Label,
    renames: &Renames<'a>,
    changes: &mut Vec<LayoutChange<'a>>,
) {
    let from = old.name();
    if from != name {
        changes.push(LayoutChange::Label {
            name,
            change: LabelChange::Renamed { from },
        });
    }
    let is_same = |a: &&'a WireReference, b: &&'a WireReference| renames.is_same_wire(a, b);
    let source = Edit::between(source(old), source(new), is_same);
    changes.extend(source.map(|edit| LayoutChange::Label {
        name,
        change: LabelChange::Source(edit),
    }));
    let bends = |source: &'a LabelSource| -> &'a [Point] { &source.via };
    if let (Some(old), Some(new)) = (&old.source, &new.source) {
        let bends = Pair::of(bends(old), bends(new));
        changes.extend(bends.map(|change| LayoutChange::Label {
            name,
            change: LabelChange::Bends(change),
        }));
    }
    place(
        Placed::Label(name),
        Pair::of(old.position, new.position),
        Pair::of(old.orientation, new.orientation),
        changes,
    );
    for (tag, versions) in by_name(&old.tags, &new.tags) {
        let change = match versions {
            Edit::Added(_) => LabelChange::TagAdded(tag),
            Edit::Removed(_) => LabelChange::TagRemoved(tag),
            Edit::Changed { old, new } => {
                place(
                    Placed::Tag { label: name, tag },
                    Pair::of(old.position, new.position),
                    Pair::of(old.orientation, new.orientation),
                    changes,
                );
                continue;
            }
        };
        changes.push(LayoutChange::Label { name, change });
    }
}

fn place<'a>(
    item: Placed<'a>,
    position: Option<Pair<Point>>,
    orientation: Option<Pair<Orientation>>,
    changes: &mut Vec<LayoutChange<'a>>,
) {
    changes.extend(position.map(|change| LayoutChange::Position { item, change }));
    changes.extend(orientation.map(|change| LayoutChange::Orientation { item, change }));
}

/// Change of a label. Its documentation is a change of the meaning, as every one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LabelChange<'a> {
    /// The label is new, with its source.
    Added(Option<&'a WireReference>),
    Removed(Option<&'a WireReference>),
    /// The label had the name `from`, and its readers follow the new one.
    Renamed {
        from: &'a str,
    },
    Source(Edit<&'a WireReference>),
    /// Bends of the wire to the label.
    Bends(Pair<&'a [Point]>),
    TagAdded(&'a str),
    TagRemoved(&'a str),
}
