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

//! Names of items with their uses in the project.

use nf_core::catalog::ArgumentKind;
use nf_core::model::{Block, BlockKind, Graph, Name, ProjectPath, Source as Feed, WireReference};
use nf_kdl::{Document, Node};

use super::source::Content;
use super::{Draft, Outcome, block, tree};
use crate::command::wire_reference;
use crate::error::{Error, NameKind};
use crate::labels::names_label;

/// Kind of a named item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Symbol {
    Block,
    Label,
    Param,
    Schedule,
    Inport,
    Outport,
    Peripheral,
}

impl Symbol {
    /// Returns the name of the node that defines an item, which is also its
    /// word in messages.
    pub fn word(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Label => "label",
            Self::Param => "param",
            Self::Schedule => "schedule",
            Self::Inport => "inport",
            Self::Outport => "outport",
            Self::Peripheral => "peripheral",
        }
    }
}

/// Item of a graph or of the hardware file.
#[derive(Debug, Clone, Copy)]
pub struct Item<'a> {
    pub symbol: Symbol,
    /// File that defines the item.
    pub scope: &'a ProjectPath,
    pub name: &'a str,
}

/// Place of a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Use {
    pub role: Role,
    /// Item that has the name in its node.
    pub by: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Definition,
    /// Reference that needs the item.
    Reference,
    /// Wire in the graph of its source, which goes with the source and leaves its reader
    /// open.
    Wire,
    /// Side of an output, which goes with the outport.
    Side,
    /// Value of a param, which goes with the param or the block.
    Value,
}

/// Returns whether a graph has a wire from `from`, to a label as well.
pub fn reads(graph: &Graph, from: &WireReference) -> bool {
    let mut wires = graph.read_references().chain(graph.label_references());
    wires.any(|wire| wire.value == *from)
}

/// Returns the name of a label that a source feeds.
pub fn label_from<'g>(graph: &'g Graph, from: &WireReference) -> Option<&'g Name> {
    let mut labels = graph.labels.iter();
    let label = labels.find(|label| {
        let source = label.source.as_ref();
        source.is_some_and(|source| source.from.value == *from)
    });
    label.map(|label| &label.name.value)
}

/// Refuses the name of a block or of a label of the graph at `path`.
pub fn expect_free(graph: &Graph, path: &ProjectPath, wanted: NameKind, name: &Name) -> Outcome {
    let holder = if graph.blocks.get(name).is_some() {
        NameKind::Block
    } else if graph.labels.get(name).is_some() {
        NameKind::Label
    } else {
        return Ok(());
    };
    Err(Error::name_taken(wanted, name, path, holder))
}

/// Returns whether a block of a graph reads the param `name`.
pub fn reads_param(graph: &Graph, name: &str) -> bool {
    graph.blocks.iter().any(|block| {
        let mut inputs = block.inputs.iter();
        let is_bound = match &block.kind {
            BlockKind::Module(_) => false,
            BlockKind::Graph { bindings, .. } => {
                bindings.iter().any(|binding| *binding.from.value == *name)
            }
        };
        is_bound
            || inputs.any(|input| match &input.source {
                Feed::Param(param) => *param.value == *name,
                Feed::Wire { .. } | Feed::Open => false,
            })
    })
}

/// Collects the uses of an item in the nodes of a file, and spells them anew.
struct Walk<'a> {
    item: Item<'a>,
    to: Option<&'a Name>,
    uses: Vec<Use>,
}

impl Walk<'_> {
    fn found(&mut self, role: Role, by: &str) {
        self.uses.push(Use {
            role,
            by: by.to_owned(),
        });
    }

    fn argument(&mut self, node: &mut Node, index: usize, role: Role, by: &str) {
        if tree::argument(node, index).as_deref() != Some(self.item.name) {
            return;
        }
        self.found(role, by);
        if let Some(to) = self.to {
            tree::respell_argument(node, index, to);
        }
    }

    fn property(&mut self, node: &mut Node, key: &str, by: &str) -> Outcome {
        if tree::text(node, key).as_deref() != Some(self.item.name) {
            return Ok(());
        }
        self.found(Role::Reference, by);
        match self.to {
            Some(to) => tree::respell_property(node, key, to),
            None => Ok(()),
        }
    }

    /// Visits the property `from` of a wire of `graph`. `is_instance` tells whether a
    /// block is an instance of the graph of the item.
    fn wire(
        &mut self,
        node: &mut Node,
        graph: &Graph,
        is_own: bool,
        is_instance: &dyn Fn(&str) -> bool,
        by: &str,
    ) -> Outcome {
        let from = tree::text(node, "from").and_then(|from| wire_reference(&from));
        let name = self.item.name;
        let to = self.to;
        let role = match self.item.symbol {
            Symbol::Outport => Role::Reference,
            _ => Role::Wire,
        };
        let renamed = match (self.item.symbol, from) {
            (Symbol::Inport, Some(WireReference::Inport(port))) if is_own && *port == *name => {
                to.map(ToString::to_string)
            }
            (Symbol::Block, Some(WireReference::Output { block, output }))
                if is_own && *block == *name =>
            {
                to.map(|to| format!("{to}.{output}"))
            }
            (Symbol::Label, Some(from @ WireReference::Output { .. }))
                if is_own && names_label(graph, name, &from) =>
            {
                let WireReference::Output { output, .. } = from else {
                    return Ok(());
                };
                to.map(|to| format!("{to}.{output}"))
            }
            (Symbol::Outport, Some(WireReference::Output { block, output }))
                if *output == *name && is_instance(&block) =>
            {
                to.map(|to| format!("{block}.{to}"))
            }
            _ => return Ok(()),
        };
        self.found(role, by);
        match renamed {
            Some(from) => tree::respell_property(node, "from", &from),
            None => Ok(()),
        }
    }
}

impl<'w> Draft<'w> {
    /// Returns the file of the graph of the project that a block
    /// instantiates.
    pub fn instance_of(&self, block: &Block) -> Option<&ProjectPath> {
        match self.target(block)? {
            super::Target::Own(path, _) => Some(path),
            _ => None,
        }
    }

    /// Returns the segments of a hierarchical name, such as `loop/lp/k`, that
    /// name the item. The last one is a param when `ends_with_param`, else a
    /// block.
    pub fn segments(&self, item: &Item<'_>, name: &str, ends_with_param: bool) -> Vec<usize> {
        let mut found = Vec::new();
        let mut scope = Some(&self.project().top.value);
        let count = name.split('/').count();
        for (index, segment) in name.split('/').enumerate() {
            let Some(path) = scope else {
                break;
            };
            let is_param = ends_with_param && index + 1 == count;
            let symbol = if is_param {
                Symbol::Param
            } else {
                Symbol::Block
            };
            if item.symbol == symbol && item.scope == path && item.name == segment {
                found.push(index);
            }
            let graph = self.graph(path).ok();
            let block = graph.and_then(|graph| graph.blocks.get(segment));
            scope = block.and_then(|block| self.instance_of(block));
        }
        found
    }

    /// Returns a hierarchical name with another one for the item.
    pub fn respelled(
        &self,
        item: &Item<'_>,
        name: &str,
        ends_with_param: bool,
        to: &str,
    ) -> String {
        let found = self.segments(item, name, ends_with_param);
        let segments = name.split('/').enumerate();
        let segments = segments.map(
            |(index, segment)| {
                if found.contains(&index) { to } else { segment }
            },
        );
        segments.collect::<Vec<_>>().join("/")
    }

    /// Finds the uses of an item in a file. With `to`, returns the tree with
    /// that name instead.
    pub fn uses(
        &self,
        path: &ProjectPath,
        item: Item<'_>,
        to: Option<&Name>,
    ) -> Outcome<(Vec<Use>, Document)> {
        let Some(source) = self.sources.get(path) else {
            return Ok((Vec::new(), Document::default()));
        };
        let mut document = source.document.clone();
        let mut walk = Walk {
            item,
            to,
            uses: Vec::new(),
        };
        let nodes = document.nodes_mut();
        match &source.content {
            Content::Graph(graph) => {
                for node in nodes {
                    self.walk_graph(&mut walk, path, graph, node)?;
                }
            }
            Content::Hardware(_) => {
                let nodes = nodes.iter_mut();
                for node in nodes.filter(|node| tree::kind(node) == "peripheral") {
                    if item.symbol == Symbol::Peripheral {
                        walk.argument(node, 0, Role::Definition, item.name);
                    }
                }
            }
            Content::Project(project) => {
                if item.symbol == Symbol::Block && project.top.value == *item.scope {
                    let output = tree::child(nodes, "output");
                    let stages = output.into_iter().flat_map(Node::children_mut);
                    for stage in stages {
                        let by = format!("stage {}", tree::label(stage).unwrap_or_default());
                        let include = tree::child(stage.children_mut(), "include");
                        let Some(include) = include else { continue };
                        if let Some(at) = block::include_position(include, item.name) {
                            walk.argument(include, at, Role::Reference, &by);
                        }
                    }
                }
            }
            Content::Variables(_) => {
                for node in nodes.iter_mut().filter(|n| tree::kind(n) == "value") {
                    let Some(name) = tree::label(node) else {
                        continue;
                    };
                    if self.segments(&item, &name, true).is_empty() {
                        continue;
                    }
                    walk.found(Role::Value, &format!("value {name}"));
                    if let Some(to) = to {
                        let name = self.respelled(&item, &name, true, to);
                        tree::respell_argument(node, 0, &name);
                    }
                }
            }
        }
        Ok((walk.uses, document))
    }

    fn walk_graph(
        &self,
        walk: &mut Walk<'_>,
        path: &ProjectPath,
        graph: &Graph,
        node: &mut Node,
    ) -> Outcome {
        let is_own = path == walk.item.scope;
        let scope = walk.item.scope;
        let is_instance_of_scope = |name: &str| {
            let block = graph.blocks.get(name);
            block.and_then(|block| self.instance_of(block)) == Some(scope)
        };
        let symbol = walk.item.symbol;
        let kind = tree::kind(node).to_owned();
        let Some(label) = tree::label(node) else {
            return Ok(());
        };
        if is_own && kind == symbol.word() {
            walk.argument(node, 0, Role::Definition, &label);
        }
        let by = format!("{kind} {label}");
        if matches!(kind.as_str(), "outport" | "label") {
            return walk.wire(node, graph, is_own, &is_instance_of_scope, &by);
        }
        let Some(block) = graph.blocks.get(&label).filter(|_| kind == "block") else {
            return Ok(());
        };
        let is_instance = is_instance_of_scope(&label);
        if node.children().is_empty() {
            return Ok(());
        }
        for child in node.children_mut() {
            match tree::kind(child).to_owned().as_str() {
                "input" => {
                    walk.wire(child, graph, is_own, &is_instance_of_scope, &by)?;
                    if symbol == Symbol::Param && is_own {
                        walk.property(child, "param", &by)?;
                    }
                    if symbol == Symbol::Inport && is_instance {
                        walk.argument(child, 0, Role::Reference, &by);
                    }
                }
                "output" if symbol == Symbol::Outport && is_instance => {
                    walk.argument(child, 0, Role::Side, &by);
                }
                "param" if symbol == Symbol::Param => {
                    if is_own {
                        walk.property(child, "from", &by)?;
                    }
                    if is_instance {
                        walk.argument(child, 0, Role::Reference, &by);
                    }
                }
                "arg" => self.walk_arguments(walk, block, child, is_own, is_instance)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn walk_arguments(
        &self,
        walk: &mut Walk<'_>,
        block: &Block,
        node: &mut Node,
        is_own: bool,
        is_instance: bool,
    ) -> Outcome {
        let Item { symbol, name, .. } = walk.item;
        let by = format!("block {}", block.name.value);
        let is_user = match symbol {
            Symbol::Schedule => is_own,
            Symbol::Peripheral => true,
            _ => return Ok(()),
        };
        let keys: Vec<String> = node.props().map(|(key, _)| key.value.to_string()).collect();
        for key in keys.iter().filter(|_| is_user) {
            if tree::text(node, key).as_deref() != Some(name) {
                continue;
            }
            let is_use = match &block.kind {
                BlockKind::Graph { .. } => symbol == Symbol::Schedule,
                BlockKind::Module(module) => {
                    let Some(module) = self.base.catalog().modules.get(&module.value) else {
                        let word = symbol.word();
                        let module = &module.value;
                        let block = &block.name.value;
                        // The name in the file tells what the catalog lacks.
                        return Err(Error::edit(format!(
                            "Uncertain use of {word} {name}, unknown module {module} of block {block}"
                        )));
                    };
                    let mut arguments = module.arguments.iter();
                    let argument = arguments.find(|argument| argument.name == *key);
                    argument.is_some_and(|argument| match argument.kind {
                        ArgumentKind::Schedule { .. } => symbol == Symbol::Schedule,
                        ArgumentKind::Peripheral { .. } => symbol == Symbol::Peripheral,
                        _ => false,
                    })
                }
            };
            if is_use {
                walk.property(node, key, &by)?;
            }
        }
        if symbol == Symbol::Schedule && is_instance && node.prop(name).is_some() {
            walk.found(Role::Reference, &by);
            if let Some(to) = walk.to {
                node.rename_prop(name, tree::word(to)?);
            }
        }
        Ok(())
    }

    pub fn is_defined(&self, item: &Item<'_>) -> bool {
        if item.symbol == Symbol::Peripheral {
            let hardware = self.hardware(item.scope);
            return hardware.is_some_and(|file| file.peripherals.get(item.name).is_some());
        }
        let Ok(graph) = self.graph(item.scope) else {
            return false;
        };
        match item.symbol {
            Symbol::Block => graph.blocks.get(item.name).is_some(),
            Symbol::Label => graph.labels.get(item.name).is_some(),
            Symbol::Param => graph.params.get(item.name).is_some(),
            Symbol::Schedule => graph.schedules.get(item.name).is_some(),
            Symbol::Inport => graph.inports.get(item.name).is_some(),
            Symbol::Outport => graph.outports.get(item.name).is_some(),
            Symbol::Peripheral => false,
        }
    }

    pub fn expect_defined(&self, item: &Item<'_>) -> Outcome {
        if self.is_defined(item) {
            return Ok(());
        }
        let headline = format!("Unknown {} {}", item.symbol.word(), item.name);
        Err(Error::edit(headline))
    }

    /// Returns the paths of the files that can use an item.
    pub fn own_paths(&self) -> Vec<ProjectPath> {
        self.sources.keys().cloned().collect()
    }

    /// Returns the first reference to an item with the path of its file.
    pub fn reference(&self, item: Item<'_>) -> Outcome<Option<(ProjectPath, String)>> {
        for path in self.own_paths() {
            let (uses, _) = self.uses(&path, item, None)?;
            let reference = uses.into_iter().find(|u| u.role == Role::Reference);
            if let Some(reference) = reference {
                return Ok(Some((path, reference.by)));
            }
        }
        Ok(None)
    }

    pub fn rename_in(&mut self, graph: &str, symbol: Symbol, name: &Name, to: &Name) -> Outcome {
        let path = self.graph_path(graph)?;
        self.rename(&path, symbol, name, to)
    }

    /// Gives an item another name in every file that has it.
    pub fn rename(
        &mut self,
        scope: &ProjectPath,
        symbol: Symbol,
        name: &Name,
        to: &Name,
    ) -> Outcome {
        let item = Item {
            symbol,
            scope,
            name,
        };
        self.expect_defined(&item)?;
        if name == to {
            return Ok(());
        }
        let word = symbol.word();
        let renamed = Item { name: to, ..item };
        match symbol {
            Symbol::Block => expect_free(self.graph(scope)?, scope, NameKind::Block, to)?,
            Symbol::Label => expect_free(self.graph(scope)?, scope, NameKind::Label, to)?,
            _ if self.is_defined(&renamed) => {
                return Err(Error::edit(format!("Duplicate {word} {to}")));
            }
            _ => {}
        }
        // A reference to nothing would lead to the item.
        for path in self.own_paths() {
            let (uses, _) = self.uses(&path, renamed, None)?;
            if let Some(found) = uses.first() {
                let headline = format!("Cannot rename {word} {name}, {to} used by {}", found.by);
                return Err(Error::edit(headline));
            }
        }
        // The netlist has no name of a label.
        let before = match symbol {
            Symbol::Label => None,
            _ => self.function(&|_, text| text.to_owned()).ok(),
        };
        for path in self.own_paths() {
            let (uses, document) = self.uses(&path, item, Some(to))?;
            if !uses.is_empty() {
                self.edit(&path, |old| {
                    *old = document;
                    Ok(())
                })?;
            }
        }
        self.follow_shown(&item, Some(to))?;
        // The names of the pending references change with the item.
        self.respell_pending(&item, to);

        let Some(before) = before else {
            return Ok(());
        };
        let after = self.function(&|part, text| self.former(&renamed, name, part, text));
        self.expect_same(&before, after, &format!("rename {word} {name}"))
    }

    fn respell_pending(&mut self, item: &Item<'_>, to: &Name) {
        use super::Pending;
        let mut pending = std::mem::take(&mut self.pending);
        for (_, path, reference) in &mut pending {
            let is_own = path == item.scope;
            let reference = match reference {
                Pending::Source(from) | Pending::LabelSource(from) => from,
                Pending::Param(param) => {
                    if item.symbol == Symbol::Param && is_own && **param == *item.name {
                        *param = to.clone();
                    }
                    continue;
                }
            };
            match (item.symbol, reference) {
                (Symbol::Block | Symbol::Label, WireReference::Output { block, .. })
                    if is_own && **block == *item.name =>
                {
                    *block = to.clone();
                }
                (Symbol::Inport, WireReference::Inport(port)) if is_own && **port == *item.name => {
                    *port = to.clone();
                }
                (Symbol::Outport, WireReference::Output { block, output })
                    if **output == *item.name =>
                {
                    let graph = self.graph(path).ok();
                    let block = graph.and_then(|graph| graph.blocks.get(block));
                    if block.and_then(|block| self.instance_of(block)) == Some(item.scope) {
                        *output = to.clone();
                    }
                }
                _ => {}
            }
        }
        self.pending = pending;
    }
}
