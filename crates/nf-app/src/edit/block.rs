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

//! Blocks with their arguments, wires and bindings.

use std::collections::BTreeMap;

use nf_core::catalog::symbol::ParamLinks;
use nf_core::catalog::{Export, Module, Operand};
use nf_core::model::{
    ArgumentValue, Block, BlockKind, Graph, Name, Orientation, Point, ProjectPath, Side, Size,
    WireReference,
};
use nf_kdl::Node;

use super::label::disconnect_readers;
use super::names::{Symbol, expect_no_label};
use super::tree::{self, Slot};
use super::{Draft, Interface, Outcome, Pending};
use crate::command::{NewBlock, NewBlockKind, NewInput, wire_reference};
use crate::error::Error;

/// Returns a block at the origin without arguments, bindings and wires.
pub fn bare(name: &Name, kind: &NewBlockKind) -> Block {
    Block {
        node: ().into(),
        name: name.clone().into(),
        kind: match kind {
            NewBlockKind::Module(module) => BlockKind::Module(module.clone().into()),
            NewBlockKind::Graph { reference, .. } => BlockKind::Graph {
                reference: reference.clone().into(),
                bindings: nf_core::model::Items::default(),
            },
        },
        arguments: nf_core::model::Items::default(),
        shown: Vec::new(),
        inputs: nf_core::model::Items::default(),
        moved_outputs: nf_core::model::Items::default(),
        position: Point { x: 0, y: 0 },
        orientation: Orientation::default(),
        size: None,
        doc: None,
    }
}

/// Returns the properties of an `input` node in canonical order.
const INPUT: &[&str] = &["from", "param", "side"];

pub fn orient(block: &mut Node, orient: Orientation) -> Outcome {
    let Some(at) = tree::child(block.children_mut(), "at") else {
        return Ok(());
    };
    if orient == Orientation::default() {
        at.remove_prop("orient");
    } else {
        at.set_prop(tree::word("orient")?, tree::bare(&orient.to_string()));
    }
    Ok(())
}

/// Sets the side of an input or output, whose default is left out.
pub fn set_side(port: &mut Node, side: Side, default: Side) -> Outcome {
    if side == default {
        port.remove_prop("side");
        return Ok(());
    }
    tree::set_property(port, INPUT, "side", tree::bare(&side.to_string()))
}

/// Returns the place for the port `name` among the present ones, in the order
/// `names` of an interface.
fn slot(block: &Node, kind: &str, names: Option<&[&str]>, name: &str) -> Slot {
    let rank = |name: &str| names.and_then(|names| names.iter().position(|n| *n == name));
    let Some(own) = rank(name) else {
        return Slot::Last;
    };
    let present = block.children().iter().filter(|n| tree::kind(n) == kind);
    let mut present = present.map(|node| tree::label(node).and_then(|label| rank(&label)));
    let later = present.position(|other| other.is_some_and(|other| other > own));
    later.map_or(Slot::Last, Slot::Index)
}

fn unknown(kind: &str, name: &str, interface: &Interface<'_>) -> Error {
    Error::edit(format!("Unknown {kind} {name} of {}", interface.shown))
}

fn expect(names: &[&str], kind: &str, name: &str, interface: &Interface<'_>) -> Outcome {
    if names.contains(&name) {
        return Ok(());
    }
    Err(unknown(kind, name, interface))
}

fn expect_input(name: &str, interface: &Interface<'_>) -> Outcome {
    let is_in_list = interface
        .module
        .is_some_and(|own| own.input(name).is_some());
    if is_in_list {
        return Ok(());
    }
    expect(&interface.inputs, "input", name, interface)
}

/// Gives an `input` node its source.
fn set_source(node: &mut Node, input: &NewInput) -> Outcome {
    match input {
        NewInput::Wire { from, side, via } => {
            node.remove_prop("param");
            tree::set_property(node, INPUT, "from", tree::quoted(&from.to_string()))?;
            set_side(node, *side, Side::INPUT)?;
            tree::set_via(node, via)
        }
        NewInput::Param(param) => {
            node.remove_prop("from");
            node.remove_prop("side");
            tree::set_via(node, &[])?;
            tree::set_property(node, INPUT, "param", tree::bare(param))
        }
        NewInput::Open => {
            node.remove_prop("param");
            open(node)
        }
    }
}

/// Takes the wire from an `input` or `outport` node, with what belongs to it alone.
pub fn open(reader: &mut Node) -> Outcome {
    reader.remove_prop("from");
    reader.remove_prop("side");
    tree::set_via(reader, &[])?;
    reader.remove_empty_block();
    Ok(())
}

fn set_input(block: &mut Node, names: Option<&[&str]>, name: &Name, input: &NewInput) -> Outcome {
    if let Some(node) = tree::find(block.children_mut(), "input", name) {
        return set_source(node, input);
    }
    let mut node = tree::named("input", name)?;
    set_source(&mut node, input)?;
    let slot = slot(block, "input", names, name);
    tree::insert(block.children_mut(), tree::ITEM, node, slot)
}

fn set_argument(
    block: &mut Node,
    names: Option<&[&str]>,
    name: &Name,
    value: &ArgumentValue,
) -> Outcome {
    let children = block.children_mut();
    if tree::child(children, "arg").is_none() {
        tree::insert(children, tree::ITEM, tree::node("arg")?, Slot::Last)?;
    }
    let value = tree::argument_value(value)?;
    let Some(node) = tree::child(children, "arg") else {
        return Ok(());
    };
    tree::set_property(node, names.unwrap_or_default(), name, value)
}

/// Refuses a name whose value a block cannot show.
fn expect_showable(name: &str, interface: &Interface<'_>) -> Outcome {
    // Of the names that a block has, a schedule alone has no value to show.
    if interface.arguments.contains(&name) && !interface.showable.contains(&name) {
        return Err(Error::edit(format!("Cannot show schedule {name}")));
    }
    expect(&interface.showable, "argument", name, interface)
}

/// Sorts names by the order `names` of an interface. Other ones keep their order and
/// come last.
pub fn sort_shown(shown: &mut [String], names: &[impl AsRef<str>]) {
    shown.sort_by_key(|name| {
        let rank = names.iter().position(|other| other.as_ref() == name);
        rank.unwrap_or(names.len())
    });
}

fn set_binding(block: &mut Node, names: Option<&[&str]>, name: &Name, from: &Name) -> Outcome {
    if let Some(node) = tree::find(block.children_mut(), "param", name) {
        node.set_prop(tree::word("from")?, tree::bare(from));
        return Ok(());
    }
    let mut node = tree::named("param", name)?;
    node.set_prop(tree::word("from")?, tree::bare(from));
    let slot = slot(block, "param", names, name);
    tree::insert(block.children_mut(), tree::ITEM, node, slot)
}

impl Draft<'_> {
    pub(super) fn block<'g>(&self, graph: &'g Graph, name: &str) -> Outcome<&'g Block> {
        let block = graph.blocks.get(name);
        block.ok_or_else(|| Error::edit(format!("Unknown block {name}")))
    }

    /// Changes the node of a block.
    pub(super) fn edit_block(
        &mut self,
        graph: &str,
        name: &Name,
        change: impl FnOnce(&mut Node) -> Outcome,
    ) -> Outcome {
        let path = self.graph_path(graph)?;
        self.edit_block_at(&path, name, change)
    }

    fn edit_block_at(
        &mut self,
        path: &ProjectPath,
        name: &Name,
        change: impl FnOnce(&mut Node) -> Outcome,
    ) -> Outcome {
        let base = self.base;
        let module = match &self.block(self.graph(path)?, name)?.kind {
            BlockKind::Module(module) => base.catalog().modules.get(&module.value),
            BlockKind::Graph { .. } => None,
        };
        self.edit(path, |document| {
            match tree::find(document.nodes_mut(), "block", name) {
                Some(node) => {
                    change(node)?;
                    if module.is_some_and(|module| has_symbol(base.catalog(), node, module)) {
                        tree::set_size(node, None)?;
                    }
                    node.remove_empty_block();
                    Ok(())
                }
                None => Ok(()),
            }
        })
    }

    /// Sets the size of a block, which a symbol fixes.
    pub(super) fn resize_block(&mut self, graph: &str, name: &Name, size: Option<Size>) -> Outcome {
        let path = self.graph_path(graph)?;
        let block = self.block(self.graph(&path)?, name)?;
        let symbol = self.base.catalog().symbol_of(block);
        if symbol.is_some() && size.is_some() {
            let headline = format!("Cannot resize block {name}, size fixed by symbol");
            return Err(Error::edit(headline));
        }
        self.edit_block_at(&path, name, |node| tree::set_size(node, size))
    }

    pub(super) fn add_block(&mut self, new: &NewBlock) -> Outcome {
        let path = self.graph_path(&new.graph)?;
        let graph = self.graph(&path)?;
        if graph.blocks.get(&new.name).is_some() {
            return Err(Error::edit(format!("Duplicate block {}", new.name)));
        }
        expect_no_label(graph, &new.name)?;
        let mut node = tree::named("block", &new.name)?;
        match &new.kind {
            NewBlockKind::Module(module) => {
                node.set_prop(tree::word("module")?, tree::bare(module));
            }
            NewBlockKind::Graph { reference, .. } => {
                let reference = tree::quoted(&reference.to_string());
                node.set_prop(tree::word("graph")?, reference);
            }
        }
        tree::set_at(&mut node, new.at)?;
        orient(&mut node, new.orient)?;
        tree::set_size(&mut node, new.size)?;
        if new.doc.is_some() {
            tree::set_doc(node.children_mut(), tree::ITEM, new.doc.as_deref())?;
        }

        let block = Block {
            position: new.at,
            orientation: new.orient,
            size: new.size.map(Into::into),
            ..bare(&new.name, &new.kind)
        };
        self.check_kind(&block)?;
        // A command after this one can add an input that the block shows.
        let inputs = new.inputs.keys().chain(&new.shown);
        let inputs: Vec<&str> = inputs.map(|name| name.as_str()).collect();
        let interface = self.interface_with(&block, &inputs);
        let interface = interface.as_ref();
        for name in new.arguments.keys() {
            interface.map_or(Ok(()), |i| expect(&i.arguments, "argument", name, i))?;
        }
        for name in new.inputs.keys() {
            interface.map_or(Ok(()), |i| expect_input(name, i))?;
        }
        for name in new.outputs.keys() {
            interface.map_or(Ok(()), |i| expect(&i.outputs, "output", name, i))?;
        }
        let names = interface.map(|i| i.arguments.as_slice());
        for (name, value) in &new.arguments {
            set_argument(&mut node, names, name, value)?;
        }
        for name in &new.shown {
            interface.map_or(Ok(()), |i| expect_showable(name, i))?;
        }
        let mut shown: Vec<String> = new.shown.iter().map(ToString::to_string).collect();
        sort_shown(
            &mut shown,
            interface.map_or(&[][..], |i| i.showable.as_slice()),
        );
        tree::set_shown(&mut node, &shown)?;
        let empty = BTreeMap::new();
        let bindings = match &new.kind {
            NewBlockKind::Module(_) => &empty,
            NewBlockKind::Graph { params, .. } => params,
        };
        for (name, binding) in bindings {
            interface.map_or(Ok(()), |i| expect(&i.params, "param", name, i))?;
            let names = interface.map(|i| i.params.as_slice());
            set_binding(&mut node, names, name, &binding.from)?;
        }
        for (name, input) in &new.inputs {
            let names = interface.map(|i| i.inputs.as_slice());
            set_input(&mut node, names, name, input)?;
        }
        for (name, output) in &new.outputs {
            let mut port = tree::named("output", name)?;
            set_side(&mut port, output.side, Side::OUTPUT)?;
            if output.side != Side::OUTPUT {
                let names = interface.map(|i| i.outputs.as_slice());
                let slot = slot(&node, "output", names, name);
                tree::insert(node.children_mut(), tree::ITEM, port, slot)?;
            }
        }

        if self.base.catalog().symbol_of(&block).is_some() {
            tree::set_size(&mut node, None)?;
        }
        for binding in bindings.values() {
            self.expect(path.clone(), Pending::Param(binding.from.clone()));
        }
        for reference in new.inputs.values().filter_map(pending) {
            self.expect(path.clone(), reference);
        }
        self.edit(&path, |document| {
            tree::insert(document.nodes_mut(), tree::GRAPH, node, Slot::Sorted)
        })
    }

    /// Refuses a block of a module or a graph that does not exist.
    fn check_kind(&self, block: &Block) -> Outcome {
        match (&block.kind, self.target(block)) {
            (BlockKind::Module(module), None) => {
                let headline = format!("Unknown module {}", module.value);
                Err(Error::edit(headline))
            }
            (BlockKind::Graph { reference, .. }, None) => {
                let headline = format!("Unknown graph {}", reference.value);
                Err(Error::edit(headline))
            }
            _ => Ok(()),
        }
    }

    pub(super) fn remove_block(&mut self, graph: &str, name: &Name) -> Outcome {
        let path = self.graph_path(graph)?;
        let content = self.graph(&path)?;
        self.block(content, name)?;
        let is_read = |from: &WireReference| match from {
            WireReference::Output { block, .. } => block == name,
            WireReference::Inport(_) => false,
        };
        let outports = content.outports.iter();
        let mut wired = outports.filter_map(|port| Some((port, &port.from.as_ref()?.value)));
        if let Some((port, from)) = wired.find(|(_, from)| is_read(content.direct(from))) {
            let label = content.label_of(from);
            let label = label.map(|label| format!(" through label {}", label.name.value));
            let label = label.unwrap_or_default();
            let port = &port.name.value;
            let headline = format!("Cannot remove block {name}, read by outport {port}{label}");
            return Err(Error::edit(headline));
        }
        self.remove_values(&path, Symbol::Block, name)?;
        if self.is_top(&path) {
            self.leave_stage(name)?;
        }
        self.edit(&path, |document| {
            let nodes = document.nodes_mut();
            nodes.retain(|node| {
                tree::kind(node) != "block" || tree::label(node).as_deref() != Some(name)
            });
            disconnect_readers(nodes, &is_read);
            // A label stays with its readers, and gets its new source from the user.
            for node in nodes.iter_mut().filter(|node| tree::kind(node) == "label") {
                let from = tree::text(node, "from").and_then(|from| wire_reference(&from));
                if from.is_some_and(|from| is_read(&from)) {
                    node.remove_prop("from");
                    tree::set_via(node, &[])?;
                }
            }
            Ok(())
        })
    }

    /// Takes a block out of the `include` nodes. A stage that has no other
    /// block goes with it, since a later stage needs one.
    fn leave_stage(&mut self, name: &Name) -> Outcome {
        let mut stages = self.project().output.stages.iter();
        let is_included = stages.any(|stage| {
            let mut blocks = stage.include.iter().flat_map(|include| &include.blocks);
            blocks.any(|block| block.value == *name)
        });
        if !is_included {
            return Ok(());
        }
        let project = self.project.clone();
        self.edit(&project, |document| {
            let Some(output) = tree::child(document.nodes_mut(), "output") else {
                return Ok(());
            };
            output.children_mut().retain_mut(|stage| {
                let Some(include) = tree::child(stage.children_mut(), "include") else {
                    return true;
                };
                while let Some(at) = include_position(include, name) {
                    include.remove_arg(at);
                }
                include.args().next().is_some()
            });
            Ok(())
        })
    }

    pub(super) fn connect(
        &mut self,
        graph: &str,
        block: &Name,
        input: &Name,
        from: &WireReference,
        side: Option<Side>,
        via: &[Point],
    ) -> Outcome {
        let path = self.graph_path(graph)?;
        let present = self.block(self.graph(&path)?, block)?.inputs.get(input);
        let present = present.map(|input| &input.source);
        let side = side.or(match present {
            Some(nf_core::model::Source::Wire { side, .. }) => Some(*side),
            _ => None,
        });
        let wire = NewInput::Wire {
            from: from.clone(),
            side: side.unwrap_or(Side::INPUT),
            via: via.to_vec(),
        };
        self.set_input(&path, block, input, &wire)
    }

    pub(super) fn bind_input(
        &mut self,
        graph: &str,
        block: &Name,
        input: &Name,
        param: &Name,
    ) -> Outcome {
        let path = self.graph_path(graph)?;
        self.set_input(&path, block, input, &NewInput::Param(param.clone()))
    }

    pub(super) fn open_input(&mut self, graph: &str, block: &Name, input: &Name) -> Outcome {
        let path = self.graph_path(graph)?;
        self.set_input(&path, block, input, &NewInput::Open)
    }

    fn set_input(
        &mut self,
        path: &ProjectPath,
        block: &Name,
        name: &Name,
        input: &NewInput,
    ) -> Outcome {
        let interface = self.interface(self.block(self.graph(path)?, block)?);
        if let Some(interface) = &interface {
            expect_input(name, interface)?;
        }
        let names = owned(interface.map(|interface| interface.inputs));
        if let Some(reference) = pending(input) {
            self.expect(path.clone(), reference);
        }
        self.edit_block_at(path, block, |node| {
            set_input(node, borrowed(&names).as_deref(), name, input)
        })
    }

    pub(super) fn disconnect(&mut self, graph: &str, block: &Name, input: &Name) -> Outcome {
        let path = self.graph_path(graph)?;
        let inputs = &self.block(self.graph(&path)?, block)?.inputs;
        if inputs.get(input).is_none() {
            return Err(unconnected(block, input));
        }
        self.edit_block_at(&path, block, |node| {
            remove_child(node, "input", input);
            Ok(())
        })
    }

    /// Changes the layout of a wire at the input that it feeds.
    pub(super) fn edit_wire(
        &mut self,
        graph: &str,
        block: &Name,
        input: &Name,
        what: &str,
        change: impl FnOnce(&mut Node) -> Outcome,
    ) -> Outcome {
        let path = self.graph_path(graph)?;
        let inputs = &self.block(self.graph(&path)?, block)?.inputs;
        match inputs.get(input).map(|input| &input.source) {
            None | Some(nf_core::model::Source::Open) => return Err(unconnected(block, input)),
            Some(nf_core::model::Source::Param(_)) => {
                let headline = format!("Unexpected {what} on input {input}, reads param");
                return Err(Error::edit(headline));
            }
            Some(nf_core::model::Source::Wire { .. }) => {}
        }
        self.edit_block_at(&path, block, |node| {
            match tree::find(node.children_mut(), "input", input) {
                Some(node) => change(node),
                None => Ok(()),
            }
        })
    }

    pub(super) fn set_output_side(
        &mut self,
        graph: &str,
        block: &Name,
        output: &Name,
        side: Side,
    ) -> Outcome {
        let path = self.graph_path(graph)?;
        let interface = self.interface(self.block(self.graph(&path)?, block)?);
        if let Some(interface) = &interface {
            expect(&interface.outputs, "output", output, interface)?;
        }
        let names = owned(interface.map(|interface| interface.outputs));
        self.edit_block_at(&path, block, |node| {
            if let Some(port) = tree::find(node.children_mut(), "output", output) {
                return set_side(port, side, Side::OUTPUT);
            }
            if side == Side::OUTPUT {
                return Ok(());
            }
            let mut port = tree::named("output", output)?;
            set_side(&mut port, side, Side::OUTPUT)?;
            let slot = slot(node, "output", borrowed(&names).as_deref(), output);
            tree::insert(node.children_mut(), tree::ITEM, port, slot)
        })
    }

    pub(super) fn set_arg(
        &mut self,
        graph: &str,
        block: &Name,
        arg: &Name,
        value: &ArgumentValue,
    ) -> Outcome {
        let path = self.graph_path(graph)?;
        let interface = self.interface(self.block(self.graph(&path)?, block)?);
        if let Some(interface) = &interface {
            expect(&interface.arguments, "argument", arg, interface)?;
        }
        let names = owned(interface.map(|interface| interface.arguments));
        self.edit_block_at(&path, block, |node| {
            set_argument(node, borrowed(&names).as_deref(), arg, value)
        })
    }

    pub(super) fn clear_arg(&mut self, graph: &str, block: &Name, arg: &Name) -> Outcome {
        let path = self.graph_path(graph)?;
        let arguments = &self.block(self.graph(&path)?, block)?.arguments;
        if arguments.get(arg).is_none() {
            let headline = format!("Unknown argument {arg} in block {block}");
            return Err(Error::edit(headline));
        }
        self.edit_block_at(&path, block, |node| {
            let children = node.children_mut();
            if let Some(node) = tree::child(children, "arg") {
                node.remove_prop(arg);
            }
            children.retain(|node| tree::kind(node) != "arg" || node.props().next().is_some());
            Ok(())
        })
    }

    /// Marks a name whose value the block shows, or removes the mark. A mark can go
    /// from every name, also from one that the block does not have.
    pub(super) fn set_shown(
        &mut self,
        graph: &str,
        block: &Name,
        name: &Name,
        is_shown: bool,
    ) -> Outcome {
        let path = self.graph_path(graph)?;
        let interface = self.interface(self.block(self.graph(&path)?, block)?);
        let check = interface
            .as_ref()
            .map_or(Ok(()), |i| expect_showable(name, i));
        let names = owned(interface.map(|interface| interface.showable));
        self.edit_block_at(&path, block, |node| {
            let mut shown = tree::shown(node);
            let present = shown.iter().position(|own| *own == **name);
            match (present, is_shown) {
                (Some(_), true) => return Ok(()),
                (Some(at), false) => drop(shown.remove(at)),
                (None, true) => {
                    check?;
                    shown.push(name.to_string());
                }
                (None, false) => return check,
            }
            sort_shown(&mut shown, names.as_deref().unwrap_or_default());
            tree::set_shown(node, &shown)
        })
    }

    pub(super) fn bind_param(
        &mut self,
        graph: &str,
        block: &Name,
        param: &Name,
        from: &Name,
    ) -> Outcome {
        let path = self.graph_path(graph)?;
        let content = self.block(self.graph(&path)?, block)?;
        if matches!(content.kind, BlockKind::Module(_)) {
            return Err(Error::edit(format!("Unexpected param on block {block}")));
        }
        let interface = self.interface(content);
        if let Some(interface) = &interface {
            expect(&interface.params, "param", param, interface)?;
        }
        let names = owned(interface.map(|interface| interface.params));
        self.expect(path.clone(), Pending::Param(from.clone()));
        self.edit_block_at(&path, block, |node| {
            set_binding(node, borrowed(&names).as_deref(), param, from)
        })
    }

    pub(super) fn unbind_param(&mut self, graph: &str, block: &Name, param: &Name) -> Outcome {
        let path = self.graph_path(graph)?;
        let is_bound = match &self.block(self.graph(&path)?, block)?.kind {
            BlockKind::Module(_) => false,
            BlockKind::Graph { bindings, .. } => bindings.get(param).is_some(),
        };
        if !is_bound {
            let headline = format!("Unbound param {param} in block {block}");
            return Err(Error::edit(headline));
        }
        self.edit_block_at(&path, block, |node| {
            remove_child(node, "param", param);
            Ok(())
        })
    }
}

/// Tells whether a block has a symbol with the inputs that its node has now, which the
/// model of the graph does not know yet.
fn has_symbol(catalog: &Export, block: &Node, module: &Module) -> bool {
    let inputs = block.children().iter();
    let inputs =
        inputs.filter(|node| tree::kind(node) == "input" && tree::text(node, "param").is_some());
    let names: Vec<String> = inputs.filter_map(tree::label).collect();
    let operands = module.operands(names.iter().map(String::as_str));
    let reads_param =
        |own: &Operand<'_>| own.is_input() && names.iter().any(|name| name == own.name);
    let links = ParamLinks::of_count(operands.filter(reads_param).count());
    catalog.symbol(&module.name, links).is_some()
}

/// Copies the names of an interface, to change the draft while they are used.
fn owned(names: Option<Vec<&str>>) -> Option<Vec<String>> {
    let names = names?.into_iter();
    Some(names.map(str::to_owned).collect())
}

fn borrowed(names: &Option<Vec<String>>) -> Option<Vec<&str>> {
    let names = names.as_ref()?.iter();
    Some(names.map(String::as_str).collect())
}

fn pending(input: &NewInput) -> Option<Pending> {
    match input {
        NewInput::Wire { from, .. } => Some(Pending::Source(from.clone())),
        NewInput::Param(param) => Some(Pending::Param(param.clone())),
        NewInput::Open => None,
    }
}

fn unconnected(block: &Name, input: &Name) -> Error {
    Error::edit(format!("Unconnected input {input} of block {block}"))
}

fn remove_child(block: &mut Node, kind: &str, name: &str) {
    let children = block.children_mut();
    children.retain(|node| tree::kind(node) != kind || tree::label(node).as_deref() != Some(name));
}

/// Returns the index of a block in an `include` node.
pub fn include_position(include: &Node, name: &str) -> Option<usize> {
    let mut blocks = include.args();
    blocks.position(|block| block.value.as_text().is_some_and(|text| text == name))
}
