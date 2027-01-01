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

//! Fields of the graph itself, of its ports and of its notes.

use std::collections::BTreeMap;

use eframe::egui::{
    Align, AtomExt as _, Button, Grid, Label, Layout, Response, RichText, Role, ScrollArea,
    TextStyle, TextWrapMode, Ui, WidgetInfo, WidgetText,
};
use egui_phosphor::regular as icon;
use nf_app::GraphOwner;
use nf_app::command::{Command, Constant, NewParam, Setting};
use nf_core::catalog::{DisplayUnit, ValueType};
use nf_core::compile::{Recorder, RecorderSum};
use nf_core::model::{
    Graph, Name, Named, NumericParam, ParamKind, ParamValue, QuantityText, Real, ScheduleRole,
    WireReference,
};
use nf_diagram::{ItemId, Picture, PortId, WireId, WireQuantity, free_name};

use super::entry::{self, Outcome, ParamPart, SchedulePart, Target};
use super::form::{Form, Hints, Shape, fact, section};
use super::{Section, Sought, block, values, wire};
use crate::bars::keyed;

fn captioned(caption: &str) -> Hints<'_> {
    Hints {
        caption,
        ..Hints::default()
    }
}

/// Shows the description of the graph and the lists of its interface.
pub(super) fn show(form: &mut Form<'_>, ui: &mut Ui) {
    let picture = form.picture.clone();
    let (project, path) = (picture.project(), picture.path());
    let Some((file, graph)) = project.graph(path) else {
        return;
    };
    let is_top = file.owner == GraphOwner::Top;
    ui.strong(format!("Graph {path}"));
    let hints = captioned("Description");
    form.text(ui, "Description", Target::GraphDoc, Shape::Paragraph, hints);

    list(
        form,
        ui,
        Section::Schedule,
        "Schedules",
        &names(&graph.schedules),
    );
    let name = "Add schedule";
    form.button(ui, name, name, true, move |picture| {
        add_schedule(picture, is_top)
    });
    form.refusal(ui, name);

    list(form, ui, Section::Param, "Params", &names(&graph.params));
    let name = "Add param";
    form.button(ui, name, name, true, |picture| {
        let graph = picture.graph().ok_or("[edit error]: Unknown graph")?;
        let name = free_name("param", |name| graph.params.get(name).is_some());
        add_param(picture, name, ValueType::Float)
    });
    form.refusal(ui, name);
    // A param cannot take the name of such a value later, which would change its meaning.
    let scopes = form.scopes.clone();
    if !open_values(form.picture, &scopes).is_empty() {
        form.choice(
            ui,
            "Add param of value",
            "Add param of value",
            Hints::default(),
            |picture| open_values(picture, &scopes),
            |picture, (name, kind)| add_param(picture, Some(name), kind),
        );
    }

    // An invalid file can have ports in the top graph. They are listed to be removed.
    list(form, ui, Section::Inport, "Inports", &names(&graph.inports));
    let name = "Add inport";
    if is_top {
        no_port(form, ui, name);
    } else {
        form.button(ui, name, name, true, |picture| Ok(picture.add_inport()));
        form.refusal(ui, name);
    }

    list(
        form,
        ui,
        Section::Outport,
        "Outports",
        &names(&graph.outports),
    );
    let name = "Add outport";
    if is_top {
        no_port(form, ui, name);
    } else if form.is_editable {
        form.choice(
            ui,
            name,
            "Add outport from",
            Hints::default(),
            starts,
            |picture, from| Ok(picture.add_outport(from)),
        );
    }
    section(ui, "Notes");
    let name = "Add note";
    form.button(ui, name, name, true, |picture| Ok(picture.add_note(None)));
    form.refusal(ui, name);
    if is_top {
        let computed = form.computed.map(|computed| &computed.recorders[..]);
        recorders(ui, computed.unwrap_or_default());
    }
}

/// Shows what the recorders of the project write, and the sum of several.
fn recorders(ui: &mut Ui, recorders: &[Recorder]) {
    const NONE: &str = "-";
    if recorders.is_empty() {
        return;
    }
    section(ui, "Recorders");
    let row = |ui: &mut Ui, cells: [&str; 5], buffers: u64, memory: u64| {
        let cells = cells.map(|cell| ui.add(Label::new(cell).extend()));
        ui.end_row();
        let [buffers, memory] = [buffers, memory].map(|bytes| bytes.div_ceil(1024));
        for cell in cells {
            cell.on_hover_text(format!("Buffer {buffers} KB, about {memory} KB memory"));
        }
    };
    // The table can be wider than the panel.
    ScrollArea::horizontal()
        .id_salt("recorders")
        .show(ui, |ui| {
            Grid::new("recorders").striped(true).show(ui, |ui| {
                for title in ["Recorder", "Values", "Rate", "Speed"] {
                    ui.weak(title);
                }
                let bridges = ui.weak("Bridges");
                bridges.on_hover_text("Time without the card before samples are lost, about");
                ui.end_row();
                for own in recorders {
                    let speed = own.speed().map(|speed| speed.to_string());
                    let pause = own.pause().map(|pause| pause.to_string());
                    let cells = [
                        own.name.as_str(),
                        &own.recording.values().to_string(),
                        &own.recording.rate(),
                        speed.as_deref().unwrap_or(NONE),
                        pause.as_deref().unwrap_or(NONE),
                    ];
                    row(ui, cells, own.buffer.into(), own.memory());
                }
                if recorders.len() > 1 {
                    let sum = RecorderSum::of(recorders);
                    let least = if sum.unknown > 0 { "at least " } else { "" };
                    let speed = format!("{least}{}", sum.speed);
                    let pause = sum.pause.map(|pause| pause.to_string());
                    let cells = ["All", "", "", &speed, pause.as_deref().unwrap_or(NONE)];
                    row(ui, cells, sum.buffers, sum.memory);
                }
            });
        });
}

/// Shows the dimmed button for a new port of the top graph, with the reason below it.
fn no_port(form: &mut Form<'_>, ui: &mut Ui, name: &str) {
    form.button(ui, name, name, false, |_| Ok(None));
    let reason = "Not available: only graphs below the top graph have ports";
    ui.add(Label::new(RichText::new(reason).small()).wrap());
}

fn names<T: Named>(items: &nf_core::model::Items<T>) -> Vec<&str> {
    items.iter().map(Named::name).collect()
}

fn starts(picture: &Picture) -> Vec<(String, WireReference)> {
    let starts = picture.starts();
    starts.map(|start| (start.to_string(), start)).collect()
}

/// Shows the items of a kind in their order, each with its fields when it is open.
fn list(form: &mut Form<'_>, ui: &mut Ui, kind: Section, title: &str, names: &[&str]) {
    section(ui, title);
    let word = kind.word();
    for (index, name) in names.iter().enumerate() {
        form.reveal(ui, &Sought::Entry(kind, (*name).to_owned()));
        let place = (form.picture.path().to_owned(), kind, (*name).to_owned());
        let mut is_open = form.inspector.expanded.contains(&place);
        let buttons = [
            (icon::ARROW_UP, "Move up", index.checked_sub(1)),
            (
                icon::ARROW_DOWN,
                "Move down",
                Some(index + 1).filter(|i| *i < names.len()),
            ),
        ];
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // The buttons have a margin of their own.
                ui.spacing_mut().item_spacing.x = 0.0;
                form.button(
                    ui,
                    icon::TRASH,
                    &format!("Remove {word} {name}"),
                    true,
                    |picture| remove(picture, kind, name),
                );
                for (icon, verb, to) in buttons.into_iter().rev() {
                    let label = format!("{verb} {word} {name}");
                    form.button(ui, icon, &label, to.is_some(), |picture| match to {
                        Some(to) => put(picture, kind, name, to),
                        None => Ok(None),
                    });
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let caret = if is_open {
                        icon::CARET_DOWN
                    } else {
                        icon::CARET_RIGHT
                    };
                    let summary = summary(form.picture, kind, name);
                    let label = format!("{} {name}", capitalized(word));
                    let row = keyed(ui, &label, |ui| header(ui, caret, name, &summary));
                    row.widget_info(|| WidgetInfo::selected(Role::Button, true, is_open, &label));
                    if row.clicked() {
                        is_open = !is_open;
                        if is_open {
                            form.inspector.expanded.insert(place);
                        } else {
                            form.inspector.expanded.remove(&place);
                        }
                    }
                });
            });
        });
        for verb in ["Move up", "Move down", "Remove"] {
            form.refusal(ui, &format!("{verb} {word} {name}"));
        }
        if is_open {
            ui.indent((word, name), |ui| fields(form, ui, kind, name));
        }
    }
}

/// Shows the name of an item, and its summary in the width that is left. The name is cut
/// only when the row has no room for it alone. A cut row has its whole text under the
/// pointer.
fn header(ui: &mut Ui, caret: &str, name: &str, summary: &str) -> Response {
    /// Least width of a summary, for the mark of a cut one.
    const LEAST: f32 = 10.0;
    let title = format!("{caret} {name}");
    let whole = WidgetText::from(title.as_str());
    let mode = Some(TextWrapMode::Extend);
    let whole = whole.into_galley(ui, mode, f32::INFINITY, TextStyle::Button);
    let spacing = ui.spacing();
    let rest = ui.available_width() - 2.0 * spacing.button_padding.x - whole.size().x;
    let has_summary = !summary.is_empty() && rest >= spacing.icon_spacing + LEAST;
    let button = if has_summary {
        let summary = RichText::new(summary).weak().small();
        Button::new((title, summary.atom_shrink(true)))
    } else {
        Button::new(title)
    };
    let row = ui.add(button.frame_when_inactive(false).truncate());
    let needed = row.intrinsic_size().map_or(0.0, |size| size.x);
    let is_whole = has_summary != summary.is_empty() && needed <= row.rect.width() + 0.5;
    if is_whole {
        row
    } else {
        row.on_hover_text(format!("{name}\n{summary}").trim_end())
    }
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    let first = chars.next().map(|c| c.to_ascii_uppercase());
    first.into_iter().chain(chars).collect()
}

/// Returns the words behind the name of an item.
fn summary(picture: &Picture, kind: Section, name: &str) -> String {
    let find = |graph: &Graph| match kind {
        Section::Schedule => match &graph.schedules.get(name)?.role {
            ScheduleRole::Definition { priority } => Some(format!("priority {}", priority.value)),
            ScheduleRole::Port => None,
        },
        Section::Param => graph.params.get(name).map(block::param_text),
        Section::Inport => {
            let quantity = graph.inports.get(name)?.quantity.as_ref()?;
            Some(quantity.value.to_string())
        }
        Section::Outport => {
            let from = &graph.outports.get(name)?.from.as_ref()?.value;
            Some(format!("from {}", entry::source_text(graph, from)))
        }
    };
    picture.graph().and_then(find).unwrap_or_default()
}

/// Shows a port that is selected in the graph.
pub(super) fn port(form: &mut Form<'_>, ui: &mut Ui, kind: Section, name: &str) {
    ui.strong(capitalized(kind.word()));
    fields(form, ui, kind, name);
}

pub(super) fn note(form: &mut Form<'_>, ui: &mut Ui, note: &ItemId) {
    ui.strong("Note");
    let target = Target::Item(note.clone());
    form.text(
        ui,
        "Text of note",
        target,
        Shape::Paragraph,
        Hints::default(),
    );
}

fn fields(form: &mut Form<'_>, ui: &mut Ui, kind: Section, name: &str) {
    let owned = || name.to_owned();
    let label = |field: &str| format!("{field} of {} {name}", kind.word());
    let (target, doc) = match kind {
        Section::Schedule => (
            Target::Schedule(owned(), SchedulePart::Name),
            Target::Schedule(owned(), SchedulePart::Doc),
        ),
        Section::Param => (
            Target::Param(owned(), ParamPart::Name),
            Target::Param(owned(), ParamPart::Doc),
        ),
        Section::Inport => (
            Target::Item(ItemId::Inport(name.into())),
            Target::InportDoc(owned()),
        ),
        Section::Outport => (
            Target::Item(ItemId::Outport(name.into())),
            Target::OutportDoc(owned()),
        ),
    };
    form.text(ui, &label("Name"), target, Shape::Line, captioned("Name"));
    let picture = form.picture.clone();
    let Some(graph) = picture.graph() else {
        return;
    };
    match kind {
        Section::Schedule => schedule(form, ui, graph, name, &label("Priority")),
        Section::Param => param(form, ui, graph, name),
        Section::Inport => {
            let target = Target::InportQuantity(owned());
            let hints = captioned("Quantity");
            form.text(ui, &label("Quantity"), target, Shape::Line, hints);
        }
        Section::Outport => {
            let end = WireId::new(ItemId::Outport(name.into()), PortId::Input(name.into()));
            let link_type = picture.link_type(&end);
            let link_type = link_type.map_or_else(|| "unknown".to_owned(), |own| own.to_string());
            fact(ui, "Type", &label("Type"), &link_type);
            let quantity = picture.quantity(&end).unwrap_or(&WireQuantity::Unknown);
            let quantity = wire::described(&picture, quantity);
            fact(ui, "Quantity", &label("Quantity"), &quantity);
        }
    }
    let hints = captioned("Description");
    form.text(ui, &label("Description"), doc, Shape::Paragraph, hints);
    if kind == Section::Param
        && let Some(param) = graph.params.get(name)
    {
        values::show(form, ui, "", name, &param.kind);
    }
}

fn schedule(form: &mut Form<'_>, ui: &mut Ui, graph: &Graph, name: &str, label: &str) {
    let role = graph.schedules.get(name).map(|schedule| schedule.role);
    let Some(computed) = form.computed.filter(|_| role == Some(ScheduleRole::Port)) else {
        if role.is_some_and(|role| role != ScheduleRole::Port) {
            let target = Target::Schedule(name.to_owned(), SchedulePart::Priority);
            let hints = Hints {
                details: "0 to 7, the greatest runs first".to_owned(),
                ..captioned("Priority")
            };
            form.text(ui, label, target, Shape::Line, hints);
            if let Some(rate) = form.computed.and_then(|computed| computed.rates.get(name)) {
                fact(
                    ui,
                    "Rate",
                    &format!("Rate of {name}"),
                    &format!("{rate} Hz"),
                );
            }
        }
        return;
    };
    let instances = computed.instances.get(form.picture.path());
    for instance in instances.into_iter().flatten() {
        let scope = instance.name.as_str();
        let Some(top) = instance.schedules.get(name) else {
            continue;
        };
        if form.scopes.iter().any(|own| own == scope) {
            let rate = computed.rates.get(top);
            let rate = rate.map_or_else(String::new, |rate| format!(" at {rate} Hz"));
            fact(
                ui,
                scope,
                &format!("Schedule of {scope}"),
                &format!("{top}{rate}"),
            );
        }
    }
}

fn param(form: &mut Form<'_>, ui: &mut Ui, graph: &Graph, name: &str) {
    let Some(param) = graph.params.get(name) else {
        return;
    };
    let label = |field: &str| format!("{field} of param {name}");
    let part = |part| Target::Param(name.to_owned(), part);
    let kinds = [ValueType::Float, ValueType::Int, ValueType::Bool];
    form.choice(
        ui,
        &label("Type"),
        &param.kind.value_type().to_string(),
        captioned("Type"),
        |_| kinds.map(|kind| (kind.to_string(), kind)).to_vec(),
        |picture, kind| entry::set_type(picture, name, kind),
    );
    if let ParamKind::Bool { default } = &param.kind {
        form.choice(
            ui,
            &label("Default"),
            &default.value.to_string(),
            captioned("Default"),
            |_| {
                [false, true]
                    .map(|value| (value.to_string(), value))
                    .to_vec()
            },
            |picture, value| entry::set_default(picture, name, Constant::Bool(value)),
        );
        return;
    }
    let unit = values::unit(form.picture, &param.kind);
    let hints = captioned("Quantity");
    form.text(
        ui,
        &label("Quantity"),
        part(ParamPart::Quantity),
        Shape::Line,
        hints,
    );
    if let ParamKind::Float(own) = &param.kind
        && DisplayUnit::fits(own.quantity.measure().quantity())
    {
        let units = [None, Some(DisplayUnit::Hertz), Some(DisplayUnit::Rpm)];
        let word = |unit: Option<DisplayUnit>| {
            unit.map_or_else(|| "rad/s".to_owned(), |unit| unit.to_string())
        };
        form.choice(
            ui,
            &label("Unit"),
            &word(own.quantity.unit()),
            Hints {
                details: "shown numbers only, the files have rad/s".to_owned(),
                ..captioned("Unit")
            },
            |_| units.map(|unit| (word(unit), unit)).to_vec(),
            |picture, unit| entry::set_unit(picture, name, unit),
        );
    }
    let hints = Hints {
        unit: &unit,
        ..captioned("Default")
    };
    form.text(
        ui,
        &label("Default"),
        part(ParamPart::Default),
        Shape::Line,
        hints,
    );
    let hints = Hints {
        unit: &unit,
        details: "<min> to <max>, empty for the range of the type".to_owned(),
        ..captioned("Range")
    };
    form.text(
        ui,
        &label("Range"),
        part(ParamPart::Range),
        Shape::Line,
        hints,
    );
}

/// Returns a schedule of the hardware patch for the top graph, and a schedule port
/// for any other one.
fn add_schedule(picture: &Picture, is_top: bool) -> Outcome {
    /// Priority of the first schedule, in the middle.
    const FIRST: u8 = 4;
    let Some(graph) = picture.graph() else {
        return Ok(None);
    };
    let name = free_name("schedule", |name| graph.schedules.get(name).is_some());
    let name = name.ok_or("[edit error]: Invalid name")?;
    // A new one does not interrupt the present ones.
    let present = graph
        .schedules
        .iter()
        .filter_map(|schedule| match &schedule.role {
            ScheduleRole::Definition { priority } => Some(priority.value),
            ScheduleRole::Port => None,
        });
    let lowest = present
        .min()
        .map_or(FIRST, |priority| priority.saturating_sub(1));
    let label = format!("Add {name}");
    let command = Command::AddSchedule {
        graph: picture.path().to_owned(),
        name,
        priority: is_top.then_some(lowest),
        doc: None,
        index: None,
    };
    Ok(Some(picture.edit(label, vec![command])))
}

/// Returns the names and types of the params that the variables files have values for,
/// in one of the instances `scopes` of the graph, and that the graph does not have.
fn open_values(picture: &Picture, scopes: &[String]) -> Vec<(String, (Name, ValueType))> {
    let Some(graph) = picture.graph() else {
        return Vec::new();
    };
    let files = picture.project().project().variables().iter();
    let values = files.flat_map(|file| &file.content().values);
    let open = values.filter_map(|value| {
        let path: &str = &value.name.value;
        let (scope, name) = path.rsplit_once('/').unwrap_or(("", path));
        let is_open = scopes.iter().any(|own| own == scope) && graph.params.get(name).is_none();
        let kind = match value.value.value {
            ParamValue::Number(_) => ValueType::Float,
            ParamValue::Bool(_) => ValueType::Bool,
        };
        Some((
            name.to_owned(),
            (Name::new(name).filter(|_| is_open)?, kind),
        ))
    });
    let open: BTreeMap<_, _> = open.collect();
    open.into_iter().collect()
}

/// Returns the edit that adds a param of the type float or bool.
fn add_param(picture: &Picture, name: Option<Name>, kind: ValueType) -> Outcome {
    let parts = name.zip(QuantityText::new("1")).zip(Real::new(0.0));
    let ((name, quantity), default) = parts.ok_or("[edit error]: Invalid name")?;
    let label = format!("Add {name}");
    let command = Command::AddParam(NewParam {
        graph: picture.path().to_owned(),
        name,
        kind: match kind {
            ValueType::Bool => ParamKind::Bool {
                default: false.into(),
            },
            ValueType::Float | ValueType::Int => ParamKind::Float(NumericParam {
                quantity: quantity.into(),
                default: default.into(),
                limits: None,
            }),
        },
        doc: None,
        index: None,
    });
    Ok(Some(picture.edit(label, vec![command])))
}

fn name_of(text: &str) -> Result<Name, String> {
    Name::new(text).ok_or_else(|| "[edit error]: Invalid name".to_owned())
}

/// Returns the edit that puts an item to another place of its list.
fn put(picture: &Picture, kind: Section, item: &str, index: usize) -> Outcome {
    let (graph, name, index) = (picture.path().to_owned(), name_of(item)?, Some(index));
    let doc = Setting::Keep;
    let command = match kind {
        Section::Schedule => Command::ChangeSchedule {
            graph,
            name,
            priority: None,
            doc,
            index,
        },
        Section::Param => entry::move_param(picture, item, index.unwrap_or_default())?,
        Section::Inport => Command::ChangeInport {
            graph,
            name,
            quantity: Setting::Keep,
            at: None,
            doc,
            index,
        },
        Section::Outport => Command::ChangeOutport {
            graph,
            name,
            from: Setting::Keep,
            at: None,
            doc,
            index,
        },
    };
    Ok(Some(picture.edit(format!("Move {item}"), vec![command])))
}

fn remove(picture: &Picture, kind: Section, item: &str) -> Outcome {
    let (graph, name) = (picture.path().to_owned(), name_of(item)?);
    let command = match kind {
        Section::Schedule => Command::RemoveSchedule { graph, name },
        Section::Param => Command::RemoveParam { graph, name },
        Section::Inport => Command::RemoveInport { graph, name },
        Section::Outport => Command::RemoveOutport { graph, name },
    };
    Ok(Some(picture.edit(format!("Remove {item}"), vec![command])))
}
