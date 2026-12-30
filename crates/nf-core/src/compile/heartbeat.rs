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

//! Reads between schedules: which schedule monitors that another one runs, and the
//! monitors that cannot report a stop.
//!
//! The link type tells the modules apart: a source has an output of the type
//! `heartbeat`, a monitor an input.

use std::collections::{BTreeMap, BTreeSet};

use super::design::{Argument, Block, Design, Link, ScheduleId, Transition};
use crate::catalog::{Direction, LinkType, Operand};
use crate::diagnostic::{Diagnostic, Severity};

/// Code of the warning about a monitor that never reports a stop.
const WARNING: &str = "heartbeat warning";
const INFO: &str = "heartbeat info";

/// Producer and consumer.
type Pair = (ScheduleId, ScheduleId);

/// Wire from the block of one schedule to a block of another one.
struct Read<'d, 'p> {
    reader: &'d Block<'p, Argument<'p>>,
    operand: Operand<'p>,
    link: Link,
}

/// Wires from one schedule to another one.
struct Reads<'d, 'p> {
    /// The first one, in the order of the blocks and their arguments.
    first: Read<'d, 'p>,
    count: usize,
}

/// Reports the reads without a monitor, and the monitors that stop with their source.
pub(super) fn report<'p>(design: &Design<'p, Argument<'p>>, diagnostics: &mut Vec<Diagnostic>) {
    let triggers = triggers(design);
    let mut monitored: BTreeSet<Pair> = BTreeSet::new();
    let mut reads: BTreeMap<Pair, Reads<'_, 'p>> = BTreeMap::new();
    for (_, reader) in design.blocks() {
        // `sch_monitor` of the firmware before the type `heartbeat` runs on both schedules.
        let mut schedules = reader.schedules(Direction::In).map(|(_, own)| own);
        if let Some(consumer) = schedules.next() {
            monitored.extend(schedules.map(|producer| (producer, consumer)));
        }
        for (operand, link) in reader.links() {
            let Link::Output { block, output } = link else {
                continue;
            };
            let driver = design.block(block);
            let read = Read {
                reader,
                operand,
                link,
            };
            match driver.module.outputs[output].signal.link_type() {
                LinkType::Heartbeat => {
                    let (Some(producer), Some(consumer)) = (driver.run_by(), reader.run_by())
                    else {
                        continue;
                    };
                    if stops_with(&triggers, consumer, producer) {
                        diagnostics.push(read.useless(design, producer, consumer));
                    } else {
                        monitored.insert((producer, consumer));
                    }
                }
                // A permit ends by itself.
                LinkType::Arming => {}
                LinkType::Value(_) | LinkType::Floats(_) => {
                    let Some(Transition { producer, consumer }) = design.transition(driver, reader)
                    else {
                        continue;
                    };
                    let found = reads.entry((producer, consumer));
                    let found = found.or_insert(Reads {
                        first: read,
                        count: 0,
                    });
                    found.count += 1;
                }
            }
        }
    }
    for ((producer, consumer), reads) in reads {
        // A producer that the consumer triggers stops with it, and nothing reads then.
        if !monitored.contains(&(producer, consumer)) && !stops_with(&triggers, producer, consumer)
        {
            let has_own_trigger = !stops_with(&triggers, consumer, producer);
            diagnostics.push(reads.unmonitored(design, producer, consumer, has_own_trigger));
        }
    }
}

/// Returns for each schedule the one whose runs trigger it; `None` for a schedule with a
/// source of its own, such as a timer.
fn triggers<'p>(design: &Design<'p, Argument<'p>>) -> Vec<Option<ScheduleId>> {
    let mut triggers = vec![None; design.schedules.len()];
    for block in &design.blocks {
        for (_, driven) in block.schedules(Direction::Out) {
            triggers[driven.0] = block.run_by();
        }
    }
    triggers
}

/// Returns whether `schedule` is `other` or gets its trigger from it, also through other
/// schedules.
fn stops_with(triggers: &[Option<ScheduleId>], schedule: ScheduleId, other: ScheduleId) -> bool {
    // Schedules that trigger each other form a loop, which ends the search here.
    let chain = std::iter::successors(Some(schedule), |own| triggers[own.0]);
    chain.take(triggers.len()).any(|own| own == other)
}

impl<'p> Read<'_, 'p> {
    fn diagnostic(&self, severity: Severity, code: &'static str, headline: String) -> Diagnostic {
        let place = self.reader.input(self.operand);
        let place = place.and_then(|input| input.node.span);
        let graph = self.reader.origin.graph;
        graph.diagnostic(place, severity, code, headline)
    }

    /// Reports a monitor whose schedule stops with the one of the source.
    fn useless(
        &self,
        design: &Design<'p, Argument<'p>>,
        producer: ScheduleId,
        consumer: ScheduleId,
    ) -> Diagnostic {
        let name = |schedule| &design.schedule(schedule).name.value;
        let reason = if producer == consumer {
            format!("both on {}", name(producer))
        } else {
            format!("{} stops with {}", name(consumer), name(producer))
        };
        let source = design.link_word(self.link);
        let headline = format!("Invalid monitor {} of {source}, {reason}", self.reader.name);
        self.diagnostic(Severity::Warning, WARNING, headline)
    }
}

impl<'p> Reads<'_, 'p> {
    /// Reports the wires of two schedules once.
    fn unmonitored(
        &self,
        design: &Design<'p, Argument<'p>>,
        producer: ScheduleId,
        consumer: ScheduleId,
        has_own_trigger: bool,
    ) -> Diagnostic {
        let name = |schedule| &design.schedule(schedule).name.value;
        let Read {
            reader,
            operand,
            link,
        } = &self.first;
        let (producer, consumer) = (name(producer), name(consumer));
        let state = if has_own_trigger {
            " without monitor".to_owned()
        } else {
            format!(", {consumer} stops with {producer}")
        };
        let others = match self.count {
            1 => String::new(),
            count => format!(", {count} inputs"),
        };
        let headline = format!(
            "{}.{} on {consumer} reads {} on {producer}{state}{others}",
            reader.name,
            operand.name,
            design.link_word(*link),
        );
        self.first.diagnostic(Severity::Info, INFO, headline)
    }
}
