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

//! Peripherals of the project: the hardware file, and the `per` lines of the
//! defaults of the board.

use std::collections::BTreeMap;

use nf_kdl::Span;

use super::allocation::{
    AllocatedPeripheral, Allocation, Conflict, PeripheralOwner, PeripheralUse,
};
use super::device::{Internal, Wiring};
use crate::catalog::{Export, InterfaceType, PeripheralFilter, Resource};
use crate::diagnostic::{Diagnostic, Severity};
use crate::model::{self, File, LoadedProject, Named};
use crate::reader::HARDWARE;

/// Peripherals by tag.
pub(super) struct Peripherals<'p> {
    file: Option<&'p File<model::Hardware>>,
    tags: BTreeMap<String, Peripheral<'p>>,
}

/// What a tag stands for.
pub(super) enum Peripheral<'p> {
    /// Node of the hardware file. `wiring` is `None` when it has an error.
    Project {
        item: &'p model::Peripheral,
        wiring: Option<Wiring<'p>>,
    },
    /// `per` line of the defaults of the board.
    Board(Wiring<'p>),
}

impl<'p> Peripheral<'p> {
    fn wiring(&self) -> Option<&Wiring<'p>> {
        match self {
            Self::Project { wiring, .. } => wiring.as_ref(),
            Self::Board(wiring) => Some(wiring),
        }
    }
}

/// Reason why an argument cannot name a tag.
pub(super) enum TagError {
    Unknown,
    /// The peripheral has another interface.
    Type(InterfaceType),
}

impl<'p> Peripherals<'p> {
    /// Reads the peripherals and checks those of the hardware file, used or
    /// not.
    pub(super) fn read(
        project: &'p LoadedProject,
        internal: &Internal<'p>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Self {
        let board = internal.board_peripherals().into_iter();
        let mut tags: BTreeMap<_, _> = board
            .map(|(tag, wiring)| (tag, Peripheral::Board(wiring)))
            .collect();
        let file = project.hardware();
        if let Some(file) = file {
            for item in &file.content().peripherals {
                let count = diagnostics.len();
                let wiring = wiring(file, item, project.catalog(), diagnostics);
                let wiring = wiring.filter(|_| diagnostics.len() == count);
                let peripheral = Peripheral::Project { item, wiring };
                tags.insert(item.name.value.to_string(), peripheral);
            }
        }
        Self { file, tags }
    }

    /// Checks that an argument which accepts `accepts` can name a tag. A peripheral with
    /// an error passes, as its type is not known.
    pub(super) fn check(&self, tag: &str, accepts: PeripheralFilter) -> Result<(), TagError> {
        let peripheral = self.tags.get(tag).ok_or(TagError::Unknown)?;
        let wiring = peripheral.wiring();
        match wiring.map(|wiring| wiring.instance.peripheral_type().interface) {
            Some(found) if !accepts.accepts(found) => Err(TagError::Type(found)),
            _ => Ok(()),
        }
    }

    /// Returns the node of the hardware file with its wiring for a tag; `None`
    /// for a peripheral of the board, whose line the device has.
    pub(super) fn assigned(&self, tag: &str) -> Option<(&'p model::Peripheral, &Wiring<'p>)> {
        match self.tags.get(tag)? {
            Peripheral::Project { item, wiring } => Some((item, wiring.as_ref()?)),
            Peripheral::Board(_) => None,
        }
    }

    pub(super) fn file(&self) -> Option<&'p File<model::Hardware>> {
        self.file
    }

    /// Returns the peripherals of the board that the hardware file does not replace,
    /// sorted by tag.
    pub(super) fn of_board(&self) -> impl Iterator<Item = (&str, &Wiring<'p>)> {
        self.tags.iter().filter_map(|(tag, found)| match found {
            Peripheral::Board(wiring) => Some((tag.as_str(), wiring)),
            Peripheral::Project { .. } => None,
        })
    }

    /// Returns the nodes of the hardware file, each with its wiring; `None` for one with
    /// an error.
    pub(super) fn of_project(
        &self,
    ) -> impl Iterator<Item = (&'p model::Peripheral, Option<&Wiring<'p>>)> {
        self.tags.values().filter_map(|found| match found {
            Peripheral::Project { item, wiring } => Some((*item, wiring.as_ref())),
            Peripheral::Board(_) => None,
        })
    }
}

/// Reports the conflicts of the peripherals in use, each at the later of its two users.
pub(super) fn check_use(
    project: &LoadedProject,
    allocation: &Allocation,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for conflict in allocation.conflicts() {
        diagnostics.extend(match conflict {
            Conflict::Use {
                peripheral,
                first,
                other,
            } => {
                let headline = format!(
                    "Duplicate use of {}, also in {}",
                    peripheral.tag, first.block
                );
                Some(use_error(project, other, headline))
            }
            Conflict::Instance {
                instance,
                peripheral,
                holder,
            } => {
                let headline = format!("Duplicate instance {instance}, also in {}", holder.tag);
                let place = |item: &model::Peripheral| item.instance.span;
                owner_error(project, peripheral, place, headline)
            }
            Conflict::Resource { claim, holder } => {
                let headline = format!(
                    "Duplicate resource {}, also in {}",
                    claim.resource, holder.tag
                );
                let place = |item: &model::Peripheral| {
                    let slot = item.slots.get(claim.slot);
                    slot.and_then(|slot| slot.resource.span)
                };
                owner_error(project, claim.peripheral, place, headline)
            }
            Conflict::Shared { peripheral, clash } => {
                let place = |item: &model::Peripheral| item.instance.span;
                owner_error(project, peripheral, place, clash.to_string())
            }
        });
    }
}

/// Builds an error at the argument that names a peripheral.
fn use_error(project: &LoadedProject, found: &PeripheralUse, headline: String) -> Diagnostic {
    let top = project.top();
    let block = top.content().blocks.get(&found.block);
    let argument = block.and_then(|block| block.arguments.get(&found.argument));
    top.error(argument.and_then(|a| a.value.span), HARDWARE, headline)
}

/// Builds an error at the `place` in the node of a peripheral, or at its use when the
/// project has no node of it. The files of the device are not those of the project.
fn owner_error(
    project: &LoadedProject,
    peripheral: &AllocatedPeripheral,
    place: impl Fn(&model::Peripheral) -> Option<Span>,
    headline: String,
) -> Option<Diagnostic> {
    match &peripheral.owner {
        PeripheralOwner::Device { .. } => None,
        PeripheralOwner::Board { uses } => {
            let found = uses.first()?;
            Some(use_error(project, found, headline))
        }
        PeripheralOwner::Project { .. } => {
            let file = project.hardware()?;
            let item = file.content().peripherals.get(&peripheral.tag);
            Some(file.error(item.and_then(place), HARDWARE, headline))
        }
    }
}

/// Reports the peripherals of the hardware file that no block uses. The project has no
/// errors.
pub(super) fn report_unused(
    project: &LoadedProject,
    allocation: &Allocation,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(file) = project.hardware() else {
        return;
    };
    for item in &file.content().peripherals {
        let tag = item.name();
        let found = allocation.peripheral(tag);
        if found.is_some_and(|peripheral| !peripheral.is_used()) {
            let headline = format!("Unused peripheral {tag}");
            let place = item.name.span;
            diagnostics.push(file.diagnostic(place, Severity::Info, "hardware info", headline));
        }
    }
}

/// Finds the instance and the resources of a peripheral. Reports what the
/// target does not have.
fn wiring<'p>(
    file: &File<model::Hardware>,
    item: &'p model::Peripheral,
    catalog: &'p Export,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Wiring<'p>> {
    let name = &item.instance.value;
    let mut error = |span, headline| diagnostics.push(file.error(span, HARDWARE, headline));
    let Some((name, instance)) = catalog.hardware.named_instance(name) else {
        error(item.instance.span, format!("Unknown instance {name}"));
        return None;
    };
    let kind = instance.peripheral_type();
    let mut has_unknown = false;
    for slot in &item.slots {
        if kind.slots.iter().all(|s| s.name != slot.slot.as_str()) {
            let headline = format!("Unknown slot {} of {}", slot.slot, kind.name);
            error(slot.resource.span, headline);
            has_unknown = true;
        }
    }
    let mut resources = Vec::new();
    for (slot, accepted) in instance.slots() {
        let given = item.slots.get(&slot.name);
        let resource = match given {
            Some(given) => accepted.iter().find(|r| r.is_named(&given.resource.value)),
            None => accepted.iter().find(|r| matches!(r, Resource::None(_))),
        };
        match (resource, given) {
            (Some(resource), _) => resources.push(resource),
            (None, Some(given)) => {
                let resource = &given.resource.value;
                let slot = &slot.name;
                let headline = format!("Invalid resource {resource} in slot {slot} of {name}");
                error(given.resource.span, headline);
            }
            // An unknown slot may be this one, misspelled.
            (None, None) if has_unknown => {}
            (None, None) => {
                let headline = format!("Missing slot {} of {name}", slot.name);
                error(item.node.span, headline);
            }
        }
    }
    Some(Wiring {
        name,
        instance,
        resources,
    })
}
