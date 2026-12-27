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

//! Computed values of a project in the drawing of one of its graphs.

use std::collections::{BTreeMap, BTreeSet};

use nf_core::compile::{Computed, Transfer};

use crate::diagram::{NodeId, WireId};

/// What the compiler computes for the items of one graph. The default is a
/// graph without computed values.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Annotations {
    /// Marks of the wires, by the block and the input that they feed.
    marks: BTreeMap<(String, String), BTreeSet<Mark>>,
    /// Rates in Hz by schedule of the graph.
    rates: BTreeMap<String, String>,
    /// Quantities by the block and the input that they reach.
    quantities: BTreeMap<(String, String), String>,
}

/// Mark of a wire.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mark {
    pub kind: MarkKind,
    /// Description of the transfer, with the instance that it belongs to.
    pub text: String,
}

/// Symbol of a [`Mark`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MarkKind {
    /// The input takes the delay of a feedback.
    Delay,
    /// The input reads an output of another schedule.
    Rate,
}

impl Annotations {
    /// Returns the values of the top graph.
    pub fn of_top(computed: &Computed) -> Self {
        let rates = computed.rates.iter();
        let rates = rates.map(|(name, rate)| (name.to_string(), rate.clone()));
        Self {
            marks: marks(computed, |instance| instance.is_none()),
            rates: rates.collect(),
            quantities: quantities(computed, |instance| instance.is_none()),
        }
    }

    /// Returns the values of the graph with the project path `path` below the
    /// top graph. A wire has the marks of all instances, and a quantity when no two
    /// instances differ in it. A schedule port has no rate, since the instances can
    /// differ.
    pub fn of_instances(computed: &Computed, path: &str) -> Self {
        let instances = computed.instances.get(path).into_iter().flatten();
        let names: BTreeSet<&str> = instances.map(|instance| instance.name.as_str()).collect();
        let is_drawn = |instance: Option<&str>| instance.is_some_and(|name| names.contains(name));
        Self {
            marks: marks(computed, is_drawn),
            rates: BTreeMap::new(),
            quantities: quantities(computed, is_drawn),
        }
    }

    /// Returns the marks of the wire to an input, sorted by kind.
    pub fn marks(&self, block: &str, input: &str) -> impl Iterator<Item = &Mark> {
        let key = (block.to_owned(), input.to_owned());
        self.marks.get(&key).into_iter().flatten()
    }

    /// Returns the marks of a wire, sorted by kind.
    pub fn marks_of(&self, wire: &WireId<'_>) -> impl Iterator<Item = &Mark> {
        let marks = match wire.block {
            NodeId::Block(block) => Some(self.marks(block, wire.port.name())),
            NodeId::Note(_) | NodeId::Inport(_) | NodeId::Outport(_) => None,
        };
        marks.into_iter().flatten()
    }

    /// Returns the quantity of a wire, as the graph format writes it.
    pub fn quantity_of(&self, wire: &WireId<'_>) -> Option<&str> {
        let NodeId::Block(block) = wire.block else {
            return None;
        };
        let key = (block.to_owned(), wire.port.name().to_owned());
        self.quantities.get(&key).map(String::as_str)
    }

    /// Returns the rate of a schedule in Hz, when it is known.
    pub fn rate(&self, schedule: &str) -> Option<&str> {
        self.rates.get(schedule).map(String::as_str)
    }
}

/// Collects the marks of the blocks in the instances that `is_drawn` accepts.
/// The top graph is `None`.
fn marks(
    computed: &Computed,
    is_drawn: impl Fn(Option<&str>) -> bool,
) -> BTreeMap<(String, String), BTreeSet<Mark>> {
    let mut marks: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
    for ((block, input), transfer) in &computed.transfers {
        let (instance, block) = split(block);
        if !is_drawn(instance) {
            continue;
        }
        let (kind, text) = match transfer {
            Transfer::Delay => (MarkKind::Delay, "value of the previous run".to_owned()),
            Transfer::Rate { producer, consumer } => {
                let schedule = |name: &str| match computed.rates.get(name) {
                    Some(rate) => format!("{name} at {rate} Hz"),
                    None => format!("{name} at unknown rate"),
                };
                let text = format!("from {} to {}", schedule(producer), schedule(consumer));
                (MarkKind::Rate, text)
            }
        };
        let text = match instance {
            Some(instance) => format!("{instance}: {text}"),
            None => text,
        };
        let key = (block.to_owned(), input.clone());
        marks.entry(key).or_default().insert(Mark { kind, text });
    }
    marks
}

/// Collects the quantities of the inputs in the instances that `is_drawn`
/// accepts, without those in which two instances differ.
fn quantities(
    computed: &Computed,
    is_drawn: impl Fn(Option<&str>) -> bool,
) -> BTreeMap<(String, String), String> {
    let mut found: BTreeMap<_, BTreeSet<String>> = BTreeMap::new();
    for ((block, input), quantity) in &computed.quantities {
        let (instance, block) = split(block);
        if is_drawn(instance) {
            let key = (block.to_owned(), input.clone());
            found.entry(key).or_default().insert(quantity.to_string());
        }
    }
    let common = found.into_iter().filter(|(_, texts)| texts.len() == 1);
    common
        .filter_map(|(key, mut texts)| Some((key, texts.pop_first()?)))
        .collect()
}

/// Splits the name of a block into its instance, `None` for the top graph, and
/// its name in the graph.
fn split(block: &str) -> (Option<&str>, &str) {
    match block.rsplit_once('/') {
        Some((instance, block)) => (Some(instance), block),
        None => (None, block),
    }
}
