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

//! Fields of the peripheral of a hardware block: its tag, its instance on the chip, and
//! the pins and DMA streams of its slots.

use eframe::egui::{Label, RichText, Ui};
use nf_app::{InstanceState, NamedPeripheral, TagState};
use nf_core::catalog::{Instance, Mismatch, Resource, ResourceKind, Slot};
use nf_core::compile::{AllocatedPeripheral, Availability, Party};
use nf_core::model::{Block, Named};

use super::block::NONE;
use super::entry::{Outcome, Target, name};
use super::form::{Entry, Form, Hints, Shape, fact};

/// Shows the argument `argument` of a block of the top graph.
pub(super) fn argument(
    form: &mut Form<'_>,
    ui: &mut Ui,
    block: &Block,
    argument: &str,
    hints: Hints<'_>,
) {
    let picture = form.picture.clone();
    let project = picture.project();
    let Some(named) = project.named_peripheral(block.name(), argument) else {
        return;
    };
    let site = Site {
        block: block.name(),
        argument,
    };
    tag(form, ui, site, named, hints);
    // The fields below belong to the peripheral.
    ui.indent(argument, |ui| parts(form, ui, site, named));
}

/// Shows the instance and the slots of a peripheral, and what is wrong with it.
fn parts(form: &mut Form<'_>, ui: &mut Ui, site: Site<'_>, named: NamedPeripheral<'_>) {
    let picture = form.picture.clone();
    let project = picture.project();
    let argument = site.argument;
    let hardware = project.project().hardware();
    let Some(file) = hardware else {
        if let Some(instance) = named.instance() {
            fact(ui, "instance", &format!("Instance of {argument}"), instance);
        }
        note(
            ui,
            "Not available: project without hardware file",
            Tone::Weak,
        );
        return;
    };
    match named {
        NamedPeripheral::Unset => note(ui, "An instance makes a new peripheral", Tone::Weak),
        NamedPeripheral::Unknown { tag } => {
            let text = format!("Unknown peripheral {tag}: an instance adds it");
            note(ui, &text, Tone::Warning);
        }
        NamedPeripheral::Board(_) => {
            let text = format!(
                "Peripheral of the board. A change adds it to {}, which replaces the one of the board.",
                file.path()
            );
            note(ui, &text, Tone::Weak);
        }
        NamedPeripheral::Project(item) => {
            let hints = Hints {
                caption: "name",
                doc: "Tag in the hardware file, for every block that names the peripheral",
                ..Hints::default()
            };
            let target = Target::Peripheral(item.name().to_owned());
            let name = format!("Name of peripheral of {argument}");
            form.text(ui, &name, target, Shape::Line, hints);
        }
    }
    let found = named
        .tag()
        .and_then(|tag| project.allocation().peripheral(tag));
    let uses = found.into_iter().flat_map(AllocatedPeripheral::uses);
    let others = uses.filter(|u| u.block != site.block || u.argument != argument);
    let others: Vec<&str> = others.map(|other| other.block.as_str()).collect();
    if !others.is_empty() {
        let text = format!("Conflict: also used by {}", others.join(", "));
        note(ui, &text, Tone::Error);
    }
    instance(form, ui, site, named);
    if let (Some(tag), Some(instance)) = (named.tag(), named.instance())
        && let Availability::Used(by) = project.allocation().instance(instance, tag)
    {
        let text = format!("Conflict: {instance} also in {}", user(by));
        note(ui, &text, Tone::Error);
    }
    slots(form, ui, site, named);
}

/// Argument of a block.
#[derive(Clone, Copy)]
struct Site<'a> {
    block: &'a str,
    argument: &'a str,
}

fn tag(
    form: &mut Form<'_>,
    ui: &mut Ui,
    site: Site<'_>,
    named: NamedPeripheral<'_>,
    hints: Hints<'_>,
) {
    let Site { block, argument } = site;
    form.list(
        ui,
        &format!("Argument {argument}"),
        named.tag().unwrap_or(NONE),
        hints,
        |picture| {
            let none = Entry {
                text: NONE.to_owned(),
                note: String::new(),
                value: Some(None),
            };
            let choices = picture.project().tag_choices(block, argument);
            let choices = choices.into_iter().map(|choice| {
                let text = choice.peripheral.tag.clone();
                let instance = choice.peripheral.parts.as_ref();
                let instance = instance.map_or("", |parts| &parts.instance);
                let value = Some(Some(text.clone()));
                let (note, value) = match choice.state {
                    TagState::Free => (instance.to_owned(), value),
                    TagState::Conflict { part, with } => {
                        (format!("{part} also in {}", with.tag), value)
                    }
                    TagState::Mismatch(found) => (mismatch(&found), value),
                    TagState::Used(by) => (format!("used by {}", by.block), None),
                };
                Entry { text, note, value }
            });
            [none].into_iter().chain(choices).collect()
        },
        |picture, tag| {
            let tag = tag.as_deref().map(name).transpose()?;
            let (block, arg) = (name(block)?, name(argument)?);
            let edit = picture.project().choose_tag(&block, &arg, tag.as_ref());
            Ok(picture.edit_peripheral(format!("Set {argument} of {block}"), edit))
        },
    );
}

fn instance(form: &mut Form<'_>, ui: &mut Ui, site: Site<'_>, named: NamedPeripheral<'_>) {
    let Site { block, argument } = site;
    let picture = form.picture.clone();
    let hardware = &picture.project().project().catalog().hardware;
    let known = named.instance().and_then(|name| hardware.instance(name));
    let hints = Hints {
        caption: "instance",
        doc: known.map_or("", |instance| &instance.peripheral_type().doc),
        details: if named.instance().is_some() && known.is_none() {
            "not on this chip".to_owned()
        } else {
            String::new()
        },
        ..Hints::default()
    };
    form.list(
        ui,
        &format!("Instance of {argument}"),
        named.instance().unwrap_or(NONE),
        hints,
        |picture| {
            let choices = picture.project().instance_choices(block, argument);
            let entry = |choice: nf_app::InstanceChoice<'_>| {
                let text = choice.name.to_owned();
                let note = match choice.state {
                    InstanceState::Free => pins(choice.instance),
                    InstanceState::Idle(by) => format!("in unused {}", by.tag),
                    InstanceState::Used(by) => format!("used by {}", user(by)),
                    InstanceState::Blocked { slot, by } => {
                        format!("{slot} used by {}", user(by))
                    }
                    InstanceState::Mismatch(found) => mismatch(&found),
                };
                let is_available = choice.state.is_available();
                Entry {
                    value: is_available.then(|| text.clone()),
                    text,
                    note,
                }
            };
            choices.into_iter().map(entry).collect()
        },
        |picture, instance| {
            let (block, arg, instance) = (name(block)?, name(argument)?, name(&instance)?);
            let edit = picture.project().choose_instance(&block, &arg, &instance);
            let label = format!("Set instance of {argument} of {block}");
            Ok(picture.edit_peripheral(label, edit))
        },
    );
}

fn slots(form: &mut Form<'_>, ui: &mut Ui, site: Site<'_>, named: NamedPeripheral<'_>) {
    let picture = form.picture.clone();
    let hardware = &picture.project().project().catalog().hardware;
    let instance = named.instance().and_then(|name| hardware.instance(name));
    let given = named.slots();
    let known: Vec<_> = instance.into_iter().flat_map(Instance::slots).collect();
    let mut pins = known
        .iter()
        .filter(|(slot, _)| slot.kind == ResourceKind::Pin);
    let has_pin = |slot: &Slot| given.iter().any(|(own, _)| *own == slot.name);
    if pins.clone().next().is_some() && !pins.any(|(slot, _)| has_pin(slot)) {
        // The catalog does not say whether the module needs a pin: a servo does, and the timer
        // of a schedule does not.
        note(ui, "No pin assigned", Tone::Weak);
    }
    for (slot, accepted) in &known {
        let present = given.iter().find(|(own, _)| *own == slot.name);
        let present = present.map(|(_, resource)| *resource);
        let can_be_empty = accepted.iter().any(|r| matches!(r, Resource::None(_)));
        let hints = Hints {
            caption: &slot.name,
            doc: &slot.doc,
            details: if present.is_none() && !can_be_empty {
                slot.kind.as_str().to_owned()
            } else {
                String::new()
            },
            is_missing: present.is_none() && !can_be_empty,
            ..Hints::default()
        };
        resource(form, ui, site, &slot.name, present, hints);
        if let Some(present) = present {
            let is_accepted = accepted.iter().any(|r| r.is_named(present));
            if !is_accepted {
                let text = format!("Not accepted by {}", named.instance().unwrap_or_default());
                note(ui, &text, Tone::Error);
            }
            let tag = named.tag().unwrap_or_default();
            let allocation = picture.project().allocation();
            if let Some(by) = allocation.rival(present, tag, &slot.name, named.instance()) {
                let text = format!("Conflict: {present} also in {}", user(by));
                note(ui, &text, Tone::Error);
            }
        }
    }
    for (slot, present) in given {
        if known.iter().all(|(known, _)| known.name != slot) {
            let hints = Hints {
                caption: slot,
                details: "Unknown slot".to_owned(),
                ..Hints::default()
            };
            resource(form, ui, site, slot, Some(present), hints);
        }
    }
}

fn resource(
    form: &mut Form<'_>,
    ui: &mut Ui,
    site: Site<'_>,
    slot: &str,
    present: Option<&str>,
    hints: Hints<'_>,
) {
    let Site { block, argument } = site;
    form.list(
        ui,
        &format!("Slot {slot} of {argument}"),
        present.unwrap_or(NONE),
        hints,
        |picture| {
            let choices = picture.project().resource_choices(block, argument, slot);
            let entry = |choice: nf_app::ResourceChoice<'_>| {
                let resource = choice.resource.map(str::to_owned);
                let text = resource.clone().unwrap_or_else(|| NONE.to_owned());
                let (note, value) = match choice.state {
                    Availability::Free => (String::new(), Some(resource)),
                    Availability::Idle(by) => (format!("in unused {}", by.tag), Some(resource)),
                    Availability::Used(by) => (format!("used by {}", user(by)), None),
                };
                Entry { text, note, value }
            };
            let mut entries: Vec<_> = choices.into_iter().map(entry).collect();
            if entries.is_empty() {
                entries.push(Entry {
                    text: NONE.to_owned(),
                    note: "removes the slot".to_owned(),
                    value: Some(None),
                });
            }
            entries
        },
        |picture, resource| -> Outcome {
            let resource = resource.as_deref().map(name).transpose()?;
            let (block, arg, slot) = (name(block)?, name(argument)?, name(slot)?);
            let project = picture.project();
            let edit = project.choose_resource(&block, &arg, &slot, resource.as_ref());
            let label = format!("Set {slot} of {argument} of {block}");
            Ok(picture.edit_peripheral(label, edit))
        },
    );
}

/// Returns what uses a peripheral, for a list and a message: its tag, and its block when
/// the two differ.
pub(crate) fn user(peripheral: &AllocatedPeripheral) -> String {
    let tag = &peripheral.tag;
    match peripheral.uses() {
        [] => format!("{tag} of the device"),
        [first, ..] if first.block == *tag => tag.clone(),
        [first, ..] => format!("{tag} of {}", first.block),
    }
}

/// Returns for a list why an instance cannot share hardware with others in use.
fn mismatch(found: &Mismatch<Party<'_>>) -> String {
    match found {
        Mismatch::Rate { holder, held, .. } => {
            format!("timer at {held} Hz for {}", user(holder.peripheral))
        }
        Mismatch::Mode { holder, held, .. } => {
            format!("timer in mode {held} for {}", user(holder.peripheral))
        }
        Mismatch::Interrupt { holder } => {
            format!("edge interrupt used by {}", user(holder.peripheral))
        }
        Mismatch::Interrupts { .. } => "no edge interrupt left".to_owned(),
    }
}

/// Returns the pins of an instance for a list, cut after the first ones.
fn pins(instance: &Instance) -> String {
    const SHOWN: usize = 4;
    let accepted = instance.slots().flat_map(|(_, accepted)| accepted);
    let pins: Vec<String> = accepted
        .filter_map(|resource| match resource {
            Resource::Claimed(name) => name.strip_prefix("pin_").map(str::to_owned),
            Resource::None(_) => None,
        })
        .collect();
    let more = if pins.len() > SHOWN { " …" } else { "" };
    let shown = &pins[..pins.len().min(SHOWN)];
    format!("{}{more}", shown.join(" "))
}

/// Weight of a line under the fields.
#[derive(Clone, Copy)]
enum Tone {
    Weak,
    Warning,
    Error,
}

fn note(ui: &mut Ui, text: &str, tone: Tone) {
    let text = RichText::new(text).small();
    let text = match tone {
        Tone::Weak => text.weak(),
        Tone::Warning => text.color(ui.visuals().warn_fg_color),
        Tone::Error => text.color(ui.visuals().error_fg_color),
    };
    ui.add(Label::new(text).wrap());
}
