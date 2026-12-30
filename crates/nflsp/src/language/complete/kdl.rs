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

//! Suggestions in project files and description files.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use nf_core::catalog::{
    ArgumentKind, Class, Constant, DisplayUnit, Measure, Module, Operand, PeripheralFilter,
};
use nf_core::compile::scenario::SignalType;
use nf_core::format::{FileKind, Format};
use nf_core::model::HierarchicalName;
use nf_core::vocabulary::{self, ValueEntry};
use nf_kdl::{Node, TokenKind};

use super::netlist::{default, default_detail};
use super::place::{OpenNode, Place, Slot};
use super::{Completion, CompletionKind, Form, Suggestions, descriptions};
use crate::language::catalog::{CatalogSet, CatalogSource};
use crate::language::describe;
use crate::language::document::Document;
use crate::language::hover::unit_of;
use crate::language::label::Labels;
use crate::language::path;
use crate::language::project::{ProjectView, Scope, first_text, text_of};
use crate::language::snapshot::Snapshot;
use crate::language::symbol::{BlockType, block_types};

pub fn complete(
    snapshot: &Snapshot,
    document: &Document,
    format: Format,
    offset: usize,
) -> Vec<Completion> {
    let Some(place) = Place::find(document, offset) else {
        return Vec::new();
    };
    let scope = if format == Format::Project {
        Some(Scope::Project(snapshot.view(document.path())))
    } else {
        snapshot.scopes_of(document.path()).into_iter().next()
    };
    let context = Context {
        snapshot,
        document,
        format,
        place: &place,
        scope,
        catalog: snapshot.catalog_of(document.path()),
    };
    let mut found = Suggestions::new(place.word, place.is_quoted);
    match &place.slot {
        Slot::NodeName => context.nodes(&mut found),
        Slot::Entry => {
            context.argument(&mut found);
            // A key has no quotes.
            if !place.is_quoted {
                context.keys(&mut found);
            }
        }
        Slot::Value { key } => context.value(key, &mut found),
    }
    found.items
}

struct Context<'a> {
    snapshot: &'a Snapshot,
    document: &'a Document,
    format: Format,
    place: &'a Place,
    scope: Option<Scope>,
    catalog: Option<Arc<CatalogSet>>,
}

/// Item of a graph file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    Schedule,
    Param,
    Inport,
    Outport,
}

impl Item {
    fn node(self) -> &'static str {
        match self {
            Self::Schedule => "schedule",
            Self::Param => "param",
            Self::Inport => "inport",
            Self::Outport => "outport",
        }
    }
}

impl Context<'_> {
    fn project(&self) -> Option<&ProjectView> {
        self.scope.as_ref()?.project().map(|project| &**project)
    }

    fn known(&self) -> Option<&nf_core::catalog::Catalog> {
        self.catalog.as_ref()?.known()
    }

    /// Returns whether the format has its table in `descriptions`.
    fn is_description(&self) -> bool {
        use Format::{Board, Chip, Modules, Peripherals, Symbols, Units};
        matches!(
            self.format,
            Board | Chip | Modules | Peripherals | Symbols | Units
        )
    }

    /// Returns the names of the top-level nodes `kind` of description files.
    fn described(&self, format: Format, kind: &str) -> Vec<String> {
        let documents = self
            .catalog
            .iter()
            .flat_map(|catalog| catalog.of_format(format));
        let nodes = documents.flat_map(|document| document.nodes());
        let nodes = nodes.filter(|node| node.name().value.as_str() == kind);
        nodes.filter_map(first_text).collect()
    }

    fn nodes(&self, found: &mut Suggestions) {
        let parents = self.place.parents();
        let node = self.place.node();
        if parents.is_empty() && node.children.is_empty() {
            let header = format!(
                "{} version={}",
                self.format.node(),
                self.format.newest_version()
            );
            found.add(
                Form::Plain,
                CompletionKind::Keyword,
                &header,
                "format of the file",
            );
            return;
        }
        let types = || self.described(Format::Peripherals, "peripheral");
        let entries: Vec<(String, bool)> = if self.is_description() {
            descriptions::nodes(self.format, &parents, &types())
        } else {
            let has = |key: &str| node.property(key).is_some();
            // Of some children, a node has only one.
            let one_of = vocabulary::alternatives(self.format, &parents);
            let is_chosen = one_of.iter().any(|name| node.has_child(name));
            let takes = |name| {
                vocabulary::takes_child(self.format, &parents, name, has)
                    && !(is_chosen && one_of.contains(&name))
            };
            let entries = vocabulary::nodes(self.format, &parents).into_iter();
            entries
                .filter(|entry| takes(entry.name))
                .map(|entry| (entry.name.to_owned(), entry.is_repeated))
                .collect()
        };
        let is_free = |(name, is_repeated): &(String, bool)| *is_repeated || !node.has_child(name);
        for (name, _) in entries.iter().filter(|entry| is_free(entry)) {
            found.add(Form::Plain, CompletionKind::Keyword, name, "node");
        }
        // The nodes below a peripheral of a family are its slots.
        if let (Format::Chip, ["family", peripheral]) = (self.format, &parents[..]) {
            for name in self.slots(peripheral) {
                found.add(Form::Plain, CompletionKind::Keyword, &name, "slot");
            }
        }
    }

    fn slots(&self, peripheral: &str) -> Vec<String> {
        let documents = self
            .catalog
            .iter()
            .flat_map(|c| c.of_format(Format::Peripherals));
        let mut nodes = documents.flat_map(|document| document.nodes());
        let node = nodes.find(|node| first_text(node).as_deref() == Some(peripheral));
        let slots = node.into_iter().flat_map(Node::children);
        let slots = slots.filter(|slot| slot.name().value.as_str() == "arg");
        slots.filter_map(first_text).collect()
    }

    /// Suggests the keys of properties that the node does not have.
    fn keys(&self, found: &mut Suggestions) {
        let node = self.place.node();
        let parents = self.place.parents();
        let mut add = |key: &str, detail: &str, doc: &str| {
            if node.property(key).is_none() {
                found.add_with(Form::Key, CompletionKind::Property, key, detail, doc);
            }
        };
        if self.is_description() {
            for (key, _) in descriptions::properties(self.format, &parents, node) {
                add(key, "property", "");
            }
            return;
        }
        // The canonical form has the arguments before the properties.
        let mut entries = vocabulary::nodes(self.format, &parents).into_iter();
        let entry = entries.find(|entry| entry.name == node.name);
        if entry.is_some_and(|e| !e.takes_list && node.arguments.len() < e.arguments.len()) {
            return;
        }
        let value = |key: &str| node.property(key).map(str::to_owned);
        for entry in vocabulary::properties(self.format, &parents, &node.name, value) {
            add(entry.key, entry.value.kind, "");
        }
        match (self.format, &parents[..], node.name.as_str()) {
            (Format::Graph, ["block"], "arg") => {
                let units = self.known().and_then(|catalog| catalog.units());
                for argument in self.module().into_iter().flat_map(|m| &m.arguments) {
                    if !matches!(argument.kind, ArgumentKind::Link { .. }) {
                        let detail = describe::argument_kind(&argument.kind, units);
                        add(&argument.name, &detail, &argument.doc);
                    }
                }
                for name in self.inner_names(Item::Schedule) {
                    add(&name, "schedule", "");
                }
            }
            (Format::Hardware, [], "peripheral") => {
                let hardware = self.known().and_then(|catalog| catalog.hardware());
                let instance = node.property("instance");
                let instance = instance.and_then(|name| hardware?.instance(name));
                for (slot, _) in instance.into_iter().flat_map(|i| i.slots()) {
                    add(&slot.name, slot.kind.as_str(), &slot.doc);
                }
            }
            _ => {}
        }
    }

    /// Returns the block that contains the line.
    fn block(&self) -> Option<&OpenNode> {
        let nodes = &self.place.nodes;
        nodes.iter().rev().skip(1).find(|node| node.name == "block")
    }

    /// Returns whether the block that contains the line has a node `kind` for
    /// `name` above the line.
    fn has_sibling(&self, kind: &str, name: &str) -> bool {
        let mut nodes = self.block().into_iter().flat_map(|block| &block.children);
        nodes.any(|(node, first)| node == kind && first == name)
    }

    /// Returns the names of the inputs above the line of the block that contains it.
    fn input_names(&self) -> impl Iterator<Item = &str> {
        let nodes = self.block().into_iter().flat_map(|block| &block.children);
        let inputs = nodes.filter(|(node, _)| node == "input");
        inputs.map(|(_, name)| name.as_str())
    }

    /// Returns the module of the block that contains the line.
    fn module(&self) -> Option<&Module> {
        let module = self.block()?.property("module")?;
        self.catalog.as_ref()?.module(module)
    }

    /// Returns the names of the items in the graph of the instance that
    /// contains the line.
    fn inner_names(&self, item: Item) -> Vec<String> {
        let inner = || {
            let reference = self.block()?.property("graph")?;
            let scope = self.scope.as_ref()?;
            let path = scope.graph(self.document.path(), reference)?;
            self.snapshot.document(path).ok()
        };
        inner().map_or_else(Vec::new, |document| names(&document, item))
    }

    fn argument(&self, found: &mut Suggestions) {
        let node = self.place.node();
        let parents = self.place.parents();
        let index = node.arguments.len();
        let name = node.name.as_str();
        match (self.format, &parents[..], name) {
            (Format::Graph, ["block"], "input") if index == 0 => {
                let units = self.known().and_then(|catalog| catalog.units());
                let taken = |name: &str| self.has_sibling("input", name);
                let links = self.module().into_iter().flat_map(|module| {
                    let single = module.links().filter(|own| own.kind.least().is_none());
                    let single = single.map(|own| (own.name.as_str(), own));
                    let free = module.free_input(self.input_names());
                    single.chain(free.zip(module.list()))
                });
                for (name, argument) in links {
                    if !taken(name) {
                        let detail = describe::argument_kind(&argument.kind, units);
                        let kind = CompletionKind::Property;
                        found.add_with(Form::Bare, kind, name, &detail, &argument.doc);
                    }
                }
                for name in self.inner_names(Item::Inport) {
                    if !taken(&name) {
                        found.add(Form::Bare, CompletionKind::Name, &name, "inport");
                    }
                }
            }
            (Format::Graph, ["block"], "show") => {
                let units = self.known().and_then(|catalog| catalog.units());
                let taken = |name: &str| node.arguments.iter().any(|own| own == name);
                let module = self.module().into_iter();
                for Operand { name, argument } in
                    module.flat_map(|m| m.showable(self.input_names()))
                {
                    if !taken(name) {
                        let detail = describe::argument_kind(&argument.kind, units);
                        let kind = CompletionKind::Property;
                        found.add_with(Form::Bare, kind, name, &detail, &argument.doc);
                    }
                }
                let params = self.inner_names(Item::Param);
                let inports = self.inner_names(Item::Inport).into_iter();
                let inports = inports.filter(|name| !params.contains(name));
                let inports = inports.map(|name| (name, Item::Inport));
                let params = params.iter().map(|name| (name.clone(), Item::Param));
                for (name, item) in inports.chain(params) {
                    if !taken(&name) {
                        found.add(Form::Bare, CompletionKind::Name, &name, item.node());
                    }
                }
            }
            (Format::Graph, ["block"], "output") if index == 0 => {
                let units = self.known().and_then(|catalog| catalog.units());
                let taken = |name: &str| self.has_sibling("output", name);
                for output in self.module().into_iter().flat_map(|m| &m.outputs) {
                    if !taken(&output.name) {
                        let detail = describe::output_kind(output, units);
                        let kind = CompletionKind::Output;
                        found.add_with(Form::Bare, kind, &output.name, &detail, &output.doc);
                    }
                }
                for name in self.inner_names(Item::Outport) {
                    if !taken(&name) {
                        found.add(Form::Bare, CompletionKind::Output, &name, "outport");
                    }
                }
            }
            (Format::Graph, ["block"], "param") if index == 0 => {
                let names = self.inner_names(Item::Param).into_iter();
                for name in names.filter(|name| !self.has_sibling("param", name)) {
                    found.add(Form::Bare, CompletionKind::Name, &name, "param");
                }
            }
            (Format::Hardware, [], "peripheral") if index == 0 => self.unassigned(found),
            (Format::Variables, [], "value") | (Format::Scenario, [], "param") => {
                self.variable(index, found);
            }
            (Format::Project, ["output", "stage"], "include") | (Format::Scenario, [], "cut") => {
                let top = self.top();
                for (block, _) in top.iter().flat_map(|top| block_types(top, None)) {
                    if !node.arguments.contains(&block) {
                        found.add(Form::Bare, CompletionKind::Name, &block, "block");
                    }
                }
            }
            (Format::Project, [], "top") if index == 0 => self.files(Format::Graph, found),
            (Format::Project | Format::Library | Format::Scenario, [], "graph") if index == 1 => {
                self.files(Format::Graph, found);
            }
            (Format::Project, [], "hardware") if index == 0 => self.files(Format::Hardware, found),
            (Format::Project, [], "variables") if index == 0 => {
                self.files(Format::Variables, found);
            }
            (Format::Project, ["ai"], "level" | "lock") if index == 0 => {
                let directory = path::parent(self.document.path()).unwrap_or("/");
                // The project file cannot contain its own digest.
                let is_taken = |file: &String| name == "level" || file != self.document.path();
                for file in self.inputs().iter().filter(|file| is_taken(file)) {
                    let file = path::relative(directory, file);
                    found.add(Form::Quoted, CompletionKind::File, &file, "file");
                }
            }
            (Format::Scenario, [], "project") if index == 0 => {
                self.files(Format::Project, found);
            }
            (Format::Scenario, [], "test") if index == 0 => {
                let project = self.project().into_iter();
                for (name, file) in project.flat_map(ProjectView::all_graphs) {
                    let detail = path::name(file);
                    found.add(Form::Quoted, CompletionKind::File, &name, detail);
                }
            }
            (Format::Scenario, [], "schedule") if index == 0 => {
                if let Some(top) = self.top() {
                    for name in names(&top, Item::Schedule) {
                        found.add(Form::Bare, CompletionKind::Name, &name, "schedule");
                    }
                }
            }
            (Format::Scenario, [], "stimulus" | "check") if index == 0 => {
                self.signals(name == "stimulus", found);
            }
            (Format::Scenario, [], "record") => self.signals(false, found),
            (Format::Modules, ["module"], "symbol") if index == 0 => {
                for name in self.symbols() {
                    found.add(Form::Bare, CompletionKind::Name, &name, "symbol");
                }
            }
            (Format::Board, [], "target") if index == 0 => {
                for target in self.targets() {
                    found.add(Form::Quoted, CompletionKind::Hardware, &target, "target");
                }
            }
            (Format::Chip, ["chip"], "with") => self.selection(found),
            (Format::Chip, ["family", _], slot) if index == 0 => {
                let kind = slot.split('_').next().unwrap_or_default();
                for name in self.resources(&format!("{kind}_")) {
                    found.add(Form::Bare, CompletionKind::Hardware, &name, kind);
                }
            }
            _ => {}
        }
        if !self.is_description() {
            let mut entries = vocabulary::nodes(self.format, &parents).into_iter();
            let entry = entries.find(|entry| entry.name == name);
            let kind = entry.as_ref().and_then(|entry| {
                let last = entry.arguments.last().filter(|_| entry.takes_list);
                entry.arguments.get(index).or(last)
            });
            if let Some(kind) = kind {
                words(kind, found);
            }
        } else if (self.format, &parents[..], name, index)
            == (Format::Modules, &["module"], "class", 0)
        {
            for class in Class::ALL {
                found.add(Form::Plain, CompletionKind::Word, class.as_str(), "class");
            }
        }
    }

    /// Returns the words of the file with a prefix that are no slots, sorted.
    /// The nodes do not matter, since a brace without its pair hides them.
    fn resources(&self, prefix: &str) -> BTreeSet<String> {
        let types = self.described(Format::Peripherals, "peripheral");
        let slots: BTreeSet<String> = types.iter().flat_map(|name| self.slots(name)).collect();
        let tokens = self.document.tokens().iter();
        let words = tokens.filter(|t| t.kind == TokenKind::Identifier && t.span != self.place.word);
        let words = words.map(|token| self.document.slice(token.span));
        let words = words.filter(|word| word.starts_with(prefix) && !slots.contains(*word));
        words.map(str::to_owned).collect()
    }

    /// Returns the names in the symbol file beside a module file.
    fn symbols(&self) -> Vec<String> {
        let path = self.document.path();
        let stem = path.rsplit_once('.').map_or(path, |(stem, _)| stem);
        let path = format!("{stem}.{}", Format::Symbols.suffix());
        let Ok(document) = self.snapshot.document(&path) else {
            return Vec::new();
        };
        let nodes = document.nodes().iter();
        let nodes = nodes.filter(|node| node.name().value.as_str() == "symbol");
        nodes.filter_map(first_text).collect()
    }

    fn targets(&self) -> BTreeSet<String> {
        let targets = self.catalog.iter().flat_map(|catalog| catalog.targets());
        targets.cloned().collect()
    }

    /// Suggests the types and instances of a `with` node.
    fn selection(&self, found: &mut Suggestions) {
        let node = self.place.node();
        let Some(kind) = node.arguments.first() else {
            for name in ["pin", "dma"] {
                found.add(Form::Bare, CompletionKind::Word, name, "resource");
            }
            for name in self.described(Format::Peripherals, "peripheral") {
                found.add(
                    Form::Bare,
                    CompletionKind::Hardware,
                    &name,
                    "peripheral type",
                );
            }
            return;
        };
        let nodes = self.document.nodes().iter();
        let families = nodes.filter(|node| node.name().value.as_str() == "family");
        for item in families.flat_map(Node::children) {
            if item.name().value.as_str() == kind
                && let Some(name) = first_text(item)
                && !node.arguments[1..].contains(&name)
                && node.property(&name).is_none()
            {
                if item.prop("variant").is_some() {
                    found.add(Form::Key, CompletionKind::Hardware, &name, "variant");
                } else {
                    found.add(Form::Bare, CompletionKind::Hardware, &name, kind);
                }
            }
        }
    }

    /// Suggests the peripherals that the graphs use and the file lacks.
    fn unassigned(&self, found: &mut Suggestions) {
        let Some(project) = self.project() else {
            return;
        };
        let known: BTreeSet<String> = self
            .document
            .nodes()
            .iter()
            .filter_map(first_text)
            .collect();
        for file in project.own_files() {
            if FileKind::of_path(file) != Some(FileKind::Kdl(Format::Graph)) {
                continue;
            }
            let Ok(document) = self.snapshot.document(file) else {
                continue;
            };
            for block in document.nodes() {
                let module = text_of(block, "module");
                let module = module.and_then(|name| self.catalog.as_ref()?.module(&name));
                let arguments = module.into_iter().flat_map(|module| &module.arguments);
                for argument in arguments {
                    let ArgumentKind::Peripheral { request, .. } = &argument.kind else {
                        continue;
                    };
                    let mut lists = block.children().iter();
                    let name = lists.find_map(|list| text_of(list, &argument.name));
                    if let Some(name) = name.filter(|name| !known.contains(name)) {
                        found.add(
                            Form::Bare,
                            CompletionKind::Name,
                            &name,
                            &request.filter().to_string(),
                        );
                    }
                }
            }
        }
    }

    /// Suggests the params of a project, and the default of one.
    fn variable(&self, index: usize, found: &mut Suggestions) {
        let top = self.project().and_then(|project| project.top.as_ref());
        let Some(top) = top else { return };
        let mut params = Vec::new();
        self.params(top, None, &BTreeSet::new(), &mut 0, &mut params);
        match index {
            0 => {
                for param in params {
                    let default = describe::value(param.unit, &param.default);
                    let detail = format!("default {default}");
                    // The canonical form quotes the name of a param of an
                    // instance only.
                    found.add(Form::Bare, CompletionKind::Name, &param.name, &detail);
                }
            }
            1 => {
                let name = self.place.node().arguments.first();
                let param = params.iter().find(|param| Some(&param.name) == name);
                if let Some(param) = param {
                    let detail = default_detail(param.unit, &param.default);
                    found.add(Form::Plain, CompletionKind::Word, &param.default, &detail);
                }
            }
            _ => {}
        }
    }

    /// Collects the params of a graph other than `bound`, and those of the
    /// instances in it. Counts the instances in `count`.
    fn params(
        &self,
        graph: &str,
        instance: Option<&HierarchicalName>,
        bound: &BTreeSet<String>,
        count: &mut usize,
        params: &mut Vec<OpenParam>,
    ) {
        // Graphs with an error can contain each other.
        const MAX_INSTANCES: usize = 10_000;
        let Ok(document) = self.snapshot.document(graph) else {
            return;
        };
        let name = |item: &str| match instance {
            Some(instance) => HierarchicalName::new(&format!("{instance}/{item}")),
            None => HierarchicalName::new(item),
        };
        let types = block_types(&document, self.scope.as_ref());
        let mut blocks: BTreeMap<String, &Node> = BTreeMap::new();
        for node in document.nodes() {
            match (node.name().value.as_str(), first_text(node)) {
                ("param", Some(param)) if !bound.contains(&param) => {
                    if let (Some(name), Some(default)) = (name(&param), node.prop("default")) {
                        params.push(OpenParam {
                            name: name.to_string(),
                            default: default.value.to_string(),
                            unit: unit_of(node),
                        });
                    }
                }
                ("block", Some(block)) => drop(blocks.insert(block, node)),
                _ => {}
            }
        }
        for (block, node) in blocks {
            let graph = types.get(&block).and_then(BlockType::graph);
            if let (Some(graph), Some(instance)) = (graph, name(&block))
                && *count < MAX_INSTANCES
            {
                *count += 1;
                let bindings = node.children().iter();
                let bindings = bindings.filter(|child| child.name().value.as_str() == "param");
                let bound = bindings.filter_map(first_text).collect();
                self.params(graph, Some(&instance), &bound, count, params);
            }
        }
    }

    /// Returns the input files of the project: its own, those of its libraries, and those
    /// of the catalog without the symbols, on which no output depends.
    fn inputs(&self) -> BTreeSet<String> {
        let Some(project) = self.project() else {
            return BTreeSet::new();
        };
        let named = project.own_files().chain(project.library_files());
        let mut files: BTreeSet<String> = named.cloned().collect();
        let catalog = project.catalog.clone();
        if let Some(directory) = catalog.filter(|d| self.snapshot.is_export(d)) {
            let documents = CatalogSource::Export(directory).documents(self.snapshot);
            let paths = documents.iter().map(|document| document.path());
            let is_input =
                |path: &&str| FileKind::of_path(path) != Some(FileKind::Kdl(Format::Symbols));
            files.extend(paths.filter(is_input).map(str::to_owned));
        }
        files
    }

    fn files(&self, format: Format, found: &mut Suggestions) {
        let directory = path::parent(self.document.path()).unwrap_or("/");
        for file in self.snapshot.neighbours(self.document.path()) {
            if FileKind::of_path(&file) == Some(FileKind::Kdl(format)) {
                // A library names the files below it only.
                let relative = path::relative(directory, &file);
                if self.format != Format::Library || !relative.starts_with("..") {
                    found.add(Form::Quoted, CompletionKind::File, &relative, format.node());
                }
            }
        }
    }

    fn value(&self, key: &str, found: &mut Suggestions) {
        let node = self.place.node();
        let parents = self.place.parents();
        let name = node.name.as_str();
        if self.is_description() {
            let properties = descriptions::properties(self.format, &parents, node);
            let property = properties.iter().find(|(name, _)| *name == key);
            // The canonical form quotes the unit alone.
            let form = if key == "unit" {
                Form::Quoted
            } else {
                Form::Plain
            };
            for word in property.into_iter().flat_map(|(_, words)| *words) {
                found.add(form, CompletionKind::Word, word, key);
            }
            match (self.format, name, key) {
                (Format::Modules, _, "quantity") => self.quantities(found),
                (Format::Chip, "chip", "family") => {
                    let nodes = self.document.nodes().iter();
                    let nodes = nodes.filter(|node| node.name().value.as_str() == "family");
                    for name in nodes.filter_map(first_text) {
                        found.add(Form::Bare, CompletionKind::Name, &name, "family");
                    }
                }
                (Format::Chip, "with", instance) => self.variants(instance, found),
                _ => {}
            }
            return;
        }
        let value = |key: &str| node.property(key).map(str::to_owned);
        let entries = vocabulary::properties(self.format, &parents, name, value);
        if let Some(entry) = entries.iter().find(|entry| entry.key == key) {
            words(&entry.value, found);
        }
        match (self.format, name, key) {
            (Format::Graph, "block", "module") => {
                let modules = self.known().and_then(|catalog| catalog.modules());
                for module in modules.into_iter().flat_map(|modules| modules.iter()) {
                    let kind = CompletionKind::Module;
                    let doc = describe::module_doc(module);
                    found.add_with(Form::Bare, kind, &module.name, "module", &doc);
                }
            }
            (Format::Graph, "block", "graph") => self.graphs(found),
            (Format::Graph, _, "quantity") => self.quantities(found),
            (Format::Graph, "input" | "outport", "from") => {
                self.sources(found);
                self.tags(found);
            }
            // A label feeds no label.
            (Format::Graph, "label", "from") => self.sources(found),
            (Format::Graph, "input", "param") | (Format::Graph, "param", "from") => {
                self.own_names(Item::Param, found);
            }
            (Format::Graph, "arg", key) => self.argument_value(key, found),
            (Format::Hardware, "peripheral", key) => {
                let hardware = self.known().and_then(|catalog| catalog.hardware());
                let Some(hardware) = hardware else { return };
                if key == "instance" {
                    for (name, instance) in hardware.instances() {
                        let peripheral = instance.peripheral_type();
                        let kind = CompletionKind::Hardware;
                        let (detail, doc) = (&peripheral.name, &peripheral.doc);
                        found.add_with(Form::Bare, kind, name, detail, doc);
                    }
                    return;
                }
                let instance = node.property("instance").and_then(|i| hardware.instance(i));
                let mut slots = instance.into_iter().flat_map(|instance| instance.slots());
                if let Some((slot, resources)) = slots.find(|(slot, _)| slot.name == key) {
                    for resource in resources {
                        let (label, kind) = (resource.to_string(), CompletionKind::Hardware);
                        found.add_with(Form::Bare, kind, &label, &slot.name, &slot.doc);
                    }
                }
            }
            _ => {}
        }
    }

    fn variants(&self, instance: &str, found: &mut Suggestions) {
        let nodes = self.document.nodes().iter().flat_map(Node::children);
        let nodes = nodes.filter(|node| first_text(node).as_deref() == Some(instance));
        for variant in nodes.filter_map(|node| text_of(node, "variant")) {
            found.add(Form::Bare, CompletionKind::Word, &variant, "variant");
        }
    }

    fn quantities(&self, found: &mut Suggestions) {
        let units = self.known().and_then(|catalog| catalog.units());
        for (name, unit) in units.into_iter().flat_map(|units| units.iter()) {
            let kind = CompletionKind::Quantity;
            found.add_with(Form::Quoted, kind, name, &unit.symbol, &unit.doc);
        }
        found.add(Form::Quoted, CompletionKind::Quantity, "1", "no quantity");
    }

    fn own_names(&self, item: Item, found: &mut Suggestions) {
        for name in names(self.document, item) {
            found.add(Form::Bare, CompletionKind::Name, &name, item.node());
        }
    }

    fn graphs(&self, found: &mut Suggestions) {
        let Some(scope) = &self.scope else { return };
        let path = self.document.path();
        // Every graph with the graphs that it instantiates.
        let mut inner = BTreeMap::new();
        let mut add = |name: &str, file: &str, directory: &str| {
            if !self.reaches(file, path, &mut inner) {
                let detail = path::relative(directory, file);
                found.add(Form::Quoted, CompletionKind::File, name, &detail);
            }
        };
        let (own, others, directory) = match scope {
            Scope::Library(library) => (&library.graphs, Vec::new(), &library.directory),
            Scope::Project(project) => {
                let library = project.library_of(path);
                // A library uses only those that it lists.
                let is_listed =
                    |name: &str| library.is_none_or(|library| library.libraries.contains(name));
                let others = project.libraries.iter();
                let others = others.filter(|(name, _)| is_listed(name)).collect();
                let own = library.map_or(&project.graphs, |library| &library.graphs);
                (own, others, &project.directory)
            }
        };
        for (name, file) in own {
            add(name, file, directory);
        }
        for (library, content) in others {
            for (graph, file) in &content.graphs {
                add(&format!("{library}/{graph}"), file, directory);
            }
        }
    }

    /// Returns whether a graph is `target` or contains it, so that an instance
    /// of it in `target` closes a loop.
    fn reaches(
        &self,
        graph: &str,
        target: &str,
        inner: &mut BTreeMap<String, BTreeSet<String>>,
    ) -> bool {
        let mut seen = BTreeSet::new();
        let mut pending = vec![graph.to_owned()];
        while let Some(graph) = pending.pop() {
            if graph == target {
                return true;
            }
            if !seen.insert(graph.clone()) {
                continue;
            }
            let graphs = inner.entry(graph).or_insert_with_key(|graph| {
                let document = self.snapshot.document(graph).ok();
                let types = document.map(|d| block_types(&d, self.scope.as_ref()));
                let types = types.iter().flat_map(BTreeMap::values);
                types.filter_map(BlockType::graph).cloned().collect()
            });
            pending.extend(graphs.iter().cloned());
        }
        false
    }

    /// Returns the top graph of the project, or the graph that a scenario runs.
    fn top(&self) -> Option<Arc<Document>> {
        let top = self.project()?.top.as_ref()?;
        self.snapshot.document(top).ok()
    }

    /// Suggests the signals of the graph that a scenario runs: the inputs, or
    /// the outports and the outputs of its blocks.
    fn signals(&self, is_input: bool, found: &mut Suggestions) {
        let Some(top) = self.top() else { return };
        if !is_input {
            for name in names(&top, Item::Outport) {
                found.add(Form::Quoted, CompletionKind::Output, &name, "outport");
            }
            self.outputs(&top, |_| true, found);
            return;
        }
        for name in names(&top, Item::Inport) {
            found.add(Form::Quoted, CompletionKind::Name, &name, "inport");
        }
        let blocks = top.nodes().iter();
        for block in blocks {
            let module = text_of(block, "module").unwrap_or_default();
            if SignalType::of_input_module(&module).is_none() {
                continue;
            }
            let children = block.children().iter();
            for name in children.filter_map(|child| text_of(child, "name")) {
                found.add(Form::Quoted, CompletionKind::Name, &name, &module);
            }
        }
        let nodes = self.document.nodes().iter();
        let cut = nodes.filter(|node| node.name().value.as_str() == "cut");
        let cut = cut.flat_map(Node::args);
        let cut: BTreeSet<String> = cut
            .filter_map(|name| Some(name.value.as_text()?.into_owned()))
            .collect();
        self.outputs(&top, |block| cut.contains(block), found);
    }

    /// Suggests the tags of the labels that have a source.
    fn tags(&self, found: &mut Suggestions) {
        for (name, label) in Labels::of(self.document).iter() {
            let Some(source) = &label.source else {
                continue;
            };
            for tag in &label.tags {
                let detail = format!("label from {source}");
                let kind = CompletionKind::Name;
                found.add_with(
                    Form::Quoted,
                    kind,
                    &format!("{name}.{tag}"),
                    &detail,
                    &label.doc,
                );
            }
        }
    }

    /// Suggests the outputs and inports that a wire can start from.
    fn sources(&self, found: &mut Suggestions) {
        for name in names(self.document, Item::Inport) {
            found.add(Form::Quoted, CompletionKind::Name, &name, "inport");
        }
        self.outputs(self.document, |_| true, found);
    }

    /// Suggests the outputs of the blocks of a graph file that `accepts` takes.
    fn outputs(&self, graph: &Document, accepts: impl Fn(&str) -> bool, found: &mut Suggestions) {
        let units = self.known().and_then(|catalog| catalog.units());
        let blocks = block_types(graph, self.scope.as_ref()).into_iter();
        for (block, kind) in blocks.filter(|(block, _)| accepts(block)) {
            match kind {
                BlockType::Module(module) => {
                    let module = self.catalog.as_ref().and_then(|c| c.module(&module));
                    for output in module.into_iter().flat_map(|module| &module.outputs) {
                        let label = format!("{block}.{}", output.name);
                        let detail = describe::output_kind(output, units);
                        let kind = CompletionKind::Output;
                        found.add_with(Form::Quoted, kind, &label, &detail, &output.doc);
                    }
                }
                BlockType::Graph { path, .. } => {
                    let graph = path.and_then(|graph| self.snapshot.document(&graph).ok());
                    for port in graph.iter().flat_map(|graph| names(graph, Item::Outport)) {
                        let label = format!("{block}.{port}");
                        found.add(Form::Quoted, CompletionKind::Output, &label, "outport");
                    }
                }
            }
        }
    }

    /// Suggests the value of an argument of the block that contains the line.
    fn argument_value(&self, key: &str, found: &mut Suggestions) {
        let Some(module) = self.module() else {
            self.own_names(Item::Schedule, found);
            return;
        };
        let argument = module
            .arguments
            .iter()
            .find(|argument| argument.name == key);
        match argument.map(|argument| &argument.kind) {
            Some(ArgumentKind::Schedule { .. }) => self.own_names(Item::Schedule, found),
            Some(ArgumentKind::Peripheral { request, .. }) => {
                self.peripherals(request.filter(), found)
            }
            Some(ArgumentKind::Const(constant)) => {
                let value = match constant {
                    Constant::Bool { omission } => {
                        for word in ["#true", "#false"] {
                            found.add(Form::Plain, CompletionKind::Word, word, "bool");
                        }
                        default(omission).map(|value| format!("#{value}"))
                    }
                    Constant::Float { omission, .. } => default(omission),
                    Constant::Int { omission, .. } => default(omission),
                };
                if let Some(value) = value {
                    let unit = constant.measure().and_then(Measure::unit);
                    let detail = default_detail(unit, &value);
                    found.add(Form::Plain, CompletionKind::Word, &value, &detail);
                }
            }
            _ => {}
        }
    }

    /// Suggests the peripherals of the hardware file with an interface.
    fn peripherals(&self, accepts: PeripheralFilter, found: &mut Suggestions) {
        let file = self.project().and_then(|project| project.hardware.clone());
        let Some(document) = file.and_then(|file| self.snapshot.document(&file).ok()) else {
            return;
        };
        let hardware = self.known().and_then(|catalog| catalog.hardware());
        for node in document.nodes() {
            let (Some(name), Some(instance)) = (first_text(node), text_of(node, "instance")) else {
                continue;
            };
            let known = hardware.and_then(|hardware| hardware.instance(&instance));
            if known.is_none_or(|i| accepts.accepts(i.peripheral_type().interface)) {
                found.add(Form::Bare, CompletionKind::Hardware, &name, &instance);
            }
        }
    }
}

/// Param of a project that a variables file can give a value.
struct OpenParam {
    name: String,
    default: String,
    unit: Option<DisplayUnit>,
}

/// Returns the names of the items of one kind of a graph file.
fn names(document: &Document, item: Item) -> Vec<String> {
    let nodes = document.nodes().iter();
    let nodes = nodes.filter(|node| node.name().value.as_str() == item.node());
    nodes.filter_map(first_text).collect()
}

/// Suggests the words of a keyword.
fn words(entry: &ValueEntry, found: &mut Suggestions) {
    let form = if entry.is_quoted {
        Form::Quoted
    } else {
        Form::Bare
    };
    for word in &entry.words {
        found.add(form, CompletionKind::Word, word, entry.kind);
    }
}
