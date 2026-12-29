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

//! Difference of two graphs.

use super::label::GraphVersion;
use super::layout::{self, LayoutChange};
use super::rename::{self, Renames};
use super::{Constant, ContentEdit, Edit, Pair, by_name};
use crate::catalog::DisplayUnit;
use crate::model::{
    Binding, Block, BlockKind, Graph, Inport, Items, Label, Literal, Name, Outport, Param,
    ParamKind, QuantityText, Schedule, ScheduleRole, Source, WireReference,
};

/// Difference of two versions of a graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphDiff<'a> {
    level: Level,
    /// Changes of the meaning, by kind and name.
    pub changes: Vec<GraphChange<'a>>,
    /// Changes of the drawing alone.
    pub layout: Vec<LayoutChange<'a>>,
}

/// Level of a graph in its project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    /// Top graph, which nothing instantiates: a version has a schedule with a
    /// priority.
    HardwarePatch,
    ControlLoop,
}

/// Change of the meaning of a graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphChange<'a> {
    Doc(ContentEdit),
    Schedule {
        name: &'a str,
        change: ScheduleChange,
    },
    Param {
        name: &'a str,
        change: ParamChange<'a>,
    },
    Inport {
        name: &'a str,
        change: InportChange<'a>,
    },
    Outport {
        name: &'a str,
        change: OutportChange<'a>,
    },
    /// Documentation of a label, whose other changes are those of the layout.
    LabelDoc {
        name: &'a str,
        edit: ContentEdit,
    },
    Block {
        /// Name in the new version, for a removed block in the old one.
        name: &'a str,
        change: BlockChange<'a>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleChange {
    /// Role, which holds the priority.
    Role(Edit<ScheduleRole>),
    Doc(ContentEdit),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamChange<'a> {
    Added(&'a Param),
    Removed(&'a Param),
    /// The types differ.
    Type(Pair<&'a ParamKind>),
    Quantity(Edit<&'a QuantityText>),
    /// Unit that tools show the values in.
    Unit(Edit<DisplayUnit>),
    Default(Pair<Constant<'a>>),
    Range(Edit<Range>),
    Doc(ContentEdit),
}

/// Range of a param, both limits inclusive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Range {
    pub min: Literal,
    pub max: Literal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InportChange<'a> {
    Added(&'a Inport),
    Removed(&'a Inport),
    Quantity(Edit<&'a QuantityText>),
    Doc(ContentEdit),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutportChange<'a> {
    Added(&'a Outport),
    Removed(&'a Outport),
    /// An outport without a source has no reference.
    Source(Edit<&'a WireReference>),
    Doc(ContentEdit),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockChange<'a> {
    Added(&'a Block),
    Removed(&'a Block),
    /// The block had the name `from`, and is the same otherwise.
    Renamed {
        from: &'a str,
    },
    /// Another module or graph.
    Kind(Pair<&'a BlockKind>),
    Argument {
        name: &'a str,
        edit: Edit<Constant<'a>>,
    },
    /// Param of the graph that a param of the instance follows.
    Binding {
        name: &'a str,
        edit: Edit<&'a Name>,
    },
    /// Source of an input.
    Input {
        name: &'a str,
        edit: Edit<&'a Source>,
    },
    Doc(ContentEdit),
}

impl GraphDiff<'_> {
    /// Returns whether a change of this graph affects the graphs that
    /// instantiate it: a change of a schedule port, a param, an inport or an
    /// outport, except for its documentation and for the source of an outport.
    /// Nothing instantiates a graph that has a schedule with a priority.
    pub fn is_interface(&self, change: &GraphChange<'_>) -> bool {
        self.level == Level::ControlLoop
            && match change {
                GraphChange::Schedule { change, .. } => matches!(change, ScheduleChange::Role(_)),
                GraphChange::Param { change, .. } => !matches!(change, ParamChange::Doc(_)),
                GraphChange::Inport { change, .. } => !matches!(change, InportChange::Doc(_)),
                GraphChange::Outport { change, .. } => {
                    matches!(change, OutportChange::Added(_) | OutportChange::Removed(_))
                }
                GraphChange::Doc(_) | GraphChange::LabelDoc { .. } | GraphChange::Block { .. } => {
                    false
                }
            }
    }

    /// Returns the text of a change of this graph, with a marker for one of the interface.
    pub fn line(&self, change: &GraphChange<'_>) -> String {
        let marker = if self.is_interface(change) {
            "interface "
        } else {
            ""
        };
        format!("{marker}{change}")
    }
}

/// Compares two versions of a graph.
///
/// A name that both versions have is one block, whatever changed in it. A
/// block that only one version has is reported as renamed when exactly one
/// block of the other version fits, else as added or removed. The same holds for
/// labels, whose changes are changes of the layout: a wire through a label means the
/// direct one.
pub fn graph<'a>(old: Option<&'a GraphVersion>, new: Option<&'a GraphVersion>) -> GraphDiff<'a> {
    let versions = Versions { old, new };
    let renames = match (old, new) {
        (Some(old), Some(new)) => rename::find(old, new),
        _ => Renames::default(),
    };
    let doc = |graph: Option<&'a GraphVersion>| graph.and_then(|graph| graph.direct().doc.as_ref());
    let doc = ContentEdit::of(doc(old), doc(new));
    let mut changes: Vec<_> = doc.map(GraphChange::Doc).into_iter().collect();
    schedules(versions.items(|graph| &graph.schedules), &mut changes);
    params(versions.items(|graph| &graph.params), &mut changes);
    inports(versions.items(|graph| &graph.inports), &mut changes);
    let outport_versions = versions.items(|graph| &graph.outports);
    outports(outport_versions, &renames, &mut changes);
    labels(versions.labels(), &renames, &mut changes);
    let block_versions = versions.items(|graph| &graph.blocks);
    blocks(block_versions, &renames, &mut changes);
    GraphDiff {
        level: versions.level(),
        changes,
        layout: layout::compare(&versions, &renames),
    }
}

/// Versions of a graph, `None` for one without a file.
pub(super) struct Versions<'a> {
    old: Option<&'a GraphVersion>,
    new: Option<&'a GraphVersion>,
}

impl<'a> Versions<'a> {
    /// Returns the items of one kind of the old and the new version.
    pub(super) fn items<T>(&self, items: fn(&Graph) -> &Items<T>) -> [&'a [T]; 2] {
        [self.old, self.new]
            .map(|graph| graph.map_or(&[][..], |graph| items(graph.direct()).as_slice()))
    }

    fn labels(&self) -> [&'a [Label]; 2] {
        [self.old, self.new].map(|graph| graph.map_or(&[][..], |graph| graph.labels().as_slice()))
    }

    /// Returns both graphs; `None` when a version has no file.
    pub(super) fn both(&self) -> Option<[&'a GraphVersion; 2]> {
        Some([self.old?, self.new?])
    }

    fn level(&self) -> Level {
        let mut schedules = self.items(|graph| &graph.schedules).into_iter().flatten();
        let is_definition =
            |schedule: &Schedule| matches!(schedule.role, ScheduleRole::Definition { .. });
        if schedules.any(is_definition) {
            Level::HardwarePatch
        } else {
            Level::ControlLoop
        }
    }
}

fn schedules<'a>([old, new]: [&'a [Schedule]; 2], changes: &mut Vec<GraphChange<'a>>) {
    for (name, versions) in by_name(old, new) {
        let mut add = |change| changes.push(GraphChange::Schedule { name, change });
        match versions {
            Edit::Added(new) => add(ScheduleChange::Role(Edit::Added(new.role))),
            Edit::Removed(old) => add(ScheduleChange::Role(Edit::Removed(old.role))),
            Edit::Changed { old, new } => {
                let role = Edit::of(Some(old.role), Some(new.role));
                let doc = ContentEdit::of(old.doc.as_ref(), new.doc.as_ref());
                role.map(ScheduleChange::Role)
                    .into_iter()
                    .for_each(&mut add);
                doc.map(ScheduleChange::Doc).into_iter().for_each(add);
            }
        }
    }
}

fn params<'a>([old, new]: [&'a [Param]; 2], changes: &mut Vec<GraphChange<'a>>) {
    for (name, versions) in by_name(old, new) {
        let mut add = |change| changes.push(GraphChange::Param { name, change });
        match versions {
            Edit::Added(new) => add(ParamChange::Added(new)),
            Edit::Removed(old) => add(ParamChange::Removed(old)),
            Edit::Changed { old, new } => {
                let doc = ContentEdit::of(old.doc.as_ref(), new.doc.as_ref());
                declaration(&old.kind, &new.kind)
                    .into_iter()
                    .for_each(&mut add);
                doc.map(ParamChange::Doc).into_iter().for_each(add);
            }
        }
    }
}

/// Compares type, quantity, unit, default and range of a param.
fn declaration<'a>(old: &'a ParamKind, new: &'a ParamKind) -> Vec<ParamChange<'a>> {
    // The type of a param is known, so that two integers are one binary32
    // value where they round to it.
    let is_float = matches!((old, new), (ParamKind::Float(_), ParamKind::Float(_)));
    let is_same = |a: &Constant<'_>, b: &Constant<'_>| {
        if is_float {
            a.is_same_float(b)
        } else {
            a.is_same(b)
        }
    };
    let is_same_range = |a: &Range, b: &Range| {
        let number = |literal: &Literal| Constant::Number(literal.clone());
        is_same(&number(&a.min), &number(&b.min)) && is_same(&number(&a.max), &number(&b.max))
    };
    let mut changes = Vec::new();
    if std::mem::discriminant(old) != std::mem::discriminant(new) {
        changes.push(ParamChange::Type(Pair { old, new }));
    }
    let quantity = Edit::between(quantity(old), quantity(new), is_same_quantity);
    changes.extend(quantity.map(ParamChange::Quantity));
    let unit = Edit::of(old.unit(), new.unit());
    changes.extend(unit.map(ParamChange::Unit));
    let (old_default, new_default) = (default(old), default(new));
    if !is_same(&old_default, &new_default) {
        changes.push(ParamChange::Default(Pair {
            old: old_default,
            new: new_default,
        }));
    }
    let range = Edit::between(range(old), range(new), is_same_range);
    changes.extend(range.map(ParamChange::Range));
    changes
}

pub(super) fn quantity(kind: &ParamKind) -> Option<&QuantityText> {
    match kind {
        ParamKind::Float(number) => Some(&number.quantity.text().value),
        ParamKind::Int(number) => Some(&number.quantity.value),
        ParamKind::Bool { .. } => None,
    }
}

pub(super) fn default(kind: &ParamKind) -> Constant<'static> {
    match kind {
        ParamKind::Float(number) => Constant::Number(number.default.value.literal().clone()),
        ParamKind::Int(number) => Constant::Number(number.default.value.into()),
        ParamKind::Bool { default } => Constant::Bool(default.value),
    }
}

/// Returns the range that a param declares.
pub(super) fn range(kind: &ParamKind) -> Option<Range> {
    match kind {
        ParamKind::Float(number) => number.limits.as_ref().map(|limits| Range {
            min: limits.min.value.literal().clone(),
            max: limits.max.value.literal().clone(),
        }),
        ParamKind::Int(number) => number.limits.as_ref().map(|limits| Range {
            min: limits.min.value.into(),
            max: limits.max.value.into(),
        }),
        ParamKind::Bool { .. } => None,
    }
}

/// Returns whether two expressions mean one quantity.
fn is_same_quantity(old: &&QuantityText, new: &&QuantityText) -> bool {
    old.quantity() == new.quantity()
}

fn inports<'a>([old, new]: [&'a [Inport]; 2], changes: &mut Vec<GraphChange<'a>>) {
    for (name, versions) in by_name(old, new) {
        let mut add = |change| changes.push(GraphChange::Inport { name, change });
        match versions {
            Edit::Added(new) => add(InportChange::Added(new)),
            Edit::Removed(old) => add(InportChange::Removed(old)),
            Edit::Changed { old, new } => {
                let text = |port: &'a Inport| port.quantity.as_ref().map(|text| &text.value);
                let quantity = Edit::between(text(old), text(new), is_same_quantity);
                let doc = ContentEdit::of(old.doc.as_ref(), new.doc.as_ref());
                let quantity = quantity.map(InportChange::Quantity);
                quantity.into_iter().for_each(&mut add);
                doc.map(InportChange::Doc).into_iter().for_each(add);
            }
        }
    }
}

fn outports<'a>(
    [old, new]: [&'a [Outport]; 2],
    renames: &Renames<'a>,
    changes: &mut Vec<GraphChange<'a>>,
) {
    for (name, versions) in by_name(old, new) {
        let mut add = |change| changes.push(GraphChange::Outport { name, change });
        match versions {
            Edit::Added(new) => add(OutportChange::Added(new)),
            Edit::Removed(old) => add(OutportChange::Removed(old)),
            Edit::Changed { old, new } => {
                let doc = ContentEdit::of(old.doc.as_ref(), new.doc.as_ref());
                let source = |port: &'a Outport| port.from.as_ref().map(|from| &from.value);
                let is_same = |a: &&'a _, b: &&'a _| renames.is_same_wire(a, b);
                let source = Edit::between(source(old), source(new), is_same);
                source
                    .map(OutportChange::Source)
                    .into_iter()
                    .for_each(&mut add);
                doc.map(OutportChange::Doc).into_iter().for_each(add);
            }
        }
    }
}

/// Compares the documentation of the labels.
fn labels<'a>(
    versions: [&'a [Label]; 2],
    renames: &Renames<'a>,
    changes: &mut Vec<GraphChange<'a>>,
) {
    for (name, versions) in renames.labels(versions) {
        if let Edit::Changed { old, new } = versions {
            let edit = ContentEdit::of(old.doc.as_ref(), new.doc.as_ref());
            changes.extend(edit.map(|edit| GraphChange::LabelDoc { name, edit }));
        }
    }
}

fn blocks<'a>(
    versions: [&'a [Block]; 2],
    renames: &Renames<'a>,
    changes: &mut Vec<GraphChange<'a>>,
) {
    for (name, versions) in renames.blocks(versions) {
        let mut add = |change| changes.push(GraphChange::Block { name, change });
        match versions {
            Edit::Added(new) => add(BlockChange::Added(new)),
            Edit::Removed(old) => add(BlockChange::Removed(old)),
            Edit::Changed { old, new } => {
                let from = old.name.value.as_str();
                if from != name {
                    add(BlockChange::Renamed { from });
                }
                definition(old, new).into_iter().for_each(&mut add);
                for (name, inputs) in by_name(&old.inputs, &new.inputs) {
                    let edit = match inputs {
                        Edit::Added(new) => Edit::Added(&new.source),
                        Edit::Removed(old) => Edit::Removed(&old.source),
                        Edit::Changed { old, new } => {
                            let (old, new) = (&old.source, &new.source);
                            if renames.is_same_source(old, new) {
                                continue;
                            }
                            Edit::Changed { old, new }
                        }
                    };
                    add(BlockChange::Input { name, edit });
                }
                let doc = ContentEdit::of(old.doc.as_ref(), new.doc.as_ref());
                doc.map(BlockChange::Doc).into_iter().for_each(add);
            }
        }
    }
}

/// Compares module or graph, arguments and bindings of a block.
pub(super) fn definition<'a>(old: &'a Block, new: &'a Block) -> Vec<BlockChange<'a>> {
    let mut changes = Vec::new();
    let is_same_kind = match (&old.kind, &new.kind) {
        (BlockKind::Module(old), BlockKind::Module(new)) => old == new,
        (BlockKind::Graph { reference: old, .. }, BlockKind::Graph { reference: new, .. }) => {
            old == new
        }
        _ => false,
    };
    if !is_same_kind {
        changes.push(BlockChange::Kind(Pair {
            old: &old.kind,
            new: &new.kind,
        }));
    }
    for (name, versions) in by_name(&old.arguments, &new.arguments) {
        let edit = versions.map(|argument| Constant::from(&argument.value.value));
        let edit = edit.differing(Constant::is_same);
        changes.extend(edit.map(|edit| BlockChange::Argument { name, edit }));
    }
    for (name, versions) in by_name(bindings(old), bindings(new)) {
        let edit = versions.map(|binding| &binding.from.value);
        let edit = edit.differing(|old, new| old == new);
        changes.extend(edit.map(|edit| BlockChange::Binding { name, edit }));
    }
    changes
}

/// Returns the params of an instance that follow a param of the graph.
pub(super) fn bindings(block: &Block) -> &[Binding] {
    match &block.kind {
        BlockKind::Module(_) => &[],
        BlockKind::Graph { bindings, .. } => bindings.as_slice(),
    }
}
