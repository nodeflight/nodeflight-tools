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

//! Fields of labels and tags.

use eframe::egui::Ui;
use nf_core::compile::WireTarget;
use nf_core::model::WireReference;
use nf_diagram::{ItemId, PortId, WireId};

use super::entry::{Target, source_text};
use super::form::{Form, Hints, Shape, fact, section};
use super::wire;
use crate::bars::counted;

/// Text for a label without a source.
const NONE: &str = "none";

/// Shows a label with its source and the inputs that read it.
pub(super) fn show(form: &mut Form<'_>, ui: &mut Ui, name: &str) {
    let picture = form.picture.clone();
    let label = picture.graph().and_then(|graph| graph.labels.get(name));
    let Some((graph, label)) = picture.graph().zip(label) else {
        return;
    };
    ui.strong("Label");
    name_field(form, ui, ItemId::Label(name.into()));
    let source = label.source.as_ref().map(|source| &source.from.value);
    let present = source.map_or_else(|| NONE.to_owned(), |from| source_text(graph, from));
    let hints = Hints {
        caption: "Source",
        details: match source {
            Some(_) => String::new(),
            None => "The readers have no source".to_owned(),
        },
        ..Hints::default()
    };
    form.choice(
        ui,
        "Source of label",
        &present,
        hints,
        |picture| {
            let sources = picture.label_sources(name).into_iter();
            let sources = sources.map(|from| (from.to_string(), Some(from)));
            [(NONE.to_owned(), None)]
                .into_iter()
                .chain(sources)
                .collect()
        },
        |picture, from: Option<WireReference>| {
            let edit = picture.feed_label(name, from.as_ref());
            edit.map_err(|refusal| refusal.to_string())
        },
    );
    quantity(form, ui, name);
    let hints = Hints {
        caption: "Description",
        ..Hints::default()
    };
    let doc = Target::LabelDoc(name.to_owned());
    form.text(ui, "Description of label", doc, Shape::Paragraph, hints);
    let tags = picture.readers(name).into_iter();
    readers(ui, tags.flat_map(|(_, readers)| readers));
}

/// Shows a tag with the source of its label and the inputs that it feeds.
pub(super) fn tag(form: &mut Form<'_>, ui: &mut Ui, label: &str, tag: &str) {
    let picture = form.picture.clone();
    let item = ItemId::Tag {
        label: label.into(),
        tag: tag.into(),
    };
    ui.strong("Tag of label");
    name_field(form, ui, item.clone());
    let own = picture.graph().and_then(|graph| graph.labels.get(label));
    let source = own.and_then(|label| label.source.as_ref());
    let source = source.map_or_else(|| NONE.to_owned(), |source| source.from.value.to_string());
    fact(ui, "Source", "Source of label", &source);
    quantity(form, ui, label);
    let tags = picture.readers(label).into_iter();
    let own = tags.filter(|(tag, _)| *tag == item);
    readers(ui, own.flat_map(|(_, readers)| readers));
}

/// Shows the field for the name, which the label and its tags share.
fn name_field(form: &mut Form<'_>, ui: &mut Ui, item: ItemId) {
    let hints = Hints {
        caption: "Name",
        doc: "Shared by the label and its tags",
        ..Hints::default()
    };
    form.text(ui, "Name of label", Target::Item(item), Shape::Line, hints);
}

fn quantity(form: &Form<'_>, ui: &mut Ui, label: &str) {
    let end = WireId::new(ItemId::Label(label.into()), PortId::Input(label.into()));
    if let Some(quantity) = form.picture.quantity(&end) {
        let quantity = wire::described(form.picture, quantity);
        fact(ui, "Quantity", "Quantity", &quantity);
    }
}

fn readers(ui: &mut Ui, readers: impl Iterator<Item = WireTarget>) {
    let readers: Vec<String> = readers.map(|reader| reader.to_string()).collect();
    section(ui, &counted(readers.len(), "reader"));
    for reader in &readers {
        fact(ui, "", &format!("Reader {reader}"), reader);
    }
}
