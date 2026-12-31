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

//! List of the signals of a row, with their values.

use eframe::egui::{
    Align, Button, Label, Layout, Rect, RichText, Role, Sense, Stroke, TextStyle, TextWrapMode, Ui,
    UiBuilder, WidgetInfo, WidgetText, pos2, vec2,
};
use egui_phosphor::regular as icon;
use nf_record::{Name, Value};

use super::draw;
use super::drawing::RowDrawing;
use super::format::{self, Digits};
use super::reading::Reading;
use super::signals::{Row, Signal, Signals};
use crate::bars;
use crate::theme;

/// Space of a value, in digits.
const VALUE: f32 = 10.0;
const SAMPLE_WIDTH: f32 = 14.0;
/// Largest width of a unit.
const UNIT: f32 = 64.0;

/// Returns the height of a list of `count` lines.
pub fn height(ui: &Ui, count: usize) -> f32 {
    let count = count as f32;
    count * line_height(ui)
}

fn line_height(ui: &Ui) -> f32 {
    ui.text_style_height(&TextStyle::Body) + 4.0
}

/// Returns the width of the widest unit, which every row has space for.
pub fn unit_width(ui: &Ui, signals: &Signals) -> f32 {
    let widths = signals.rows().iter().map(|row| {
        let text = WidgetText::from(row.symbol());
        let text = text.into_galley(ui, Some(TextWrapMode::Extend), UNIT, TextStyle::Body);
        text.size().x
    });
    widths.fold(0.0, f32::max).min(UNIT)
}

/// Shows the signals with their values, and below each the value of the run before. Returns the
/// signal that the user removes.
pub fn show(
    ui: &mut Ui,
    place: Rect,
    row: &Row,
    drawing: &RowDrawing,
    reading: &Reading<'_>,
    unit_width: f32,
) -> Option<Name> {
    let mut removed = None;
    let height = line_height(ui);
    let mut line = Rect::from_min_size(place.min, vec2(place.width(), height));
    for ((color, signal), lines) in row.signals().zip(&drawing.lines) {
        let color = theme::signals(ui.visuals())[color];
        let behind = drawing.behind.iter().find(|own| own.place == lines.place);
        let largest = behind.map_or(0.0, |behind| behind.largest);
        let digits = Digits::new(lines.largest.max(largest));
        let text = |value: Value| format::value(&signal.values, value, digits);
        let value = reading.value(&signal.name).map(text);
        let layout = Layout::right_to_left(Align::Center);
        // The identity follows the signal, so that a click stays one on it.
        let id = ui.scope_id().with(("signal", signal.name.as_str()));
        let child = UiBuilder::new().max_rect(line).layout(layout).scope_id(id);
        let mut child = ui.new_child(child);
        child.spacing_mut().item_spacing.x = 6.0;
        let y = line.center().y;
        let ends = [pos2(line.left(), y), pos2(line.left() + SAMPLE_WIDTH, y)];
        child.painter().line_segment(ends, Stroke::new(2.5, color));
        let (is_removed, right) = show_line(&mut child, signal, value, unit_width);
        if is_removed {
            removed = Some(signal.name.clone());
        }
        line = line.translate(vec2(0.0, height));
        if behind.is_some() {
            let value = reading.before(&signal.name).map(text);
            let child = UiBuilder::new().max_rect(line.with_max_x(right));
            let child = child.layout(layout).scope_id(id.with("before"));
            let mut child = ui.new_child(child);
            let y = line.center().y;
            let ends = [pos2(line.left(), y), pos2(line.left() + SAMPLE_WIDTH, y)];
            let stroke = Stroke::new(2.5, draw::faint(ui.visuals(), color));
            child.painter().line_segment(ends, stroke);
            show_before(&mut child, signal, value);
            line = line.translate(vec2(0.0, height));
        }
    }
    removed
}

/// Returns a name that is wider than `width` without its first characters; `None` for one that
/// fits. The end tells the signals of a graph apart, since they share the names of the instances
/// before it.
fn shortened(ui: &Ui, name: &str, width: f32) -> Option<String> {
    let fits = |text: &str| {
        let text = WidgetText::from(text);
        let text = text.into_galley(ui, Some(TextWrapMode::Extend), width, TextStyle::Body);
        text.size().x <= width
    };
    if fits(name) {
        return None;
    }
    let mut ends = name.char_indices().skip(1);
    let short = ends.find_map(|(start, _)| {
        let short = format!("\u{2026}{}", &name[start..]);
        fits(&short).then_some(short)
    });
    Some(short.unwrap_or_else(|| "\u{2026}".to_owned()))
}

/// Shows the line below a signal, whose value ends where that of the signal does.
fn show_before(ui: &mut Ui, signal: &Signal, value: Option<String>) {
    let text = value.as_deref().unwrap_or(format::NONE);
    let label = ui.add(Label::new(RichText::new(text).monospace().weak()).truncate());
    let unit = match signal.values.symbol() {
        symbol if value.is_some() && !symbol.is_empty() => format!(" {symbol}"),
        _ => String::new(),
    };
    let name = format!("{} before: {text}{unit}", signal.name);
    label.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.add_space(SAMPLE_WIDTH + 6.0);
        ui.add(Label::new(RichText::new("run before").weak()).truncate());
    });
}

/// Shows a line of the list from its right end. Returns whether the user removes the signal, and
/// the right end of its value.
fn show_line(ui: &mut Ui, signal: &Signal, value: Option<String>, unit_width: f32) -> (bool, f32) {
    let name = signal.name.as_str();
    let symbol = signal.values.symbol();
    let button = Button::new(RichText::new(icon::X).small()).frame_when_inactive(false);
    let button = ui.add(button);
    bars::name(&button, &format!("Remove {name}"));
    let is_removed = button.on_hover_text("Remove signal from plot").clicked();

    let height = ui.available_height();
    let left = Layout::left_to_right(Align::Center);
    if unit_width > 0.0 {
        ui.allocate_ui_with_layout(vec2(unit_width, height), left, |ui| {
            ui.set_min_width(unit_width);
            ui.add(Label::new(RichText::new(&symbol).weak()).truncate());
        });
    }

    let text = value.as_deref().unwrap_or(format::NONE);
    let digit = ui.fonts_mut(|fonts| {
        let font = TextStyle::Monospace.resolve(ui.style());
        fonts.glyph_width(&font, '0')
    });
    let right = Layout::right_to_left(Align::Center);
    let width = VALUE * digit;
    let shown = ui.allocate_ui_with_layout(vec2(width, height), right, |ui| {
        ui.set_min_width(width);
        let label = Label::new(RichText::new(text).monospace()).truncate();
        let label = ui.add(label.sense(Sense::hover()));
        let unit = match &value {
            Some(_) if !symbol.is_empty() => format!(" {symbol}"),
            _ => String::new(),
        };
        label.widget_info(|| {
            WidgetInfo::labeled(Role::Label, true, format!("{name}: {text}{unit}"))
        });
    });

    ui.with_layout(left, |ui| {
        ui.add_space(SAMPLE_WIDTH + 6.0);
        let short = shortened(ui, name, ui.available_width());
        let label = ui.add(Label::new(short.as_deref().unwrap_or(name)).extend());
        label.widget_info(|| WidgetInfo::labeled(Role::Label, true, name));
        if short.is_some() {
            label.on_hover_text(name);
        }
    });
    (is_removed, shown.response.rect.right())
}
