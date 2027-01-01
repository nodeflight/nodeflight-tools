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

//! Flat netlist: blocks of modules with hierarchical names, params and
//! schedules, before the blocks have an order.
//!
//! [`flatten`](super::flatten) builds it from the graphs of a project. An
//! instance of a graph has no representation here: its blocks and params are
//! in the lists, under their hierarchical names, each with its origin.

use nf_kdl::Span;

use super::graphs::Source;
use super::value::Constant;
use crate::catalog::{self, Direction, Module, Operand};
use crate::model::{At, HierarchicalName, Input, Name, ParamKind};

/// Index of a block in [`Design::blocks`], which is in the order of the names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct BlockId(pub(super) usize);

/// Index of a param in [`Design::params`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct ParamId(pub(super) usize);

/// Index of a schedule in [`Design::schedules`], which is in the order of the
/// top graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct ScheduleId(pub(super) usize);

/// Flat netlist. `A` is [`Argument`], or `Option<Argument>` in a [`Draft`].
#[derive(Debug)]
pub(super) struct Design<'p, A> {
    /// In the order of the top graph.
    pub(super) schedules: Vec<Schedule<'p>>,
    /// Sorted by name.
    pub(super) params: Vec<Param<'p>>,
    /// Sorted by name.
    pub(super) blocks: Vec<Block<'p, A>>,
}

/// Flat netlist of a project that may have errors: an argument with an error
/// is `None`, and a block with an unknown module is left out.
pub(super) type Draft<'p> = Design<'p, Option<Argument<'p>>>;

/// Schedule of the top graph.
#[derive(Debug)]
pub(super) struct Schedule<'p> {
    pub(super) graph: Source<'p>,
    pub(super) name: &'p At<Name>,
    pub(super) priority: u8,
}

/// Graph that holds an item, and the instance of the graph.
#[derive(Debug, Clone)]
pub(super) struct Origin<'p> {
    pub(super) graph: Source<'p>,
    /// `None` for the top graph.
    pub(super) instance: Option<HierarchicalName>,
}

/// Param of the project with its value: from a variables file, else the default.
#[derive(Debug)]
pub(super) struct Param<'p> {
    pub(super) name: HierarchicalName,
    pub(super) origin: Origin<'p>,
    pub(super) item: &'p crate::model::Param,
    pub(super) value: Constant,
}

/// Instance of a module.
#[derive(Debug)]
pub(super) struct Block<'p, A> {
    pub(super) name: HierarchicalName,
    pub(super) origin: Origin<'p>,
    pub(super) item: &'p crate::model::Block,
    pub(super) module: &'p Module,
    /// One per [`operand`](Module::operands) of the block, in their order.
    pub(super) arguments: Vec<A>,
}

/// Value of an argument of a module.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Argument<'p> {
    /// Optional argument without a value.
    LeftOut,
    Schedule(ScheduleId),
    /// Tag of a peripheral.
    Peripheral(&'p str),
    Constant(Constant),
    Text(&'p str),
    /// Block that the argument names.
    Block(BlockId),
    Link(Link),
}

/// What an input reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Link {
    Output {
        block: BlockId,
        /// Index of the output in the module of the block.
        output: usize,
    },
    Param(ParamId),
}

/// Two schedules that a wire connects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Transition {
    pub(super) producer: ScheduleId,
    pub(super) consumer: ScheduleId,
}

/// Place of an argument in a [`Block`], filled or not.
pub(super) trait Slot<'p> {
    /// Returns the value; `None` for an argument with an error.
    fn value(&self) -> Option<Argument<'p>>;
}

impl<'p> Slot<'p> for Argument<'p> {
    fn value(&self) -> Option<Argument<'p>> {
        Some(*self)
    }
}

impl<'p> Slot<'p> for Option<Argument<'p>> {
    fn value(&self) -> Option<Argument<'p>> {
        *self
    }
}

impl<'p> Draft<'p> {
    /// Returns the design; `None` when an argument has an error.
    pub(super) fn complete(self) -> Option<Design<'p, Argument<'p>>> {
        let complete = |block: Block<'p, Option<Argument<'p>>>| {
            Some(Block {
                name: block.name,
                origin: block.origin,
                item: block.item,
                module: block.module,
                arguments: block.arguments.into_iter().collect::<Option<_>>()?,
            })
        };
        let blocks = self.blocks.into_iter().map(complete);
        Some(Design {
            blocks: blocks.collect::<Option<_>>()?,
            schedules: self.schedules,
            params: self.params,
        })
    }
}

impl<'p, A: Slot<'p>> Design<'p, A> {
    /// Returns the blocks with their indices.
    pub(super) fn blocks(&self) -> impl Iterator<Item = (BlockId, &Block<'p, A>)> {
        let blocks = self.blocks.iter().enumerate();
        blocks.map(|(index, block)| (BlockId(index), block))
    }

    pub(super) fn block(&self, id: BlockId) -> &Block<'p, A> {
        &self.blocks[id.0]
    }

    pub(super) fn param(&self, id: ParamId) -> &Param<'p> {
        &self.params[id.0]
    }

    pub(super) fn schedule(&self, id: ScheduleId) -> &Schedule<'p> {
        &self.schedules[id.0]
    }

    /// Returns the schedules of a wire from `driver` to `reader` when they differ;
    /// `None` also when an error hides one of them.
    pub(super) fn transition(
        &self,
        driver: &Block<'p, A>,
        reader: &Block<'p, A>,
    ) -> Option<Transition> {
        if !driver.has_known_schedules() || !reader.has_known_schedules() {
            return None;
        }
        let producer = driver.outputs_belong_to()?;
        let consumer = reader.run_by()?;
        (producer != consumer).then_some(Transition { producer, consumer })
    }

    /// Returns the word of a netlist that names the source of an input.
    pub(super) fn link_word(&self, link: Link) -> String {
        match link {
            Link::Output { block, output } => {
                let block = self.block(block);
                format!("{}.{}", block.name, block.module.outputs[output].name)
            }
            Link::Param(param) => format!("@{}", self.param(param).name),
        }
    }
}

impl<'p, A> Block<'p, A> {
    /// Returns the place of an argument in the `arg` node.
    pub(super) fn argument_span(&self, argument: &catalog::Argument) -> Option<Span> {
        self.item.arguments.get(&argument.name)?.value.span
    }

    /// Returns the `input` node of an operand.
    pub(super) fn input(&self, operand: Operand<'_>) -> Option<&'p Input> {
        self.item.inputs.get(operand.name)
    }

    /// Returns the operands, each with its place in `arguments`.
    pub(super) fn operands(&self) -> impl Iterator<Item = (Operand<'p>, &A)> {
        self.module
            .operands(self.item.input_names())
            .zip(&self.arguments)
    }
}

impl<'p, A: Slot<'p>> Block<'p, A> {
    /// Returns the values that are given, each with its operand.
    pub(super) fn given(&self) -> impl Iterator<Item = (Operand<'p>, Argument<'p>)> {
        self.operands()
            .filter_map(|(operand, slot)| match slot.value()? {
                Argument::LeftOut => None,
                value => Some((operand, value)),
            })
    }

    /// Returns the inputs, each link of a list under its own name.
    pub(super) fn links(&self) -> impl Iterator<Item = (Operand<'p>, Link)> {
        self.given().filter_map(|(operand, value)| match value {
            Argument::Link(link) => Some((operand, link)),
            _ => None,
        })
    }

    /// Returns the blocks that the arguments name, each with its argument.
    pub(super) fn named(&self) -> impl Iterator<Item = (&'p catalog::Argument, BlockId)> {
        self.given()
            .filter_map(|(Operand { argument, .. }, value)| match value {
                Argument::Block(block) => Some((argument, block)),
                _ => None,
            })
    }

    /// Returns the schedules of the arguments with a direction, each with its
    /// argument.
    pub(super) fn schedules(
        &self,
        direction: Direction,
    ) -> impl Iterator<Item = (&'p catalog::Argument, ScheduleId)> {
        self.given()
            .filter_map(move |(Operand { argument, .. }, value)| {
                let is_asked = argument.kind.direction() == Some(direction);
                match value {
                    Argument::Schedule(schedule) if is_asked => Some((argument, schedule)),
                    _ => None,
                }
            })
    }

    /// Returns whether no error hides a schedule of the block.
    pub(super) fn has_known_schedules(&self) -> bool {
        self.operands().all(|(operand, slot)| {
            operand.argument.kind.direction().is_none() || slot.value().is_some()
        })
    }

    /// Returns the schedule that runs the block.
    pub(super) fn run_by(&self) -> Option<ScheduleId> {
        let mut schedules = self.schedules(Direction::In);
        schedules.next().map(|(_, schedule)| schedule)
    }

    /// Returns the schedule that the outputs of the block belong to.
    pub(super) fn outputs_belong_to(&self) -> Option<ScheduleId> {
        self.run_by().or_else(|| {
            let mut schedules = self.schedules(Direction::Out);
            schedules.next().map(|(_, schedule)| schedule)
        })
    }
}

impl Param<'_> {
    /// Returns the kind of the declaration.
    pub(super) fn kind(&self) -> &ParamKind {
        &self.item.kind
    }
}
