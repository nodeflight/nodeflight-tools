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

//! Params, schedules, ports and notes of a graph.

use nf_core::catalog::DisplayUnit;
use nf_core::model::{
    Literal, Name, ParamKind, Point, ProjectPath, QuantityText, Real, WireReference,
};
use nf_kdl::{Node, Value};

use super::label::open_readers;
use super::names::{Item, Symbol};
use super::tree::{self, Slot};
use super::{Draft, Outcome, block};
use crate::command::{Constant, NewParam, ParamType, Setting};
use crate::error::Error;

/// Properties of a `param` node in canonical order.
const PARAM: &[&str] = &["type", "quantity", "unit", "default", "min", "max"];

pub fn set_priority(schedule: &mut Node, priority: Option<u8>) -> Outcome {
    if let Some(priority) = priority {
        let priority = tree::number(&Literal::from(i32::from(priority)))?;
        schedule.set_prop(tree::word("priority")?, priority);
    }
    Ok(())
}

pub fn set_quantity(item: &mut Node, quantity: &Setting<QuantityText>) -> Outcome {
    match quantity {
        Setting::Keep => Ok(()),
        Setting::Clear => {
            item.remove_prop("quantity");
            Ok(())
        }
        Setting::Set(text) => tree::set_property(item, PARAM, "quantity", tree::quoted(text)),
    }
}

/// Changes a note.
pub fn change_note(note: &mut Node, text: Option<&str>, at: Option<Point>) -> Outcome {
    if let Some(text) = text {
        note.set_arg(0, tree::quoted(text));
    }
    at.map_or(Ok(()), |at| tree::set_at(note, at))
}

/// New values of a param.
pub struct ParamChange<'a> {
    pub kind: Option<ParamType>,
    pub quantity: &'a Setting<QuantityText>,
    pub unit: &'a Setting<DisplayUnit>,
    pub default: Option<&'a Constant>,
    /// `min` and `max`.
    pub limits: [&'a Setting<Literal>; 2],
}

impl ParamChange<'_> {
    pub fn apply(&self, node: &mut Node) -> Outcome {
        if let Some(kind) = self.kind {
            tree::set_property(node, PARAM, "type", tree::bare(&kind.to_string()))?;
        }
        set_quantity(node, self.quantity)?;
        match self.unit {
            Setting::Keep => {}
            Setting::Clear => drop(node.remove_prop("unit")),
            Setting::Set(unit) => {
                tree::set_property(node, PARAM, "unit", tree::quoted(&unit.to_string()))?;
            }
        }
        if let Some(default) = self.default {
            tree::set_property(node, PARAM, "default", tree::constant(default)?)?;
        }
        for (key, limit) in ["min", "max"].into_iter().zip(self.limits) {
            match limit {
                Setting::Keep => {}
                Setting::Clear => drop(node.remove_prop(key)),
                Setting::Set(value) => {
                    tree::set_property(node, PARAM, key, tree::number(value)?)?;
                }
            }
        }
        Ok(())
    }
}

/// Sets the properties of a param.
pub fn set_kind(node: &mut Node, kind: &ParamKind) -> Outcome {
    let real = |value: &Real| tree::number(value.literal());
    let integer = |value: i32| tree::number(&Literal::from(value));
    let (word, quantity, default, limits): (_, _, Value, Option<[Value; 2]>) = match kind {
        ParamKind::Float(param) => {
            let limits = param.limits.as_ref();
            let limits = limits.map(|l| Ok::<_, Error>([real(&l.min.value)?, real(&l.max.value)?]));
            let default = real(&param.default.value)?;
            (
                "float",
                Some(param.quantity.text()),
                default,
                limits.transpose()?,
            )
        }
        ParamKind::Int(param) => {
            let limits = param.limits.as_ref();
            let limits =
                limits.map(|l| Ok::<_, Error>([integer(l.min.value)?, integer(l.max.value)?]));
            let default = integer(param.default.value)?;
            ("int", Some(&param.quantity), default, limits.transpose()?)
        }
        ParamKind::Bool { default } => ("bool", None, Value::Bool(default.value), None),
    };
    node.set_prop(tree::word("type")?, tree::bare(word));
    if let Some(quantity) = quantity {
        node.set_prop(tree::word("quantity")?, tree::quoted(&quantity.value));
    }
    if let Some(unit) = kind.unit() {
        node.set_prop(tree::word("unit")?, tree::quoted(&unit.to_string()));
    }
    node.set_prop(tree::word("default")?, default);
    for (key, value) in ["min", "max"].into_iter().zip(limits.into_iter().flatten()) {
        node.set_prop(tree::word(key)?, value);
    }
    Ok(())
}

impl Draft<'_> {
    pub(super) fn add_param(&mut self, param: &NewParam) -> Outcome {
        let doc = param.doc.as_deref();
        self.add_item(
            &param.graph,
            Symbol::Param,
            &param.name,
            doc,
            param.index,
            |node| set_kind(node, &param.kind),
        )
    }

    /// Adds an item of the interface, with the nodes and properties that
    /// `fill` sets.
    pub(super) fn add_item(
        &mut self,
        graph: &str,
        symbol: Symbol,
        name: &Name,
        doc: Option<&str>,
        index: Option<usize>,
        fill: impl FnOnce(&mut Node) -> Outcome,
    ) -> Outcome {
        let path = self.graph_path(graph)?;
        let word = symbol.word();
        let item = Item {
            symbol,
            scope: &path,
            name,
        };
        if self.is_defined(&item) {
            return Err(Error::edit(format!("Duplicate {word} {name}")));
        }
        let mut node = tree::named(word, name)?;
        fill(&mut node)?;
        if doc.is_some() {
            tree::set_doc(node.children_mut(), tree::ITEM, doc)?;
        }
        let slot = index.map_or(Slot::Last, Slot::Index);
        self.edit(&path, |document| {
            tree::insert(document.nodes_mut(), tree::GRAPH, node, slot)
        })
    }

    pub(super) fn change_item(
        &mut self,
        graph: &str,
        symbol: Symbol,
        name: &Name,
        doc: &Setting<String>,
        index: Option<usize>,
        change: impl FnOnce(&mut Node) -> Outcome,
    ) -> Outcome {
        let path = self.graph_path(graph)?;
        let item = Item {
            symbol,
            scope: &path,
            name,
        };
        self.expect_defined(&item)?;
        let word = symbol.word();
        self.edit(&path, |document| {
            let nodes = document.nodes_mut();
            if let Some(node) = tree::find(nodes, word, name) {
                change(node)?;
                match doc {
                    Setting::Keep => {}
                    Setting::Clear => tree::set_doc(node.children_mut(), tree::ITEM, None)?,
                    Setting::Set(text) => {
                        tree::set_doc(node.children_mut(), tree::ITEM, Some(text))?;
                    }
                }
                node.remove_empty_block();
            }
            match index {
                Some(index) => tree::reorder(nodes, tree::GRAPH, word, name, index),
                None => Ok(()),
            }
        })
    }

    /// Removes an item that nothing needs. The values of a param, the side of an
    /// outport and the shown names go with it. What reads an inport in its graph stays
    /// without a source.
    pub(super) fn remove_item(&mut self, graph: &str, symbol: Symbol, name: &Name) -> Outcome {
        let path = self.graph_path(graph)?;
        let item = Item {
            symbol,
            scope: &path,
            name,
        };
        self.expect_unused(item)?;
        self.remove_values(&path, symbol, name)?;
        if symbol == Symbol::Outport {
            self.remove_sides(&path, name)?;
        }
        self.edit(&path, |document| {
            let nodes = document.nodes_mut();
            if let Some(at) = tree::position(nodes, symbol.word(), name) {
                nodes.remove(at);
            }
            if symbol == Symbol::Inport {
                let is_read = |from: &WireReference| matches!(from, WireReference::Inport(port) if port == name);
                open_readers(nodes, &is_read)?;
            }
            Ok(())
        })?;
        self.follow_shown(&item, None)
    }

    pub(super) fn expect_unused(&self, item: Item<'_>) -> Outcome {
        self.expect_defined(&item)?;
        let Some((path, by)) = self.reference(item)? else {
            return Ok(());
        };
        let (word, name) = (item.symbol.word(), item.name);
        let headline = if path == *item.scope {
            format!("Cannot remove {word} {name}, used by {by}")
        } else {
            format!("Cannot remove {word} {name}, used by {by} in {path}")
        };
        Err(Error::edit(headline))
    }

    /// Removes the `output` nodes of the instances of a graph that place an
    /// outport.
    fn remove_sides(&mut self, scope: &ProjectPath, outport: &Name) -> Outcome {
        for path in self.graph_paths() {
            let blocks = self.graph(&path)?.blocks.iter();
            let instances = blocks.filter(|block| {
                self.instance_of(block) == Some(scope) && block.moved_outputs.get(outport).is_some()
            });
            let instances: Vec<Name> = instances.map(|block| block.name.value.clone()).collect();
            if instances.is_empty() {
                continue;
            }
            self.edit(&path, |document| {
                for name in &instances {
                    let block = tree::find(document.nodes_mut(), "block", name);
                    let Some(children) = block.map(Node::children_mut) else {
                        continue;
                    };
                    if let Some(at) = tree::position(children, "output", outport) {
                        children.remove(at);
                    }
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    /// Updates the names that the instances of a graph show, after the graph has the
    /// item under the name `to`, or no longer. An instance that does not show the item
    /// keeps its node, so that its file needs no access.
    pub(super) fn follow_shown(&mut self, item: &Item<'_>, to: Option<&Name>) -> Outcome {
        let Item {
            symbol,
            scope,
            name,
        } = *item;
        if !matches!(symbol, Symbol::Param | Symbol::Inport) {
            return Ok(());
        }
        let graph = self.graph(scope)?;
        let showable: Vec<String> = graph.showable().map(str::to_owned).collect();
        // A param hides an inport of its name.
        let is_covered = |name: &str| symbol == Symbol::Inport && graph.params.get(name).is_some();
        let is_kept = match to {
            Some(_) => is_covered(name),
            None => showable.iter().any(|other| other == name),
        };
        if is_kept {
            return Ok(());
        }
        let to = to.filter(|to| !is_covered(to));
        for path in self.graph_paths() {
            let blocks = self.graph(&path)?.blocks.iter();
            let instances = blocks.filter(|block| {
                let mut shown = block.shown.iter();
                self.instance_of(block) == Some(scope) && shown.any(|own| *own.value == *name)
            });
            let instances: Vec<Name> = instances.map(|block| block.name.value.clone()).collect();
            if instances.is_empty() {
                continue;
            }
            self.edit(&path, |document| {
                for block in &instances {
                    let Some(node) = tree::find(document.nodes_mut(), "block", block) else {
                        continue;
                    };
                    let mut shown = tree::shown(node);
                    shown.retain(|own| *own != *name);
                    if let Some(to) = to {
                        if !shown.iter().any(|own| *own == **to) {
                            shown.push(to.to_string());
                        }
                        block::sort_shown(&mut shown, &showable);
                    }
                    tree::set_shown(node, &shown)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    pub(super) fn add_note(
        &mut self,
        graph: &str,
        text: &str,
        at: Point,
        index: Option<usize>,
    ) -> Outcome {
        let path = self.graph_path(graph)?;
        let mut node = tree::node("note")?;
        node.push_arg(tree::quoted(text));
        tree::set_at(&mut node, at)?;
        let slot = index.map_or(Slot::Last, Slot::Index);
        self.edit(&path, |document| {
            tree::insert(document.nodes_mut(), tree::GRAPH, node, slot)
        })
    }

    /// Changes the note `index`, which has the text `expected`: the index alone
    /// can name another note than the client has seen. `change` gets the nodes
    /// of the graph and the place of the note among them.
    pub(super) fn edit_note(
        &mut self,
        graph: &str,
        index: usize,
        expected: &str,
        change: impl FnOnce(&mut Vec<Node>, usize) -> Outcome,
    ) -> Outcome {
        let path = self.graph_path(graph)?;
        let Some(note) = self.graph(&path)?.notes.get(index) else {
            return Err(Error::edit(format!("Unknown note {index}")));
        };
        if note.text != expected {
            return Err(Error::edit(format!("Unexpected text of note {index}")));
        }
        self.edit(&path, |document| {
            let nodes = document.nodes_mut();
            let notes = nodes.iter().enumerate();
            let mut notes = notes.filter(|(_, node)| tree::kind(node) == "note");
            match notes.nth(index) {
                Some((place, _)) => change(nodes, place),
                None => Err(Error::edit(format!("Unknown note {index}"))),
            }
        })
    }
}
