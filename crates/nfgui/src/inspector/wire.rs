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

//! Facts about wires and about several selected items.

use std::collections::BTreeSet;

use eframe::egui::{Label, RichText, Ui};
use nf_core::catalog::{ArgumentKind, Measure};
use nf_core::model::{ArgumentValue, BlockKind, Named};
use nf_diagram::{ItemId, Picture, PortId, WireId, WireQuantity};
use nf_layout::MarkKind;

use super::entry;
use super::form::{Form, fact, section};
use crate::bars::counted;

/// Returns the name of an end, as a reference in the file has it.
fn end(end: &WireId) -> String {
    let (PortId::Input(port) | PortId::Output(port)) = &end.port;
    match &end.block {
        ItemId::Block(block) => format!("{block}.{port}"),
        ItemId::Inport(name) => format!("inport {name}"),
        ItemId::Outport(name) => format!("outport {name}"),
        ItemId::Label(label) | ItemId::Tag { label, .. } => format!("label {label}"),
        ItemId::Note(_) => port.to_string(),
    }
}

/// Shows how the value of a wire reaches its input, when it takes a delay or comes
/// from another schedule.
pub(super) fn marks(ui: &mut Ui, picture: &Picture, wire: &WireId) {
    for mark in picture.marks(wire) {
        let kind = match mark.kind {
            MarkKind::Delay => "Delay",
            MarkKind::Rate => "Rate transition",
        };
        fact(ui, kind, kind, &mark.text);
    }
}

/// Returns the text of a quantity, with the unit of a known one.
pub(super) fn described(picture: &Picture, quantity: &WireQuantity) -> String {
    let WireQuantity::Known(text) = quantity else {
        return quantity.to_string();
    };
    let units = &picture.project().project().catalog().units;
    let parsed = nf_core::catalog::Quantity::parse(text).unwrap_or_default();
    let unit = units.symbol_of(&parsed);
    if unit.is_empty() || unit == *text {
        text.clone()
    } else {
        format!("{text} ({unit})")
    }
}

pub(super) fn show(form: &mut Form<'_>, ui: &mut Ui, wire: &WireId) {
    let picture = form.picture;
    let Some(source) = picture.source(wire) else {
        return;
    };
    ui.strong("Wire");
    fact(ui, "Source", "Source", &end(source));
    fact(ui, "Target", "Target", &end(wire));
    if let Some(label) = picture.wire_label(wire) {
        fact(ui, "Label", "Label", label);
    }
    if let Some(fault) = picture.wire_fault(wire) {
        for line in fault.lines() {
            let text = RichText::new(line).color(ui.visuals().error_fg_color);
            ui.add(Label::new(text).wrap());
        }
    }
    if let Some(quantity) = picture.quantity(wire) {
        fact(ui, "Quantity", "Quantity", &described(picture, quantity));
    }
    if let Some(range) = picture.range(wire) {
        fact(ui, "Values", "Values", &range.to_string());
    }
    if let Some(vector) = picture.vector(wire) {
        fact(ui, "Type", "Type", &vector.to_string());
    }
    marks(ui, picture, wire);
    if let (ItemId::Block(block), PortId::Input(input)) = (&wire.block, &wire.port) {
        // Without a result of the compiler, nothing is known.
        if picture.marks(wire).is_empty()
            && super::block::is_direct(form, block, input) == Some(true)
        {
            fact(ui, "Transfer", "Transfer", "same run");
        }
    }
}

/// Shows what several selected items have in common.
pub(super) fn several(ui: &mut Ui, picture: &Picture, items: &[ItemId], wires: &[WireId]) {
    ui.strong(format!(
        "{} selected",
        counted(items.len() + wires.len(), "item")
    ));
    let count = |is_kind: fn(&ItemId) -> bool| items.iter().filter(|item| is_kind(item)).count();
    let counts = [
        ("block", count(|item| matches!(item, ItemId::Block(_)))),
        ("inport", count(|item| matches!(item, ItemId::Inport(_)))),
        ("outport", count(|item| matches!(item, ItemId::Outport(_)))),
        ("label", count(|item| matches!(item, ItemId::Label(_)))),
        ("tap", count(|item| matches!(item, ItemId::Tag { .. }))),
        ("note", count(|item| matches!(item, ItemId::Note(_)))),
        ("wire", wires.len()),
    ];
    for (word, count) in counts.into_iter().filter(|(_, count)| *count > 0) {
        ui.label(counted(count, word));
    }
    let blocks = items.iter().filter_map(|item| match item {
        ItemId::Block(name) => picture.graph()?.blocks.get(name),
        _ => None,
    });
    let blocks: Vec<_> = blocks.collect();
    if blocks.len() < 2 || blocks.len() < items.len() {
        return;
    }
    let mut common = Vec::new();
    let kinds = blocks.iter().map(|block| match &block.kind {
        BlockKind::Module(module) => ("Module", module.value.to_string()),
        BlockKind::Graph { reference, .. } => ("Graph", reference.value.to_string()),
    });
    let kinds: BTreeSet<_> = kinds.collect();
    if kinds.len() == 1 {
        common.extend(kinds);
    }
    let first = blocks[0].arguments.iter();
    let arguments = first.filter(|argument| {
        let mut others = blocks[1..].iter();
        others.all(|block| {
            let other = block.arguments.get(argument.name());
            other.is_some_and(|other| other.value == argument.value)
        })
    });
    let arguments = arguments.map(|argument| {
        let texts = blocks.iter().map(|block| {
            let kind = entry::kind_of(picture, block, argument);
            let measure = kind.and_then(ArgumentKind::measure);
            let unit = measure.and_then(Measure::unit);
            let value = &argument.value.value;
            match (kind, unit, value) {
                (Some(kind), Some(unit), ArgumentValue::Number(_)) => {
                    format!("{} {unit}", kind.text(value))
                }
                _ => value.to_string(),
            }
        });
        let texts: BTreeSet<String> = texts.collect();
        let text = match texts.into_iter().collect::<Vec<_>>().as_slice() {
            [text] => text.clone(),
            // Modules can choose different units for the same stored value.
            _ => format!("{} rad/s", argument.value.value),
        };
        (argument.name(), text)
    });
    common.extend(arguments);
    if common.is_empty() {
        return;
    }
    section(ui, "In common");
    for (caption, value) in common {
        fact(ui, caption, &format!("Common {caption}"), &value);
    }
}
