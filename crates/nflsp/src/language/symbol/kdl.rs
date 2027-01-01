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

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use nf_core::Span;
use nf_core::catalog::{ArgumentKind, ResourceKind};
use nf_core::compile::scenario::SignalType;
use nf_core::format::Format;
use nf_kdl::{Node, Spanned, Value, Word};

use super::{
    Collector, FamilyType, LocalKind, Occurrence, Role, Symbol, local, quantity_names, tag,
};
use crate::language::catalog::CatalogSet;
use crate::language::document::{Document, span};
use crate::language::label::Labels;
use crate::language::path;
use crate::language::project::{ProjectView, Scope, first_text, text_of};
use crate::language::snapshot::Snapshot;

pub fn collect(snapshot: &Snapshot, document: &Document, format: Format) -> Vec<Occurrence> {
    let path = document.path();
    let scopes = if format == Format::Project {
        vec![Scope::Project(snapshot.view(path))]
    } else {
        snapshot.scopes_of(path)
    };
    if scopes.is_empty() {
        return names(snapshot, document, format, None);
    }
    let found = scopes.iter();
    let mut found: Vec<Occurrence> = found
        .flat_map(|scope| names(snapshot, document, format, Some(scope)))
        .collect();
    if scopes.len() > 1 {
        let mut seen = BTreeSet::new();
        found.retain(|o| seen.insert((o.span.start, o.span.end, o.role, o.symbol.clone())));
    }
    found
}

/// Returns the names with the meaning that `scope` gives them.
fn names(
    snapshot: &Snapshot,
    document: &Document,
    format: Format,
    scope: Option<&Scope>,
) -> Vec<Occurrence> {
    let path = document.path();
    let mut names = Names {
        document,
        scope,
        instances: Instances::new(snapshot, scope),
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
            Format::Scenario => names.scenario(node),
            Format::Graph | Format::Manifest | Format::Catalog | Format::Symbols => {}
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
    Graph {
        /// As the file has it.
        reference: String,
        /// Path of the graph file; `None` when no project gives the reference
        /// a file.
        path: Option<String>,
    },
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
            Self::Graph { path, .. } => Some(local(path.as_ref()?, LocalKind::Outport, name)),
        }
    }

    /// Returns the path of the graph file of an instance.
    pub fn graph(&self) -> Option<&String> {
        match self {
            Self::Module(_) => None,
            Self::Graph { path, .. } => path.as_ref(),
        }
    }
}

/// Returns what the blocks of a graph file are, by name.
pub fn block_types(document: &Document, scope: Option<&Scope>) -> BTreeMap<String, BlockType> {
    let blocks = document.nodes().iter();
    let blocks = blocks.filter(|node| node.name().value.as_str() == "block");
    let blocks = blocks.filter_map(|node| {
        let kind = if let Some(module) = text_of(node, "module") {
            BlockType::Module(module)
        } else {
            let reference = text_of(node, "graph")?;
            let path = scope.and_then(|scope| scope.graph(document.path(), &reference));
            BlockType::Graph {
                path: path.cloned(),
                reference,
            }
        };
        Some((first_text(node)?, kind))
    });
    blocks.collect()
}

/// Way of a hierarchical name through the instances of a project.
pub struct Followed {
    /// One per part, from the first one on: blocks, then a param. The parts
    /// after the first unknown one are left out.
    pub symbols: Vec<Symbol>,
    /// Instance after which the way ends, since its reference names no graph,
    /// with the reference.
    pub unresolved: Option<(String, String)>,
    /// Path of the graph that has the last part; `None` when the way ends
    /// before it.
    graph: Option<String>,
}

/// Follows the hierarchical names of params.
pub struct Instances<'d> {
    snapshot: &'d Snapshot,
    scope: Option<&'d Scope>,
    /// Blocks of the graphs that a name led to, by path.
    types: BTreeMap<String, BTreeMap<String, BlockType>>,
}

impl<'d> Instances<'d> {
    pub fn new(snapshot: &'d Snapshot, scope: Option<&'d Scope>) -> Self {
        Self {
            snapshot,
            scope,
            types: BTreeMap::new(),
        }
    }

    /// Follows the name of a param.
    pub fn follow(&mut self, name: &str) -> Followed {
        self.follow_to(name, LocalKind::Param)
    }

    /// Follows a name whose last part is of the kind `last`.
    fn follow_to(&mut self, name: &str, last: LocalKind) -> Followed {
        let mut followed = Followed {
            symbols: Vec::new(),
            unresolved: None,
            graph: None,
        };
        let project = self.scope.and_then(Scope::project);
        let Some(mut graph) = project.and_then(|project| project.top.clone()) else {
            return followed;
        };
        let mut parts = name.split('/').peekable();
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                followed.symbols.push(local(&graph, last, part));
                followed.graph = Some(graph);
                break;
            }
            followed.symbols.push(local(&graph, LocalKind::Block, part));
            match self.types(&graph).get(part) {
                Some(BlockType::Graph {
                    path: Some(inner), ..
                }) => graph = inner.clone(),
                Some(BlockType::Graph {
                    path: None,
                    reference,
                }) => {
                    followed.unresolved = Some((part.to_owned(), reference.clone()));
                    break;
                }
                Some(BlockType::Module(_)) | None => break,
            }
        }
        followed
    }

    /// Returns the blocks of a graph file.
    fn types(&mut self, graph: &str) -> &BTreeMap<String, BlockType> {
        let (snapshot, scope) = (self.snapshot, self.scope);
        self.types.entry(graph.to_owned()).or_insert_with(|| {
            let document = snapshot.document(graph);
            document.map_or_else(|_| BTreeMap::new(), |d| block_types(&d, scope))
        })
    }
}

struct Names<'d> {
    document: &'d Document,
    scope: Option<&'d Scope>,
    instances: Instances<'d>,
    catalog: Option<Arc<CatalogSet>>,
    found: Collector,
}

impl Names<'_> {
    fn project_view(&self) -> Option<Arc<ProjectView>> {
        self.scope.and_then(Scope::project).cloned()
    }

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
        let Some(project) = self.project_view() else {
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
                for stage in node.children() {
                    self.first(stage, Role::Definition, |name| {
                        local(&project.path, LocalKind::Stage, &name)
                    });
                }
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
                let project = self.project_view();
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
            let catalog = catalog.as_ref()?;
            let instance = catalog.known()?.hardware()?.instance(&instance)?;
            Some(FamilyType::of_target(catalog, instance.peripheral_type()))
        });
        for (key, value) in node.props() {
            if key.value.as_str() == "instance" {
                continue;
            }
            self.text(value, Role::Reference, Symbol::Resource);
            if let Some(peripheral) = &peripheral {
                let symbol = Symbol::Slot {
                    peripheral: peripheral.clone(),
                    name: key.value.as_str().to_owned(),
                };
                self.word(key, Role::Reference, symbol);
            }
        }
    }

    /// Adds the params that a variables file gives values, by the instances
    /// that lead to them.
    fn variables(&mut self, node: &Node) {
        let name = node.args().next();
        let Some((text, place)) = name.and_then(|name| self.document.string(name)) else {
            return;
        };
        let symbols = self.instances.follow(&text).symbols;
        self.parts(&text, place.start, symbols);
    }

    /// Adds the symbols of the parts of a hierarchical name that starts at an
    /// offset.
    fn parts(&mut self, name: &str, mut start: usize, symbols: Vec<Symbol>) {
        for (part, symbol) in name.split('/').zip(symbols) {
            let place = span(start, start + part.len());
            start = place.end + 1;
            self.found.add(place, symbol, Role::Reference);
        }
    }

    fn scenario(&mut self, node: &Node) {
        let directory = path::parent(self.document.path()).unwrap_or("/").to_owned();
        let kind = node.name().value.as_str();
        match kind {
            "project" => self.file(node.args().next(), &directory),
            "graph" => self.graph_entry(node, &directory),
            _ => {}
        }
        // The top graph of the view is the one that the scenario runs.
        let Some(top) = self.project_view().and_then(|project| project.top.clone()) else {
            return;
        };
        match kind {
            "test" => self.first(node, Role::Reference, |_| Symbol::File(top.clone())),
            "schedule" => self.first(node, Role::Reference, |name| {
                local(&top, LocalKind::Schedule, &name)
            }),
            "cut" => {
                for block in node.args() {
                    self.text(block, Role::Reference, |name| {
                        local(&top, LocalKind::Block, &name)
                    });
                }
            }
            "param" => self.variables(node),
            "stimulus" | "record" | "check" => {
                for signal in node.args() {
                    self.signal(signal, &top, kind == "stimulus");
                }
            }
            _ => {}
        }
    }

    /// Adds the names of a signal of the graph `top`, `<port>` or
    /// `<block>.<output>` with the hierarchical name of a block.
    fn signal(&mut self, value: &Spanned<Value>, top: &str, is_input: bool) {
        let Some((text, place)) = self.document.string(value) else {
            return;
        };
        let Some((block, output)) = text.split_once('.') else {
            if let Some((symbol, role)) = self.port(top, &text, is_input) {
                self.found.add(place, symbol, role);
            }
            return;
        };
        let followed = self.instances.follow_to(block, LocalKind::Block);
        self.parts(block, place.start, followed.symbols);
        let Some(graph) = followed.graph else { return };
        let name = block.rsplit('/').next().unwrap_or(block);
        let own = self.instances.types(&graph).get(name);
        if let Some(symbol) = own.and_then(|own| own.output(output)) {
            let start = place.start + block.len() + 1;
            self.found
                .add(span(start, place.end), symbol, Role::Reference);
        }
    }

    /// Returns the port of a graph with a name, else the block of the
    /// simulation that has the name as its argument.
    fn port(&self, graph: &str, name: &str, is_input: bool) -> Option<(Symbol, Role)> {
        let document = self.instances.snapshot.document(graph).ok()?;
        let has = |kind: &str| {
            let mut nodes = document.nodes().iter();
            nodes.any(|node| {
                node.name().value.as_str() == kind && first_text(node).as_deref() == Some(name)
            })
        };
        if !is_input && has("outport") {
            return Some((local(graph, LocalKind::Outport, name), Role::Reference));
        }
        if has("inport") {
            return Some((local(graph, LocalKind::Inport, name), Role::Reference));
        }
        let takes_input = |node: &Node| {
            let module = text_of(node, "module");
            module.is_some_and(|module| SignalType::of_input_module(&module).is_some())
        };
        let mut blocks = document
            .nodes()
            .iter()
            .filter(|node| node.name().value.as_str() == "block" && takes_input(node));
        let block = blocks.find(|node| {
            let mut lists = node.children().iter();
            lists.any(|list| {
                list.name().value.as_str() == "arg"
                    && text_of(list, "name").as_deref() == Some(name)
            })
        })?;
        let symbol = local(graph, LocalKind::Block, &first_text(block)?);
        Some((symbol, Role::Value))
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
        let types = block_types(document, self.scope);
        let labels = Labels::of(document);
        for node in document.nodes() {
            let kind = match node.name().value.as_str() {
                "schedule" => LocalKind::Schedule,
                "param" => LocalKind::Param,
                "inport" => LocalKind::Inport,
                "outport" => LocalKind::Outport,
                "block" => LocalKind::Block,
                "label" => LocalKind::Label,
                _ => continue,
            };
            self.first(node, Role::Definition, |name| local(scope, kind, &name));
            self.quantity(node);
            if let Some(from) = node.prop("from") {
                self.wire(from, &types, &labels);
            }
            match kind {
                LocalKind::Block => {
                    let own = first_text(node).and_then(|name| types.get(&name));
                    self.block(node, own, &types, &labels);
                }
                LocalKind::Label => self.tags(node),
                _ => {}
            }
        }
    }

    /// Adds the tags of a label.
    fn tags(&mut self, node: &Node) {
        let Some(label) = first_text(node) else {
            return;
        };
        for child in node.children() {
            if child.name().value.as_str() == "tag" {
                let scope = self.document.path();
                self.first(child, Role::Definition, |name| tag(scope, &label, &name));
            }
        }
    }

    /// Adds the names of a wire source: `<block>.<output>`, `<label>.<tag>` or
    /// `<inport>`.
    fn wire(
        &mut self,
        value: &Spanned<Value>,
        types: &BTreeMap<String, BlockType>,
        labels: &Labels,
    ) {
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
        // Of a label and a block with one name, which is an error, the compiler takes the
        // label when it has the tag.
        let is_label = labels.of_reference(&text).is_some()
            || !types.contains_key(block) && labels.get(block).is_some();
        if is_label {
            let label = local(scope, LocalKind::Label, block);
            self.found
                .add(span(place.start, split), label, Role::Reference);
            let tag = tag(scope, block, output);
            self.found
                .add(span(split + 1, place.end), tag, Role::Reference);
            return;
        }
        let symbol = local(scope, LocalKind::Block, block);
        self.found
            .add(span(place.start, split), symbol, Role::Reference);
        let Some(symbol) = types.get(block).and_then(|own| own.output(output)) else {
            return;
        };
        self.found
            .add(span(split + 1, place.end), symbol, Role::Reference);
    }

    fn block(
        &mut self,
        node: &Node,
        own: Option<&BlockType>,
        types: &BTreeMap<String, BlockType>,
        labels: &Labels,
    ) {
        let scope = self.document.path();
        if let Some(module) = node.prop("module") {
            self.text(module, Role::Reference, Symbol::Module);
        }
        let graph = own.and_then(BlockType::graph);
        if let (Some(value), Some(graph)) = (node.prop("graph"), graph) {
            self.text(value, Role::Reference, |_| Symbol::File(graph.clone()));
        }
        for child in node.children() {
            match child.name().value.as_str() {
                "arg" => {
                    for (key, value) in child.props() {
                        self.argument(key, value, own);
                    }
                }
                "show" => self.shown(child, own),
                "param" => {
                    if let Some(graph) = graph {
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
                            let symbol = self.input_of(module);
                            self.first(child, Role::Reference, symbol);
                        }
                        _ => {
                            if let Some(graph) = graph {
                                self.first(child, Role::Reference, |name| {
                                    local(graph, LocalKind::Inport, &name)
                                });
                            }
                        }
                    }
                    if let Some(from) = child.prop("from") {
                        self.wire(from, types, labels);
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

    /// Adds the names that a block shows: arguments of its module, or params and
    /// inports of its graph. A name of both stands for the param.
    fn shown(&mut self, node: &Node, own: Option<&BlockType>) {
        match own {
            Some(BlockType::Module(module)) => {
                let symbol = self.input_of(module);
                for value in node.args() {
                    self.text(value, Role::Reference, &symbol);
                }
            }
            Some(BlockType::Graph {
                path: Some(graph), ..
            }) => {
                let Ok(document) = self.instances.snapshot.document(graph) else {
                    return;
                };
                let has = |kind: &str, name: &str| {
                    let mut nodes = document.nodes().iter();
                    nodes.any(|node| {
                        node.name().value.as_str() == kind
                            && first_text(node).as_deref() == Some(name)
                    })
                };
                for value in node.args() {
                    self.text(value, Role::Reference, |name| {
                        let is_inport = !has("param", &name) && has("inport", &name);
                        let kind = if is_inport {
                            LocalKind::Inport
                        } else {
                            LocalKind::Param
                        };
                        local(graph, kind, &name)
                    });
                }
            }
            Some(BlockType::Graph { path: None, .. }) | None => {}
        }
    }

    /// Returns the argument that a name of a block stands for, by the name: the one with
    /// this name, or a list.
    fn input_of(&self, module: &str) -> impl Fn(String) -> Symbol + use<> {
        let (catalog, module) = (self.catalog.clone(), module.to_owned());
        move |name| {
            let known = catalog.as_ref().and_then(|c| c.module(&module));
            let argument = known.and_then(|known| known.input(&name));
            Symbol::Argument {
                module: module.clone(),
                name: argument.map_or(name, |argument| argument.name.clone()),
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
                        let hardware = self.project_view().and_then(|p| p.hardware.clone());
                        if let Some(hardware) = hardware {
                            self.text(value, Role::Reference, |name| {
                                local(&hardware, LocalKind::Peripheral, &name)
                            });
                        }
                    }
                    _ => {}
                }
            }
            Some(BlockType::Graph { path, .. }) => {
                if let Some(graph) = path {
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
        let Some(name) = first_text(node) else {
            return;
        };
        let file = Some(self.document.path().to_owned());
        let peripheral = FamilyType { file, name };
        if node.name().value.as_str() == "peripheral" {
            self.first(node, Role::Definition, |_| {
                Symbol::PeripheralType(peripheral.clone())
            });
        }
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
        let catalog = self.catalog.clone();
        let types = catalog
            .as_ref()
            .map(|c| c.peripheral_types(self.document.path()));
        let of_family = |name: &str| FamilyType {
            file: types
                .as_ref()
                .and_then(|t| Some(t.get(name)?.file.to_owned())),
            name: name.to_owned(),
        };
        for child in node.children() {
            let name = child.name().value.as_str();
            if is_family {
                if ![ResourceKind::Pin, ResourceKind::Dma]
                    .iter()
                    .any(|k| k.as_str() == name)
                {
                    self.family_instance(child, &of_family(name));
                }
            } else if name == "with" {
                self.selection(child, of_family);
            }
        }
    }

    /// Adds the names of a peripheral of a family with its options.
    fn family_instance(&mut self, node: &Node, peripheral: &FamilyType) {
        let symbol = Symbol::PeripheralType(peripheral.clone());
        self.word(node.name(), Role::Reference, symbol);
        self.first(node, Role::Definition, Symbol::Instance);
        for option in node.children() {
            let symbol = Symbol::Slot {
                peripheral: peripheral.clone(),
                name: option.name().value.as_str().to_owned(),
            };
            self.word(option.name(), Role::Reference, symbol);
            self.first(option, Role::Reference, Symbol::Resource);
        }
    }

    /// Adds the names of a `with` node, `with <type> <instance>...`. `of_family` gives the
    /// type of a name.
    fn selection(&mut self, node: &Node, of_family: impl Fn(&str) -> FamilyType) {
        let mut arguments = node.args();
        let Some(kind) = arguments.next() else { return };
        let word = kind.value.as_text().unwrap_or_default();
        if [ResourceKind::Pin, ResourceKind::Dma]
            .iter()
            .any(|k| k.as_str() == word)
        {
            return;
        }
        self.text(kind, Role::Reference, |name| {
            Symbol::PeripheralType(of_family(&name))
        });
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
