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

//! Execution order: the blocks of each stage and schedule in the order in
//! which they run, so that an input reads the value of the same run wherever
//! possible.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::design::{BlockId, Design, Link, ScheduleId, Slot};
use super::loops;
use super::stages::Stages;
use crate::catalog::Direction;
use crate::model::{BlockOrder, HierarchicalName};

/// Blocks of a stage in the order of their lines.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Execution {
    /// Blocks that no schedule runs and that name no other block, sorted by name.
    pub(super) unscheduled: Vec<BlockId>,
    /// Schedules that run blocks, in the order of the lines.
    pub(super) groups: Vec<Group>,
    /// Blocks that name another block, sorted by name. The catalog has no such module
    /// that runs on a schedule, or whose blocks others name.
    pub(super) followers: Vec<BlockId>,
}

/// Blocks that one schedule runs, in execution order.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Group {
    pub(super) schedule: ScheduleId,
    pub(super) blocks: Vec<BlockId>,
}

impl Execution {
    /// Returns the blocks in the order of their lines.
    pub(super) fn blocks(&self) -> impl Iterator<Item = BlockId> {
        let groups = self.groups.iter().flat_map(|group| &group.blocks);
        let blocks = self.unscheduled.iter().chain(groups);
        blocks.chain(&self.followers).copied()
    }
}

/// Orders the blocks of a design. The result has one entry per stage. A wire
/// that has an error counts as none.
pub(super) fn order<'p, A: Slot<'p>>(
    design: &Design<'p, A>,
    stages: &Stages<'_>,
    order: &BlockOrder,
) -> Vec<Execution> {
    let drivers: Vec<Vec<BlockId>> = design.blocks.iter().map(drivers_of).collect();
    let distances = distances(&drivers);
    let ranks = match order {
        BlockOrder::Computed => None,
        BlockOrder::Kept(names) => Some(ranks(design, names)),
    };
    let mut members = vec![Vec::new(); stages.iter().count()];
    for (id, block) in design.blocks() {
        members[stages.of(&block.name).0].push(id);
    }
    let executions = members.iter();
    executions
        .map(|members| stage_order(design, members, &drivers, &distances, ranks.as_deref()))
        .collect()
}

/// Returns the place of each block in the list `names`; `usize::MAX` for one that
/// the list lacks.
fn ranks<'p, A: Slot<'p>>(design: &Design<'p, A>, names: &[HierarchicalName]) -> Vec<usize> {
    let places: BTreeMap<&str, usize> = names.iter().map(|name| name.as_str()).zip(0..).collect();
    let blocks = design.blocks.iter();
    blocks
        .map(|block| places.get(block.name.as_str()).copied())
        .map(|place| place.unwrap_or(usize::MAX))
        .collect()
}

/// Orders the blocks of one stage, which are sorted by name. With `ranks`, the
/// blocks of each schedule are in their order.
fn stage_order<'p, A: Slot<'p>>(
    design: &Design<'p, A>,
    blocks: &[BlockId],
    drivers: &[Vec<BlockId>],
    distances: &[usize],
    ranks: Option<&[usize]>,
) -> Execution {
    let (mut unscheduled, mut followers) = (Vec::new(), Vec::new());
    // The blocks of each group are sorted by name as well.
    let mut members: BTreeMap<ScheduleId, Vec<BlockId>> = BTreeMap::new();
    for id in blocks.iter().copied() {
        let block = design.block(id);
        match block.run_by() {
            Some(schedule) => members.entry(schedule).or_default().push(id),
            None if block.named().next().is_some() => followers.push(id),
            None => unscheduled.push(id),
        }
    }
    let mut groups = Vec::new();
    for schedule in schedule_order(design, blocks, &members, drivers) {
        if let Some(ranks) = ranks {
            let mut blocks = members.remove(&schedule).unwrap_or_default();
            blocks.sort_by_key(|block| ranks[block.0]);
            groups.push(Group { schedule, blocks });
            continue;
        }
        let is_source = |id: &BlockId| {
            let mut driven = design.block(*id).schedules(Direction::Out);
            driven.any(|(_, driven)| driven != schedule)
        };
        let all = members.get(&schedule).into_iter().flatten().copied();
        let (sources, others): (Vec<_>, Vec<_>) = all.partition(is_source);
        let has_outputs = |id: BlockId| !design.block(id).module.outputs.is_empty();
        let mut blocks = Placement::new(&others, drivers, has_outputs).run(distances);
        blocks.extend(sources);
        groups.push(Group { schedule, blocks });
    }
    Execution {
        unscheduled,
        groups,
        followers,
    }
}

/// Returns the blocks that drive the inputs of a block, in the order of its
/// arguments. A block is there once per wire.
fn drivers_of<'p, A: Slot<'p>>(block: &super::design::Block<'p, A>) -> Vec<BlockId> {
    let links = block.links();
    let drivers = links.filter_map(|(_, link)| match link {
        Link::Output { block, .. } => Some(block),
        Link::Param(_) => None,
    });
    drivers.collect()
}

/// Returns the least number of wires from a block without wires to each block;
/// `usize::MAX` for a block that none of them reaches.
fn distances(drivers: &[Vec<BlockId>]) -> Vec<usize> {
    let mut readers = vec![Vec::new(); drivers.len()];
    for (reader, own) in drivers.iter().enumerate() {
        for driver in own {
            readers[driver.0].push(reader);
        }
    }
    let mut distances = vec![usize::MAX; drivers.len()];
    let mut queue = VecDeque::new();
    for (block, own) in drivers.iter().enumerate() {
        if own.is_empty() {
            distances[block] = 0;
            queue.push_back(block);
        }
    }
    while let Some(block) = queue.pop_front() {
        for reader in &readers[block] {
            if distances[*reader] == usize::MAX {
                distances[*reader] = distances[block] + 1;
                queue.push_back(*reader);
            }
        }
    }
    distances
}

/// Orders the schedules that run blocks of a stage: one after those that it
/// reads in the stage, as far as possible, else in the order of the top graph.
/// `stage` holds the blocks of the stage, sorted.
fn schedule_order<'p, A: Slot<'p>>(
    design: &Design<'p, A>,
    stage: &[BlockId],
    members: &BTreeMap<ScheduleId, Vec<BlockId>>,
    drivers: &[Vec<BlockId>],
) -> Vec<ScheduleId> {
    // Per schedule the others whose blocks it reads.
    let mut reads: BTreeMap<ScheduleId, BTreeSet<ScheduleId>> = BTreeMap::new();
    for (schedule, blocks) in members {
        let drivers = blocks.iter().flat_map(|block| &drivers[block.0]);
        let mut read: BTreeSet<_> = drivers
            .filter(|driver| stage.binary_search(driver).is_ok())
            .filter_map(|driver| design.block(*driver).run_by())
            .collect();
        read.remove(schedule);
        reads.insert(*schedule, read);
    }
    let mut order = Vec::new();
    while let Some(first) = reads.keys().next().copied() {
        let free = reads
            .iter()
            .find(|(_, read)| read.iter().all(|other| !reads.contains_key(other)));
        let next = free.map_or(first, |(schedule, _)| *schedule);
        reads.remove(&next);
        order.push(next);
    }
    order
}

/// Input that waits for a block: index of the reading block in the group, and
/// of the wire among those of the block.
type Wire = (usize, usize);

/// State of the placement of one group. Blocks are indices in `members`, whose
/// order is the one of the names.
struct Placement<'a> {
    members: &'a [BlockId],
    has_outputs: Vec<bool>,
    is_placed: Vec<bool>,
    /// Per block and wire the driver; `None` when the input does not wait.
    waiting: Vec<Vec<Option<usize>>>,
    /// Per block the inputs that it drives.
    readers: Vec<Vec<Wire>>,
}

impl<'a> Placement<'a> {
    fn new(
        members: &'a [BlockId],
        drivers: &[Vec<BlockId>],
        has_outputs: impl Fn(BlockId) -> bool,
    ) -> Self {
        let mut waiting = Vec::new();
        let mut readers = vec![Vec::new(); members.len()];
        for (index, block) in members.iter().enumerate() {
            let own = drivers[block.0].iter();
            let own: Vec<_> = own
                .map(|driver| members.binary_search(driver).ok())
                .collect();
            for (wire, driver) in own.iter().enumerate() {
                if let Some(driver) = driver {
                    readers[*driver].push((index, wire));
                }
            }
            waiting.push(own);
        }
        Self {
            members,
            has_outputs: members.iter().map(|block| has_outputs(*block)).collect(),
            is_placed: vec![false; members.len()],
            waiting,
            readers,
        }
    }

    fn is_ready(&self, block: usize) -> bool {
        !self.is_placed[block] && self.waiting[block].iter().all(Option::is_none)
    }

    fn run(mut self, distances: &[usize]) -> Vec<BlockId> {
        // Blocks with outputs come first, then the lowest name.
        let key = |has_outputs: &[bool], block: usize| (!has_outputs[block], block);
        let ready = (0..self.members.len()).filter(|block| self.is_ready(*block));
        let mut ready: BTreeSet<_> = ready.map(|b| key(&self.has_outputs, b)).collect();
        let mut order = Vec::new();
        while order.len() < self.members.len() {
            let served = if let Some((_, block)) = ready.pop_first() {
                self.is_placed[block] = true;
                order.push(self.members[block]);
                self.readers[block].clone()
            } else {
                vec![self.delayed(distances)]
            };
            for (reader, wire) in served {
                self.waiting[reader][wire] = None;
                if self.is_ready(reader) {
                    ready.insert(key(&self.has_outputs, reader));
                }
            }
        }
        order
    }

    /// Returns the input that stops waiting when every block left has a
    /// waiting input.
    fn delayed(&self, distances: &[usize]) -> Wire {
        let drivers = |inputs: &Vec<Option<usize>>| inputs.iter().flatten().copied().collect();
        let edges: Vec<Vec<usize>> = self.waiting.iter().map(drivers).collect();
        let loops = loops::components(&edges);
        let mut wires = Vec::new();
        for (reader, inputs) in self.waiting.iter().enumerate() {
            for (wire, driver) in inputs.iter().enumerate() {
                if let Some(driver) = *driver
                    && loops[driver] == loops[reader]
                {
                    let distance = distances[self.members[driver].0];
                    wires.push((Reverse(distance), reader, wire));
                }
            }
        }
        let first = wires.into_iter().min();
        let (_, reader, wire) = first.expect("blocks that all wait for another one form a loop");
        (reader, wire)
    }
}
