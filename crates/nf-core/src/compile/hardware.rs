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

use super::design::{Argument, Block, Draft};
use super::device::{Internal, Wiring};
use crate::catalog::{self, Export, InterfaceType, Resource};
use crate::diagnostic::{Diagnostic, Severity};
use crate::model::{self, File, LoadedProject};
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

/// Argument of a block that uses a peripheral.
struct Use<'d, 'p> {
    block: &'d Block<'p, Option<Argument<'p>>>,
    argument: &'p catalog::Argument,
    tag: &'p str,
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

    /// Returns whether a peripheral has the tag.
    pub(super) fn contains(&self, tag: &str) -> bool {
        self.tags.contains_key(tag)
    }

    /// Returns the interface of a peripheral; `None` when it is not known.
    pub(super) fn interface(&self, tag: &str) -> Option<InterfaceType> {
        let wiring = self.tags.get(tag)?.wiring()?;
        Some(wiring.instance.peripheral_type().interface)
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

    /// Checks that one argument uses a tag, and one tag in use a resource.
    pub(super) fn check_use(
        &self,
        draft: &Draft<'p>,
        internal: &Internal<'p>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let mut in_use: BTreeMap<&str, Use<'_, 'p>> = BTreeMap::new();
        for found in uses(draft) {
            match in_use.get(found.tag) {
                Some(first) => {
                    let headline =
                        format!("Duplicate use of {}, also in {}", found.tag, first.name());
                    diagnostics.push(found.error(headline));
                }
                None => drop(in_use.insert(found.tag, found)),
            }
        }

        let mut claims: BTreeMap<&Resource, String> = internal.claims().into_iter().collect();
        // Errors are in the hardware file where possible: the tags of the
        // board come first.
        for (tag, found) in &in_use {
            if let Some(Peripheral::Board(wiring)) = self.tags.get(*tag) {
                for resource in wiring.claimed() {
                    if let Some(other) = claims.get(resource) {
                        diagnostics.push(found.error(duplicate_resource(resource, other)));
                    } else {
                        claims.insert(resource, (*tag).to_owned());
                    }
                }
            }
        }
        let Some(file) = self.file else { return };
        let peripherals = file.content().peripherals.iter();
        let mut peripherals: Vec<_> = peripherals
            .filter(|item| in_use.contains_key(item.name.value.as_str()))
            .collect();
        peripherals.sort_by_key(|item| item.node.span.map(|span| span.start));
        for item in peripherals {
            let Some((_, wiring)) = self.assigned(&item.name.value) else {
                continue;
            };
            for resource in wiring.claimed() {
                let Some(other) = claims.get(resource) else {
                    claims.insert(resource, item.name.value.to_string());
                    continue;
                };
                let mut slots = item.slots.iter();
                let slot = slots.rfind(|slot| resource.is_named(&slot.resource.value));
                let place = slot.map_or(item.name.span, |slot| slot.resource.span);
                let headline = duplicate_resource(resource, other);
                diagnostics.push(file.error(place, HARDWARE, headline));
            }
        }
    }

    /// Reports the peripherals of the hardware file that no block uses. The
    /// project has no errors.
    pub(super) fn report_unused(&self, draft: &Draft<'p>, diagnostics: &mut Vec<Diagnostic>) {
        let Some(file) = self.file else { return };
        let uses = uses(draft);
        for item in &file.content().peripherals {
            let tag = &item.name.value;
            if !uses.iter().any(|found| *tag == found.tag) {
                let headline = format!("Unused peripheral {tag}");
                let place = item.name.span;
                diagnostics.push(file.diagnostic(place, Severity::Info, "hardware info", headline));
            }
        }
    }
}

fn duplicate_resource(resource: &Resource, tag: &str) -> String {
    format!("Duplicate resource {resource}, also in {tag}")
}

/// Returns the uses of peripherals in the order of the graph file.
fn uses<'d, 'p>(draft: &'d Draft<'p>) -> Vec<Use<'d, 'p>> {
    let mut uses = Vec::new();
    for block in &draft.blocks {
        for (argument, value) in block.given() {
            if let Argument::Peripheral(tag) = value {
                uses.push(Use {
                    block,
                    argument,
                    tag,
                });
            }
        }
    }
    uses.sort_by_key(|found| found.block.argument_span(found.argument).map(|s| s.start));
    uses
}

impl Use<'_, '_> {
    fn name(&self) -> &str {
        &self.block.name
    }

    fn error(&self, headline: String) -> Diagnostic {
        let place = self.block.argument_span(self.argument);
        self.block.origin.graph.error(place, HARDWARE, headline)
    }
}

/// Finds the instance and the resources of a peripheral. Reports what the
/// target does not have.
fn wiring<'p>(
    file: &File<model::Hardware>,
    item: &model::Peripheral,
    catalog: &'p Export,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Wiring<'p>> {
    let name = &item.instance.value;
    let mut error = |span, headline| diagnostics.push(file.error(span, HARDWARE, headline));
    let Some(instance) = catalog.hardware.instance(name) else {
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
        instance,
        resources,
    })
}
