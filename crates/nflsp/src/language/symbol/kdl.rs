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

//! Names in project files and description files.

use std::collections::BTreeMap;
use std::sync::Arc;

use nf_core::Span;
use nf_core::catalog::{ArgumentKind, ResourceKind};
use nf_core::format::Format;
use nf_kdl::{Node, Spanned, Value, Word};

use super::{Collector, LocalKind, Occurrence, Role, Symbol, local, quantity_names};
use crate::language::catalog::CatalogSet;
use crate::language::document::{Document, span};
use crate::language::path;
use crate::language::project::{ProjectView, first_text, text_of};
use crate::language::snapshot::Snapshot;

pub fn collect(snapshot: &Snapshot, document: &Document, format: Format) -> Vec<Occurrence> {
    let path = document.path();
    let project = if format == Format::Project {
        Some(snapshot.view(path))
    } else {
        snapshot.projects_of(path).first().cloned()
    };
    let mut names = Names {
        snapshot,
        document,
        project,
        catalog: snapshot.catalog_of(path),
        found: Collector::new(),
    };
    for node in document.nodes() {
        match format {
            Format::Project => names.project(node),
            Format::Library => names.library(node),
            Format::Hardware => names.hardware(node),
            Format::Variables => names.variables(node),
            Format::Modules => names.modules(node),
            Format::Peripherals => names.peripherals(node),
            Format::Chip => names.chip(node),
            Format::Units => {
                names.catalog_name(node, "unit", Symbol::Quantity);
            }
            Format::Board => {
                if node.name().value.as_str() == "target" {
                    names.first(node, Role::Reference, Symbol::Target);
                }
            }
            Format::Graph | Format::Manifest | Format::Catalog | Format::Scenario => {}
        }
    }
    if format == Format::Graph {
        names.graph();
    }
    names.found.occurrences
}

/// Meaning of a block, as far as its file tells.
pub enum BlockType {
    Module(String),
    /// Path of the graph file; `None` when no project gives the reference a
    /// file.
    Graph(Option<String>),
}

impl BlockType {
    /// Returns the symbol of an output; `None` for an instance of an unknown
    /// graph.
    fn output(&self, name: &str) -> Option<Symbol> {
        match self {
            Self::Module(module) => Some(Symbol::Output {
                module: module.clone(),
                name: name.to_owned(),
            }),
            Self::Graph(graph) => Some(local(graph.as_ref()?, LocalKind::Outport, name)),
        }
    }
}

/// Returns what the blocks of a graph file are, by name.
pub fn block_types(
    document: &Document,
    project: Option<&ProjectView>,
) -> BTreeMap<String, BlockType> {
    let blocks = document.nodes().iter();
    let blocks = blocks.filter(|node| node.name().value.as_str() == "block");
    let blocks = blocks.filter_map(|node| {
        let kind = if let Some(module) = text_of(node, "module") {
            BlockType::Module(module)
        } else {
            let reference = text_of(node, "graph")?;
            let path = project.and_then(|p| p.graph(document.path(), &reference));
            BlockType::Graph(path.cloned())
        };
        Some((first_text(node)?, kind))
    });
    blocks.collect()
}

struct Names<'d> {
    snapshot: &'d Snapshot,
    document: &'d Document,
    project: Option<Arc<ProjectView>>,
    catalog: Option<Arc<CatalogSet>>,
    found: Collector,
}

impl Names<'_> {
    /// Adds the symbol of the first argument.
    fn first(&mut self, node: &Node, role: Role, symbol: impl Fn(String) -> Symbol) {
        if let Some(value) = node.args().next() {
            self.text(value, role, symbol);
        }
    }

    /// Adds the symbol of the first argument when `symbol` finds one.
    fn first_known(&mut self, node: &Node, symbol: impl Fn(&str) -> Option<Symbol>) {
        let name = node.args().next();
        if let Some((text, span)) = name.and_then(|name| self.document.string(name))
            && let Some(symbol) = symbol(&text)
        {
            self.found.add(span, symbol, Role::Reference);
        }
    }

    /// Adds the symbol of a string or word.
    fn text(&mut self, value: &Spanned<Value>, role: Role, symbol: impl Fn(String) -> Symbol) {
        if let Some((text, span)) = self.document.string(value) {
            self.found.add(span, symbol(text), role);
        }
    }

    /// Adds the symbol of a property key or a node name.
    fn word(&mut self, word: &Spanned<Word>, role: Role, symbol: Symbol) {
        if let Some(span) = word.span {
            self.found.add(span, symbol, role);
        }
    }

    /// Adds the definition that a top-level node of a description file makes.
    fn catalog_name(&mut self, node: &Node, kind: &str, symbol: fn(String) -> Symbol) {
        if node.name().value.as_str() == kind {
            self.first(node, Role::Definition, symbol);
        }
    }

    fn file(&mut self, value: Option<&Spanned<Value>>, directory: &str) {
        if let Some(value) = value {
            self.text(value, Role::Reference, |text| {
                Symbol::File(path::join(directory, &text))
            });
        }
    }

    fn project(&mut self, node: &Node) {
        let Some(project) = self.project.clone() else {
            return;
        };
        match node.name().value.as_str() {
            "top" | "hardware" | "variables" => self.file(node.args().next(), &project.directory),
            "graph" => self.graph_entry(node, &project.directory),
            "library" => {
                let library = first_text(node).and_then(|name| project.libraries.get(&name));
                if let Some(file) = library.and_then(|library| library.file.clone()) {
                    self.first(node, Role::Reference, |_| Symbol::File(file.clone()));
                    if let Some(path) = node.prop("path") {
                        self.text(path, Role::Reference, |_| Symbol::File(file.clone()));
                    }
                }
            }
            "output" => {
                let Some(top) = &project.top else { return };
                let includes = node.children().iter().flat_map(Node::children);
                for block in includes.flat_map(Node::args) {
                    self.text(block, Role::Reference, |name| {
                        local(top, LocalKind::Block, &name)
                    });
                }
            }
            "ai" => {
                for entry in node.children() {
                    self.file(entry.args().next(), &project.directory);
                }
            }
            _ => {}
        }
    }

    fn library(&mut self, node: &Node) {
        let directory = path::parent(self.document.path()).unwrap_or("/").to_owned();
        match node.name().value.as_str() {
            "graph" => self.graph_entry(node, &directory),
            "library" => {
                let name = first_text(node);
                let project = self.project.as_ref();
                let library = project.and_then(|p| p.libraries.get(&name?)?.file.clone());
                if let Some(file) = library {
                    self.first(node, Role::Reference, |_| Symbol::File(file.clone()));
                }
            }
            _ => {}
        }
    }

    /// Adds the names of a node that lists a graph.
    fn graph_entry(&mut self, node: &Node, directory: &str) {
        let Some(path) = node.args().nth(1).and_then(|value| value.value.as_text()) else {
            return;
        };
        let path = path::join(directory, &path);
        self.first(node, Role::Reference, |_| Symbol::File(path.clone()));
        self.file(node.args().nth(1), directory);
    }

    fn hardware(&mut self, node: &Node) {
        if node.name().value.as_str() != "peripheral" {
            return;
        }
        let scope = self.document.path();
        self.first(node, Role::Definition, |name| {
            local(scope, LocalKind::Peripheral, &name)
        });
        if let Some(instance) = node.prop("instance") {
            self.text(instance, Role::Reference, Symbol::Instance);
        }
        let catalog = self.catalog.clone();
        let peripheral = text_of(node, "instance").and_then(|instance| {
            let hardware = catalog.as_ref()?.known()?.hardware()?;
            Some(hardware.instance(&instance)?.peripheral_type())
        });
        for (key, value) in node.props() {
            if key.value.as_str() == "instance" {
                continue;
            }
            self.text(value, Role::Reference, Symbol::Resource);
            if let Some(peripheral) = peripheral {
                let symbol = Symbol::Slot {
                    peripheral: peripheral.name.clone(),
                    name: key.value.as_str().to_owned(),
                };
                self.word(key, Role::Reference, symbol);
            }
        }
    }

    /// Adds the params that a variables file gives values, by the instances
    /// that lead to them.
    fn variables(&mut self, node: &Node) {
        let top = self
            .project
            .as_ref()
            .and_then(|project| project.top.clone());
        let (Some(mut graph), Some(value)) = (top, node.args().next()) else {
            return;
        };
        let Some((text, place)) = self.document.string(value) else {
            return;
        };
        let mut start = place.start;
        let mut parts = text.split('/').peekable();
        while let Some(part) = parts.next() {
            let place = span(start, start + part.len());
            start = place.end + 1;
            if parts.peek().is_none() {
                let symbol = local(&graph, LocalKind::Param, part);
                self.found.add(place, symbol, Role::Reference);
                return;
            }
            self.found.add(
                place,
                local(&graph, LocalKind::Block, part),
                Role::Reference,
            );
            let Ok(document) = self.snapshot.document(&graph) else {
                return;
            };
            let mut types = block_types(&document, self.project.as_deref());
            let Some(BlockType::Graph(Some(inner))) = types.remove(part) else {
                return;
            };
            graph = inner;
        }
    }

    fn quantity(&mut self, node: &Node) {
        let Some(value) = node.prop("quantity") else {
            return;
        };
        let Some((text, place)) = self.document.string(value) else {
            return;
        };
        for (start, name) in quantity_names(&text) {
            let start = place.start + start;
            let symbol = Symbol::Quantity(name.to_owned());
            self.found
                .add(span(start, start + name.len()), symbol, Role::Reference);
        }
    }

    fn graph(&mut self) {
        let document = self.document;
        let scope = document.path();
        let types = block_types(document, self.project.as_deref());
        for node in document.nodes() {
            let kind = match node.name().value.as_str() {
                "schedule" => LocalKind::Schedule,
                "param" => LocalKind::Param,
                "inport" => LocalKind::Inport,
                "outport" => LocalKind::Outport,
                "block" => LocalKind::Block,
                _ => continue,
            };
            self.first(node, Role::Definition, |name| local(scope, kind, &name));
            self.quantity(node);
            if let Some(from) = node.prop("from") {
                self.wire(from, &types);
            }
            if kind == LocalKind::Block {
                let own = first_text(node).and_then(|name| types.get(&name));
                self.block(node, own, &types);
            }
        }
    }

    /// Adds the names of a wire source, `<block>.<output>` or `<inport>`.
    fn wire(&mut self, value: &Spanned<Value>, types: &BTreeMap<String, BlockType>) {
        let scope = self.document.path();
        let Some((text, place)) = self.document.string(value) else {
            return;
        };
        let Some((block, output)) = text.split_once('.') else {
            let symbol = local(scope, LocalKind::Inport, &text);
            self.found.add(place, symbol, Role::Reference);
            return;
        };
        let split = place.start + block.len();
        let symbol = local(scope, LocalKind::Block, block);
        self.found
            .add(span(place.start, split), symbol, Role::Reference);
        let Some(symbol) = types.get(block).and_then(|own| own.output(output)) else {
            return;
        };
        self.found
            .add(span(split + 1, place.end), symbol, Role::Reference);
    }

    fn block(&mut self, node: &Node, own: Option<&BlockType>, types: &BTreeMap<String, BlockType>) {
        let scope = self.document.path();
        if let Some(module) = node.prop("module") {
            self.text(module, Role::Reference, Symbol::Module);
        }
        if let (Some(value), Some(BlockType::Graph(Some(graph)))) = (node.prop("graph"), own) {
            self.text(value, Role::Reference, |_| Symbol::File(graph.clone()));
        }
        for child in node.children() {
            match child.name().value.as_str() {
                "arg" => {
                    for (key, value) in child.props() {
                        self.argument(key, value, own);
                    }
                }
                "param" => {
                    if let Some(BlockType::Graph(Some(graph))) = own {
                        self.first(child, Role::Reference, |name| {
                            local(graph, LocalKind::Param, &name)
                        });
                    }
                    if let Some(from) = child.prop("from") {
                        self.text(from, Role::Reference, |name| {
                            local(scope, LocalKind::Param, &name)
                        });
                    }
                }
                "input" => {
                    match own {
                        Some(BlockType::Module(module)) => {
                            self.first(child, Role::Reference, |name| Symbol::Argument {
                                module: module.clone(),
                                name,
                            });
                        }
                        Some(BlockType::Graph(Some(graph))) => {
                            self.first(child, Role::Reference, |name| {
                                local(graph, LocalKind::Inport, &name)
                            });
                        }
                        _ => {}
                    }
                    if let Some(from) = child.prop("from") {
                        self.wire(from, types);
                    }
                    if let Some(param) = child.prop("param") {
                        self.text(param, Role::Reference, |name| {
                            local(scope, LocalKind::Param, &name)
                        });
                    }
                }
                "output" => {
                    if let Some(own) = own {
                        self.first_known(child, |name| own.output(name));
                    }
                }
                _ => {}
            }
        }
    }

    /// Adds the names of an argument with its value: a schedule or a
    /// peripheral, as the module tells, or a schedule of an instance.
    fn argument(&mut self, key: &Spanned<Word>, value: &Spanned<Value>, own: Option<&BlockType>) {
        let scope = self.document.path();
        let name = key.value.as_str();
        match own {
            Some(BlockType::Module(module)) => {
                let symbol = Symbol::Argument {
                    module: module.clone(),
                    name: name.to_owned(),
                };
                self.word(key, Role::Reference, symbol);
                let catalog = self.catalog.clone();
                let module = catalog.as_ref().and_then(|c| c.module(module));
                let argument = module.and_then(|m| m.arguments.iter().find(|a| a.name == name));
                match argument.map(|argument| &argument.kind) {
                    Some(ArgumentKind::Schedule { .. }) => {
                        self.text(value, Role::Reference, |name| {
                            local(scope, LocalKind::Schedule, &name)
                        });
                    }
                    Some(ArgumentKind::Peripheral { .. }) => {
                        let hardware = self.project.as_ref().and_then(|p| p.hardware.clone());
                        if let Some(hardware) = hardware {
                            self.text(value, Role::Reference, |name| {
                                local(&hardware, LocalKind::Peripheral, &name)
                            });
                        }
                    }
                    _ => {}
                }
            }
            Some(BlockType::Graph(graph)) => {
                if let Some(graph) = graph {
                    self.word(
                        key,
                        Role::Reference,
                        local(graph, LocalKind::Schedule, name),
                    );
                }
                self.text(value, Role::Reference, |name| {
                    local(scope, LocalKind::Schedule, &name)
                });
            }
            None => {}
        }
    }

    fn modules(&mut self, node: &Node) {
        if node.name().value.as_str() != "module" {
            return;
        }
        self.first(node, Role::Definition, Symbol::Module);
        let Some(module) = first_text(node) else {
            return;
        };
        for item in node.children() {
            let module = module.clone();
            let symbol = |name| match item.name().value.as_str() {
                "arg" => Some(Symbol::Argument { module, name }),
                "output" => Some(Symbol::Output { module, name }),
                _ => None,
            };
            let name = item
                .args()
                .next()
                .and_then(|name| self.document.string(name));
            if let Some((name, span)) = name
                && let Some(symbol) = symbol(name)
            {
                self.found.add(span, symbol, Role::Definition);
            }
            self.quantity(item);
        }
    }

    fn peripherals(&mut self, node: &Node) {
        self.catalog_name(node, "peripheral", Symbol::PeripheralType);
        let Some(peripheral) = first_text(node) else {
            return;
        };
        for slot in node.children() {
            if slot.name().value.as_str() == "arg" {
                self.first(slot, Role::Definition, |name| Symbol::Slot {
                    peripheral: peripheral.clone(),
                    name,
                });
            }
        }
    }

    fn chip(&mut self, node: &Node) {
        self.catalog_name(node, "chip", Symbol::Target);
        let is_family = node.name().value.as_str() == "family";
        for child in node.children() {
            let name = child.name().value.as_str();
            if is_family {
                if ![ResourceKind::Pin, ResourceKind::Dma]
                    .iter()
                    .any(|k| k.as_str() == name)
                {
                    self.family_instance(child, name);
                }
            } else if name == "with" {
                self.selection(child);
            }
        }
    }

    /// Adds the names of a peripheral of a family with its options.
    fn family_instance(&mut self, node: &Node, peripheral: &str) {
        let symbol = Symbol::PeripheralType(peripheral.to_owned());
        self.word(node.name(), Role::Reference, symbol);
        self.first(node, Role::Definition, Symbol::Instance);
        for option in node.children() {
            let symbol = Symbol::Slot {
                peripheral: peripheral.to_owned(),
                name: option.name().value.as_str().to_owned(),
            };
            self.word(option.name(), Role::Reference, symbol);
            self.first(option, Role::Reference, Symbol::Resource);
        }
    }

    /// Adds the names of a `with` node, `with <type> <instance>...`.
    fn selection(&mut self, node: &Node) {
        let mut arguments = node.args();
        let Some(kind) = arguments.next() else { return };
        let word = kind.value.as_text().unwrap_or_default();
        if [ResourceKind::Pin, ResourceKind::Dma]
            .iter()
            .any(|k| k.as_str() == word)
        {
            return;
        }
        self.text(kind, Role::Reference, Symbol::PeripheralType);
        for instance in arguments {
            self.text(instance, Role::Reference, Symbol::Instance);
        }
        for (key, _) in node.props() {
            let symbol = Symbol::Instance(key.value.as_str().to_owned());
            self.word(key, Role::Reference, symbol);
        }
    }
}

/// Returns the range of the first argument, or of the name of the node.
pub fn name_span(node: &Node) -> Option<Span> {
    let argument = node.args().next().and_then(|value| value.span);
    argument.or(node.name().span)
}
