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

//! Drawing of the draft of a scenario.

use std::collections::{BTreeMap, BTreeSet};

use eframe::egui::{Button, Checkbox, CollapsingHeader, Key, Label, RichText, TextEdit, Ui, vec2};
use egui_phosphor::regular as icon;
use nf_app::{DraftNeeds, Extent};
use nf_core::compile::scenario::{NeededInput, NeededSchedule, NeededType, SignalType};
use nf_core::model::{
    At, BoolWaveform, ChannelName, FloatWaveform, Name, ProjectPath, Real, RecordedChannel,
    Waveform,
};

use super::draft::{Beginning, Form, Refusal, Scale, Sketch, whole};
use crate::bars::{counted, keyed};
use crate::command::Request;
use crate::device;
use crate::document::Document;
use crate::inspector::dropdown::{self, Lines};

/// Width of a field for a number, and of one for several.
const NUMBER: f32 = 72.0;
const NUMBERS: f32 = 140.0;
/// Width of the list with the forms of a curve.
const FORMS: f32 = 110.0;
/// Entry for the values of a record in this list.
const RECORD: &str = "record";
/// Width of the names beside the fields.
const CAPTION: f32 = 110.0;

/// Fields of the draft while they are drawn.
struct Fields<'a> {
    refused: &'a mut BTreeMap<String, Refusal>,
    drawn: BTreeSet<String>,
}

/// Shows the choice of a catalog for a draft that has none. Returns the chosen one.
pub fn show_catalog(
    ui: &mut Ui,
    beginning: &Beginning,
    catalogs: &[ProjectPath],
    is_searching: bool,
    requests: &mut Vec<Request>,
) -> Option<ProjectPath> {
    ui.horizontal(|ui| {
        ui.strong(beginning.title());
        discard(ui, requests);
    });
    let text = if is_searching {
        "Searching the scenarios of the project for a catalog"
    } else if catalogs.is_empty() {
        "A scenario names the catalog of the native firmware. No scenario of the project has one."
    } else {
        "A scenario names the catalog of the native firmware. Those of the project have several."
    };
    ui.add(Label::new(text).wrap());
    catalog(ui, None, catalogs, requests)
}

fn discard(ui: &mut Ui, requests: &mut Vec<Request>) {
    let button = ui.button("Discard");
    if button.on_hover_text("Drop the draft").clicked() {
        requests.push(Request::DiscardDraft);
    }
}

/// Shows the list of the catalogs. Returns another one than `present`.
fn catalog(
    ui: &mut Ui,
    present: Option<&ProjectPath>,
    catalogs: &[ProjectPath],
    requests: &mut Vec<Request>,
) -> Option<ProjectPath> {
    let mut chosen = None;
    caption(ui, "Catalog", |ui| {
        ui.vertical(|ui| {
            let text = present.map_or("not chosen", ProjectPath::as_str);
            let texts = catalogs.iter().map(ProjectPath::as_str);
            if let Some(index) = list(ui, "Catalog of scenario", text, ui.available_width(), texts)
            {
                chosen = catalogs.get(index).cloned();
            }
            let button = ui.button("Choose catalog...");
            let hint = "Choose the directory of a catalog that no scenario names";
            if button.on_hover_text(hint).clicked() {
                requests.push(Request::ChooseNativeCatalog);
            }
        });
    });
    chosen.filter(|chosen| Some(chosen) != present)
}

/// Shows the draft.
pub fn show(
    ui: &mut Ui,
    sketch: &mut Sketch,
    document: &Document,
    catalogs: &[ProjectPath],
    requests: &mut Vec<Request>,
) {
    ui.horizontal(|ui| {
        ui.strong(sketch.title());
        ui.add(Label::new(RichText::new(sketch.state()).weak()).truncate());
    });
    ui.horizontal_wrapped(|ui| {
        let barrier = sketch.barrier(document);
        let save = Button::new("Save as scenario...");
        let save = ui.add_enabled(barrier.is_none(), save);
        let save =
            save.on_hover_text("Write the draft to a file below the directory of the project");
        let save = save.on_disabled_hover_text(barrier.as_deref().unwrap_or_default());
        if save.clicked() {
            requests.push(Request::SaveDraftAs);
        }
        if let Some(path) = sketch.path() {
            let save = ui.add_enabled(barrier.is_none(), Button::new("Save scenario"));
            let save = save.on_hover_text(format!("Write the draft to {path}"));
            let save = save.on_disabled_hover_text(barrier.unwrap_or_default());
            if save.clicked() {
                requests.push(Request::SaveDraft);
            }
        }
        discard(ui, requests);
    });
    let present = sketch.draft.catalog.clone();
    if let Some(chosen) = catalog(ui, Some(&present), catalogs, requests) {
        sketch.draft.catalog = chosen;
    }
    if present.as_str().starts_with("..") {
        let text = "The catalog is outside of the project. A run in CI needs it there too.";
        ui.add(Label::new(RichText::new(text).weak()).wrap());
    }
    for error in sketch.errors() {
        error_line(ui, &format!("[{}]: {}", error.code, error.headline));
    }
    let mut refused = std::mem::take(&mut sketch.refused);
    let mut fields = Fields {
        refused: &mut refused,
        drawn: BTreeSet::new(),
    };
    caption(ui, "Duration", |ui| {
        let duration = &sketch.draft.duration;
        if let Some(duration) = fields.real(ui, "Duration of scenario", duration, &Scale::time()) {
            sketch.draft.duration = duration;
        }
    });
    if let Some(needs) = sketch.needs().cloned() {
        keyed(ui, "blocks", |ui| blocks(ui, &sketch.draft.extent, &needs));
        keyed(ui, "inputs", |ui| {
            inputs(ui, &mut fields, sketch, &needs, requests);
        });
        keyed(ui, "schedules", |ui| {
            schedules(ui, &mut fields, sketch, document, &needs);
        });
        keyed(ui, "records", |ui| records(ui, sketch, &needs));
    }
    let drawn = fields.drawn;
    // A field that is gone does not keep the draft from running.
    refused.retain(|name, _| drawn.contains(name));
    sketch.refused = refused;
    for fault in sketch.faults(document) {
        error_line(ui, &fault);
    }
}

fn blocks(ui: &mut Ui, extent: &Extent, needs: &DraftNeeds) {
    let names = |names: &[Name]| {
        let names: Vec<_> = names.iter().map(Name::as_str).collect();
        names.join(", ")
    };
    let count = counted(needs.running.len(), "block");
    let text = match extent {
        Extent::Whole => format!("Runs {count}"),
        Extent::Blocks(_) => format!("Runs {count}: {}", names(&needs.running)),
    };
    ui.add(Label::new(text).wrap());
    if !needs.foreign.is_empty() {
        let text = format!("Left out, for a device only: {}", names(&needs.foreign));
        ui.add(Label::new(RichText::new(text).weak()).wrap());
    }
}

fn inputs(
    ui: &mut Ui,
    fields: &mut Fields<'_>,
    sketch: &mut Sketch,
    needs: &DraftNeeds,
    requests: &mut Vec<Request>,
) {
    ui.add_space(6.0);
    let list = &needs.needs.inputs;
    let is_open = |input: &&NeededInput| {
        !matches!(input.signal_type, NeededType::Unsupported(_))
            && sketch.draft.curve(input).is_none()
    };
    let open: Vec<NeededInput> = list.iter().filter(is_open).cloned().collect();
    ui.horizontal(|ui| {
        ui.strong("Inputs");
        let button = ui.add_enabled(!open.is_empty(), Button::new("Set others to 0"));
        let hint = "Give each input without a curve the constant 0 or false";
        let button = button.on_hover_text(hint);
        if button
            .on_disabled_hover_text("Each input has a curve")
            .clicked()
        {
            for input in &open {
                let form = match input.signal_type {
                    NeededType::Known(SignalType::Bool) => Form::ConstantBool,
                    _ => Form::Constant,
                };
                let curve = form.curve(&sketch.draft.duration);
                sketch.draft.curves.insert(input.signal.clone(), curve);
            }
        }
    });
    if list.is_empty() {
        ui.weak("None: the blocks that run make all signals");
    }
    for input in list {
        keyed(ui, input.signal.as_str(), |ui| {
            self::input(ui, fields, sketch, input, requests);
        });
    }
    let unused = sketch.draft.unused(&needs.needs);
    let unused: Vec<_> = unused.into_iter().cloned().collect();
    for signal in unused {
        // One of another type is with its input above.
        if list.iter().any(|input| input.signal == signal) {
            continue;
        }
        ui.horizontal(|ui| {
            ui.weak(format!("{signal}: curve without input"));
            let button = ui.small_button(icon::X);
            let name = format!("Remove curve of {signal}");
            named(ui, &button, &name);
            if button.on_hover_text(name).clicked() {
                sketch.draft.curves.remove(&signal);
            }
        });
    }
}

fn input(
    ui: &mut Ui,
    fields: &mut Fields<'_>,
    sketch: &mut Sketch,
    input: &NeededInput,
    requests: &mut Vec<Request>,
) {
    let signal = input.signal.as_str();
    let forms: Vec<Form> = match input.signal_type {
        NeededType::Unsupported(link_type) => {
            let text = format!("{signal}: no curve for the type {link_type}. Its block has to run");
            return error_line(ui, &text);
        }
        NeededType::Known(SignalType::Float) => Form::FLOAT.to_vec(),
        NeededType::Known(SignalType::Bool) => Form::BOOL.to_vec(),
        NeededType::Open => Form::FLOAT.into_iter().chain(Form::BOOL).collect(),
    };
    let scale = sketch.scale(input);
    let mut curve = sketch.draft.curve(input).cloned();
    caption(ui, signal, |ui| {
        let present = match &curve {
            None => "no curve",
            Some(Waveform::Playback(_)) => RECORD,
            Some(curve) => curve.node_name(),
        };
        let text = |form: &Form| match (input.signal_type, form) {
            (NeededType::Open, Form::ConstantBool) => "constant bool",
            _ => form.text(),
        };
        let name = format!("Curve of {signal}");
        let texts = forms.iter().map(text).chain([RECORD]);
        if let Some(index) = list(ui, &name, present, FORMS, texts) {
            match forms.get(index) {
                Some(form) => curve = Some(form.curve(&sketch.draft.duration)),
                // The curve changes with the answer of the dialog.
                None => requests.push(Request::ChooseCurve(input.signal.clone())),
            }
        }
    });
    ui.horizontal_wrapped(|ui| match &mut curve {
        Some(Waveform::Float(waveform)) => float(ui, fields, signal, waveform, &scale),
        Some(Waveform::Bool(waveform)) => bool(ui, fields, signal, waveform),
        Some(Waveform::Playback(recorded)) => {
            let channels = sketch.channels(&recorded.path.value, input);
            if playback(ui, fields, signal, recorded, &channels) {
                requests.push(Request::ChooseCurve(input.signal.clone()));
            }
        }
        None => {}
    });
    if let Some(curve) = curve {
        sketch.draft.curves.insert(input.signal.clone(), curve);
    }
}

/// Shows the values of a record. Returns whether the user wants another record.
fn playback(
    ui: &mut Ui,
    fields: &mut Fields<'_>,
    signal: &str,
    recorded: &mut RecordedChannel,
    channels: &[ChannelName],
) -> bool {
    let path = recorded.path.value.as_str();
    let (_, file) = path.rsplit_once('/').unwrap_or(("", path));
    let button = ui.button(file);
    named(ui, &button, &format!("Record of {signal}"));
    let is_clicked = button
        .on_hover_text(format!("{path}. Choose another record"))
        .clicked();
    let present = recorded.channel.value.as_str().to_owned();
    let names = channels.iter().map(ChannelName::as_str);
    if let Some(index) = list(ui, &format!("Channel of {signal}"), &present, FORMS, names) {
        recorded.channel = channels[index].clone().into();
    }
    fields.part(ui, signal, "start", &mut recorded.start, &Scale::time());
    is_clicked
}

fn float(
    ui: &mut Ui,
    fields: &mut Fields<'_>,
    signal: &str,
    waveform: &mut FloatWaveform,
    scale: &Scale,
) {
    let time = &Scale::time();
    match waveform {
        FloatWaveform::Constant(constant) => fields.part(ui, signal, "value", constant, scale),
        FloatWaveform::Step { at, from, to } => {
            fields.part(ui, signal, "from", from, scale);
            fields.part(ui, signal, "to", to, scale);
            fields.part(ui, signal, "at", at, time);
        }
        FloatWaveform::Ramp {
            at,
            until,
            from,
            to,
        } => {
            fields.part(ui, signal, "from", from, scale);
            fields.part(ui, signal, "to", to, scale);
            fields.part(ui, signal, "at", at, time);
            fields.part(ui, signal, "until", until, time);
        }
        FloatWaveform::Sine {
            frequency,
            amplitude,
            offset,
        } => {
            fields.part(ui, signal, "amplitude", amplitude, scale);
            fields.part(ui, signal, "offset", offset, scale);
            fields.part(ui, signal, "frequency", frequency, &Scale::frequency());
        }
        // No form of the list makes one.
        FloatWaveform::Chirp { .. } => {}
    }
}

fn bool(ui: &mut Ui, fields: &mut Fields<'_>, signal: &str, waveform: &mut BoolWaveform) {
    match waveform {
        BoolWaveform::Constant(value) => choose_bool(ui, signal, "value", value),
        BoolWaveform::Switch { from, times } => {
            choose_bool(ui, signal, "from", from);
            ui.weak("at");
            let name = format!("{signal} at");
            let present = times.iter().map(|time| time.value.to_string());
            let present = present.collect::<Vec<_>>().join(", ");
            let hint = "Times at which the value changes, with commas between them";
            let read = |text: &str| {
                let texts = text.split(',');
                let times = texts.map(|text| Scale::time().read(&name, text).map(At::from));
                times.collect::<Result<Vec<_>, _>>()
            };
            if let Some(read) = fields.text(ui, &name, &present, NUMBERS, hint, read) {
                *times = read;
            }
            ui.weak("s");
        }
    }
}

fn choose_bool(ui: &mut Ui, signal: &str, word: &str, value: &mut At<bool>) {
    ui.weak(word);
    let present = value.value.to_string();
    let texts = ["false", "true"];
    let name = format!("{signal} {word}");
    if let Some(index) = list(ui, &name, &present, NUMBER, texts.into_iter()) {
        *value = (index == 1).into();
    }
}

fn schedules(
    ui: &mut Ui,
    fields: &mut Fields<'_>,
    sketch: &mut Sketch,
    document: &Document,
    needs: &DraftNeeds,
) {
    let schedules = needs.needs.schedules.iter();
    let open = |schedule: &&NeededSchedule| schedule.needs_frequency || schedule.needs_priority;
    let open: Vec<_> = schedules.filter(open).collect();
    if open.is_empty() {
        return;
    }
    ui.add_space(6.0);
    ui.strong("Schedules");
    let rates = device::rates(document, sketch.draft.graph.as_ref());
    let draft = &mut sketch.draft;
    for schedule in open {
        let name = &schedule.name;
        caption(ui, name.as_str(), |ui| {
            if schedule.needs_frequency {
                let own = draft.frequencies.get(name).copied();
                let known = rates.get(name).copied();
                let present = own
                    .or(known)
                    .map_or_else(String::new, |rate| rate.to_string());
                let field = format!("Rate of {name}");
                let read = |text: &str| optional(&field, text);
                let hint = "Runs per second. An empty field takes the rate of the project";
                match fields.text(ui, &field, &present, NUMBER, hint, read) {
                    Some(Some(rate)) => drop(draft.frequencies.insert(name.clone(), rate)),
                    Some(None) => drop(draft.frequencies.remove(name)),
                    None => {}
                }
                ui.weak("Hz");
            }
        });
        if schedule.needs_priority {
            // The panel is too narrow for both fields in a line.
            caption(ui, "priority", |ui| {
                let own = draft.priorities.get(name);
                let present = own.map_or_else(String::new, ToString::to_string);
                let field = format!("Priority of {name}");
                let hint = "0 to 7. The greater one interrupts the others";
                let read = |text: &str| optional(&field, text);
                match fields.text(ui, &field, &present, NUMBER, hint, read) {
                    Some(Some(priority)) => {
                        draft.priorities.insert(name.clone(), priority);
                    }
                    Some(None) => drop(draft.priorities.remove(name)),
                    None => {}
                }
            });
        }
    }
}

/// Reads a whole number; `None` for an empty text.
fn optional<T: std::str::FromStr>(name: &str, text: &str) -> Result<Option<T>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    whole(name, text).map(Some)
}

fn records(ui: &mut Ui, sketch: &mut Sketch, needs: &DraftNeeds) {
    ui.add_space(6.0);
    let needs = &needs.needs;
    let recorded = sketch.draft.recorded(needs).to_vec();
    let title = format!("Recorded signals: {}", recorded.len());
    let list = CollapsingHeader::new(RichText::new(title).strong()).id_salt("list");
    // A recorded signal that is gone stays in the list, so that the user can take it out.
    let gone = recorded.iter().filter(|own| !needs.signals.contains(own));
    let mut chosen = None;
    list.default_open(true).show(ui, |ui| {
        for signal in needs.signals.iter().chain(gone) {
            let mut is_recorded = recorded.contains(signal);
            let line = ui.add(Checkbox::new(&mut is_recorded, signal.as_str()));
            if line.changed() {
                chosen = Some(signal.clone());
            }
        }
    });
    if let Some(signal) = chosen {
        sketch.draft.toggle_record(needs, &signal);
    }
}

impl Fields<'_> {
    /// Shows a field for a part of a curve with its word and unit.
    fn part(&mut self, ui: &mut Ui, signal: &str, word: &str, value: &mut At<Real>, scale: &Scale) {
        ui.weak(word);
        let name = format!("{signal} {word}");
        if let Some(read) = self.real(ui, &name, &value.value, scale) {
            *value = read.into();
        }
    }

    /// Shows a field for a number with its unit. Returns another number.
    fn real(&mut self, ui: &mut Ui, name: &str, present: &Real, scale: &Scale) -> Option<Real> {
        let text = scale.text(present);
        let read = self.text(ui, name, &text, NUMBER, "", |text| scale.read(name, text));
        if !scale.symbol().is_empty() {
            ui.weak(scale.symbol());
        }
        read
    }

    /// Shows a field. `Enter` and leaving the field take its text, and `Escape` drops it. One that
    /// `read` refuses stays with the reason.
    fn text<T>(
        &mut self,
        ui: &mut Ui,
        name: &str,
        present: &str,
        width: f32,
        hint: &str,
        read: impl FnOnce(&str) -> Result<T, String>,
    ) -> Option<T> {
        self.drawn.insert(name.to_owned());
        let id = ui.scope_id().with(("field", name));
        let typed = ui.data(|data| data.get_temp::<String>(id));
        let refused = self.refused.get(name);
        let mut text = match (&typed, refused) {
            (Some(typed), _) => typed.clone(),
            (None, Some(refused)) => refused.text.clone(),
            (None, None) => present.to_owned(),
        };
        let field = TextEdit::singleline(&mut text).id(id).desired_width(width);
        let field = field.text_color_opt(refused.map(|_| ui.visuals().error_fg_color));
        let response = ui.add(field);
        named(ui, &response, name);
        if response.changed() {
            ui.data_mut(|data| data.insert_temp(id, text.clone()));
        }
        let reason = refused.map(|refused| refused.reason.clone());
        let mut taken = None;
        if !response.has_focus() {
            let typed = ui.data_mut(|data| data.remove_temp::<String>(id));
            let is_dropped =
                response.lost_focus() && ui.input(|input| input.key_pressed(Key::Escape));
            if is_dropped {
                self.refused.remove(name);
            } else if let Some(text) = typed {
                match read(&text) {
                    Ok(value) => {
                        self.refused.remove(name);
                        taken = Some(value);
                    }
                    Err(reason) => {
                        self.refused
                            .insert(name.to_owned(), Refusal { text, reason });
                    }
                }
            }
        }
        match reason {
            Some(reason) => drop(response.on_hover_text(&reason)),
            None if !hint.is_empty() => drop(response.on_hover_text(hint)),
            None => {}
        }
        taken
    }
}

/// Shows a list of texts with an accessible name. Returns the place of another one than
/// `present`.
fn list<'t>(
    ui: &mut Ui,
    name: &str,
    present: &str,
    width: f32,
    texts: impl Iterator<Item = &'t str>,
) -> Option<usize> {
    let mut chosen = None;
    let height = ui.spacing().interact_size.y;
    ui.allocate_ui(vec2(width, height), |ui| {
        let shown = dropdown::show(ui, name, present, Lines::Fixed, |ui| {
            for (index, text) in texts.enumerate() {
                let line = ui.add(Button::selectable(text == present, text));
                if line.clicked() {
                    ui.close();
                    chosen = (text != present).then_some(index);
                }
            }
        });
        named(ui, &shown.response, name);
    });
    chosen
}

/// Shows widgets behind a name.
fn caption(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let height = ui.spacing().interact_size.y;
        let label = Label::new(name).truncate();
        ui.allocate_ui(vec2(CAPTION, height), |ui| {
            ui.set_min_width(CAPTION);
            ui.add(label);
        });
        add(ui);
    });
}

fn named(ui: &Ui, response: &eframe::egui::Response, name: &str) {
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(name));
}

pub(super) fn error_line(ui: &mut Ui, text: &str) {
    let text = RichText::new(text).color(ui.visuals().error_fg_color);
    ui.add(Label::new(text).wrap());
}
