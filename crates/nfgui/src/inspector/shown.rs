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

//! Boxes for the values that blocks show in the drawing.

use eframe::egui::{Checkbox, Rect, Response, Ui, UiBuilder, accesskit::Toggled};
use nf_app::command::Command;
use nf_core::catalog::ArgumentKind;
use nf_core::model::{Block, BlockKind, Named, Source};
use nf_diagram::{ItemId, Picture};

use super::entry::{Outcome, name};
use super::form::{Form, fact, section};
use crate::bars::keyed;

/// Width that a box takes from a caption, with the gap before it.
pub(super) const BOX: f32 = 18.0;
pub(super) const BOX_GAP: f32 = 4.0;

/// Whether blocks show a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    Hidden,
    Shown,
    /// The selected blocks differ.
    Mixed,
}

/// Box for a value of the selected blocks.
#[derive(Debug, Clone)]
pub(super) struct Mark {
    /// Argument, input or param.
    name: String,
    /// Blocks that have the value.
    blocks: Vec<String>,
    state: State,
}

impl Mark {
    /// Returns the box of a value of a block; `None` when the block has none to show.
    pub(super) fn of(picture: &Picture, block: &Block, name: &str) -> Option<Self> {
        let is_shown = block.shown.iter().any(|own| *own.value == *name);
        tickable(picture, block).contains(&name).then(|| Self {
            name: name.to_owned(),
            blocks: vec![block.name().to_owned()],
            state: if is_shown {
                State::Shown
            } else {
                State::Hidden
            },
        })
    }

    /// Returns the accessible name.
    pub(super) fn label(&self) -> String {
        format!("Show {} in block", self.name)
    }

    /// Draws the box in `rect`, or in a line with the name of the value.
    pub(super) fn show(&self, ui: &mut Ui, rect: Option<Rect>, is_editable: bool) -> Response {
        let mut is_ticked = self.state == State::Shown;
        let is_mixed = self.state == State::Mixed;
        let response = match rect {
            // A scope in the row would take a space of its own.
            Some(rect) => {
                let id = ui.scope_id().with(self.label());
                let mut place = ui.new_child(UiBuilder::new().max_rect(rect).scope_id(id));
                let own = Checkbox::without_text(&mut is_ticked);
                place.add_enabled(is_editable, own)
            }
            None => keyed(ui, self.label(), |ui| {
                let own = Checkbox::new(&mut is_ticked, &self.name).indeterminate(is_mixed);
                ui.add_enabled(is_editable, own)
            }),
        };
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_label(self.label());
            if is_mixed {
                node.set_toggled(Toggled::Mixed);
            }
        });
        let text = match (self.blocks.len(), self.state) {
            (1, _) => self.label(),
            (count, State::Mixed) => {
                format!(
                    "Show {} in the {count} blocks that have it, now in some",
                    self.name
                )
            }
            (count, _) => format!("Show {} in the {count} blocks that have it", self.name),
        };
        response.on_hover_text(text)
    }

    /// Returns the edit of a click: every block shows the value, or none of them.
    pub(super) fn toggled(&self, picture: &Picture) -> Outcome {
        let is_shown = self.state != State::Shown;
        let verb = if is_shown { "Show" } else { "Hide" };
        let place = match self.blocks.as_slice() {
            [block] => format!("block {block}"),
            blocks => format!("{} blocks", blocks.len()),
        };
        let own = name(&self.name)?;
        let commands = self.blocks.iter().map(|block| {
            Ok(Command::SetShown {
                graph: picture.path().to_owned(),
                block: name(block)?,
                name: own.clone(),
                shown: is_shown,
            })
        });
        let commands = commands.collect::<Result<Vec<_>, String>>()?;
        let label = format!("{verb} {own} in {place}");
        Ok(Some(picture.edit(label, commands)))
    }
}

/// Returns the names whose values a block can show at present, in the order of its
/// interface. An input has one while it reads a param.
fn tickable<'a>(picture: &'a Picture, block: &'a Block) -> Vec<&'a str> {
    let project = picture.project();
    let reads_param = |input: &str| {
        let input = block.inputs.get(input);
        input.is_some_and(|input| matches!(input.source, Source::Param(_)))
    };
    match &block.kind {
        BlockKind::Module(module) => {
            let module = project.project().catalog().modules.get(&module.value);
            let arguments = module.into_iter().flat_map(|module| module.showable());
            let names = arguments.filter(|argument| {
                let is_input = matches!(argument.kind, ArgumentKind::Link { .. });
                !is_input || reads_param(&argument.name)
            });
            names.map(|argument| argument.name.as_str()).collect()
        }
        BlockKind::Graph { .. } => {
            let target = project.target(picture.path(), block.name());
            let Some((_, graph)) = target.and_then(|path| project.graph(path)) else {
                return Vec::new();
            };
            let names = graph.showable();
            let names = names.filter(|name| graph.params.get(name).is_some() || reads_param(name));
            names.collect()
        }
    }
}

/// Shows the names that the module or the graph of a block does not have, with a button
/// that removes each.
pub(super) fn unknown(form: &mut Form<'_>, ui: &mut Ui, block: &Block) {
    let picture = form.picture.clone();
    let unknown = picture
        .project()
        .unknown_shown(picture.path(), block.name());
    if unknown.is_empty() {
        return;
    }
    section(ui, "Shown values");
    for own in unknown {
        fact(ui, own, &format!("Shown value {own}"), "Not known");
        let button = format!("Remove shown value {own}");
        let mark = Mark {
            name: own.to_owned(),
            blocks: vec![block.name().to_owned()],
            state: State::Shown,
        };
        form.button(ui, "Remove unknown name", &button, true, |picture| {
            mark.toggled(picture)
        });
        form.refusal(ui, &button);
    }
}

/// Shows a box for each value that one of several selected blocks can show.
pub(super) fn several(form: &mut Form<'_>, ui: &mut Ui, items: &[ItemId]) {
    let picture = form.picture.clone();
    let Some(graph) = picture.graph() else {
        return;
    };
    let mut marks: Vec<Mark> = Vec::new();
    let blocks = items.iter().filter_map(|item| match item {
        ItemId::Block(name) => graph.blocks.get(name),
        ItemId::Note(_) | ItemId::Inport(_) | ItemId::Outport(_) => None,
    });
    for block in blocks {
        for name in tickable(&picture, block) {
            let Some(own) = Mark::of(&picture, block, name) else {
                continue;
            };
            match marks.iter_mut().find(|mark| mark.name == name) {
                Some(mark) => {
                    mark.blocks.extend(own.blocks);
                    if mark.state != own.state {
                        mark.state = State::Mixed;
                    }
                }
                None => marks.push(own),
            }
        }
    }
    if marks.is_empty() {
        return;
    }
    section(ui, "Show in block");
    for mark in &marks {
        form.mark_line(ui, mark);
    }
}
