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

//! Peripherals of a project with the pins and DMA streams that they take, as the
//! compiler counts them.

use std::collections::BTreeMap;
use std::fmt;

use super::device::{Internal, Wiring};
use super::hardware::Peripherals;
use crate::catalog::{
    ArgumentKind, Constant, Export, Instance, InterfaceType, Module, Omission, PeripheralRequest,
    PulseMode, PulseRequest, Rate, Resource, Shared,
};
use crate::model::{ArgumentValue, Block, BlockKind, Graph, LoadedProject, Named};

/// Peripherals of a project, which may have errors.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Allocation {
    /// In the order in which they take their instances and resources. The first one that
    /// is in use has an instance or a resource, and a later one with it has the error.
    peripherals: Vec<AllocatedPeripheral>,
}

/// Peripheral under a tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllocatedPeripheral {
    pub tag: String,
    pub owner: PeripheralOwner,
    /// `None` when the entry of the hardware file has an error. The compiler then
    /// counts none of its resources.
    pub parts: Option<PeripheralParts>,
}

/// Where a peripheral is defined, and what uses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeripheralOwner {
    /// An `/int` file of the load, one of whose modules uses the peripheral. The blocks
    /// of the project do not have it.
    Device { demand: Demand },
    /// Defaults of the board, for the blocks of the project.
    Board { uses: Vec<PeripheralUse> },
    /// Hardware file.
    Project {
        uses: Vec<PeripheralUse>,
        /// Instance of the peripheral of the board that this one replaces.
        replaced: Option<String>,
    },
}

/// Argument of a block of the top graph that names a peripheral.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralUse {
    pub block: String,
    pub argument: String,
    pub demand: Demand,
}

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

/// What a peripheral takes of the chip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralParts {
    pub instance: String,
    /// Name of the type.
    pub kind: String,
    pub interface: InterfaceType,
    pub shared: Shared,
    /// Slots with a resource, in the order of the type.
    pub resources: Vec<SlotResource>,
}

/// Pin or DMA stream in a slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotResource {
    pub slot: String,
    pub resource: String,
}

/// Resource that a peripheral in use takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Claim<'a> {
    pub resource: &'a str,
    pub slot: &'a str,
    pub peripheral: &'a AllocatedPeripheral,
}

/// Reason why the compiler and the firmware refuse a peripheral in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conflict<'a> {
    /// Another argument names the peripheral as well.
    Use {
        peripheral: &'a AllocatedPeripheral,
        first: &'a PeripheralUse,
        other: &'a PeripheralUse,
    },
    /// An earlier peripheral has the instance.
    Instance {
        instance: &'a str,
        peripheral: &'a AllocatedPeripheral,
        holder: &'a AllocatedPeripheral,
    },
    /// An earlier peripheral, or another slot of the same one, has the resource.
    Resource {
        claim: Claim<'a>,
        holder: &'a AllocatedPeripheral,
    },
    /// Hardware that the peripheral shares with others cannot do what both modules ask.
    Shared {
        peripheral: &'a AllocatedPeripheral,
        clash: Clash<'a>,
    },
}

/// Reason why peripherals cannot share hardware. `Display` writes the headline, which
/// names what uses them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clash<'a> {
    /// The channels of one timer have different rates.
    Rate {
        own: Party<'a>,
        rate: Rate,
        holder: Party<'a>,
        held: Rate,
    },
    /// The channels of one timer have different modes.
    Mode {
        own: Party<'a>,
        mode: PulseMode,
        holder: Party<'a>,
        held: PulseMode,
    },
    /// Two pins with one edge interrupt wait for an edge.
    Interrupt { own: Party<'a>, holder: Party<'a> },
    /// More pins wait for an edge than the chip has interrupts for.
    Interrupts { own: Party<'a>, limit: u32 },
}

/// Instance with what uses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Party<'a> {
    pub instance: &'a str,
    pub peripheral: &'a AllocatedPeripheral,
}

/// Whether a peripheral can take a resource or an instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability<'a> {
    Free,
    /// A peripheral has it that no block uses, so the compiler accepts it twice.
    Idle(&'a AllocatedPeripheral),
    /// Another peripheral in use has it.
    Used(&'a AllocatedPeripheral),
}

impl Allocation {
    /// Reads the peripherals of a project.
    pub fn of(project: &LoadedProject) -> Self {
        let internal = Internal::read(project.catalog());
        let peripherals = Peripherals::read(project, &internal, &mut Vec::new());
        Self::read(project, &internal, &peripherals)
    }

    pub(super) fn read(
        project: &LoadedProject,
        internal: &Internal<'_>,
        peripherals: &Peripherals<'_>,
    ) -> Self {
        let mut uses = uses(project.top().content(), project.catalog(), peripherals);
        let mut take = |tag: &str| uses.remove(tag).unwrap_or_default();
        let mut found: Vec<AllocatedPeripheral> = Vec::new();
        for (tag, wiring, demand) in internal.used_peripherals() {
            let peripheral = AllocatedPeripheral {
                tag,
                owner: PeripheralOwner::Device { demand },
                parts: Some(PeripheralParts::new(&wiring)),
            };
            if !found.contains(&peripheral) {
                found.push(peripheral);
            }
        }
        // Errors are in the hardware file where possible: the tags of the board come
        // first.
        for (tag, wiring) in peripherals.of_board() {
            found.push(AllocatedPeripheral {
                tag: tag.to_owned(),
                owner: PeripheralOwner::Board { uses: take(tag) },
                parts: Some(PeripheralParts::new(wiring)),
            });
        }
        let board = internal.board_peripherals();
        let mut own: Vec<_> = peripherals.of_project().collect();
        own.sort_by_key(|(item, _)| item.node.span.map(|span| span.start));
        for (item, wiring) in own {
            let replaced = board.get(item.name());
            found.push(AllocatedPeripheral {
                tag: item.name().to_owned(),
                owner: PeripheralOwner::Project {
                    uses: take(item.name()),
                    replaced: replaced.map(|wiring| wiring.name.to_owned()),
                },
                parts: wiring.map(PeripheralParts::new),
            });
        }
        Self { peripherals: found }
    }

    /// Returns the peripherals, in use or not.
    pub fn peripherals(&self) -> &[AllocatedPeripheral] {
        &self.peripherals
    }

    /// Returns the peripheral that a tag stands for in a block of the top graph.
    pub fn peripheral(&self, tag: &str) -> Option<&AllocatedPeripheral> {
        self.of_blocks().find(|peripheral| peripheral.tag == tag)
    }

    /// Returns the peripherals that a block of the top graph can name.
    pub fn of_blocks(&self) -> impl Iterator<Item = &AllocatedPeripheral> {
        let peripherals = self.peripherals.iter();
        peripherals.filter(|peripheral| !peripheral.is_of_device())
    }

    fn in_use(&self) -> impl Iterator<Item = &AllocatedPeripheral> {
        self.peripherals.iter().filter(|p| p.is_used())
    }

    /// Returns the resources in use. Two claims of one resource are a conflict.
    pub fn claims(&self) -> impl Iterator<Item = Claim<'_>> {
        self.in_use().flat_map(AllocatedPeripheral::claims)
    }

    /// Returns the conflicts of the peripherals in use: those of arguments, then those of
    /// instances, those of resources, and those of shared hardware.
    ///
    /// Two peripherals with one instance have no conflict of their resources beside it,
    /// since most instances take the same ones under each tag.
    pub fn conflicts(&self) -> Vec<Conflict<'_>> {
        let mut conflicts = Vec::new();
        for peripheral in self.in_use() {
            if let Some((first, others)) = peripheral.uses().split_first() {
                conflicts.extend(others.iter().map(|other| Conflict::Use {
                    peripheral,
                    first,
                    other,
                }));
            }
        }
        let mut holders: BTreeMap<&str, &AllocatedPeripheral> = BTreeMap::new();
        for peripheral in self.in_use() {
            let Some(instance) = peripheral.instance() else {
                continue;
            };
            let holder = *holders.entry(instance).or_insert(peripheral);
            if !std::ptr::eq(holder, peripheral) {
                conflicts.push(Conflict::Instance {
                    instance,
                    peripheral,
                    holder,
                });
            }
        }
        let mut holders: BTreeMap<&str, Claim<'_>> = BTreeMap::new();
        for claim in self.claims() {
            let first = *holders.entry(claim.resource).or_insert(claim);
            let holder = first.peripheral;
            let is_own = std::ptr::eq(holder, claim.peripheral);
            let is_reported = if is_own {
                first.slot != claim.slot
            } else {
                holder.instance() != claim.peripheral.instance()
            };
            if is_reported {
                conflicts.push(Conflict::Resource { claim, holder });
            }
        }
        self.add_clashes(&mut conflicts);
        conflicts
    }

    /// Adds a conflict for each peripheral that does not fit one before it.
    fn add_clashes<'a>(&'a self, conflicts: &mut Vec<Conflict<'a>>) {
        let mut earlier: Vec<(&PeripheralParts, &AllocatedPeripheral)> = Vec::new();
        for peripheral in self.in_use() {
            let Some(parts) = &peripheral.parts else {
                continue;
            };
            let own = Party::new(parts, peripheral);
            // One instance twice is a conflict of its own.
            let others = || {
                let others = earlier.iter().filter(|(other, _)| {
                    other.kind == parts.kind && other.instance != parts.instance
                });
                others.map(|(parts, other)| (parts.shared, Party::new(parts, other)))
            };
            let clash = match (parts.shared, peripheral.demand()) {
                (Shared::Timer(_), Demand::Timer { rate, mode }) => {
                    let mut same = others().filter(|(shared, _)| *shared == parts.shared);
                    same.find_map(|(_, holder)| own.timer_clash(rate, mode, holder))
                }
                (Shared::EdgeInterrupt(_), Demand::Edge) => {
                    let mut same = others().filter(|(shared, _)| *shared == parts.shared);
                    let found = same.find(|(_, holder)| holder.peripheral.demand() == Demand::Edge);
                    found.map(|(_, holder)| Clash::Interrupt { own, holder })
                }
                (Shared::EdgeInterrupts(limit), Demand::Edge) => {
                    let waiting = others().filter(|(_, o)| o.peripheral.demand() == Demand::Edge);
                    let count = waiting.count();
                    let is_over = u32::try_from(count).is_ok_and(|count| count >= limit);
                    is_over.then_some(Clash::Interrupts { own, limit })
                }
                _ => None,
            };
            conflicts.extend(clash.map(|clash| Conflict::Shared { peripheral, clash }));
            earlier.push((parts, peripheral));
        }
    }

    /// Returns whether the slot `slot` of the peripheral `tag` of a block can have a
    /// resource, whatever the slot has now. The peripheral counts as used.
    pub fn resource(&self, resource: &str, tag: &str, slot: &str) -> Availability<'_> {
        let is_other = |claim: &Claim<'_>| {
            claim.resource == resource && !(claim.peripheral.is(tag) && claim.slot == slot)
        };
        self.find(tag, |peripheral| peripheral.claims().any(|c| is_other(&c)))
    }

    /// Returns the peripheral that a conflict of the resource in the slot `slot` of the
    /// peripheral `tag` is with. One with the same instance is left out, as in
    /// [`conflicts`](Self::conflicts).
    pub fn rival(
        &self,
        resource: &str,
        tag: &str,
        slot: &str,
        instance: Option<&str>,
    ) -> Option<&AllocatedPeripheral> {
        self.in_use().find(|peripheral| {
            let is_own = peripheral.is(tag);
            let mut claims = peripheral.claims();
            (is_own || peripheral.instance() != instance)
                && claims.any(|claim| claim.resource == resource && !(is_own && claim.slot == slot))
        })
    }

    /// Returns whether the peripheral `tag` of a block can have an instance, whatever its
    /// resources.
    pub fn instance(&self, instance: &str, tag: &str) -> Availability<'_> {
        self.find(tag, |peripheral| {
            !peripheral.is(tag) && peripheral.instance() == Some(instance)
        })
    }

    /// Returns the slot of an instance that keeps the peripheral `tag` from having it,
    /// with a peripheral that is in the way: the slot needs a resource, and each one that
    /// it accepts is in use.
    pub fn obstacle<'c>(
        &self,
        instance: &'c Instance,
        tag: &str,
    ) -> Option<(&'c str, &AllocatedPeripheral)> {
        instance.slots().find_map(|(slot, accepted)| {
            let mut user = None;
            for resource in accepted {
                let Resource::Claimed(name) = resource else {
                    return None;
                };
                let mut others = self.peripherals.iter();
                // The slots of the peripheral itself are free again with another instance.
                let other = others.find(|p| {
                    !p.is(tag) && p.is_used() && p.claims().any(|claim| claim.resource == name)
                })?;
                user = user.or(Some(other));
            }
            user.map(|user| (slot.name.as_str(), user))
        })
    }

    fn find(
        &self,
        tag: &str,
        mut has: impl FnMut(&AllocatedPeripheral) -> bool,
    ) -> Availability<'_> {
        let mut idle = Availability::Free;
        for peripheral in self.peripherals.iter().filter(|p| has(p)) {
            if peripheral.is_used() || peripheral.is(tag) {
                return Availability::Used(peripheral);
            }
            idle = Availability::Idle(peripheral);
        }
        idle
    }
}

impl AllocatedPeripheral {
    /// Returns whether the peripheral is the one of the blocks under a tag.
    fn is(&self, tag: &str) -> bool {
        !self.is_of_device() && self.tag == tag
    }

    fn is_of_device(&self) -> bool {
        matches!(self.owner, PeripheralOwner::Device { .. })
    }

    /// Returns whether its resources count.
    pub fn is_used(&self) -> bool {
        self.is_of_device() || !self.uses().is_empty()
    }

    /// Returns the arguments of blocks that name the peripheral, in the order of the
    /// graph file. More than one is an error.
    pub fn uses(&self) -> &[PeripheralUse] {
        match &self.owner {
            PeripheralOwner::Device { .. } => &[],
            PeripheralOwner::Board { uses } | PeripheralOwner::Project { uses, .. } => uses,
        }
    }

    /// Returns what the first module that uses the peripheral asks.
    fn demand(&self) -> Demand {
        match &self.owner {
            PeripheralOwner::Device { demand } => *demand,
            PeripheralOwner::Board { .. } | PeripheralOwner::Project { .. } => {
                let first = self.uses().first();
                first.map_or(Demand::Unknown, |first| first.demand)
            }
        }
    }

    /// Returns the name of the instance; `None` with an error in the hardware file.
    pub fn instance(&self) -> Option<&str> {
        self.parts.as_ref().map(|parts| parts.instance.as_str())
    }

    /// Returns the resources of the slots, whether they count or not.
    pub fn claims(&self) -> impl Iterator<Item = Claim<'_>> {
        let resources = self.parts.iter().flat_map(|parts| &parts.resources);
        resources.map(|own| Claim {
            resource: &own.resource,
            slot: &own.slot,
            peripheral: self,
        })
    }
}

impl PeripheralParts {
    fn new(wiring: &Wiring<'_>) -> Self {
        let slots = wiring.instance.slots().zip(&wiring.resources);
        let resources = slots.filter_map(|((slot, _), resource)| match resource {
            Resource::None(_) => None,
            Resource::Claimed(resource) => Some(SlotResource {
                slot: slot.name.clone(),
                resource: resource.clone(),
            }),
        });
        Self {
            instance: wiring.name.to_owned(),
            kind: wiring.instance.peripheral_type().name.clone(),
            shared: wiring.instance.shared(),
            interface: wiring.instance.peripheral_type().interface,
            resources: resources.collect(),
        }
    }
}

impl<'a> Party<'a> {
    fn new(parts: &'a PeripheralParts, peripheral: &'a AllocatedPeripheral) -> Self {
        Self {
            instance: &parts.instance,
            peripheral,
        }
    }

    /// Returns why the channel cannot have a rate and a mode beside another one of the
    /// timer.
    fn timer_clash(self, rate: Option<Rate>, mode: PulseMode, holder: Self) -> Option<Clash<'a>> {
        let Demand::Timer {
            rate: held_rate,
            mode: held,
        } = holder.peripheral.demand()
        else {
            return None;
        };
        let own = self;
        if mode != held {
            return Some(Clash::Mode {
                own,
                mode,
                holder,
                held,
            });
        }
        let (rate, held) = (rate?, held_rate?);
        (rate != held).then_some(Clash::Rate {
            own,
            rate,
            holder,
            held,
        })
    }
}

impl fmt::Display for Party<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let user = match self.peripheral.uses().first() {
            Some(found) => &found.block,
            None => &self.peripheral.tag,
        };
        write!(f, "{user} on {}", self.instance)
    }
}

impl fmt::Display for Clash<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rate {
                own,
                rate,
                holder,
                held,
            } => write!(
                f,
                "Different rates on one timer, {rate} Hz of {own}, {held} Hz of {holder}"
            ),
            Self::Mode {
                own,
                mode,
                holder,
                held,
            } => write!(
                f,
                "Different modes on one timer, {mode} of {own}, {held} of {holder}"
            ),
            Self::Interrupt { own, holder } => {
                write!(f, "Duplicate edge interrupt of {own}, also of {holder}")
            }
            Self::Interrupts { own, limit } => {
                write!(
                    f,
                    "Too many edge interrupts with {own}, expected at most {limit}"
                )
            }
        }
    }
}

impl Demand {
    /// Reads what a module asks through an argument. `value` gives the ints of the block by
    /// the names of the arguments.
    pub(super) fn of(request: &PeripheralRequest, value: impl FnOnce(&str) -> Option<i32>) -> Self {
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

/// Returns the int of a constant of a block, given or by default.
fn int_of(block: &Block, module: &Module, name: &str) -> Option<i32> {
    match block.arguments.get(name).map(|given| &given.value.value) {
        Some(ArgumentValue::Number(number)) => number.to_i32(),
        Some(_) => None,
        None => {
            let argument = module.arguments.iter().find(|a| a.name == name)?;
            match &argument.kind {
                ArgumentKind::Const(Constant::Int {
                    omission: Omission::Default(value),
                    ..
                }) => Some(*value),
                _ => None,
            }
        }
    }
}

/// Returns the arguments of the blocks of the top graph that name a peripheral which they
/// accept, by tag, each list in the order of the file. Other graphs have no hardware
/// blocks: one there is an error, and does not use its peripheral.
fn uses(
    top: &Graph,
    catalog: &Export,
    peripherals: &Peripherals<'_>,
) -> BTreeMap<String, Vec<PeripheralUse>> {
    let mut found = Vec::new();
    for block in &top.blocks {
        let BlockKind::Module(module) = &block.kind else {
            continue;
        };
        let Some(module) = catalog.modules.get(&module.value) else {
            continue;
        };
        for argument in &module.arguments {
            if let ArgumentKind::Peripheral { request, .. } = &argument.kind
                && let Some(given) = block.arguments.get(&argument.name)
                && let ArgumentValue::Text(tag) = &given.value.value
                && peripherals.check(tag, request.filter()).is_ok()
            {
                let usage = PeripheralUse {
                    block: block.name().to_owned(),
                    argument: argument.name.clone(),
                    demand: Demand::of(request, |name| int_of(block, module, name)),
                };
                found.push((given.value.span.map(|span| span.start), tag, usage));
            }
        }
    }
    found.sort_by_key(|(start, ..)| *start);
    let mut uses: BTreeMap<String, Vec<PeripheralUse>> = BTreeMap::new();
    for (_, tag, usage) in found {
        uses.entry(tag.clone()).or_default().push(usage);
    }
    uses
}
