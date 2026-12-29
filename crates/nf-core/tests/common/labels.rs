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

//! Projects whose wires go through labels.

use nf_core::model::{
    At, Graph, Items, Label, LabelSource, Name, Named, Orientation, Point, Source, SourceFile, Tag,
    WireReference,
};

use super::projects::Files;

/// Tags of a label with several readers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tags {
    PerReader,
    Shared,
}

fn name(prefix: &str, index: usize) -> Name {
    Name::new(&format!("{prefix}{index}")).expect("name is valid")
}

fn tag(index: usize) -> Tag {
    Tag {
        node: ().into(),
        name: name("t", index).into(),
        position: Point { x: 10, y: 20 },
        orientation: Orientation::Right,
    }
}

/// Returns a graph with a label for each output and each inport that an input or an
/// outport reads. The names of the labels start with `label_`.
pub fn labelled(graph: &Graph, tags: Tags) -> Graph {
    let mut found: Vec<(WireReference, usize)> = Vec::new();
    let mut by_label = |from: &WireReference| {
        let index = found.iter().position(|(source, _)| source == from);
        let index = index.unwrap_or_else(|| {
            found.push((from.clone(), 0));
            found.len() - 1
        });
        let count = &mut found[index].1;
        if tags == Tags::PerReader || *count == 0 {
            *count += 1;
        }
        At::from(WireReference::Output {
            block: name("label_", index),
            output: name("t", *count - 1),
        })
    };
    let mut blocks = graph.blocks.as_slice().to_vec();
    for block in &mut blocks {
        let mut inputs = block.inputs.as_slice().to_vec();
        for input in &mut inputs {
            if let Source::Wire { from, .. } = &mut input.source {
                *from = by_label(&from.value);
            }
        }
        block.inputs = Items::new(inputs).expect("names are unique");
    }
    let mut outports = graph.outports.as_slice().to_vec();
    for port in &mut outports {
        port.from = port.from.as_ref().map(|from| by_label(&from.value));
    }
    let labels = found.into_iter().enumerate();
    let labels = labels.map(|(index, (from, count))| Label {
        node: ().into(),
        name: name("label_", index).into(),
        source: Some(LabelSource {
            from: from.into(),
            via: Vec::new(),
        }),
        tags: Items::new((0..count).map(tag).collect()).expect("names are unique"),
        position: Point { x: 0, y: 0 },
        orientation: Orientation::Right,
        doc: None,
    });
    let mut labels: Vec<Label> = labels.collect();
    labels.sort_by(|a, b| a.name().cmp(b.name()));
    Graph {
        labels: Items::new(labels).expect("names are unique"),
        blocks: Items::new(blocks).expect("names are unique"),
        outports: Items::new(outports).expect("names are unique"),
        ..graph.clone()
    }
}

/// Returns the files with [`labelled`] graphs, and the number of the labels.
pub fn with_labels(files: &Files, tags: Tags) -> (Files, usize) {
    let mut files = files.clone();
    let mut count = 0;
    for (path, bytes) in &mut files {
        if !path.ends_with(".nfgraph") {
            continue;
        }
        let file = SourceFile {
            name: path.clone(),
            bytes: bytes.clone(),
        };
        let graph = Graph::parse(&file).unwrap_or_else(|errors| panic!("{errors:#?}"));
        let graph = labelled(&graph, tags);
        count += graph.labels.len();
        *bytes = graph.to_text().into_bytes();
    }
    (files, count)
}
