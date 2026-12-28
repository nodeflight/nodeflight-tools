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

//! Labels of a graph file, and what their sources carry.

use std::collections::{BTreeMap, BTreeSet};

use nf_core::catalog::{ArgumentKind, LinkType, Quantity};
use nf_kdl::Node;

use super::document::Document;
use super::project::{Scope, first_text, text_of};
use super::snapshot::Snapshot;
use super::symbol::{BlockType, block_types};
use super::uses::Use;

/// Labels by name, as far as the nodes of the file tell.
pub struct Labels(BTreeMap<String, Label>);

pub struct Label {
    /// Reference in `from`.
    pub source: Option<String>,
    pub doc: String,
    /// Tags in the order of the file.
    pub tags: Vec<String>,
}

impl Labels {
    pub fn of(document: &Document) -> Self {
        let mut labels = BTreeMap::new();
        for node in nodes(document.nodes(), "label") {
            let Some(name) = first_text(node) else {
                continue;
            };
            let label = Label {
                source: text_of(node, "from"),
                doc: doc(node),
                tags: nodes(node.children(), "tag")
                    .filter_map(first_text)
                    .collect(),
            };
            labels.entry(name).or_insert(label);
        }
        Self(labels)
    }

    pub fn get(&self, name: &str) -> Option<&Label> {
        self.0.get(name)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &Label)> {
        self.0.iter()
    }

    /// Returns the label whose tag a reference names; `None` for an unknown tag.
    pub fn of_reference(&self, reference: &str) -> Option<&Label> {
        let (label, tag) = reference.split_once('.')?;
        let label = self.0.get(label)?;
        label.tags.iter().any(|own| own == tag).then_some(label)
    }

    /// Returns the reference of the direct wire: for a tag the source of its label.
    fn direct<'a>(&'a self, reference: &'a str) -> &'a str {
        let label = self.of_reference(reference);
        let source = label.and_then(|label| label.source.as_deref());
        source.unwrap_or(reference)
    }
}

fn nodes<'n>(nodes: &'n [Node], kind: &str) -> impl Iterator<Item = &'n Node> {
    let nodes = nodes.iter();
    nodes.filter(move |node| node.name().value.as_str() == kind)
}

/// Returns the text of the `doc` node of a node.
pub fn doc(node: &Node) -> String {
    let doc = nodes(node.children(), "doc").next();
    doc.and_then(first_text).unwrap_or_default()
}

/// Output or inport that a label names, in one graph file.
pub struct Source {
    /// Inputs of blocks that read it, directly or through a label.
    readers: Vec<(String, String)>,
    /// Name, when it is an inport.
    inport: Option<String>,
    link_type: Option<LinkType>,
    /// Quantity that the module or the inport declares, without a variable.
    declared: Option<Quantity>,
}

impl Source {
    /// Finds what `reference`, the `from` of a label, leads to.
    pub fn of(snapshot: &Snapshot, document: &Document, reference: &str) -> Self {
        let scopes = snapshot.scopes_of(document.path());
        let scope = scopes.first();
        let labels = Labels::of(document);
        let mut readers = Vec::new();
        for block in nodes(document.nodes(), "block") {
            for input in nodes(block.children(), "input") {
                let from = text_of(input, "from");
                if from.is_some_and(|from| labels.direct(&from) == reference)
                    && let (Some(block), Some(input)) = (first_text(block), first_text(input))
                {
                    readers.push((block, input));
                }
            }
        }
        let declared = declared(snapshot, document, scope, reference);
        let mut types = Types {
            snapshot,
            scope,
            seen: BTreeSet::new(),
        };
        Self {
            readers,
            inport: (!reference.contains('.')).then(|| reference.to_owned()),
            link_type: types.of_source(document.path(), reference),
            declared: declared.filter(|quantity| quantity.variables().next().is_none()),
        }
    }

    /// Returns the type, with the size of a vector; `None` when no known module gives
    /// it.
    pub fn link_type(&self) -> Option<LinkType> {
        self.link_type
    }

    pub fn declared(&self) -> Option<&Quantity> {
        self.declared.as_ref()
    }

    /// Returns the quantity in one use of the graph, which an input that reads the
    /// source has.
    pub fn quantity<'u>(&self, of: Use<'u>) -> Option<&'u Quantity> {
        let mut readers = self.readers.iter();
        readers
            .find_map(|(block, input)| of.input(block, input))
            .or_else(|| of.inport(self.inport.as_deref()?))
    }
}

fn declared(
    snapshot: &Snapshot,
    document: &Document,
    scope: Option<&Scope>,
    reference: &str,
) -> Option<Quantity> {
    let Some((block, output)) = reference.split_once('.') else {
        let mut inports = nodes(document.nodes(), "inport");
        let inport = inports.find(|node| first_text(node).as_deref() == Some(reference))?;
        return Quantity::parse(&text_of(inport, "quantity")?);
    };
    let BlockType::Module(module) = block_types(document, scope).remove(block)? else {
        return None;
    };
    let catalog = snapshot.catalog_of(document.path())?;
    let mut outputs = catalog.module(&module)?.outputs.iter();
    let output = outputs.find(|own| own.name == output)?;
    output.signal.quantity().cloned()
}

/// Follows wires to a module, which gives them their type.
struct Types<'s> {
    snapshot: &'s Snapshot,
    scope: Option<&'s Scope>,
    /// Paths and references so far. A graph that contains itself has no end.
    seen: BTreeSet<(String, String)>,
}

impl Types<'_> {
    /// Returns the type of what a wire of the graph file at `path` starts at.
    fn of_source(&mut self, path: &str, reference: &str) -> Option<LinkType> {
        if !self.seen.insert((path.to_owned(), reference.to_owned())) {
            return None;
        }
        let document = self.snapshot.document(path).ok()?;
        let labels = Labels::of(&document);
        let reference = labels.direct(reference);
        let types = block_types(&document, self.scope);
        let Some((block, output)) = reference.split_once('.') else {
            // Every reader of an inport has its type.
            let blocks = nodes(document.nodes(), "block");
            let mut inputs = blocks.flat_map(|block| {
                let inputs = nodes(block.children(), "input");
                inputs.map(move |input| (block, input))
            });
            return inputs.find_map(|(block, input)| {
                let from = text_of(input, "from")?;
                if labels.direct(&from) != reference {
                    return None;
                }
                let own = types.get(&first_text(block)?)?;
                self.of_input(path, own, &first_text(input)?)
            });
        };
        match types.get(block)? {
            BlockType::Module(module) => {
                let catalog = self.snapshot.catalog_of(path)?;
                let mut outputs = catalog.module(module)?.outputs.iter();
                Some(outputs.find(|own| own.name == output)?.signal.link_type())
            }
            BlockType::Graph { path, .. } => {
                let path = path.as_ref()?;
                let inner = self.snapshot.document(path).ok()?;
                let mut outports = nodes(inner.nodes(), "outport");
                let port = outports.find(|node| first_text(node).as_deref() == Some(output))?;
                self.of_source(path, &text_of(port, "from")?)
            }
        }
    }

    /// Returns the type of an input of a block of the graph file at `path`.
    fn of_input(&mut self, path: &str, own: &BlockType, input: &str) -> Option<LinkType> {
        match own {
            BlockType::Module(module) => {
                let catalog = self.snapshot.catalog_of(path)?;
                let mut arguments = catalog.module(module)?.arguments.iter();
                match &arguments.find(|own| own.name == input)?.kind {
                    ArgumentKind::Link { signal, .. } => Some(signal.link_type()),
                    _ => None,
                }
            }
            BlockType::Graph { path, .. } => self.of_source(path.as_ref()?, input),
        }
    }
}
