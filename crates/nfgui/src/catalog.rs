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

//! List of the modules and graphs that a block can instantiate.

use eframe::egui::{
    AtomExt as _, Button, DragAndDrop, Label, RichText, ScrollArea, Sense, TextEdit, TextWrapMode,
    Ui,
};
use egui_phosphor::regular as icon;
use nf_app::Part;
use nf_app::command::NewBlockKind;
use nf_core::model::GraphReference;
use nf_diagram::{Addition, Picture};

use crate::tabs::graph_name;

/// Accessible name of the search field.
pub const SEARCH: &str = "Search catalog";

/// Shows the parts whose name or description has every word of `search`. The user
/// drags one to the graph of `picture`; one with a double click is returned. A graph
/// that would make the graph contain itself is dimmed and has the reason below it.
pub fn show(ui: &mut Ui, picture: &Picture, search: &mut String) -> Option<Addition> {
    let field = TextEdit::singleline(search).hint_text("Search");
    let field = ui.add(field.desired_width(f32::INFINITY));
    let node = |node: &mut eframe::egui::accesskit::Node| node.set_label(SEARCH);
    ui.ctx().accesskit_node_builder(field.id, node);
    ui.add_space(4.0);

    let words: Vec<String> = search.split_whitespace().map(str::to_lowercase).collect();
    let mut chosen = None;
    let area = ScrollArea::vertical().auto_shrink(false);
    area.show(ui, |ui| {
        let project = picture.project();
        let parts = project.parts();
        let containers = project.containers(picture.path());
        let shown = graph_name(project, picture.path());
        let mut found = parts
            .iter()
            .filter(|part| is_match(part, &words))
            .peekable();
        if found.peek().is_none() {
            ui.weak("No match");
        }
        let mut group = None;
        for part in found {
            let own = group_of(part);
            if group.as_ref() != Some(&own) {
                if group.is_some() {
                    ui.add_space(6.0);
                }
                ui.weak(&own);
                group = Some(own);
            }
            let path = project.part_path(picture.path(), &part.kind);
            if let Some(path) = path.filter(|path| containers.contains(path)) {
                let reason = if path == picture.path() {
                    "Not available: is the open graph".to_owned()
                } else {
                    format!("Not available: contains the open graph {shown}")
                };
                unavailable(ui, part, &reason);
            } else if row(ui, picture, part) {
                chosen = Some(Addition::new(picture, part));
            }
        }
    });
    chosen
}

fn is_match(part: &Part<'_>, words: &[String]) -> bool {
    let text = format!("{} {} {}", reference(part), part.name, part.doc).to_lowercase();
    words.iter().all(|word| text.contains(word))
}

fn group_of(part: &Part<'_>) -> String {
    match &part.kind {
        NewBlockKind::Module(_) => "Modules".to_owned(),
        NewBlockKind::Graph { reference, .. } => match reference {
            GraphReference::Own(_) => "Graphs of the project".to_owned(),
            GraphReference::Library { library, .. } => format!("Library {library}"),
        },
    }
}

/// Returns the name that a graph file uses for a part.
fn reference(part: &Part<'_>) -> String {
    match &part.kind {
        NewBlockKind::Module(name) => name.to_string(),
        NewBlockKind::Graph { reference, .. } => reference.to_string(),
    }
}

/// Shows a part that the graph cannot have.
fn unavailable(ui: &mut Ui, part: &Part<'_>, reason: &str) {
    let button = Button::new((part.name, sign(ui, part)))
        .frame_when_inactive(false)
        .wrap_mode(TextWrapMode::Truncate);
    let row = ui.add_enabled(false, button);
    let name = accessible_name(part);
    crate::bars::name(&row, &format!("{name}, {reason}"));
    ui.indent(name, |ui| {
        ui.add(Label::new(RichText::new(reason).small()).wrap());
    });
}

/// Returns the sign of a dangerous module, or of a graph that contains one; an empty text
/// for the others.
fn sign(ui: &Ui, part: &Part<'_>) -> RichText {
    let is_dangerous = part.caution.as_ref().is_some_and(|own| own.is_dangerous);
    let sign = if is_dangerous { icon::WARNING } else { "" };
    RichText::new(sign).color(ui.visuals().warn_fg_color)
}

fn accessible_name(part: &Part<'_>) -> String {
    let danger = match &part.caution {
        Some(caution) if caution.is_dangerous => ", dangerous",
        _ => "",
    };
    format!("Block {}{danger}", reference(part))
}

/// Returns the text about a part beside the pointer: first what the user has to know.
fn hover_text(part: &Part<'_>) -> String {
    let help = "Drag to the graph or double-click to add";
    let warning = part.caution.as_ref().map(|own| own.text.as_str());
    let texts = [warning.unwrap_or_default(), part.doc.trim(), help].into_iter();
    let texts = texts.filter(|text| !text.is_empty());
    texts.collect::<Vec<_>>().join("\n\n")
}

/// Shows a part. Returns whether the user adds it by a double click.
fn row(ui: &mut Ui, picture: &Picture, part: &Part<'_>) -> bool {
    let first = part.doc.lines().next().unwrap_or_default();
    let texts = (
        part.name,
        sign(ui, part),
        RichText::new(first).weak().small().atom_shrink(true),
    );
    let button = Button::new(texts)
        .frame_when_inactive(false)
        .wrap_mode(TextWrapMode::Truncate)
        .sense(Sense::click_and_drag());
    let row = ui.add(button);
    crate::bars::name(&row, &accessible_name(part));
    // The addition keeps the files of this moment, so it is made once per drag.
    if row.drag_started() {
        DragAndDrop::set_payload(ui.ctx(), Addition::new(picture, part));
    }
    let is_added = row.double_clicked();
    row.on_hover_text(hover_text(part));
    is_added
}

#[cfg(test)]
mod tests {
    use nf_core::model::Name;

    use super::*;

    #[test]
    fn a_search_finds_words_of_the_name_and_the_description() {
        let part = Part {
            kind: NewBlockKind::Module(Name::new("sub_f").expect("name is valid")),
            name: "sub_f",
            doc: "Difference of two values.",
            caution: None,
        };
        let finds = |search: &str| {
            let words: Vec<_> = search.split_whitespace().map(str::to_owned).collect();
            is_match(&part, &words)
        };
        assert!(finds("") && finds("sub") && finds("two diff") && finds("sub values"));
        assert!(!finds("add") && !finds("sub three"));
    }
}
