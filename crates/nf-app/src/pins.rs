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

//! Peripherals of the hardware blocks: what an argument can have, and the edits that give
//! it an instance, pins and DMA streams.
//!
//! The rules are those of the compiler, by its [`Allocation`].

use std::cmp::Ordering;
use std::collections::BTreeMap;

use nf_core::catalog::{ArgumentKind, Demand, Instance, Mismatch, PeripheralFilter, Resource};
use nf_core::compile::{
    AllocatedPeripheral, Allocation, Availability, Party, PeripheralUse, demand,
};
use nf_core::model::{self, ArgumentValue, BlockKind, Name, Named};

use crate::command::Command;
use crate::copy::free_name;
use crate::revision::Revisions;
use crate::snapshot::Snapshot;

/// Peripheral that an argument of a block of the top graph names.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NamedPeripheral<'a> {
    /// The block does not give the argument, or not as a name.
    Unset,
    /// Neither the hardware file nor the board has the tag.
    Unknown { tag: &'a str },
    /// Peripheral of the board.
    Board(&'a AllocatedPeripheral),
    /// Node of the hardware file.
    Project(&'a model::Peripheral),
}

/// Peripheral that an argument can name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TagChoice<'a> {
    pub peripheral: &'a AllocatedPeripheral,
    pub state: TagState<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TagState<'a> {
    Free,
    /// Unused, but another peripheral in use has its instance or one of its resources.
    Conflict {
        /// Name of the instance or of the resource.
        part: &'a str,
        with: &'a AllocatedPeripheral,
    },
    /// Unused, and its instance cannot share hardware with others in use.
    Mismatch(Mismatch<Party<'a>>),
    /// Another argument names it.
    Used(&'a PeripheralUse),
}

/// Instance of the chip that a peripheral can have.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InstanceChoice<'a> {
    pub name: &'a str,
    pub instance: &'a Instance,
    pub state: InstanceState<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InstanceState<'a> {
    Free,
    /// A peripheral has it that no block uses.
    Idle(&'a AllocatedPeripheral),
    Used(&'a AllocatedPeripheral),
    /// The slot needs a resource, and others use each one that it accepts.
    Blocked {
        slot: &'a str,
        by: &'a AllocatedPeripheral,
    },
    /// It cannot share hardware with others in use, such as a timer with another rate.
    Mismatch(Mismatch<Party<'a>>),
}

/// Resource that a slot accepts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResourceChoice<'a> {
    /// `None` for the choice to have no resource.
    pub resource: Option<&'a str>,
    pub state: Availability<'a>,
}

/// Use of a resource that the chip has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceFunction<'a> {
    pub instance: &'a str,
    pub slot: &'a str,
}

/// Batch that changes a peripheral. Without commands, the project has the choice already.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PeripheralEdit {
    pub commands: Vec<Command>,
    /// Revisions of the files that the choice depends on.
    pub revisions: Revisions,
    /// Resources that slots lose with their instance.
    pub changes: Vec<SlotChange>,
}

/// Slot whose resource the new instance does not accept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotChange {
    pub peripheral: String,
    pub slot: String,
    pub from: String,
    /// `None` when the slot is empty now.
    pub to: Option<String>,
}

/// Argument of a block of the top graph that takes a peripheral.
#[derive(Debug, Clone, Copy)]
struct Site<'a> {
    block: &'a model::Block,
    argument: &'a str,
    accepts: PeripheralFilter,
    /// What the module asks of the hardware that the peripheral shares.
    demand: Demand,
    /// Whether the module takes no other peripheral.
    is_only: bool,
}

type Slots = BTreeMap<Name, Name>;

impl<'a> NamedPeripheral<'a> {
    /// Returns the tag; `None` when the block does not give one.
    pub fn tag(self) -> Option<&'a str> {
        match self {
            Self::Unset => None,
            Self::Unknown { tag } => Some(tag),
            Self::Board(peripheral) => Some(&peripheral.tag),
            Self::Project(item) => Some(item.name()),
        }
    }

    /// Returns the name of the instance, which the chip may not have.
    pub fn instance(self) -> Option<&'a str> {
        match self {
            Self::Unset | Self::Unknown { .. } => None,
            Self::Board(found) => found.instance(),
            Self::Project(item) => Some(&item.instance.value),
        }
    }

    /// Returns the slots with a resource, each as the file has it.
    pub fn slots(self) -> Vec<(&'a str, &'a str)> {
        match self {
            Self::Unset | Self::Unknown { .. } => Vec::new(),
            Self::Board(peripheral) => {
                let claims = peripheral.claims();
                claims.map(|claim| (claim.slot, claim.resource)).collect()
            }
            Self::Project(item) => {
                let slots = item.slots.iter();
                let slots = slots.map(|slot| (slot.slot.as_str(), slot.resource.value.as_str()));
                slots.collect()
            }
        }
    }

    fn named_slots(self) -> Slots {
        let slots = self.slots().into_iter();
        let slots = slots.filter_map(|(slot, own)| Some((Name::new(slot)?, Name::new(own)?)));
        slots.collect()
    }
}

impl Snapshot {
    /// Returns what the argument of a block of the top graph names; `None` when the block
    /// has no such argument for a peripheral.
    pub fn named_peripheral(&self, block: &str, argument: &str) -> Option<NamedPeripheral<'_>> {
        Some(self.named(&self.hardware_site(block, argument)?))
    }

    /// Lists what the arguments of a block of the top graph name, by the arguments that
    /// take a peripheral, in the order of the module.
    pub fn named_peripherals(&self, block: &str) -> Vec<(&str, NamedPeripheral<'_>)> {
        let sites = self.hardware_sites(block).into_iter();
        sites
            .map(|site| (site.argument, self.named(&site)))
            .collect()
    }

    fn named<'a>(&'a self, site: &Site<'a>) -> NamedPeripheral<'a> {
        let given = site.block.arguments.get(site.argument);
        let Some(ArgumentValue::Text(tag)) = given.map(|given| &given.value.value) else {
            return NamedPeripheral::Unset;
        };
        let file = self.project().hardware();
        if let Some(item) = file.and_then(|file| file.content().peripherals.get(tag)) {
            return NamedPeripheral::Project(item);
        }
        let board = self.allocation().peripheral(tag);
        board.map_or(NamedPeripheral::Unknown { tag }, NamedPeripheral::Board)
    }

    fn hardware_site(&self, block: &str, argument: &str) -> Option<Site<'_>> {
        let mut sites = self.hardware_sites(block).into_iter();
        sites.find(|site| site.argument == argument)
    }

    /// Returns the arguments for a peripheral, none for a block of an unknown module.
    fn hardware_sites(&self, block: &str) -> Vec<Site<'_>> {
        let Some(block) = self.project().top().content().blocks.get(block) else {
            return Vec::new();
        };
        let BlockKind::Module(module) = &block.kind else {
            return Vec::new();
        };
        let Some(module) = self.project().catalog().modules.get(&module.value) else {
            return Vec::new();
        };
        let peripherals = module.arguments.iter().filter_map(|a| match &a.kind {
            ArgumentKind::Peripheral { request, .. } => {
                let demand = demand(block, module, request);
                Some((a.name.as_str(), request.filter(), demand))
            }
            _ => None,
        });
        let peripherals: Vec<_> = peripherals.collect();
        let is_only = peripherals.len() == 1;
        let sites = peripherals
            .into_iter()
            .map(|(argument, accepts, demand)| Site {
                block,
                argument,
                accepts,
                demand,
                is_only,
            });
        sites.collect()
    }

    /// Lists the peripherals of a type that the argument of a block accepts: free ones,
    /// then those with a conflict, then those that other arguments name, each group in
    /// natural order.
    pub fn tag_choices(&self, block: &str, argument: &str) -> Vec<TagChoice<'_>> {
        let Some(site) = self.hardware_site(block, argument) else {
            return Vec::new();
        };
        let allocation = self.allocation();
        let fitting = allocation.of_blocks().filter(|peripheral| {
            let interface = self.interface(peripheral);
            interface.is_some_and(|interface| site.accepts.accepts(interface))
        });
        let mut choices: Vec<_> = fitting
            .map(|peripheral| {
                let is_other = |u: &&PeripheralUse| u.block != block || u.argument != argument;
                let state = match peripheral.uses().iter().find(is_other) {
                    Some(other) => TagState::Used(other),
                    None => conflict(allocation, peripheral)
                        .or_else(|| self.mismatch(peripheral, site.demand))
                        .unwrap_or(TagState::Free),
                };
                TagChoice { peripheral, state }
            })
            .collect();
        let rank = |choice: &TagChoice<'_>| match choice.state {
            TagState::Free => 0,
            TagState::Conflict { .. } | TagState::Mismatch(_) => 1,
            TagState::Used(_) => 2,
        };
        choices.sort_by(|a, b| {
            let names = || natural(&a.peripheral.tag, &b.peripheral.tag);
            rank(a).cmp(&rank(b)).then_with(names)
        });
        choices
    }

    /// Returns why a peripheral that no other argument names cannot share its hardware.
    fn mismatch<'a>(
        &'a self,
        own: &'a AllocatedPeripheral,
        demand: Demand,
    ) -> Option<TagState<'a>> {
        let name = own.instance()?;
        let instance = self.project().catalog().hardware.instance(name)?;
        let found = self
            .allocation()
            .mismatch(name, instance, &own.tag, demand)?;
        Some(TagState::Mismatch(found))
    }

    /// Returns the interface of a peripheral, also of one with an error in its slots.
    fn interface(&self, found: &AllocatedPeripheral) -> Option<nf_core::catalog::InterfaceType> {
        if let Some(parts) = &found.parts {
            return Some(parts.interface);
        }
        let item = self
            .project()
            .hardware()?
            .content()
            .peripherals
            .get(&found.tag)?;
        let hardware = &self.project().catalog().hardware;
        let instance = hardware.instance(&item.instance.value)?;
        Some(instance.peripheral_type().interface)
    }

    /// Lists the instances of the chip that the argument of a block accepts: free ones,
    /// then the others, each group in natural order.
    pub fn instance_choices(&self, block: &str, argument: &str) -> Vec<InstanceChoice<'_>> {
        let Some(site) = self.hardware_site(block, argument) else {
            return Vec::new();
        };
        let tag = self.named(&site).tag().unwrap_or_default();
        let allocation = self.allocation();
        let instances = self.project().catalog().hardware.instances();
        let fitting = instances
            .filter(|(_, instance)| site.accepts.accepts(instance.peripheral_type().interface));
        let mut choices: Vec<_> = fitting
            .map(|(name, instance)| {
                let state = match allocation.instance(name, tag) {
                    Availability::Used(by) => InstanceState::Used(by),
                    free => {
                        let mismatch = allocation.mismatch(name, instance, tag, site.demand);
                        match (allocation.obstacle(instance, tag), mismatch, free) {
                            (Some((slot, by)), ..) => InstanceState::Blocked { slot, by },
                            (None, Some(found), _) => InstanceState::Mismatch(found),
                            (None, None, Availability::Idle(by)) => InstanceState::Idle(by),
                            (None, None, _) => InstanceState::Free,
                        }
                    }
                };
                InstanceChoice {
                    name,
                    instance,
                    state,
                }
            })
            .collect();
        choices.sort_by(|a, b| {
            let is_taken = |c: &InstanceChoice<'_>| !c.state.is_available();
            let names = || natural(a.name, b.name);
            is_taken(a).cmp(&is_taken(b)).then_with(names)
        });
        choices
    }

    /// Lists what a slot of the instance of the argument accepts: no resource where the
    /// slot can be empty, then free ones, then the others, each group in natural order.
    pub fn resource_choices(
        &self,
        block: &str,
        argument: &str,
        slot: &str,
    ) -> Vec<ResourceChoice<'_>> {
        let Some(site) = self.hardware_site(block, argument) else {
            return Vec::new();
        };
        let named = self.named(&site);
        let hardware = &self.project().catalog().hardware;
        let instance = named.instance().and_then(|name| hardware.instance(name));
        let tag = named.tag().unwrap_or_default();
        let accepted = instance.and_then(|instance| accepted(instance, slot));
        let mut choices: Vec<_> = accepted
            .unwrap_or_default()
            .iter()
            .map(|resource| match resource {
                Resource::None(_) => ResourceChoice {
                    resource: None,
                    state: Availability::Free,
                },
                Resource::Claimed(name) => ResourceChoice {
                    resource: Some(name),
                    state: self.allocation().resource(name, tag, slot),
                },
            })
            .collect();
        choices.sort_by(|a, b| {
            let rank = |choice: &ResourceChoice<'_>| {
                let is_used = matches!(choice.state, Availability::Used(_));
                (is_used, choice.resource.is_some())
            };
            let names = || {
                let (a, b) = (a.resource, b.resource);
                natural(a.unwrap_or_default(), b.unwrap_or_default())
            };
            rank(a).cmp(&rank(b)).then_with(names)
        });
        choices
    }

    /// Lists what the chip can use each resource for.
    pub fn resource_functions(&self) -> BTreeMap<&str, Vec<ResourceFunction<'_>>> {
        let mut functions: BTreeMap<&str, Vec<ResourceFunction<'_>>> = BTreeMap::new();
        for (name, instance) in self.project().catalog().hardware.instances() {
            for (slot, accepted) in instance.slots() {
                for resource in accepted {
                    if let Resource::Claimed(resource) = resource {
                        functions
                            .entry(resource)
                            .or_default()
                            .push(ResourceFunction {
                                instance: name,
                                slot: &slot.name,
                            });
                    }
                }
            }
        }
        for uses in functions.values_mut() {
            uses.sort_by(|a, b| natural(a.instance, b.instance));
        }
        functions
    }

    /// Returns the revisions of the top graph and of the hardware file.
    pub fn hardware_revisions(&self) -> Revisions {
        let hardware = self.project().hardware().map(|file| file.path());
        let paths = hardware.into_iter().chain([self.project().top().path()]);
        let revision = |path: &str| Some((path.to_owned(), self.revision(path)?));
        paths.filter_map(revision).collect()
    }

    /// Returns the batch that lets the argument of a block name `tag`; `None` as `tag`
    /// takes the argument away. The peripheral that it named stays in the file.
    pub fn choose_tag(&self, block: &Name, argument: &Name, tag: Option<&Name>) -> PeripheralEdit {
        let site = self.hardware_site(block, argument);
        let present = site.and_then(|site| self.named(&site).tag());
        if present == tag.map(Name::as_str) {
            return self.peripheral_edit(Vec::new());
        }
        self.peripheral_edit(vec![self.argument_command(block, argument, tag)])
    }

    fn argument_command(&self, block: &Name, argument: &Name, tag: Option<&Name>) -> Command {
        let graph = self.project().top().path().to_owned();
        let (block, arg) = (block.clone(), argument.clone());
        match tag {
            Some(tag) => Command::SetArg {
                graph,
                block,
                arg,
                value: ArgumentValue::Text(tag.to_string()),
            },
            None => Command::ClearArg { graph, block, arg },
        }
    }

    /// Returns the batch that gives the peripheral of an argument an instance.
    ///
    /// A slot keeps a resource that the instance accepts under the same name of a slot. Of
    /// the others, one that needs a resource gets it when the instance accepts exactly one.
    /// The rest are empty: any other resource would be a guess.
    ///
    /// Without a tag, the block gets a new peripheral with a name after the block. A
    /// peripheral of the board gets a node in the hardware file, which replaces it.
    pub fn choose_instance(
        &self,
        block: &Name,
        argument: &Name,
        instance: &Name,
    ) -> PeripheralEdit {
        let hardware = &self.project().catalog().hardware;
        let found = hardware.instance(instance);
        let (Some(site), Some(found)) = (self.hardware_site(block, argument), found) else {
            return self.peripheral_edit(Vec::new());
        };
        let named = self.named(&site);
        if named.instance() == Some(instance) {
            return self.peripheral_edit(Vec::new());
        }
        let slots = fill(found, &named.named_slots());
        let mut commands = Vec::new();
        let tag = match named.tag() {
            // A tag of a graph file can have text that is no name.
            Some(tag) => Name::new(tag),
            None => None,
        };
        let is_new = tag.is_none();
        let Some(tag) = tag.or_else(|| self.new_tag(&site)) else {
            return self.peripheral_edit(Vec::new());
        };
        let before = named.named_slots();
        commands.push(if let NamedPeripheral::Project(_) = named {
            let removed = before.keys().filter(|slot| !slots.contains_key(*slot));
            let removed = removed.map(|slot| (slot.clone(), None));
            let set = slots
                .iter()
                .filter(|(slot, own)| before.get(*slot) != Some(*own));
            let set = set.map(|(slot, own)| (slot.clone(), Some(own.clone())));
            Command::ChangePeripheral {
                name: tag.clone(),
                instance: Some(instance.clone()),
                slot: removed.chain(set).collect(),
            }
        } else {
            Command::AddPeripheral {
                name: tag.clone(),
                instance: instance.clone(),
                slot: slots.clone(),
            }
        });
        if is_new {
            commands.push(self.argument_command(block, argument, Some(&tag)));
        }
        let changed = before
            .iter()
            .filter(|(slot, own)| slots.get(*slot) != Some(*own));
        let changes = changed.map(|(slot, from)| SlotChange {
            peripheral: tag.to_string(),
            slot: slot.to_string(),
            from: from.to_string(),
            to: slots.get(slot).map(ToString::to_string),
        });
        PeripheralEdit {
            changes: changes.collect(),
            ..self.peripheral_edit(commands)
        }
    }

    /// Returns the batch that gives a slot of the peripheral of an argument a resource, or
    /// none. A peripheral of the board gets a node in the hardware file, which replaces it.
    pub fn choose_resource(
        &self,
        block: &Name,
        argument: &Name,
        slot: &Name,
        resource: Option<&Name>,
    ) -> PeripheralEdit {
        let named = self.named_peripheral(block, argument);
        let named = named.unwrap_or(NamedPeripheral::Unset);
        let mut slots = named.named_slots();
        let names = (named.tag(), named.instance());
        let (Some(tag), Some(instance)) = (names.0.and_then(Name::new), names.1) else {
            return self.peripheral_edit(Vec::new());
        };
        if slots.get(slot) == resource {
            return self.peripheral_edit(Vec::new());
        }
        let command = if let NamedPeripheral::Project(_) = named {
            Some(Command::ChangePeripheral {
                name: tag,
                instance: None,
                slot: BTreeMap::from([(slot.clone(), resource.cloned())]),
            })
        } else {
            match resource {
                Some(resource) => drop(slots.insert(slot.clone(), resource.clone())),
                None => drop(slots.remove(slot)),
            }
            Name::new(instance).map(|instance| Command::AddPeripheral {
                name: tag,
                instance,
                slot: slots,
            })
        };
        self.peripheral_edit(command.into_iter().collect())
    }

    /// Returns the batch that takes a peripheral out of the hardware file. A block that
    /// uses it makes the command fail.
    pub fn remove_peripheral(&self, tag: &Name) -> PeripheralEdit {
        self.peripheral_edit(vec![Command::RemovePeripheral { name: tag.clone() }])
    }

    fn peripheral_edit(&self, commands: Vec<Command>) -> PeripheralEdit {
        PeripheralEdit {
            commands,
            revisions: self.hardware_revisions(),
            changes: Vec::new(),
        }
    }

    /// Returns a free tag for a new peripheral of an argument.
    fn new_tag(&self, site: &Site<'_>) -> Option<Name> {
        let block = site.block.name();
        let name = if site.is_only {
            block.to_owned()
        } else {
            format!("{block}_{}", site.argument)
        };
        let known = self.allocation().peripherals();
        free_name(&name, "peripheral", |name| {
            known.iter().all(|p| p.tag != name)
        })
    }
}

/// Returns the resources that a slot of an instance accepts.
fn accepted<'a>(instance: &'a Instance, slot: &str) -> Option<&'a [Resource]> {
    let mut slots = instance.slots();
    let (_, accepted) = slots.find(|(own, _)| own.name == slot)?;
    Some(accepted)
}

/// Returns the resources of an instance that takes the place of another one with the
/// resources `before`.
fn fill(instance: &Instance, before: &Slots) -> Slots {
    let slots = instance.slots().filter_map(|(slot, accepted)| {
        let slot = Name::new(&slot.name)?;
        let kept = before.get(&slot);
        let kept = kept.filter(|own| accepted.iter().any(|r| r.is_named(own)));
        let resource = match (kept, accepted) {
            (Some(kept), _) => kept.clone(),
            (None, [Resource::Claimed(only)]) => Name::new(only)?,
            (None, _) => return None,
        };
        Some((slot, resource))
    });
    slots.collect()
}

fn conflict<'a>(allocation: &'a Allocation, own: &'a AllocatedPeripheral) -> Option<TagState<'a>> {
    let conflict = |part, state| match state {
        Availability::Used(with) => Some(TagState::Conflict { part, with }),
        Availability::Free | Availability::Idle(_) => None,
    };
    let instance = own.instance();
    let instance = instance.and_then(|name| conflict(name, allocation.instance(name, &own.tag)));
    instance.or_else(|| {
        own.claims().find_map(|claim| {
            let state = allocation.resource(claim.resource, &own.tag, claim.slot);
            conflict(claim.resource, state)
        })
    })
}

impl InstanceState<'_> {
    /// Returns whether the compiler and the firmware take the instance.
    pub fn is_available(self) -> bool {
        matches!(self, Self::Free | Self::Idle(_))
    }
}

/// Compares names with their numbers as numbers: `pin_a2` is before `pin_a10`.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut left, mut right) = (a, b);
    loop {
        let (Some(one), Some(other)) = (left.chars().next(), right.chars().next()) else {
            // Names that differ in leading zeros only have an order as well.
            return left.len().cmp(&right.len()).then_with(|| a.cmp(b));
        };
        let order = if one.is_ascii_digit() && other.is_ascii_digit() {
            let (one, other) = (number(&mut left), number(&mut right));
            one.len().cmp(&other.len()).then_with(|| one.cmp(other))
        } else {
            left = &left[one.len_utf8()..];
            right = &right[other.len_utf8()..];
            one.cmp(&other)
        };
        if order.is_ne() {
            return order;
        }
    }
}

/// Takes the digits from the start of a text and returns them without leading zeros.
fn number<'a>(text: &mut &'a str) -> &'a str {
    let is_digit = |c: char| c.is_ascii_digit();
    let end = text.find(|c| !is_digit(c)).unwrap_or(text.len());
    let (digits, rest) = text.split_at(end);
    *text = rest;
    digits.trim_start_matches('0')
}
