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

use nf_core::compile::{Computed, InputName, Span, Transfer};

use crate::diagram::{NodeId, WireId};

/// What the compiler computes for the items of one graph. The default is a
/// graph without computed values.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Annotations {
    /// Marks of the wires, by the block and the input that they feed.
    marks: BTreeMap<(String, String), BTreeSet<Mark>>,
    /// Texts of the rates by schedule of the graph.
    rates: BTreeMap<String, String>,
    /// Quantities by the block and the input that they reach.
    quantities: BTreeMap<(String, String), BTreeSet<String>>,
    /// Quantities by the outport that they reach.
    outports: BTreeMap<String, BTreeSet<String>>,
    /// Ranges over all instances, by the block and the input that the values reach.
    ranges: BTreeMap<(String, String), Span>,
    /// Ranges over all instances, by the outport that the values reach.
    outport_ranges: BTreeMap<String, Span>,
}

/// Mark of a wire.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mark {
    pub kind: MarkKind,
    /// Description of the transfer, with the instance that it belongs to, or with
    /// the input inside of the instance that the wire enters.
    pub text: String,
}

/// Symbol of a [`Mark`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MarkKind {
    /// The input takes the delay of a feedback.
    Delay,
    /// The input reads an output of another schedule, or leads to an input inside of
    /// an instance that has a rate warning.
    Rate,
}

impl Annotations {
    /// Returns the values of the top graph.
    pub fn of_top(computed: &Computed) -> Self {
        let rates = computed.rates.iter();
        let rates = rates.map(|(name, rate)| (name.to_string(), format!("{rate} Hz")));
        Self {
            marks: marks(computed, |instance| instance.is_none()),
            rates: rates.collect(),
            quantities: quantities(computed, |instance| instance.is_none()),
            // The top graph has no outports.
            outports: BTreeMap::new(),
            ranges: ranges(computed, |instance| instance.is_none(), 1),
            outport_ranges: BTreeMap::new(),
        }
    }

    /// Returns the values of the graph with the project path `path` below the
    /// top graph. A wire has the marks and the quantities of all instances, and a
    /// schedule port has their rates.
    pub fn of_instances(computed: &Computed, path: &str) -> Self {
        let instances = computed.instances.get(path).into_iter().flatten();
        let names: BTreeSet<&str> = instances.map(|instance| instance.name.as_str()).collect();
        let is_drawn = |instance: Option<&str>| instance.is_some_and(|name| names.contains(name));
        let mut outports: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for ((instance, outport), quantity) in &computed.outport_quantities {
            if names.contains(instance.as_str()) {
                let found = outports.entry(outport.clone()).or_default();
                found.insert(quantity.to_string());
            }
        }
        let outport_ranges = computed.outport_ranges.iter();
        let outport_ranges = outport_ranges
            .filter(|((instance, _), _)| names.contains(instance.as_str()))
            .map(|((_, outport), range)| (outport.clone(), *range));
        Self {
            marks: marks(computed, is_drawn),
            rates: port_rates(computed, path),
            quantities: quantities(computed, is_drawn),
            outports,
            ranges: ranges(computed, is_drawn, names.len()),
            outport_ranges: united(outport_ranges, names.len()),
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
            NodeId::Note(_)
            | NodeId::Inport(_)
            | NodeId::Label(_)
            | NodeId::Tag { .. }
            | NodeId::Outport(_) => None,
        };
        marks.into_iter().flatten()
    }

    /// Returns the quantities that a wire has in the instances of the graph, as the
    /// graph format writes them. An instance whose quantity is not known has none here.
    pub fn quantities_of(&self, wire: &WireId<'_>) -> Option<&BTreeSet<String>> {
        match wire.block {
            NodeId::Block(block) => {
                let key = (block.to_owned(), wire.port.name().to_owned());
                self.quantities.get(&key)
            }
            NodeId::Outport(name) => self.outports.get(name),
            NodeId::Note(_) | NodeId::Inport(_) | NodeId::Label(_) | NodeId::Tag { .. } => None,
        }
    }

    /// Returns the range of the values of a wire over all instances of the graph; `None`
    /// when it is not known in one of them.
    pub fn range_of(&self, wire: &WireId<'_>) -> Option<Span> {
        match wire.block {
            NodeId::Block(block) => {
                let key = (block.to_owned(), wire.port.name().to_owned());
                self.ranges.get(&key).copied()
            }
            NodeId::Outport(name) => self.outport_ranges.get(name).copied(),
            NodeId::Note(_) | NodeId::Inport(_) | NodeId::Label(_) | NodeId::Tag { .. } => None,
        }
    }

    /// Returns the rate of a schedule with its unit, when it is known: for a schedule
    /// port, the different rates of the instances.
    pub fn rate(&self, schedule: &str) -> Option<&str> {
        self.rates.get(schedule).map(String::as_str)
    }
}

/// Returns the rates of the schedule ports of the graph `path`, as text. Each different
/// rate is there once, and instances of unknown rate count as one more. A port whose
/// rate no instance knows is not there.
fn port_rates(computed: &Computed, path: &str) -> BTreeMap<String, String> {
    /// Limit of the rates in a text, which keeps the legend narrow.
    const SHOWN: usize = 3;
    let mut ports: BTreeMap<&str, BTreeSet<Option<&str>>> = BTreeMap::new();
    for instance in computed.instances.get(path).into_iter().flatten() {
        for (port, schedule) in &instance.schedules {
            let rate = computed.rates.get(schedule).map(String::as_str);
            ports.entry(port.as_str()).or_default().insert(rate);
        }
    }
    let texts = ports.into_iter().filter_map(|(port, rates)| {
        let has_unknown = rates.contains(&None);
        let mut known: Vec<&str> = rates.into_iter().flatten().collect();
        if known.is_empty() {
            return None;
        }
        let number = |rate: &str| rate.parse::<f64>().unwrap_or(f64::INFINITY);
        known.sort_by(|a, b| number(a).total_cmp(&number(b)));
        let shown = known.iter().take(SHOWN);
        let mut parts: Vec<String> = shown.map(|rate| format!("{rate} Hz")).collect();
        if known.len() > SHOWN {
            parts.push("…".to_owned());
        }
        if has_unknown {
            parts.push("unknown rate".to_owned());
        }
        Some((port.to_owned(), parts.join(", ")))
    });
    texts.collect()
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
        let kind = match transfer {
            Transfer::Delay => MarkKind::Delay,
            Transfer::Rate { .. } => MarkKind::Rate,
        };
        let text = described(computed, transfer);
        let text = match instance {
            Some(instance) => format!("{instance}: {text}"),
            None => text,
        };
        let key = (block.to_owned(), input.clone());
        marks.entry(key).or_default().insert(Mark { kind, text });
    }
    for ((block, inport), readers) in &computed.lowered {
        let (instance, block) = split(block);
        if is_drawn(instance)
            && let Some(text) = lowered(computed, readers)
        {
            let key = (block.to_owned(), inport.clone());
            let kind = MarkKind::Rate;
            marks.entry(key).or_default().insert(Mark { kind, text });
        }
    }
    marks
}

/// Describes how a value reaches its input.
fn described(computed: &Computed, transfer: &Transfer) -> String {
    let schedule = |name: &str| match computed.rates.get(name) {
        Some(rate) => format!("{name} at {rate} Hz"),
        None => format!("{name} at unknown rate"),
    };
    match transfer {
        Transfer::Delay => "value of the previous run".to_owned(),
        Transfer::Rate { producer, consumer } => {
            format!("from {} to {}", schedule(producer), schedule(consumer))
        }
    }
}

/// Describes the first of the inputs that an input of an instance leads to, and
/// counts the others.
fn lowered(computed: &Computed, readers: &BTreeSet<InputName>) -> Option<String> {
    let first = readers.first()?;
    let transfer = described(computed, computed.transfers.get(first)?);
    let (block, input) = first;
    let others = match readers.len() - 1 {
        0 => String::new(),
        1 => ", and 1 more input".to_owned(),
        count => format!(", and {count} more inputs"),
    };
    Some(format!("{block}.{input}: {transfer}{others}"))
}

/// Collects the quantities of the inputs in the instances that `is_drawn` accepts.
fn quantities(
    computed: &Computed,
    is_drawn: impl Fn(Option<&str>) -> bool,
) -> BTreeMap<(String, String), BTreeSet<String>> {
    let mut found: BTreeMap<_, BTreeSet<String>> = BTreeMap::new();
    for ((block, input), quantity) in &computed.quantities {
        let (instance, block) = split(block);
        if is_drawn(instance) {
            let key = (block.to_owned(), input.clone());
            found.entry(key).or_default().insert(quantity.to_string());
        }
    }
    found
}

/// Collects the ranges of the inputs in the `count` instances that `is_drawn` accepts.
fn ranges(
    computed: &Computed,
    is_drawn: impl Fn(Option<&str>) -> bool,
    count: usize,
) -> BTreeMap<(String, String), Span> {
    let found = computed
        .ranges
        .iter()
        .filter_map(|((block, input), range)| {
            let (instance, block) = split(block);
            is_drawn(instance).then(|| ((block.to_owned(), input.clone()), *range))
        });
    united(found, count)
}

/// Unites the ranges of each key. One that not all of the `count` instances have is left out.
fn united<K: Ord>(found: impl Iterator<Item = (K, Span)>, count: usize) -> BTreeMap<K, Span> {
    let mut all: BTreeMap<K, (Span, usize)> = BTreeMap::new();
    for (key, range) in found {
        let (united, instances) = all.entry(key).or_insert((range, 0));
        *united = united.hull(range);
        *instances += 1;
    }
    let all = all.into_iter();
    all.filter(|(_, (_, instances))| *instances == count)
        .map(|(key, (range, _))| (key, range))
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
