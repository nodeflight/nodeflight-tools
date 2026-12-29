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

//! Layout of a graph: what the drawing shows and the netlist does not.
//!
//! The comparison of the meaning reads none of the values that this module
//! compares. A new property or node of the layout belongs here alone.

use std::collections::{BTreeMap, BTreeSet};

use super::graph::Versions;
use super::label::{self, LabelChange};
use super::rename::Renames;
use super::{Edit, Pair, by_name};
use crate::compile::WireTarget;
use crate::model::{Block, Input, Note, Orientation, Point, Side, Size, Source, WireReference};

/// Change of the drawing of an item that both versions have, of a label or of a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutChange<'a> {
    Position {
        item: Placed<'a>,
        change: Pair<Point>,
    },
    Size {
        block: &'a str,
        edit: Edit<Size>,
    },
    /// Names whose values the block shows, in the order of the file.
    Shown {
        block: &'a str,
        edit: Edit<Vec<&'a str>>,
    },
    Orientation {
        item: Placed<'a>,
        change: Pair<Orientation>,
    },
    /// Side of an input that a wire feeds in both versions.
    InputSide {
        block: &'a str,
        input: &'a str,
        change: Pair<Side>,
    },
    OutputSide {
        block: &'a str,
        output: &'a str,
        change: Pair<Side>,
    },
    /// Bends of the wire to an input.
    Bends {
        block: &'a str,
        input: &'a str,
        change: Pair<&'a [Point]>,
    },
    Label {
        /// Name in the new version, for a removed label in the old one.
        name: &'a str,
        change: LabelChange<'a>,
    },
    /// Reference of an input or an outport that reads a label in a version.
    Reference {
        /// Name in the new version.
        target: WireTarget,
        change: Pair<&'a WireReference>,
    },
    Note {
        text: &'a str,
        edit: Edit<Point>,
    },
}

/// Item with a position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placed<'a> {
    Inport(&'a str),
    Outport(&'a str),
    Label(&'a str),
    Tag { label: &'a str, tag: &'a str },
    Block(&'a str),
}

/// Compares the layout of two versions. An item that only one version has is
/// a change of the meaning and gives none here; a version without a file
/// gives none at all.
pub(super) fn compare<'a>(versions: &Versions<'a>, renames: &Renames<'a>) -> Vec<LayoutChange<'a>> {
    let Some([old, new]) = versions.both() else {
        return Vec::new();
    };
    let graphs = [old, new];
    let [old, new] = graphs.map(|version| version.direct());
    let mut changes = Vec::new();
    let mut position = |item, old, new| {
        let change = Pair::of(old, new);
        changes.extend(change.map(|change| LayoutChange::Position { item, change }));
    };
    for (name, versions) in by_name(&old.inports, &new.inports) {
        if let Edit::Changed { old, new } = versions {
            position(Placed::Inport(name), old.position, new.position);
        }
    }
    for (name, versions) in by_name(&old.outports, &new.outports) {
        if let Edit::Changed { old, new } = versions {
            position(Placed::Outport(name), old.position, new.position);
        }
    }
    label::compare(graphs[0], graphs[1], renames, &mut changes);
    for (name, versions) in renames.blocks(versions.items(|graph| &graph.blocks)) {
        if let Edit::Changed { old, new } = versions {
            block(name, old, new, &mut changes);
        }
    }
    notes(&old.notes, &new.notes, &mut changes);
    changes
}

fn block<'a>(name: &'a str, old: &'a Block, new: &'a Block, changes: &mut Vec<LayoutChange<'a>>) {
    let position = Pair::of(old.position, new.position);
    changes.extend(position.map(|change| LayoutChange::Position {
        item: Placed::Block(name),
        change,
    }));
    let size = Edit::of(old.size.map(|s| s.value), new.size.map(|s| s.value));
    changes.extend(size.map(|edit| LayoutChange::Size { block: name, edit }));
    let names = |block: &'a Block| -> Option<Vec<&'a str>> {
        let names = block.shown.iter().map(|name| name.value.as_str());
        (!block.shown.is_empty()).then(|| names.collect())
    };
    // The drawing has the order of the description, whatever the one of the file.
    let is_same = |old: &Vec<&str>, new: &Vec<&str>| {
        let [old, new] = [old, new].map(|names| names.iter().collect::<BTreeSet<_>>());
        old == new
    };
    let shown = Edit::between(names(old), names(new), is_same);
    changes.extend(shown.map(|edit| LayoutChange::Shown { block: name, edit }));
    let orientation = Pair::of(old.orientation, new.orientation);
    changes.extend(orientation.map(|change| LayoutChange::Orientation {
        item: Placed::Block(name),
        change,
    }));
    for (input, versions) in by_name(&old.inputs, &new.inputs) {
        if let Edit::Changed { old, new } = versions
            && let (Some((old_side, old_bends)), Some((new_side, new_bends))) =
                (wire(old), wire(new))
        {
            let side = Pair::of(old_side, new_side);
            changes.extend(side.map(|change| LayoutChange::InputSide {
                block: name,
                input,
                change,
            }));
            let bends = Pair::of(old_bends, new_bends);
            changes.extend(bends.map(|change| LayoutChange::Bends {
                block: name,
                input,
                change,
            }));
        }
    }
    for (output, _) in by_name(&old.moved_outputs, &new.moved_outputs) {
        let side = Pair::of(old.output_side(output), new.output_side(output));
        changes.extend(side.map(|change| LayoutChange::OutputSide {
            block: name,
            output,
            change,
        }));
    }
}

/// Returns side and bends of the wire to an input; `None` when a param feeds
/// it, or nothing.
fn wire(input: &Input) -> Option<(Side, &[Point])> {
    match &input.source {
        Source::Wire { side, via, .. } => Some((*side, via)),
        Source::Param(_) | Source::Open => None,
    }
}

/// Compares the notes. They have no names: a note moved when one place of its
/// text is replaced by one other.
fn notes<'a>(old: &'a [Note], new: &'a [Note], changes: &mut Vec<LayoutChange<'a>>) {
    let mut texts: BTreeMap<&str, [Vec<Point>; 2]> = BTreeMap::new();
    for (version, notes) in [old, new].into_iter().enumerate() {
        for note in notes {
            texts.entry(&note.text).or_default()[version].push(note.position);
        }
    }
    for (text, [mut old, mut new]) in texts {
        old.retain(|point| {
            let same = new.iter().position(|other| other == point);
            same.map(|index| new.remove(index)).is_none()
        });
        for points in [&mut old, &mut new] {
            points.sort_by_key(|point| (point.x, point.y));
        }
        let mut add = |edit| changes.push(LayoutChange::Note { text, edit });
        if let ([old], [new]) = (&old[..], &new[..]) {
            add(Edit::Changed {
                old: *old,
                new: *new,
            });
            continue;
        }
        old.into_iter().map(Edit::Removed).for_each(&mut add);
        new.into_iter().map(Edit::Added).for_each(add);
    }
}
