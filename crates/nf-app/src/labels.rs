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

//! Readers of labels, and free names for labels and tags.

use std::collections::BTreeSet;

use nf_core::compile::WireTarget;
use nf_core::model::{Graph, Label, Name, Named, WireReference};

/// Returns the inputs and the outports that a wire feeds, with the reference in the
/// file: the inputs in the order of the blocks, then the outports.
pub(crate) fn readers(graph: &Graph) -> impl Iterator<Item = (WireTarget, &WireReference)> {
    let inputs = graph.blocks.iter().flat_map(|block| {
        block.inputs.iter().filter_map(|input| {
            let from = &input.source.wire()?.value;
            let target = WireTarget::Input {
                block: block.name.value.clone(),
                input: input.name.value.clone(),
            };
            Some((target, from))
        })
    });
    let outports = graph.outports.iter().filter_map(|port| {
        let target = WireTarget::Outport(port.name.value.clone());
        Some((target, &port.from.as_ref()?.value))
    });
    inputs.chain(outports)
}

/// Returns whether a reference names a label or one of its tags, also a tag that the
/// label does not have. The block of the same name, an error, has every other wire.
pub(crate) fn names_label(graph: &Graph, label: &str, reference: &WireReference) -> bool {
    match reference {
        WireReference::Inport(_) => false,
        WireReference::Output { block, .. } => {
            **block == *label
                && (graph.blocks.get(label).is_none() || graph.label_of(reference).is_some())
        }
    }
}

/// Returns the reference of a tag.
pub(crate) fn reference(label: &Name, tag: &Name) -> WireReference {
    WireReference::Output {
        block: label.clone(),
        output: tag.clone(),
    }
}

/// Returns the names that a new tag of a label cannot have. A name that a wire reads
/// without a tag is one of them: the tag would feed that wire.
pub(crate) fn taken_tags(graph: &Graph, label: &Name) -> BTreeSet<Name> {
    let read = readers(graph).filter_map(|(_, from)| match from {
        WireReference::Output { block, output } if block == label => Some(output.clone()),
        _ => None,
    });
    let tags = graph.labels.get(label).into_iter();
    let tags = tags.flat_map(|label| label.tags.iter().map(|tag| tag.name.value.clone()));
    read.chain(tags).collect()
}

/// Returns the names `t1`, `t2` and so on that are free for tags of a label.
pub(crate) fn free_tags(graph: &Graph, label: &Name) -> impl Iterator<Item = Name> {
    tags_beside(taken_tags(graph, label))
}

/// Returns the names `t1`, `t2` and so on without those in `taken`.
pub(crate) fn tags_beside(taken: BTreeSet<Name>) -> impl Iterator<Item = Name> {
    let names = (1..).map_while(|number: usize| Name::new(&format!("t{number}")));
    names.filter(move |name| !taken.contains(name))
}

/// Returns the readers of each tag of a label that has one, in the order of the tags.
pub(crate) fn tag_readers<'g>(
    graph: &'g Graph,
    label: &'g Label,
) -> impl Iterator<Item = (&'g Name, Vec<WireTarget>)> {
    label.tags.iter().filter_map(|tag| {
        let name = &tag.name.value;
        let is_tag = |from: &WireReference| match from {
            WireReference::Inport(_) => false,
            WireReference::Output { block, output } => **block == *label.name() && output == name,
        };
        let found = readers(graph).filter(|(_, from)| is_tag(from));
        let found: Vec<_> = found.map(|(reader, _)| reader).collect();
        (!found.is_empty()).then_some((name, found))
    })
}
