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

use std::ops::Range;

use eframe::egui::{Button, Color32, Label, Rect, RichText, ScrollArea, TextWrapMode, Ui};
use egui_phosphor::regular as icon;
use nf_app::{Problem, Unplaced};
use nf_core::diagnostic::{Diagnostic, Severity};

use crate::bars::{counted, keyed};
use crate::builds::NewerBuild;
use crate::command::{Request, ViewCommand};
use crate::document::{Document, Problems};
use crate::focus::revealing;
use crate::jump::description;

/// Reason why no line leads anywhere while the compiler runs.
const CHECKING: &str = "The check of the last change is not done";

/// Shows the findings with the number of each kind.
///
/// `private` gets the places that AI clients do not see.
pub fn show(
    ui: &mut Ui,
    document: &Document,
    private: &mut Vec<Rect>,
    requests: &mut Vec<Request>,
) {
    let problems = document.problems();
    let newer_build = document.newer_build();
    if problems.list.is_empty() && newer_build.is_none() {
        ui.weak(if problems.is_current {
            "No problems"
        } else {
            "Checking"
        });
        return;
    }
    let found = problems.list.iter().map(|problem| &problem.diagnostic);
    let found = found.chain(newer_build.as_ref().map(|(_, finding)| finding));
    ui.weak(count(found.map(|finding| finding.severity)));
    ScrollArea::both().auto_shrink(false).show(ui, |ui| {
        revealing(ui, |ui| {
            // The list has the infos last. A project has many of them in its usual state, which
            // would leave the finding about the catalog out of view.
            let infos = problems
                .list
                .partition_point(|problem| problem.diagnostic.severity != Severity::Info);
            let mut lines = |ui: &mut Ui, range: Range<usize>| {
                for index in range {
                    let problem = &problems.list[index];
                    let text = problem.diagnostic.to_string();
                    keyed(ui, (index, &text), |ui| {
                        line(ui, &problems, problem, &text, requests);
                    });
                }
            };
            lines(ui, 0..infos);
            if let Some((build, finding)) = &newer_build {
                private.push(old_catalog(ui, build, finding));
            }
            lines(ui, infos..problems.list.len());
        });
    });
}

/// Shows the finding about the catalog with what differs and the way to a newer one. Returns
/// the place of the paths.
fn old_catalog(ui: &mut Ui, build: &NewerBuild, finding: &Diagnostic) -> Rect {
    let reason = Unplaced::Item.reason();
    unplaced(
        ui,
        finding.severity,
        RichText::new(finding.to_string()),
        reason,
    );
    let clip = ui.clip_rect();
    let command = ui.indent("old catalog", |ui| {
        for line in build.differences() {
            ui.add(Label::new(RichText::new(line).weak()).extend());
        }
        ui.add(Label::new(build.command()).extend())
    });
    command.inner.rect.intersect(clip)
}

/// Returns the number of findings of each kind.
fn count(severities: impl Iterator<Item = Severity> + Clone) -> String {
    let kinds = [
        (Severity::Error, "error"),
        (Severity::Warning, "warning"),
        (Severity::Info, "info"),
    ];
    let counts = kinds.map(|(severity, noun)| {
        let found = severities.clone().filter(|found| *found == severity);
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
    let site = match (&problem.site, problems.version) {
        (Err(reason), _) => Err(reason.reason()),
        (Ok(site), Some(version)) => Ok((site, version)),
        (Ok(_), None) => Err(CHECKING),
    };
    let mut rich = RichText::new(text);
    if !problems.is_current {
        rich = rich.weak();
    }
    let severity = problem.diagnostic.severity;
    match site {
        Ok((site, version)) => {
            ui.horizontal(|ui| {
                sign(ui, severity);
                let button = Button::new(rich).wrap_mode(TextWrapMode::Extend);
                let button = ui.add(button.frame_when_inactive(false));
                if button.on_hover_text(description(site)).clicked() {
                    let site = site.clone();
                    let command = ViewCommand::ShowSite { version, site };
                    requests.push(Request::View(command));
                }
            });
        }
        Err(reason) => unplaced(ui, severity, rich, reason),
    }
}

/// Shows a finding that leads nowhere, for a reason.
fn unplaced(ui: &mut Ui, severity: Severity, text: RichText, reason: &str) {
    ui.horizontal(|ui| {
        sign(ui, severity);
        // In line with the texts of the buttons.
        ui.add_space(ui.spacing().button_padding.x);
        ui.add(Label::new(text).extend()).on_hover_text(reason);
    });
}

fn sign(ui: &mut Ui, severity: Severity) {
    let (icon, colour): (_, Color32) = match severity {
        Severity::Error => (icon::X_CIRCLE, ui.visuals().error_fg_color),
        Severity::Warning => (icon::WARNING, ui.visuals().warn_fg_color),
        Severity::Info => (icon::INFO, ui.visuals().weak_text_color()),
    };
    ui.label(RichText::new(icon).color(colour));
}
