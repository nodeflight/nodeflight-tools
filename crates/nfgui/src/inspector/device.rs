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

//! Values of params on the connected device beside those of the project.
//!
//! A field, a list and a button belong to the value that the window showed when the user began
//! to use them, and the device refuses a change of another one.

use eframe::egui::{
    Button, Color32, Id, Rect, Response, Role, TextStyle, TextWrapMode, Ui, WidgetInfo,
};
use nf_app::Snapshot;
use nf_app::command::Constant;
use nf_core::model::{HierarchicalName, ParamKind, ParamValue, Real};
use nf_device::show;
use nf_device::values::is_same;
use nf_diagram::{Edit, Picture};
use nfcp::param::Value;

use super::entry;
use super::form::{Form, Hints};
use super::values;
use crate::device::{Act, Matched, Row, Seen, Write};

/// Side of the device in a panel with the params of the project.
pub struct Side<'a> {
    pub matched: Matched<'a>,
    /// Gets the places that AI clients do not see.
    pub private: &'a mut Vec<Rect>,
    pub acts: &'a mut Vec<Act>,
}

/// Value on the device that a field shows and changes.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct DeviceValue {
    pub(super) seen: Seen,
    /// Declaration of the param in the project.
    pub(super) kind: ParamKind,
}

impl DeviceValue {
    pub(super) fn present(&self) -> String {
        text(&self.kind, self.seen.value)
    }

    /// Returns the description of the change, which names no value.
    pub(super) fn label(&self) -> String {
        format!("Set value of {} on device", self.seen.name)
    }

    /// Returns the change for the text of the field; `None` for the present value, also when
    /// only its spelling differs.
    pub(super) fn change(&self, text: &str) -> Result<Option<Write>, String> {
        if text == self.present() {
            return Ok(None);
        }
        // Without a value of the project's type, nothing is kept.
        let present = param_value(self.seen.value).unwrap_or(ParamValue::Bool(false));
        let new = entry::constant(self.seen.name.as_str(), &self.kind, &present, text)?;
        let Some(new) = new else {
            return Ok(None);
        };
        let new = match (&self.kind, &new) {
            (ParamKind::Float(_), Constant::Number(number)) => number.to_f32().map(Value::Float),
            (ParamKind::Int(_), Constant::Number(number)) => number.to_i32().map(Value::Int),
            (_, Constant::Bool(value)) => Some(Value::Bool(*value)),
            (ParamKind::Bool { .. }, Constant::Number(_)) => None,
        };
        let new = new.ok_or("[type error]: Invalid value for device")?;
        Ok(self.write(new))
    }

    fn write(&self, new: Value) -> Option<Write> {
        let seen = self.seen.clone();
        (!is_same(seen.value, new)).then_some(Write { seen, new })
    }
}

/// Returns the value as the project has it; `None` for a float that is not finite.
fn param_value(value: Value) -> Option<ParamValue> {
    Some(match value {
        Value::Float(value) => ParamValue::Number(Real::new(value)?),
        Value::Int(value) => ParamValue::Number(value.into()),
        Value::Bool(value) => ParamValue::Bool(value),
    })
}

/// Returns the text of a value of the device in the unit of the project.
pub(crate) fn text(kind: &ParamKind, value: Value) -> String {
    match param_value(value) {
        Some(value) => kind.text(&value),
        None => show::value(value),
    }
}

/// Returns the declaration of a param of the project and the unit of its texts.
pub(crate) fn declared<'a>(project: &'a Snapshot, name: &str) -> Option<(&'a ParamKind, String)> {
    let kind = entry::declaration(project, name)?;
    Some((kind, values::unit_of(project, kind)))
}

/// Returns the edit that takes values of the device into the project, as one step. Its label
/// names no value.
pub fn keep(picture: &Picture, rows: &[Row]) -> Result<Edit, String> {
    let label = match rows {
        [row] => format!("Keep value of {}", row.seen.name),
        rows => format!("Keep {} values", rows.len()),
    };
    let mut all = picture.edit(label, Vec::new());
    all.revisions.clear();
    for Row { seen, .. } in rows {
        let unknown = || format!("[edit error]: Unknown param {}", seen.name);
        let name = HierarchicalName::new(seen.name.as_str()).ok_or_else(unknown)?;
        let value = match param_value(seen.value) {
            Some(ParamValue::Number(number)) => Constant::Number(number.literal().clone()),
            Some(ParamValue::Bool(value)) => Constant::Bool(value),
            None => return Err(format!("[range error]: Not a finite number, {name}")),
        };
        if let Some(edit) = entry::set_value(picture, &name, Some(value))? {
            all.commands.extend(edit.commands);
            all.revisions.extend(edit.revisions);
        }
    }
    Ok(all)
}

/// Returns `present`, or what it was when the use of a widget began.
fn since_begin<T>(ui: &Ui, id: Id, is_used: bool, present: T) -> T
where
    T: Clone + Send + Sync + 'static,
{
    let own = ui.data(|data| data.get_temp::<T>(id)).unwrap_or(present);
    ui.data_mut(|data| {
        if is_used {
            data.insert_temp(id, own.clone());
        } else {
            data.remove::<T>(id);
        }
    });
    own
}

/// Texts of the actions on one value.
pub(crate) const TEXTS: [&str; 2] = ["Keep in project", "Revert device"];

/// Texts and accessible names of the two actions on values that differ.
pub(crate) struct Labels<'a> {
    pub keep: [&'a str; 2],
    pub revert: [&'a str; 2],
}

/// Shows the two actions on values that differ. An action takes the values that the window
/// showed at the press.
pub(crate) fn actions(
    ui: &mut Ui,
    matched: &Matched<'_>,
    project: &Snapshot,
    rows: &[Row],
    labels: &Labels<'_>,
    acts: &mut Vec<Act>,
) {
    // Rows go with their values, and those of another param take the place. A repeated click
    // would act on it.
    let resting = Id::unique("clicked action on values of device");
    let pointer = ui.input(|input| input.pointer.latest_pos());
    let clicked = ui.data(|data| data.get_temp::<Rect>(resting));
    let is_there = |place: Rect| pointer.is_some_and(|pointer| place.contains(pointer));
    let is_resting = clicked.is_some_and(is_there);
    if clicked.is_some() && !is_resting {
        ui.data_mut(|data| data.remove::<Rect>(resting));
    }

    let barrier = matched.barrier_of(rows).map(|reason| {
        let text = reason.split_once("]: ").map(|(_, text)| text);
        text.unwrap_or(reason)
    });
    let barrier = barrier.or(is_resting.then_some("Move the pointer away before the next click"));
    let has_files = !project.project().variables().is_empty();
    let keep_barrier = barrier.or((!has_files).then_some("Missing variables file"));
    let act = |ui: &mut Ui, [text, name]: [&str; 2], barrier: Option<&str>| {
        let button = Button::new(text)
            .frame_when_inactive(text.is_ascii())
            .wrap_mode(TextWrapMode::Extend);
        new_row_unless_fits(ui, text);
        let id = ui.scope_id().with(name);
        let response = crate::bars::keyed(ui, id, |ui| ui.add_enabled(barrier.is_none(), button));
        response.widget_info(|| WidgetInfo::labeled(Role::Button, barrier.is_none(), name));
        let is_down = response.is_pointer_button_down_on();
        let rows = since_begin(ui, id.with("rows"), is_down, rows.to_vec());
        let is_clicked = response.clicked();
        if is_clicked && pointer.is_some() {
            ui.data_mut(|data| data.insert_temp(resting, response.rect));
        }
        hovered(response, name, barrier);
        is_clicked.then_some(rows)
    };
    acts.extend(act(ui, labels.keep, keep_barrier).map(Act::Keep));
    acts.extend(act(ui, labels.revert, barrier).map(Act::Revert));
}

/// Starts a row for a button with `text` that does not fit into the rest of this one. The
/// button has a part of the window of its own, which does not wrap to the next row.
fn new_row_unless_fits(ui: &mut Ui, text: &str) {
    let font = TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
    let width = galley.size().x + 2.0 * ui.spacing().button_padding.x;
    let is_first = ui.cursor().left() <= ui.max_rect().left();
    if !is_first && ui.available_size_before_wrap().x < width {
        ui.end_row();
    }
}

fn hovered(response: Response, name: &str, barrier: Option<&str>) {
    let response = response.on_hover_text(name);
    if let Some(barrier) = barrier {
        response.on_disabled_hover_text(format!("{name}\n{barrier}"));
    }
}

/// Shows the value of a param on the device, and the actions when it is another one than in
/// the project.
pub(super) fn show(
    form: &mut Form<'_>,
    ui: &mut Ui,
    param: &HierarchicalName,
    kind: &ParamKind,
    unit: &str,
) {
    let Some(row) = form.device.as_ref().map(|side| side.matched.row(param)) else {
        return;
    };
    let name = format!("Device value of {param}");
    let group = ui.scope(|ui| {
        let hints = Hints {
            caption: "Device",
            unit,
            doc: param.as_str(),
            details: match &row {
                Some(_) => "Differs from project".to_owned(),
                None => String::new(),
            },
            is_other: row.is_some(),
            ..Hints::default()
        };
        field(form, ui, &name, param, kind, hints);
        form.refusal(ui, &name);
        if let Some(row) = row {
            ui.horizontal_wrapped(|ui| {
                let names = [
                    format!("Keep value of {param} in project"),
                    format!("Revert value of {param} on device"),
                ];
                buttons(form, ui, row, TEXTS, &names)
            });
        }
    });
    cover(form, ui, group.response.rect);
}

/// Shows the actions on the value of one param, with their accessible names. Each panel has
/// its own ones, since several can show the param at once.
pub(super) fn buttons(
    form: &mut Form<'_>,
    ui: &mut Ui,
    row: Row,
    texts: [&str; 2],
    names: &[String; 2],
) {
    if let Some(side) = &mut form.device {
        let labels = Labels {
            keep: [texts[0], &names[0]],
            revert: [texts[1], &names[1]],
        };
        let project = form.picture.project();
        actions(ui, &side.matched, project, &[row], &labels, side.acts);
    }
}

/// Hides a place from AI clients.
pub(super) fn cover(form: &mut Form<'_>, ui: &Ui, place: Rect) {
    if let Some(side) = &mut form.device {
        let place = place.expand(2.0).intersect(ui.clip_rect());
        if place.is_positive() {
            side.private.push(place);
        }
    }
}

/// Shows the field for the value of a param on the device, without the reason of a refusal.
pub(super) fn field(
    form: &mut Form<'_>,
    ui: &mut Ui,
    name: &str,
    param: &HierarchicalName,
    kind: &ParamKind,
    hints: Hints<'_>,
) {
    let Some(side) = &form.device else {
        return;
    };
    let Some(seen) = side.matched.seen(param) else {
        return;
    };
    // The device has not confirmed the last change yet.
    let is_editable = !side.matched.is_pending(param);
    let value = DeviceValue {
        seen,
        kind: kind.clone(),
    };
    if !matches!(kind, ParamKind::Bool { .. }) {
        return form.device_text(ui, name, value, hints, is_editable);
    }
    let options = [false, true].map(|value| (value.to_string(), value));
    let present = value.present();
    let chosen = form.device_choice(ui, name, &present, hints, options.to_vec(), is_editable);
    let id = ui.scope_id().with((name, "seen"));
    let value = since_begin(ui, id, chosen.list.is_some(), value);
    if let Some(list) = chosen.list
        && let Some(side) = &mut form.device
    {
        // The list lies over other panels.
        side.private.push(list);
    }
    if let Some((_, new)) = chosen.chosen {
        form.send_write(name, value.label(), value.write(Value::Bool(new)));
    }
}
