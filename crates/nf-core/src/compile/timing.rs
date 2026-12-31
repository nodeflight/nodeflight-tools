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

use super::design::{Argument, Block, BlockId, Design, Link, ScheduleId, Slot, Transition};
use super::order::Execution;
use super::value::Constant;
use crate::catalog::{self, ArgumentKind, Direction, Divider, RateSource, Signal};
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

impl<'a, 'p> Timing<'a, 'p> {
    pub(super) fn new(design: &'a Design<'p, Argument<'p>>, executions: &[Execution]) -> Self {
        // The blocks of an earlier stage run first in their schedule.
        let mut places = vec![0; design.blocks.len()];
        let blocks = executions.iter().flat_map(Execution::blocks);
        for (place, block) in blocks.enumerate() {
            places[block.0] = place;
        }
        Self {
            design,
            rates: rates(design),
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
        let design = self.design;
        design.transition(design.block(driver), design.block(reader))
    }

    /// Returns whether a transition at the input `reader` loses values that it needs:
    /// the reader runs at a lower rate than the source, and is not meant to read
    /// single samples. A rate that is not known is not lower. No low-pass takes a
    /// vector, whose transition is an error of its own, or a heartbeat, whose readers are on
    /// other schedules by design.
    ///
    /// The warning of the input and the mark at the instances around it follow
    /// from this one rule.
    pub(super) fn needs_low_pass(
        &self,
        reader: &catalog::Argument,
        transition: Transition,
    ) -> bool {
        if matches!(
            reader.kind,
            ArgumentKind::Link {
                downsample: true,
                ..
            } | ArgumentKind::Link {
                signal: Signal::Floats { .. } | Signal::Heartbeat,
                ..
            }
        ) {
            return false;
        }
        let number = |schedule| self.rate(schedule).and_then(Constant::number);
        let rates = (number(transition.consumer), number(transition.producer));
        matches!(rates, (Some(consumer), Some(producer)) if consumer < producer)
    }

    /// Reports the delays and the rate transitions.
    pub(super) fn report(&self, diagnostics: &mut Vec<Diagnostic>) {
        for (id, block) in self.design.blocks() {
            for (operand, link) in block.links() {
                let place = block.input(operand).and_then(|input| input.node.span);
                let reads = format!(
                    "{}.{} reads {}",
                    block.name,
                    operand.name,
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
                    if self.needs_low_pass(operand.argument, transition) {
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

/// Rate of a schedule as its source tells it.
#[derive(Clone, Copy)]
enum Source {
    Unknown,
    Fixed(Constant),
    Divided { by: i32, from: ScheduleId },
}

/// Returns the rate of each schedule in Hz; `None` when it is not known.
pub(super) fn rates<'p, A: Slot<'p>>(design: &Design<'p, A>) -> Vec<Option<Constant>> {
    let mut sources = vec![Source::Unknown; design.schedules.len()];
    for block in &design.blocks {
        for (argument, schedule) in block.schedules(Direction::Out) {
            sources[schedule.0] = source(block, argument).unwrap_or(Source::Unknown);
        }
    }
    let schedules = 0..sources.len();
    schedules.map(|index| resolve(&sources, index)).collect()
}

fn source<'p, A: Slot<'p>>(block: &Block<'p, A>, schedule: &catalog::Argument) -> Option<Source> {
    match block.module.rate_source(schedule)? {
        RateSource::Module(rate) => Some(Source::Fixed(Constant::Float(rate.hertz()))),
        RateSource::Argument(index) => match block.arguments.get(index)?.value() {
            Some(Argument::Constant(rate)) => Some(Source::Fixed(rate)),
            _ => None,
        },
        RateSource::Divided(divider) => {
            let (from, by) = divided(block, divider)?;
            Some(Source::Divided { by, from })
        }
    }
}

/// Returns the schedule that a divider follows, and the factor.
pub(super) fn divided<'p, A: Slot<'p>>(
    block: &Block<'p, A>,
    divider: Divider,
) -> Option<(ScheduleId, i32)> {
    let value = |index: usize| block.arguments.get(index)?.value();
    match (value(divider.source)?, value(divider.factor)?) {
        (Argument::Schedule(from), Argument::Constant(Constant::Int(by))) if by > 0 => {
            Some((from, by))
        }
        _ => None,
    }
}

/// Follows the dividers to a rate. An integer stays one where the factors divide it.
fn resolve(sources: &[Source], index: usize) -> Option<Constant> {
    let mut factor = 1_i64;
    let mut index = index;
    // A chain without a circle has at most one step per schedule.
    for _ in sources {
        match sources[index] {
            Source::Unknown => return None,
            Source::Fixed(rate) if factor == 1 => return Some(rate),
            Source::Fixed(Constant::Int(rate)) if i64::from(rate) % factor == 0 => {
                let rate = i64::from(rate) / factor;
                return i32::try_from(rate).ok().map(Constant::Int);
            }
            Source::Fixed(rate) => {
                #[expect(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
                let rate = (rate.number()? / factor as f64) as f32;
                return Some(Constant::Float(rate));
            }
            Source::Divided { by, from } => {
                factor = factor.checked_mul(by.into())?;
                index = from.0;
            }
        }
    }
    None
}

fn shown(rate: Option<Constant>) -> String {
    rate.map_or("unknown rate".to_owned(), |rate| format!("{rate} Hz"))
}
