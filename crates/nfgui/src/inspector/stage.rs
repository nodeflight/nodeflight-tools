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

//! Stage of the selected blocks.

use eframe::egui::Ui;
use nf_app::Snapshot;
use nf_core::model::Name;
use nf_diagram::ItemId;

use super::form::{Form, Hints, fact};
use crate::stages;

/// Text for blocks of different stages, and for a block that two stages name.
const SEVERAL: &str = "several stages";

/// Shows the stage of blocks of the graph. Below the top graph, a block has the stage of
/// the instance of the top graph that holds it.
pub(super) fn show<'i>(
    form: &mut Form<'_>,
    ui: &mut Ui,
    items: impl IntoIterator<Item = &'i ItemId>,
) {
    let blocks = items.into_iter().filter_map(|item| match item {
        ItemId::Block(name) => Name::new(name),
        ItemId::Note(_) | ItemId::Inport(_) | ItemId::Outport(_) => None,
    });
    let blocks: Vec<Name> = blocks.collect();
    if blocks.is_empty() {
        return;
    }
    let picture = form.picture.clone();
    let project = picture.project();
    if picture.path() != project.project().top().path() {
        return fact(ui, "Stage", "Stage", &inherited(form, project));
    }
    let stages = project.stages();
    let own = stages.iter().filter(|stage| {
        let mut own = stage.blocks.iter();
        own.any(|block| blocks.contains(block))
    });
    let own: Vec<&str> = own.map(|stage| stage.name.as_str()).collect();
    let shown = match own.as_slice() {
        [stage] => stage,
        _ => SEVERAL,
    };
    let emptied = stages::emptied(&stages, &blocks);
    let details = match emptied.as_slice() {
        _ if stages.len() == 1 => "The only stage. The panel Stages adds others.".to_owned(),
        [] => String::new(),
        [stage] => format!("Another choice removes stage {stage}, which has no other block"),
        stages => {
            let stages = stages.join(", ");
            format!("Another choice removes stages without other blocks: {stages}")
        }
    };
    let hints = Hints {
        caption: "Stage",
        doc: "Part of the netlist that loads the block",
        details,
        ..Hints::default()
    };
    form.choice(
        ui,
        "Stage",
        shown,
        hints,
        |picture| {
            let stages = picture.project().stages().into_iter();
            stages
                .map(|stage| (stage.name.to_string(), stage.name.clone()))
                .collect()
        },
        |picture, stage| Ok(Some(stages::assigned(picture.project(), blocks, &stage))),
    );
}

/// Returns the stages of the instances of the shown graph.
fn inherited(form: &Form<'_>, project: &Snapshot) -> String {
    let stages = project.stages();
    let mut found: Vec<String> = Vec::new();
    for scope in &form.scopes {
        let instance = scope.split('/').next().unwrap_or_default();
        let stage = stages.iter().find(|stage| {
            let mut blocks = stage.blocks.iter();
            blocks.any(|block| block.as_str() == instance)
        });
        if let Some(stage) = stage {
            let text = format!("{} of instance {instance}", stage.name);
            if !found.contains(&text) {
                found.push(text);
            }
        }
    }
    if found.is_empty() {
        return "none without an instance".to_owned();
    }
    if form.omitted > 0 {
        found.push(format!("{} more instances", form.omitted));
    }
    found.join(", ")
}
