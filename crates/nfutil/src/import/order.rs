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

//! Effect of the order of the blocks: which inputs read the value of the same
//! run, and in which order blocks without a schedule start.

use nf_core::catalog::{Direction, Location};
use nf_core::diagnostic::{Diagnostic, Severity};

use super::read::{Content, Value, diagnostic};

const CODE: &str = "order warning";

/// Reports what `compiled`, the blocks in the order of the compiler, changes
/// against the order of the netlist. `names` holds the names of the blocks in
/// the project.
pub fn compare(content: &Content<'_>, compiled: &[usize], names: &[&str]) -> Vec<Diagnostic> {
    let written: Vec<usize> = (0..content.blocks.len()).collect();
    let (before, after) = (runs(content, &written), runs(content, compiled));
    let mut found = Vec::new();
    for (reader, block) in content.blocks.iter().enumerate() {
        for (argument, item) in block.arguments() {
            let Value::Output {
                block: driver,
                output,
            } = &item.value
            else {
                continue;
            };
            let (was, is) = (
                is_delayed(&before, *driver, reader),
                is_delayed(&after, *driver, reader),
            );
            if was != is {
                let run = |is_delayed| if is_delayed { "previous" } else { "same" };
                let headline = format!(
                    "{}.{} reads {}.{output} of the {} run, {} run in netlist",
                    names[reader],
                    argument.name,
                    names[*driver],
                    run(is),
                    run(was)
                );
                found.push(diagnostic(&item.place, Severity::Warning, CODE, headline));
            }
        }
    }
    found.extend(starts(content, compiled, names));
    found
}

/// Reports the first block without a schedule that starts at another place
/// among those blocks. The order numbers USB ports, for example.
fn starts(content: &Content<'_>, compiled: &[usize], names: &[&str]) -> Option<Diagnostic> {
    let is_unscheduled = |block: &usize| {
        content.blocks[*block]
            .schedules(Direction::In)
            .next()
            .is_none()
    };
    let compiled: Vec<usize> = compiled.iter().copied().filter(is_unscheduled).collect();
    let written = (0..content.blocks.len()).filter(is_unscheduled);
    let (block, first) = written.zip(&compiled).find(|(a, b)| a != *b)?;
    let headline = format!(
        "{} starts after {}, before it in netlist",
        names[block], names[*first]
    );
    let place: &Location = content.blocks[block].name.place();
    Some(diagnostic(place, Severity::Warning, CODE, headline))
}

/// Place of a block in the runs that one trigger causes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Run {
    /// Schedule that the trigger from outside starts.
    root: usize,
    place: usize,
}

/// Returns whether `reader` reads what `driver` computed before the trigger.
/// Blocks without a common trigger have no order, and are not delayed.
fn is_delayed(runs: &[Option<Run>], driver: usize, reader: usize) -> bool {
    match (runs[driver], runs[reader]) {
        (Some(driver), Some(reader)) => driver.root == reader.root && driver.place >= reader.place,
        _ => false,
    }
}

/// Follows each trigger through the schedules, as the tasks of the firmware
/// run: the blocks of a schedule in the order of `order`; a schedule that one
/// of them triggers runs at once when its priority is higher, else later.
/// Returns the place of each block; `None` for a block that no schedule runs.
fn runs(content: &Content<'_>, order: &[usize]) -> Vec<Option<Run>> {
    let count = content.schedules.len();
    let mut members = vec![Vec::new(); count];
    let mut is_inner = vec![false; count];
    for index in order {
        let block = &content.blocks[*index];
        if let Some(schedule) = block.schedules(Direction::In).next() {
            members[schedule].push(*index);
            for driven in block.schedules(Direction::Out) {
                is_inner[driven] = true;
            }
        }
    }
    let mut trace = Trace {
        content,
        members,
        is_started: vec![false; count],
        waiting: Vec::new(),
        order: Vec::new(),
    };
    let mut runs = vec![None; content.blocks.len()];
    // Schedules that trigger each other in a circle have no root.
    let (inner, roots): (Vec<_>, Vec<_>) = (0..count).partition(|s| is_inner[*s]);
    for root in roots.into_iter().chain(inner) {
        trace.trigger(root);
        while let Some(next) = trace.next(None) {
            trace.run(next);
        }
        for (place, block) in trace.order.drain(..).enumerate() {
            runs[block] = Some(Run { root, place });
        }
    }
    runs
}

struct Trace<'a, 'c> {
    content: &'a Content<'c>,
    /// Blocks of each schedule in their order.
    members: Vec<Vec<usize>>,
    is_started: Vec<bool>,
    /// Triggered schedules in the order of the triggers.
    waiting: Vec<usize>,
    /// Blocks that ran.
    order: Vec<usize>,
}

impl Trace<'_, '_> {
    fn trigger(&mut self, schedule: usize) {
        if !std::mem::replace(&mut self.is_started[schedule], true) {
            self.waiting.push(schedule);
        }
    }

    /// Takes the waiting schedule with the highest priority, if it is above
    /// `running`.
    fn next(&mut self, running: Option<u8>) -> Option<usize> {
        let priority = |schedule: usize| self.content.schedules[schedule].priority;
        let highest = self.waiting.iter().map(|s| priority(*s)).max()?;
        if running.is_some_and(|running| highest <= running) {
            return None;
        }
        let at = self.waiting.iter().position(|s| priority(*s) == highest)?;
        Some(self.waiting.remove(at))
    }

    fn run(&mut self, schedule: usize) {
        for block in std::mem::take(&mut self.members[schedule]) {
            self.order.push(block);
            let block = &self.content.blocks[block];
            for driven in block.schedules(Direction::Out) {
                self.trigger(driven);
            }
            while let Some(next) = self.next(Some(self.content.schedules[schedule].priority)) {
                self.run(next);
            }
        }
    }
}
