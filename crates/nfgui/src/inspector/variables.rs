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

//! Panel with the values of all params of the project, on the fields of the inspector.

use std::sync::Arc;

use eframe::egui::{
    Align, Align2, Button, Color32, Layout, Rect, Response, RichText, Role, ScrollArea, Sense,
    TextEdit, TextStyle, TextWrapMode, Ui, UiBuilder, WidgetInfo, WidgetText, pos2, vec2,
};
use egui_phosphor::regular as icon;
use nf_app::{
    Snapshot, SortDirection, StrayReason, StrayValue, TunableParam, Variable, VariableColumn,
    VariableFilter, VariableOrder, VariableTable,
};
use nf_core::model::ParamKind;
use nf_diagram::Picture;

use super::device::{self, Side, cover};
use super::entry;
use super::form::{Form, Hints};
use super::{Area, Inspector, SCROLL_BAR, values};
use crate::command::{Request, ViewCommand};
use crate::document::Access;
use crate::focus::revealing;

/// Accessible name of the search field.
const SEARCH: &str = "Search variables";
const CHANGED_ONLY: &str = "Changed only";

/// Starts of the accessible names of the widgets of a row, before the name of the param.
/// The inspector can show the same param, and has other names.
const FIELD: &str = "Variable ";
const USE_DEFAULT: &str = "Use default of ";
const REMOVE: &str = "Remove value ";
const DEVICE_FIELD: &str = "Device variable ";

/// Height of a row. All have the same, so that only those on the window are drawn.
const HEIGHT: f32 = 24.0;
/// Free space at the right of a cell.
const GAP: f32 = 6.0;
/// Space for a unit behind the field of a value.
const UNIT: f32 = 44.0;
/// Least widths of the columns, those of [`VariableColumn::ALL`] and the button. A narrower
/// panel scrolls.
const WIDTHS: [f32; 6] = [126.0, 132.0, 66.0, 124.0, 96.0, 24.0];
/// Parts of the columns in the width beyond that.
const SHARES: [f32; 6] = [0.4, 0.15, 0.1, 0.2, 0.15, 0.0];
/// Width of the column with the values of the device, which stands behind the one with the
/// values of the project while there is a device to compare with.
const DEVICE: f32 = 156.0;
/// Space for the two actions behind the field of a value of the device.
const ACTIONS: f32 = 60.0;

/// State of the panel between frames.
#[derive(Debug, Default)]
pub struct VariablePanel {
    filter: VariableFilter,
    /// Follows from the project and the filter.
    list: Option<List>,
    /// Button that the pointer has clicked and not left. The one of another param can take
    /// its place, so a repeated click would change that one.
    clicked: Option<Rect>,
}

/// Rows for a state of the project.
#[derive(Debug)]
struct List {
    project: Snapshot,
    table: VariableTable,
    filter: VariableFilter,
    /// Places in the table.
    rows: Vec<usize>,
}

/// Places in a row.
struct Cells {
    /// Those of [`VariableColumn::ALL`] and the button.
    own: [Rect; 6],
    /// `None` without a device to compare with.
    device: Option<Rect>,
}

/// Look of a row.
struct Row {
    cells: Cells,
    /// The pointer has not left a button since its click.
    is_resting: bool,
}

impl List {
    fn new(project: &Snapshot, filter: &VariableFilter) -> Self {
        let table = project.variables();
        Self {
            project: project.clone(),
            rows: table.select(filter),
            filter: filter.clone(),
            table,
        }
    }

    /// Returns the list for a state of the project and a filter. Computes what differs.
    fn follow(own: Option<Self>, project: &Snapshot, filter: &VariableFilter) -> Self {
        match own {
            Some(mut list) if list.project == *project => {
                if list.filter != *filter {
                    list.rows = list.table.select(filter);
                    list.filter = filter.clone();
                }
                list
            }
            _ => Self::new(project, filter),
        }
    }

    fn row(&self, index: usize) -> Option<&Variable> {
        self.table.get(*self.rows.get(index)?)
    }
}

impl VariablePanel {
    /// Shows the values. `picture` is the one of the top graph.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        inspector: &mut Inspector,
        picture: &Arc<Picture>,
        access: Access,
        device: Option<Side<'_>>,
        requests: &mut Vec<Request>,
    ) {
        let pointer = ui.input(|input| input.pointer.latest_pos());
        let is_there = |place: &Rect| pointer.is_some_and(|pointer| place.contains(pointer));
        self.clicked = self.clicked.filter(is_there);

        self.show_bar(ui);
        let mut form = Form {
            inspector,
            picture,
            area: Area::Variables,
            is_editable: access == Access::Edit,
            computed: None,
            scopes: Vec::new(),
            omitted: 0,
            device,
        };
        let area = ScrollArea::horizontal().id_salt("columns");
        area.auto_shrink(false).show(ui, |ui| {
            let has_device = form.device.is_some();
            let least = least(has_device) + SCROLL_BAR;
            ui.set_width(ui.available_width().max(least));
            ui.spacing_mut().item_spacing.y = 0.0;
            let device = self.show_header(ui, has_device);
            let list = List::follow(self.list.take(), picture.project(), &self.filter);
            // The area of the rows scrolls only down, and a column can be out of the panel.
            revealing(ui, |ui| self.show_rows(ui, &mut form, &list, requests));
            self.list = Some(list);
            if let Some(title) = device {
                let column = title.with_max_y(ui.clip_rect().bottom());
                cover(&mut form, ui, column);
            }
        });
    }

    fn show_bar(&mut self, ui: &mut Ui) {
        /// Width of the choice beside the field.
        const CHOICE: f32 = 130.0;
        const LEAST: f32 = 80.0;
        ui.horizontal(|ui| {
            let field = TextEdit::singleline(&mut self.filter.search).hint_text("Search");
            let width = (ui.available_width() - CHOICE).max(LEAST);
            let field = ui.add(field.desired_width(width));
            ui.ctx()
                .accesskit_node_builder(field.id, |node| node.set_label(SEARCH));
            ui.checkbox(&mut self.filter.changed_only, CHANGED_ONLY)
                .on_hover_text("Only params with a value in a file");
        });
    }

    /// Shows the titles, which sort the rows. Returns the place of the one of the device.
    fn show_header(&mut self, ui: &mut Ui, has_device: bool) -> Option<Rect> {
        let Cells { own, device } = Cells::new(line(ui), has_device);
        if let Some(place) = device {
            text(ui, place, "Device", ui.visuals().weak_text_color());
        }
        for (column, place) in VariableColumn::ALL.into_iter().zip(own) {
            let title = title(column);
            let mark = match self.filter.order {
                VariableOrder::Column(own, direction) if own == column => match direction {
                    SortDirection::Ascending => icon::CARET_UP,
                    SortDirection::Descending => icon::CARET_DOWN,
                },
                _ => "",
            };
            let text = RichText::new(format!("{title} {mark}")).weak();
            let name = format!("Sort by {}", title.to_lowercase());
            let button = Button::new(text).frame_when_inactive(false).truncate();
            // A painted cell has no padding, so its title starts at the same place without it.
            let place = match column {
                VariableColumn::Name | VariableColumn::Value => place,
                VariableColumn::Default | VariableColumn::Type | VariableColumn::File => {
                    place.with_min_x(place.left() - ui.spacing().button_padding.x)
                }
            };
            let response = within(ui, place, &name, |ui| ui.add(button));
            crate::bars::name(&response, &name);
            if response.on_hover_text(name).clicked() {
                self.filter.order = self.filter.order.clicked(column);
            }
        }
        device
    }

    fn show_rows(
        &mut self,
        ui: &mut Ui,
        form: &mut Form<'_>,
        list: &List,
        requests: &mut Vec<Request>,
    ) {
        if list.rows.is_empty() {
            ui.weak(if self.filter == VariableFilter::default() {
                "No params"
            } else {
                "No match"
            });
            return;
        }
        // The reason of a refusal has a line of its own below the row.
        let refused = form.inspector.refused_in(&Area::Variables);
        let refused = refused.and_then(|widget| {
            let mut starts = [FIELD, USE_DEFAULT, REMOVE, DEVICE_FIELD].into_iter();
            let name = starts.find_map(|start| widget.strip_prefix(start))?;
            let is_own = |index: &usize| {
                let own = list.row(*index).map(Variable::name);
                own.is_some_and(|own| own.as_str() == name)
            };
            Some(((0..list.rows.len()).find(is_own)?, widget.to_owned()))
        });
        let count = list.rows.len() + usize::from(refused.is_some());
        let area = ScrollArea::vertical().id_salt("rows").auto_shrink(false);
        area.show_rows(ui, HEIGHT, count, |ui, range| {
            revealing(ui, |ui| {
                for index in range {
                    let rect = line(ui);
                    let index = match &refused {
                        Some((row, widget)) if index == row + 1 => {
                            reason(ui, rect, form, widget);
                            if widget.starts_with(DEVICE_FIELD) {
                                cover(form, ui, rect);
                            }
                            continue;
                        }
                        Some((row, _)) if index > *row => index - 1,
                        _ => index,
                    };
                    let Some(variable) = list.row(index) else {
                        continue;
                    };
                    if let Some((row, widget)) = &refused
                        && *row == index
                        && let Some((_, true)) = form.reason(widget)
                    {
                        let below = rect.with_max_y(rect.bottom() + HEIGHT);
                        ui.scroll_to_rect(below, None);
                    }
                    // The place of a row changes with the order, its identity does not.
                    let id = ui.scope_id().with(variable.name().as_str());
                    let builder = UiBuilder::new().max_rect(rect).scope_id(id);
                    let mut ui = ui.new_child(builder);
                    let row = Row {
                        cells: Cells::new(rect, form.device.is_some()),
                        is_resting: self.clicked.is_some(),
                    };
                    let button = match variable {
                        Variable::Param(param) => row.param(&mut ui, form, param, requests),
                        Variable::Stray(stray) => row.stray(&mut ui, form, stray),
                    };
                    if let Some(button) = button
                        && button.clicked_by(eframe::egui::PointerButton::Primary)
                    {
                        self.clicked = Some(button.rect);
                    }
                }
            });
        });
    }
}

impl Row {
    /// Shows a param. Returns the button that takes its value out of the file.
    fn param(
        &self,
        ui: &mut Ui,
        form: &mut Form<'_>,
        param: &TunableParam,
        requests: &mut Vec<Request>,
    ) -> Option<Response> {
        let name = param.name.as_str();
        let [first, value, default, kind, file, last] = self.cells.own;
        let button = Button::new(name).frame_when_inactive(false).truncate();
        let button = within(ui, first, "name", |ui| ui.add(button));
        crate::bars::name(&button, &format!("Show param {name}"));
        let help = format!("{name}\n{}", param.doc);
        if button.on_hover_text(help.trim_end()).clicked() {
            let command = ViewCommand::ShowParam(name.to_owned());
            requests.push(Request::View(command));
        }

        let unit = values::unit(form.picture, &param.kind);
        let field = value.with_max_x(value.right() - UNIT);
        // The field starts at the top of its space.
        let above = (HEIGHT - ui.spacing().interact_size.y) / 2.0;
        let field = field.with_min_y(field.top() + above);
        within(ui, field, "value", |ui| {
            let hints = Hints {
                doc: name,
                ..Hints::default()
            };
            let label = format!("{FIELD}{name}");
            values::field(form, ui, &label, &param.name, &param.kind, hints);
        });
        let weak = ui.visuals().weak_text_color();
        let behind = value.with_min_x(field.right() + GAP);
        text(ui, behind, &unit, ui.visuals().text_color());
        if let Some(cell) = self.cells.device {
            device_cell(ui, form, cell.with_min_y(cell.top() + above), param);
        }

        let default_text = param.kind.text(&param.kind.default_value());
        let kind_text = kind_text(&param.kind);
        let (file_text, file_color) = match &param.given {
            Some(given) => (given.file.as_str(), ui.visuals().text_color()),
            None => ("default", weak),
        };
        text(ui, default, &default_text, weak);
        text(ui, kind, &kind_text, weak);
        text(ui, file, file_text, file_color);
        let default_text = format!("default {default_text} {unit}");
        let facts = [default_text.trim_end(), &kind_text, file_text];
        info(ui, default.union(file), name, &facts, "");

        param.given.as_ref()?;
        let name = format!("{USE_DEFAULT}{name}");
        Some(self.button(ui, form, last, icon::ERASER, &name, &param.name))
    }

    /// Shows a value that no param takes. Returns the button that removes it.
    fn stray(&self, ui: &mut Ui, form: &mut Form<'_>, stray: &StrayValue) -> Option<Response> {
        let name = stray.name.as_str();
        let [first, value, default, kind, file, last] = self.cells.own;
        let color = ui.visuals().warn_fg_color;
        let shown = stray.given.value.to_string();
        let (reason, help) = match &stray.reason {
            StrayReason::Missing => ("no param".to_owned(), "No param has this name".to_owned()),
            StrayReason::Bound(param) => (
                format!("follows {param}"),
                format!("The param has the value of {param}"),
            ),
            StrayReason::Unknown => (
                "graph not known".to_owned(),
                "The graph of the instance is not known".to_owned(),
            ),
        };
        // The texts start where those of the button and the field of a param do.
        let padding = ui.spacing().button_padding.x;
        let [start, inner] = [first, value].map(|cell| cell.with_min_x(cell.left() + padding));
        text(ui, start, &format!("{} {name}", icon::WARNING), color);
        text(ui, inner, &shown, ui.visuals().text_color());
        // It has no default, so the reason takes the space.
        text(ui, default.union(kind), &reason, color);
        text(ui, file, &stray.given.file, ui.visuals().text_color());
        let facts = [shown.as_str(), &reason, &stray.given.file];
        info(ui, first.union(file), name, &facts, &help);

        // Without the graph, the value is not known to be superfluous.
        if stray.reason == StrayReason::Unknown {
            return None;
        }
        let name = format!("{REMOVE}{name}");
        Some(self.button(ui, form, last, icon::TRASH, &name, &stray.name))
    }

    fn button(
        &self,
        ui: &mut Ui,
        form: &mut Form<'_>,
        place: Rect,
        icon: &str,
        name: &str,
        param: &nf_core::model::HierarchicalName,
    ) -> Response {
        let is_possible = !self.is_resting;
        let response = within(ui, place, "button", |ui| {
            values::use_default(form, ui, icon, name, param, is_possible)
        });
        if self.is_resting {
            let help = format!("{name}\nMove the pointer away before the next click");
            return response.on_disabled_hover_text(help);
        }
        response
    }
}

fn title(column: VariableColumn) -> &'static str {
    match column {
        VariableColumn::Name => "Name",
        VariableColumn::Value => "Value",
        VariableColumn::Default => "Default",
        VariableColumn::Type => "Type, range",
        VariableColumn::File => "File",
    }
}

/// Returns the type and the range of a param.
fn kind_text(kind: &ParamKind) -> String {
    let word = kind.value_type();
    match entry::range(kind) {
        range if range.is_empty() => word.to_string(),
        range => format!("{word}, {range}"),
    }
}

/// Takes the space of a row.
fn line(ui: &mut Ui) -> Rect {
    let size = vec2(ui.available_width(), HEIGHT);
    ui.allocate_exact_size(size, Sense::hover()).0
}

/// Returns the least width of a row without the scroll bar.
fn least(has_device: bool) -> f32 {
    let device = if has_device { DEVICE } else { 0.0 };
    WIDTHS.iter().sum::<f32>() + device
}

impl Cells {
    fn new(row: Rect, has_device: bool) -> Self {
        let row = row.with_max_x(row.right() - SCROLL_BAR);
        let more = (row.width() - least(has_device)).max(0.0);
        let place = |left: f32, right: f32| {
            Rect::from_min_max(pos2(left, row.top()), pos2(right, row.bottom()))
        };
        let mut left = row.left();
        let mut device = None;
        let own = std::array::from_fn(|index| {
            if has_device && index == 2 {
                device = Some(place(left, left + DEVICE - GAP));
                left += DEVICE;
            }
            let right = left + WIDTHS[index] + SHARES[index] * more;
            // The button needs its whole width.
            let gap = if index == WIDTHS.len() - 1 { 0.0 } else { GAP };
            let cell = place(left, right - gap);
            left = right;
            cell
        });
        Self { own, device }
    }
}

/// Shows the value of a param on the device, and the actions when it is another one than in
/// the project.
fn device_cell(ui: &mut Ui, form: &mut Form<'_>, cell: Rect, param: &TunableParam) {
    let name = param.name.as_str();
    let row = form.device.as_ref().and_then(|side| side.matched.row(name));
    let field = cell.with_max_x(cell.right() - ACTIONS);
    within(ui, field, "device value", |ui| {
        let doc = match &row {
            Some(_) => format!("{name}, value on device differs from project"),
            None => format!("{name}, value on device"),
        };
        let hints = Hints {
            doc: &doc,
            is_other: row.is_some(),
            ..Hints::default()
        };
        let label = format!("{DEVICE_FIELD}{name}");
        device::field(form, ui, &label, &param.name, &param.kind, hints);
    });
    if let Some(row) = row {
        let place = cell.with_min_x(field.right() + GAP);
        within(ui, place, "device actions", |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let icons = [icon::ARROW_FAT_LINE_LEFT, icon::ARROW_COUNTER_CLOCKWISE];
            let names = [
                format!("Keep variable {name} in project"),
                format!("Revert variable {name} on device"),
            ];
            device::buttons(form, ui, row, icons, &names);
        });
    }
}

/// Shows a widget in a cell.
fn within<R>(ui: &mut Ui, cell: Rect, salt: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let id = ui.scope_id().with(salt);
    let layout = Layout::left_to_right(Align::Center);
    let builder = UiBuilder::new().max_rect(cell).layout(layout).scope_id(id);
    add(&mut ui.new_child(builder))
}

/// Paints a text in a cell, cut at its end.
fn text(ui: &Ui, cell: Rect, text: &str, color: Color32) {
    let text = WidgetText::from(RichText::new(text).color(color));
    let mode = Some(TextWrapMode::Truncate);
    let galley = text.into_galley(ui, mode, cell.width(), TextStyle::Body);
    let place = Align2::LEFT_CENTER.align_size_within_rect(galley.size(), cell);
    ui.painter().galley(place.min, galley, color);
}

/// Gives the painted texts of a row to the pointer and to a screen reader.
fn info(ui: &mut Ui, place: Rect, name: &str, facts: &[&str], help: &str) {
    let id = ui.scope_id().with("info");
    let response = ui.interact(place, id, Sense::hover());
    let label = format!("{name}: {}", facts.join(", "));
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
    response.on_hover_text(format!("{name}\n{}\n{help}", facts.join("\n")).trim_end());
}

/// Shows why the change of a widget in the row above was refused.
fn reason(ui: &mut Ui, place: Rect, form: &mut Form<'_>, widget: &str) {
    if let Some((reason, _)) = form.reason(widget) {
        let reason = &reason.to_string();
        let color = ui.visuals().error_fg_color;
        // The row has one line. The pointer shows the reason as it is.
        text(ui, place, &reason.replace('\n', ", "), color);
        let response = ui.interact(place, ui.scope_id().with("reason"), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, reason));
        response.on_hover_text(reason);
    }
}
