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

//! Panel with the findings of the compiler.

use eframe::egui::{Button, Color32, Label, RichText, ScrollArea, TextWrapMode, Ui};
use egui_phosphor::regular as icon;
use nf_app::{GraphItem, Problem, Site};
use nf_core::diagnostic::Severity;

use crate::bars::{counted, keyed};
use crate::command::{Request, ViewCommand};
use crate::document::{Document, Problems};
use crate::jump::named;

/// Reason why no line leads anywhere while the compiler runs.
const CHECKING: &str = "The check of the last change is not done";

/// Shows the findings with the number of each kind.
pub fn show(ui: &mut Ui, document: &Document, requests: &mut Vec<Request>) {
    let problems = document.problems();
    if problems.list.is_empty() {
        ui.weak(if problems.is_current {
            "No problems"
        } else {
            "Checking"
        });
        return;
    }
    ui.weak(count(problems.list));
    ScrollArea::both().auto_shrink(false).show(ui, |ui| {
        for (index, problem) in problems.list.iter().enumerate() {
            let text = problem.diagnostic.to_string();
            keyed(ui, (index, &text), |ui| {
                line(ui, &problems, problem, &text, requests);
            });
        }
    });
}

/// Returns the number of findings of each kind.
fn count(list: &[Problem]) -> String {
    let kinds = [
        (Severity::Error, "error"),
        (Severity::Warning, "warning"),
        (Severity::Info, "info"),
    ];
    let counts = kinds.map(|(severity, noun)| {
        let found = list.iter().filter(|p| p.diagnostic.severity == severity);
        counted(found.count(), noun)
    });
    counts.join(", ")
}

fn line(
    ui: &mut Ui,
    problems: &Problems<'_>,
    problem: &Problem,
    text: &str,
    requests: &mut Vec<Request>,
) {
    let (icon, colour): (_, Color32) = match problem.diagnostic.severity {
        Severity::Error => (icon::X_CIRCLE, ui.visuals().error_fg_color),
        Severity::Warning => (icon::WARNING, ui.visuals().warn_fg_color),
        Severity::Info => (icon::INFO, ui.visuals().weak_text_color()),
    };
    let site = match (&problem.site, problems.version) {
        (Err(reason), _) => Err(reason.reason()),
        (Ok(site), Some(version)) => Ok((site, version)),
        (Ok(_), None) => Err(CHECKING),
    };
    let mut rich = RichText::new(text);
    if !problems.is_current {
        rich = rich.weak();
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(icon).color(colour));
        match site {
            Ok((site, version)) => {
                let button = Button::new(rich).wrap_mode(TextWrapMode::Extend);
                let button = ui.add(button.frame_when_inactive(false));
                if button.gained_focus() {
                    button.scroll_to_me(None);
                }
                if button.on_hover_text(description(site)).clicked() {
                    let site = site.clone();
                    let command = ViewCommand::ShowSite { version, site };
                    requests.push(Request::View(command));
                }
            }
            Err(reason) => {
                // In line with the texts of the buttons.
                ui.add_space(ui.spacing().button_padding.x);
                ui.add(Label::new(rich).extend()).on_hover_text(reason);
            }
        }
    });
}

/// Returns what a click on a finding does.
fn description(site: &Site) -> String {
    match site {
        Site::Graph { graph, item } => match item {
            GraphItem::Graph => format!("Show graph {graph}"),
            item => format!("Show {} in {graph}", named(item)),
        },
        Site::Peripheral(tag) => format!("Show peripheral {tag}"),
        Site::Value(param) => format!("Show param {param}"),
    }
}
