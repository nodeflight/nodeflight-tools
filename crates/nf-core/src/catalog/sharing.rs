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

//! Hardware that instances of one type share, and what their modules ask of it.

use std::fmt;

use super::hardware::{Instance, Shared};
use super::module::{PeripheralRequest, PulseMode, PulseRequest, Rate};

/// What a module asks of the hardware that its peripheral shares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Demand {
    /// Nothing that the description of the module tells.
    Unknown,
    Timer {
        /// `None` for a rate that is not known.
        rate: Option<Rate>,
        mode: PulseMode,
    },
    Edge,
}

/// Instance with what its module asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Usage<'a> {
    pub(crate) instance: &'a str,
    /// Name of the type.
    pub(crate) kind: &'a str,
    pub(crate) shared: Shared,
    pub(crate) demand: Demand,
}

/// Reason why an instance cannot share hardware with others in use, each of which has a
/// description `H`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mismatch<H> {
    /// The channels of one timer have different rates.
    Rate { rate: Rate, holder: H, held: Rate },
    /// The channels of one timer have different modes.
    Mode {
        mode: PulseMode,
        holder: H,
        held: PulseMode,
    },
    /// Two pins with one edge interrupt wait for an edge.
    Interrupt { holder: H },
    /// More pins wait for an edge than the chip has interrupts for.
    Interrupts { limit: u32 },
}

impl Demand {
    /// Reads what a module asks through an argument. `value` gives the ints of the block by
    /// the names of the arguments.
    pub(crate) fn of(request: &PeripheralRequest, value: impl FnOnce(&str) -> Option<i32>) -> Self {
        match request {
            PeripheralRequest::Gpio { edge: true } => Self::Edge,
            PeripheralRequest::Pwm(Some(PulseRequest { rate, mode })) => Self::Timer {
                rate: rate.as_ref().and_then(|rate| rate.of(value)),
                mode: *mode,
            },
            PeripheralRequest::Any
            | PeripheralRequest::Gpio { edge: false }
            | PeripheralRequest::Serial
            | PeripheralRequest::Pwm(None)
            | PeripheralRequest::Spi => Self::Unknown,
        }
    }
}

impl<'a> Usage<'a> {
    pub(crate) fn new(name: &'a str, instance: &'a Instance, demand: Demand) -> Self {
        Self {
            instance: name,
            kind: &instance.peripheral_type().name,
            shared: instance.shared(),
            demand,
        }
    }
}

impl<H> Mismatch<H> {
    /// Finds the first of the `others` that `own` does not fit. One with the same instance
    /// is a conflict of its own, and left out.
    pub(crate) fn find<'a>(
        own: &Usage<'_>,
        others: impl IntoIterator<Item = (Usage<'a>, H)>,
    ) -> Option<Self> {
        let others = others.into_iter();
        let mut others =
            others.filter(|(other, _)| other.kind == own.kind && other.instance != own.instance);
        match (own.shared, own.demand) {
            (Shared::Timer(_), Demand::Timer { rate, mode }) => others
                .filter(|(other, _)| other.shared == own.shared)
                .find_map(|(other, holder)| Self::of_timer(rate, mode, other.demand, holder)),
            (Shared::EdgeInterrupt(_), Demand::Edge) => others
                .find(|(other, _)| other.shared == own.shared && other.demand == Demand::Edge)
                .map(|(_, holder)| Self::Interrupt { holder }),
            (Shared::EdgeInterrupts(limit), Demand::Edge) => {
                let count = others
                    .filter(|(other, _)| other.demand == Demand::Edge)
                    .count();
                let is_over = u32::try_from(count).is_ok_and(|count| count >= limit);
                is_over.then_some(Self::Interrupts { limit })
            }
            _ => None,
        }
    }

    /// Returns why a channel cannot have a rate and a mode beside another one of the timer.
    fn of_timer(rate: Option<Rate>, mode: PulseMode, other: Demand, holder: H) -> Option<Self> {
        let Demand::Timer {
            rate: held_rate,
            mode: held,
        } = other
        else {
            return None;
        };
        if mode != held {
            return Some(Self::Mode { mode, holder, held });
        }
        let (rate, held) = (rate?, held_rate?);
        (rate != held).then_some(Self::Rate { rate, holder, held })
    }

    /// Returns what has the hardware; `None` when no single one does.
    pub fn holder(&self) -> Option<&H> {
        match self {
            Self::Rate { holder, .. } | Self::Mode { holder, .. } | Self::Interrupt { holder } => {
                Some(holder)
            }
            Self::Interrupts { .. } => None,
        }
    }
}

impl<H: fmt::Display> Mismatch<H> {
    /// Returns the headline of the error at `own`.
    pub(crate) fn headline(&self, own: &impl fmt::Display) -> String {
        match self {
            Self::Rate { rate, holder, held } => {
                format!("Different rates on one timer, {rate} Hz of {own}, {held} Hz of {holder}")
            }
            Self::Mode { mode, holder, held } => {
                format!("Different modes on one timer, {mode} of {own}, {held} of {holder}")
            }
            Self::Interrupt { holder } => {
                format!("Duplicate edge interrupt of {own}, also of {holder}")
            }
            Self::Interrupts { limit } => {
                format!("Too many edge interrupts with {own}, expected at most {limit}")
            }
        }
    }
}
