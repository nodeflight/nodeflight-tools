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

//! Values of the params of the project.

use eframe::egui::Ui;
use nf_app::command::Constant;
use nf_core::model::{HierarchicalName, ParamKind};
use nf_diagram::Picture;

use super::entry::{self, Target};
use super::form::{Form, Hints, Shape, fact};

/// Returns the name of an item below an instance, which is empty for the top graph.
pub(super) fn below(instance: &str, item: &str) -> String {
    if instance.is_empty() {
        item.to_owned()
    } else {
        format!("{instance}/{item}")
    }
}

/// Returns the unit of the numbers of a param.
pub(super) fn unit(picture: &Picture, kind: &ParamKind) -> String {
    let units = &picture.project().project().catalog().units;
    if let Some(unit) = kind.unit() {
        return unit.to_string();
    }
    let quantity = kind.quantity();
    quantity.map_or_else(String::new, |q| units.symbol_of(&q.quantity()))
}

/// Shows the value of a param in every instance of the graph that has it. `block` is
/// the instance in the shown graph that has the param, empty for the graph itself.
pub(super) fn show(form: &mut Form<'_>, ui: &mut Ui, block: &str, param: &str, kind: &ParamKind) {
    for scope in form.scopes.clone() {
        let instance = match block {
            "" => scope,
            block => below(&scope, block),
        };
        let Some(name) = form.picture.project().project_param(&instance, param) else {
            continue;
        };
        value(form, ui, &below(&instance, param), &name, kind);
    }
    if form.omitted > 0 {
        ui.weak(format!("{} further instances", form.omitted));
    }
}

/// Shows the value of the param of the project that `own` stands for.
fn value(form: &mut Form<'_>, ui: &mut Ui, own: &str, param: &HierarchicalName, kind: &ParamKind) {
    if param.as_str() != own {
        return fact(
            ui,
            "Value",
            &format!("Value of {own}"),
            &format!("of {param}"),
        );
    }
    let project = form.picture.project();
    let file = project.value(param).map(|(file, _)| file.to_owned());
    let has_files = !project.project().variables().is_empty();
    let name = format!("Value of {param}");
    let unit = unit(form.picture, kind);
    let hints = Hints {
        caption: "Value",
        unit: &unit,
        doc: param.as_str(),
        details: match &file {
            Some(file) => format!("{param}, from {file}"),
            None => format!("{param}, default"),
        },
        is_missing: false,
        mark: None,
    };
    let target = Target::Value(param.clone());
    match kind {
        _ if !has_files => fact(ui, "Value", &name, &target.present(form.picture)),
        ParamKind::Bool { .. } => {
            let present = target.present(form.picture);
            form.choice(
                ui,
                &name,
                &present,
                hints,
                |_| {
                    [false, true]
                        .map(|value| (value.to_string(), value))
                        .to_vec()
                },
                |picture, value| entry::set_value(picture, param, Some(Constant::Bool(value))),
            );
        }
        ParamKind::Float(_) | ParamKind::Int(_) => {
            form.text(ui, &name, target, Shape::Line, hints);
        }
    }
    if file.is_some() {
        let name = format!("Remove value of {param}");
        form.button(ui, "Use default", &name, true, |picture| {
            entry::set_value(picture, param, None)
        });
        form.refusal(ui, &name);
    }
}
