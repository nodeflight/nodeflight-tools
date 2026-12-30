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

//! Section of the panel Device with the values of the params that differ from the project, or
//! with those of the device alone.

use eframe::egui::{Button, CollapsingHeader, Label, RichText, Ui, WidgetInfo};
use egui_phosphor::regular as icon;
use nf_device::difference::SinceStart;
use nf_device::parameters::Parameters;
use nf_device::{show, values};
use nfcp::param::Value;

use super::Act;
use super::compare::Relation;
use super::values::{Match, Matched, Row, Values};
use super::worker::DeviceParameters;
use crate::bars::counted;
use crate::command::{Request, ViewCommand};
use crate::document::Document;
use crate::inspector::{Labels, TEXTS, actions, declared, text};

/// Width of the names of the values.
const NAMES: f32 = 64.0;

/// Shows the params. `refusals` are the reasons for the last changes that were not made.
pub(super) fn show(
    ui: &mut Ui,
    values: &Values,
    matched: Option<Matched<'_>>,
    refusals: &[String],
    relation: Option<&Relation>,
    document: Option<&Document>,
    requests: &mut Vec<Request>,
) {
    ui.weak("Params");
    for reason in refusals {
        let text = RichText::new(reason).color(ui.visuals().error_fg_color);
        ui.add(Label::new(text).wrap());
    }
    match (matched, document.and_then(Document::shown)) {
        (Some(matched), Some(project)) => {
            let mut acts = Vec::new();
            differences(ui, &matched, project, &mut acts, requests);
            requests.extend(acts.into_iter().map(Request::Device));
        }
        _ => alone(ui, values, relation, document),
    }
}

/// Shows the params whose values differ, with the actions on them.
fn differences(
    ui: &mut Ui,
    matched: &Matched<'_>,
    project: &nf_app::Snapshot,
    acts: &mut Vec<Act>,
    requests: &mut Vec<Request>,
) {
    let rows: Vec<Row> = matched.rows().collect();
    if rows.is_empty() {
        ui.label("Device has the values of the project");
    } else {
        let verb = if rows.len() == 1 { "differs" } else { "differ" };
        let count = counted(rows.len(), "value");
        ui.label(format!("{count} {verb} from the project"));
    }
    if rows.len() > 1 {
        ui.horizontal_wrapped(|ui| {
            let labels = Labels {
                keep: ["Keep all in project", "Keep all values in project"],
                revert: ["Revert all on device", "Revert all values on device"],
            };
            actions(ui, matched, project, &rows, &labels, acts);
        });
    }
    for row in rows {
        let name = row.seen.name.as_str();
        ui.push_id(name, |ui| {
            ui.add_space(4.0);
            let button = ui.add(Button::new(format!("{} {name}", icon::ARROW_SQUARE_OUT)).wrap());
            let label = format!("Show param {name} of device");
            crate::bars::name(&button, &label);
            if button.on_hover_text(label).clicked() {
                let command = ViewCommand::ShowParam(name.to_owned());
                requests.push(Request::View(command));
            }
            let declared = declared(project, name);
            let text = |value: Value| match &declared {
                Some((kind, unit)) => format!("{} {unit}", text(kind, value)),
                None => show::value(value),
            };
            line(ui, "Project", &text(row.project));
            line(ui, "Device", &text(row.seen.value));
            if let SinceStart::Changed { start } = row.since_start {
                line(ui, "At start", &text(start));
            }
            ui.horizontal_wrapped(|ui| {
                let keep = format!("Keep {name} in project");
                let revert = format!("Revert {name} on device");
                let labels = Labels {
                    keep: [TEXTS[0], &keep],
                    revert: [TEXTS[1], &revert],
                };
                let row = std::slice::from_ref(&row);
                actions(ui, matched, project, row, &labels, acts);
            });
        });
    }
    let firmware = &matched.difference.firmware;
    if !firmware.is_empty() {
        ui.add_space(4.0);
        let title = format!(
            "{} of the firmware changed",
            counted(firmware.len(), "param")
        );
        CollapsingHeader::new(title).show(ui, |ui| {
            for change in firmware {
                let values = [change.old, change.new].map(show::value);
                let text = format!("{}: {}, default {}", change.name, values[1], values[0]);
                ui.add(Label::new(text).wrap());
            }
        });
    }
}

fn line(ui: &mut Ui, name: &str, value: &str) {
    ui.horizontal_top(|ui| {
        let start = ui.cursor().left();
        ui.weak(name);
        ui.add_space((start + NAMES - ui.cursor().left()).max(0.0));
        ui.add(Label::new(value.trim_end()).wrap());
    });
}

/// Shows the params of the device without the project, and why they cannot be compared.
fn alone(ui: &mut Ui, values: &Values, relation: Option<&Relation>, document: Option<&Document>) {
    let reasons = match (document, values.state()) {
        (None, _) => vec!["No open project to compare with".to_owned()],
        (Some(_), Match::None(reasons)) => {
            let title = "Values are not compared with the project:".to_owned();
            std::iter::once(title)
                .chain(reasons.iter().cloned())
                .collect()
        }
        // Nothing is compared before the end of a load.
        (Some(document), Match::Unknown | Match::Same(_)) => vec![match relation {
            Some(own @ (Relation::Loading | Relation::Stopped)) => own.text(),
            _ => super::compare::waiting(document).to_owned(),
        }],
    };
    for reason in reasons {
        ui.add(Label::new(RichText::new(reason).weak()).wrap());
    }
    match &values.parameters {
        DeviceParameters::Unknown => {
            ui.weak("Reading the params");
        }
        // It is one of the reasons above for an open project.
        DeviceParameters::Refused(reason) if document.is_none() => {
            let text = RichText::new(reason).color(ui.visuals().error_fg_color);
            ui.add(Label::new(text).wrap());
        }
        DeviceParameters::Refused(_) => {}
        DeviceParameters::Known(parameters) => list(ui, parameters),
    }
}

/// Lists the values in SI units, which only a declaration of the project gives another unit.
fn list(ui: &mut Ui, parameters: &Parameters) {
    let title = format!(
        "{} of the device",
        counted(parameters.iter().count(), "param")
    );
    CollapsingHeader::new(title).show(ui, |ui| {
        ui.weak("Read-only, SI units");
        for own in parameters.iter() {
            let value = show::value(own.setting.value());
            let range = match values::limits(own.setting) {
                (None, None) => String::new(),
                (min, max) => format!(", range {} to {}", show::limit(min), show::limit(max)),
            };
            let text = format!("{}: {value}{range}", own.name);
            let label = ui.add(Label::new(&text).wrap());
            label.widget_info(|| WidgetInfo::labeled(eframe::egui::Role::Label, true, &text));
        }
    });
}
