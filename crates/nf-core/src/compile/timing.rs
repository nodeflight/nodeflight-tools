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

//! Rates of the schedules, rate transitions and the inputs that take the delay
//! of a feedback.

use super::design::{Argument, Block, BlockId, Design, Link, ScheduleId, Slot};
use super::order::Execution;
use super::value::Constant;
use crate::catalog::{ArgumentKind, Constant as ConstantKind, Direction, Quantity};
use crate::diagnostic::{Diagnostic, Severity};

/// Code of the warnings about rates.
pub(super) const RATE_WARNING: &str = "rate warning";

/// What the order and the rates mean for the inputs of a design.
pub(super) struct Timing<'a, 'p> {
    design: &'a Design<'p, Argument<'p>>,
    /// Per schedule, in Hz; `None` when it is not known.
    rates: Vec<Option<Constant>>,
    /// Per block the place among the lines of all stages.
    places: Vec<usize>,
}

/// Wire between blocks of different schedules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Transition {
    pub(super) producer: ScheduleId,
    pub(super) consumer: ScheduleId,
}

impl<'a, 'p> Timing<'a, 'p> {
    pub(super) fn new(design: &'a Design<'p, Argument<'p>>, executions: &[Execution]) -> Self {
        let mut rates = vec![None; design.schedules.len()];
        for block in &design.blocks {
            for (_, schedule) in block.schedules(Direction::Out) {
                rates[schedule.0] = rate(block);
            }
        }
        // The blocks of an earlier stage run first in their schedule.
        let mut places = vec![0; design.blocks.len()];
        let blocks = executions.iter().flat_map(Execution::blocks);
        for (place, block) in blocks.enumerate() {
            places[block.0] = place;
        }
        Self {
            design,
            rates,
            places,
        }
    }

    /// Returns the rate of a schedule in Hz; `None` when it is not known.
    pub(super) fn rate(&self, schedule: ScheduleId) -> Option<Constant> {
        self.rates[schedule.0]
    }

    /// Returns whether an input of the block `reader` reads the value of the
    /// run before.
    pub(super) fn is_delayed(&self, reader: BlockId, link: Link) -> bool {
        let Link::Output { block: driver, .. } = link else {
            return false;
        };
        let schedule = |id| self.design.block(id).run_by();
        schedule(reader).is_some()
            && schedule(reader) == schedule(driver)
            && self.places[driver.0] >= self.places[reader.0]
    }

    /// Returns the rate transition of an input of the block `reader`.
    pub(super) fn transition(&self, reader: BlockId, link: Link) -> Option<Transition> {
        let Link::Output { block: driver, .. } = link else {
            return None;
        };
        let producer = self.design.block(driver).outputs_belong_to()?;
        let consumer = self.design.block(reader).run_by()?;
        (producer != consumer).then_some(Transition { producer, consumer })
    }

    /// Returns whether the reader of a transition runs at a lower rate than the
    /// source. A rate that is not known is not lower.
    pub(super) fn is_lowering(&self, transition: Transition) -> bool {
        let number = |schedule| self.rate(schedule).and_then(Constant::number);
        let rates = (number(transition.consumer), number(transition.producer));
        matches!(rates, (Some(consumer), Some(producer)) if consumer < producer)
    }

    /// Reports the delays and the rate transitions.
    pub(super) fn report(&self, diagnostics: &mut Vec<Diagnostic>) {
        for (id, block) in self.design.blocks() {
            for (argument, link) in block.links() {
                let place = block.input(argument).and_then(|input| input.node.span);
                let reads = format!(
                    "{}.{} reads {}",
                    block.name,
                    argument.name,
                    self.design.link_word(link)
                );
                let mut push = |severity, code, headline| {
                    let graph = block.origin.graph;
                    diagnostics.push(graph.diagnostic(place, severity, code, headline));
                };
                if self.is_delayed(id, link) {
                    let headline = format!("{reads} of the previous run");
                    push(Severity::Info, "feedback info", headline);
                }
                if let Some(transition) = self.transition(id, link) {
                    let consumer = self.rate(transition.consumer);
                    let producer = self.rate(transition.producer);
                    let headline =
                        format!("{reads} at {} from {}", shown(consumer), shown(producer));
                    if self.is_lowering(transition) {
                        let headline = format!("{headline} without low-pass");
                        push(Severity::Warning, RATE_WARNING, headline);
                    } else {
                        push(Severity::Info, "rate info", headline);
                    }
                }
            }
        }
    }
}

/// Returns the rate of the schedule that a block drives: the only constant with
/// the quantity `1/time`.
pub(super) fn rate<'p, A: Slot<'p>>(block: &Block<'p, A>) -> Option<Constant> {
    let frequency = Quantity::parse("1/time");
    let is_rate = |kind: &ArgumentKind| match kind {
        ArgumentKind::Const(ConstantKind::Float { numeric, .. }) => {
            Some(&numeric.quantity) == frequency.as_ref()
        }
        ArgumentKind::Const(ConstantKind::Int { numeric, .. }) => {
            Some(&numeric.quantity) == frequency.as_ref()
        }
        _ => false,
    };
    let slots = block.module.arguments.iter().zip(&block.arguments);
    let mut rates = slots.filter(|(argument, _)| is_rate(&argument.kind));
    match (rates.next(), rates.next()) {
        (Some((_, slot)), None) => match slot.value() {
            Some(Argument::Constant(rate)) => Some(rate),
            _ => None,
        },
        _ => None,
    }
}

fn shown(rate: Option<Constant>) -> String {
    rate.map_or("unknown rate".to_owned(), |rate| format!("{rate} Hz"))
}
