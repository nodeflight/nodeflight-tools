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

//! Drawing of the panel Simulation.

use eframe::egui::{Button, CollapsingHeader, Label, RichText, ScrollArea, Spinner, Ui};
use egui_phosphor::regular as icon;
use nf_app::ScenarioList;
use nf_core::diagnostic::Diagnostic;
use nf_core::model::SourceFile;
use nf_sim::SimulationError;

use super::draft::{Drafting, UNSAVED};
use super::form::{self, error_line};
use super::run::{Check, Failure, Finished, Results};
use super::{Activity, Beginning, Choice, Search, SimulationPanel};
use crate::bars::{counted, keyed};
use crate::command::{Request, ViewCommand};
use crate::document::Document;
use crate::focus::revealing;

/// Part of the height that the list of the scenarios has at most.
const LIST: f32 = 0.4;

/// Shows the scenarios of the project, the last result and the draft. `has_signals` tells that the
/// plot can show the last run, and `graph` is the one on the screen as a whole.
pub fn show(
    ui: &mut Ui,
    document: &Document,
    panel: &mut SimulationPanel,
    has_signals: bool,
    graph: Option<Beginning>,
    requests: &mut Vec<Request>,
) {
    panel.search(document);
    panel.follow_draft(document);
    keyed(ui, "buttons", |ui| {
        buttons(ui, document, panel, graph, requests)
    });
    if panel.program.is_none() {
        keyed(ui, "program", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("No native firmware chosen on this computer.");
                if ui.button("Open settings").clicked() {
                    requests.push(Request::View(ViewCommand::ShowSettings));
                }
            });
        });
    }
    keyed(ui, "scenarios", |ui| list(ui, panel));
    ui.separator();
    ScrollArea::vertical()
        .id_salt("result")
        .auto_shrink(false)
        .show(ui, |ui| {
            revealing(ui, |ui| {
                keyed(ui, "result", |ui| {
                    result(ui, document, panel, has_signals, requests);
                });
                if panel.chosen == Some(Choice::Draft) {
                    ui.separator();
                    keyed(ui, "draft", |ui| draft(ui, document, panel, requests));
                }
            });
        });
}

fn draft(
    ui: &mut Ui,
    document: &Document,
    panel: &mut SimulationPanel,
    requests: &mut Vec<Request>,
) {
    let catalogs = panel.scenarios.catalogs();
    let chosen = match &mut panel.drafting {
        Drafting::None => None,
        Drafting::Catalog(beginning) => {
            let is_searching = !matches!(panel.search, Search::Done);
            form::show_catalog(ui, beginning, &catalogs, is_searching, requests)
        }
        Drafting::Open(sketch) => {
            form::show(ui, sketch, document, &catalogs, requests);
            None
        }
    };
    if let Some(catalog) = chosen {
        panel.set_catalog(catalog);
    }
}

/// Returns why the selected scenario cannot run now.
fn barrier(document: &Document, panel: &SimulationPanel) -> Option<String> {
    let text = match (&panel.activity, &panel.program, &panel.chosen) {
        (Activity::Running(_), ..) => "A scenario runs",
        (Activity::Leaving(_), ..) => "The run of the last project ends",
        (_, None, _) => "No native firmware chosen in settings",
        (_, _, None) => "No scenario selected",
        (Activity::Idle, Some(_), Some(Choice::File(_))) => return None,
        (Activity::Idle, Some(_), Some(Choice::Draft)) => match &panel.drafting {
            Drafting::Open(sketch) => return sketch.barrier(document),
            Drafting::None | Drafting::Catalog(_) => "The draft has no catalog",
        },
    };
    Some(text.to_owned())
}

fn buttons(
    ui: &mut Ui,
    document: &Document,
    panel: &mut SimulationPanel,
    graph: Option<Beginning>,
    requests: &mut Vec<Request>,
) {
    ui.horizontal_wrapped(|ui| {
        let barrier = barrier(document, panel);
        let run = ui.add_enabled(barrier.is_none(), Button::new("Run"));
        let run = run.on_hover_text("Run the scenario with the project as it is on the screen");
        let run = run.on_disabled_hover_text(barrier.unwrap_or_default());
        if run.clicked() {
            requests.extend(panel.chosen.clone().map(Request::Simulate));
        }
        let is_running = matches!(&panel.activity, Activity::Running(run) if !run.is_stopping());
        let stop = ui.add_enabled(is_running, Button::new("Stop"));
        if stop.on_disabled_hover_text("No scenario runs").clicked() {
            requests.push(Request::StopSimulation);
        }
        let search = ui.button("Search again");
        let search = search.on_hover_text("Search the directory of the project for scenarios");
        if search.clicked() {
            panel.outdate();
        }
        let new = ui.add_enabled(graph.is_some(), Button::new("New scenario"));
        let new = new.on_hover_text("Make a scenario of the graph on the screen");
        let new = new.on_disabled_hover_text("No open graph");
        if new.clicked() {
            requests.extend(graph.map(Request::BeginDraft));
        }
    });
}

fn list(ui: &mut Ui, panel: &mut SimulationPanel) {
    let title = match &panel.drafting {
        Drafting::None => None,
        Drafting::Catalog(beginning) => Some(format!("{} ({UNSAVED})", beginning.title())),
        Drafting::Open(sketch) => Some(format!("{} ({})", sketch.title(), sketch.state())),
    };
    if let Some(title) = title {
        let is_chosen = panel.chosen == Some(Choice::Draft);
        let entry = keyed(ui, "draft", |ui| {
            ui.add(Button::selectable(is_chosen, title).truncate())
        });
        if entry.clicked() {
            panel.chosen = Some(Choice::Draft);
        }
    }
    if panel.scenarios.is_empty() {
        ui.weak(match panel.search {
            Search::Done => "No scenarios in the directory of the project",
            Search::Due | Search::Running(_) => "Searching scenarios",
        });
        return;
    }
    let height = ui.available_height() * LIST;
    let area = ScrollArea::vertical().id_salt("list").max_height(height);
    area.auto_shrink([false, true]).show(ui, |ui| {
        revealing(ui, |ui| {
            let ScenarioList { sources, ignored } = &panel.scenarios;
            entries(ui, sources, &mut panel.chosen);
            if ignored.is_empty() {
                return;
            }
            let is_only = sources.is_empty();
            // The user opens and closes the group by itself in each of the two cases.
            let group = CollapsingHeader::new("Not in Git").id_salt(("ignored", is_only));
            let group = group.default_open(is_only);
            let group = group.show(ui, |ui| entries(ui, ignored, &mut panel.chosen));
            let hint = "Scenarios in directories that a .gitignore names, such as generated ones";
            group.header_response.on_hover_text(hint);
        });
    });
}

fn entries(ui: &mut Ui, scenarios: &[SourceFile], chosen: &mut Option<Choice>) {
    for scenario in scenarios {
        let path = &scenario.name;
        let is_chosen = matches!(chosen, Some(Choice::File(own)) if own == path);
        let entry = keyed(ui, path, |ui| {
            ui.add(Button::selectable(is_chosen, path).truncate())
        });
        if entry.clicked() {
            *chosen = Some(Choice::File(path.clone()));
        }
    }
}

fn result(
    ui: &mut Ui,
    document: &Document,
    panel: &SimulationPanel,
    has_signals: bool,
    requests: &mut Vec<Request>,
) {
    if let Activity::Running(run) = &panel.activity {
        ui.horizontal(|ui| {
            ui.add(Spinner::new());
            let verb = if run.is_stopping() {
                "Stopping"
            } else {
                "Running"
            };
            ui.label(format!("{verb} {}", run.subject.name()));
        });
        return;
    }
    let Some(Finished { subject, outcome }) = &panel.last else {
        ui.weak("No result");
        return;
    };
    let name = subject.name();
    let verdict = match outcome {
        // Such a run proves nothing.
        Ok(results) if results.checks.is_empty() => "completed",
        Ok(results) if results.checks.iter().all(|check| check.is_passed) => "passed",
        Ok(_) => "failed",
        Err(Failure::Simulation(SimulationError::Stopped)) => "stopped",
        Err(_) => "error",
    };
    ui.add(Label::new(RichText::new(format!("{name}: {verdict}")).strong()).wrap());
    if panel.is_outdated(document, subject) {
        let text = format!(
            "{} Outdated: the project or the scenario has changed since the run",
            icon::WARNING
        );
        let text = RichText::new(text).color(ui.visuals().warn_fg_color);
        ui.add(Label::new(text).wrap());
    }
    match outcome {
        Ok(results) => {
            keyed(ui, "plot", |ui| {
                let button = ui.add_enabled(has_signals, Button::new("Show in plot"));
                let hint = "Show the recorded signals in place of what the panel Plot has";
                let button = button.on_hover_text(hint);
                if button
                    .on_disabled_hover_text("No recorded signals")
                    .clicked()
                {
                    requests.push(Request::PlotSimulation);
                }
            });
            completed(ui, results);
        }
        Err(failure) => failed(ui, failure),
    }
}

fn completed(ui: &mut Ui, results: &Results) {
    let Results {
        duration,
        checks,
        warnings,
    } = results;
    let passed = checks.iter().filter(|check| check.is_passed).count();
    let count = counted(checks.len(), "check");
    let seconds = duration.seconds();
    let checked = if checks.is_empty() {
        "No checks".to_owned()
    } else {
        format!("{passed} of {count} passed")
    };
    ui.weak(format!("{checked}, {seconds} s simulated"));
    ui.add_space(4.0);
    for check in checks {
        line(ui, check);
    }
    diagnostics(ui, warnings);
}

fn line(ui: &mut Ui, check: &Check) {
    let Check {
        signal,
        limit,
        is_passed,
        details,
    } = check;
    let (icon, verdict, colour) = if *is_passed {
        (icon::CHECK_CIRCLE, "passed", ui.visuals().text_color())
    } else {
        (icon::X_CIRCLE, "failed", ui.visuals().error_fg_color)
    };
    let text = RichText::new(format!("{icon} {signal}: {verdict}, {limit}"));
    ui.add(Label::new(text.color(colour)).wrap());
    if let Some(details) = details {
        ui.indent(("details", ui.next_auto_id()), |ui| {
            ui.add(Label::new(RichText::new(details).weak()).wrap());
        });
    }
}

fn failed(ui: &mut Ui, failure: &Failure) {
    let error = match failure {
        Failure::Simulation(SimulationError::Stopped) => return,
        Failure::Simulation(SimulationError::Files(list)) => return diagnostics(ui, list),
        Failure::Simulation(error) => error,
        Failure::Lost => {
            return error_line(ui, "[run error]: Simulation ended early");
        }
    };
    error_line(ui, &error.to_string());
    match error {
        SimulationError::OtherBuild(_) => {
            let text = "The native firmware in the settings is of another build than the catalog \
                        of the scenario. Choose the program of the build that exported the \
                        catalog.";
            ui.add(Label::new(text).wrap());
        }
        SimulationError::Firmware { log, .. } if !log.is_empty() => {
            CollapsingHeader::new("Log of the firmware").show(ui, |ui| {
                ui.add(Label::new(RichText::new(log).monospace()).wrap());
            });
        }
        _ => {}
    }
}

/// Shows errors and warnings. Their paths start at the directory of the scenario.
fn diagnostics(ui: &mut Ui, list: &[Diagnostic]) {
    for diagnostic in list {
        ui.add(Label::new(diagnostic.to_string()).wrap());
    }
}
