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

//! Pins and DMA streams of the project: the panel, and the removal of a peripheral that no
//! block uses.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use eframe::egui::{
    Align2, Button, Label, Rect, Response, RichText, Role, ScrollArea, Sense, StrokeKind, TextEdit,
    TextStyle, TextWrapMode, Ui, WidgetInfo, WidgetText, pos2, vec2,
};
use egui_phosphor::regular as icon;
use nf_app::{Snapshot, Version, natural};
use nf_core::compile::{AllocatedPeripheral, Allocation, PeripheralOwner};
use nf_core::model::Name;
use nf_diagram::{Edit, ItemId};

use crate::bars::{counted, keyed};
use crate::command::{Request, ViewCommand};
use crate::press::Press;

/// Accessible name of the field for a part of a name.
pub const FILTER: &str = "Filter pins";
/// Accessible name of the choice to see free pins.
pub const FREE: &str = "Free pins";

/// Height of a line of the list. All have the same, so that only those on the window are
/// drawn.
const HEIGHT: f32 = 36.0;
const MARGIN: f32 = 6.0;

/// What the panel shows of the window.
pub struct View<'a> {
    pub project: &'a Snapshot,
    /// Reason why the project cannot be changed.
    pub barrier: Option<&'static str>,
    /// Selected items of the top graph; empty while it is not open.
    pub selected: Vec<ItemId>,
}

/// State of the panel between frames.
#[derive(Debug, Default)]
pub struct PinPanel {
    filter: String,
    has_free: bool,
    /// Follows from the project and the choices above.
    list: Option<List>,
    press: Press,
    /// Button that the pointer has clicked and not left. The one of another peripheral
    /// takes its place, so a repeated click would remove that one.
    clicked: Option<Rect>,
}

/// Lines for a state of the project.
#[derive(Debug)]
struct List {
    version: Version,
    filter: String,
    has_free: bool,
    problems: Vec<String>,
    lines: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Line {
    Heading(String),
    Claim(Claim),
    Unused(Unused),
    Free(Free),
}

/// Pin, DMA stream or instance without one, in use.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Claim {
    name: String,
    /// Tag and slot.
    place: String,
    user: User,
    /// Another line has the same name, or the hardware file has an error here.
    is_conflict: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum User {
    Block(String),
    /// Module of an `/int` file.
    Device,
}

/// Peripheral of the hardware file that no block uses.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Unused {
    tag: String,
    parts: String,
}

/// Pin that no peripheral in use has.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Free {
    name: String,
    /// What the chip can use it for.
    functions: Vec<String>,
}

impl Line {
    /// Returns whether the line has every word. A heading has none of its own.
    fn is_match(&self, words: &[String]) -> bool {
        let text = match self {
            Self::Heading(_) => return true,
            Self::Claim(claim) => {
                let user = claim.user.text();
                format!("{} {} {user}", claim.name, claim.place)
            }
            Self::Unused(unused) => format!("{} {}", unused.tag, unused.parts),
            Self::Free(free) => format!("{} {}", free.name, free.functions.join(" ")),
        };
        let text = text.to_lowercase();
        words.iter().all(|word| text.contains(word))
    }
}

impl User {
    fn text(&self) -> &str {
        match self {
            Self::Block(block) => block,
            Self::Device => "device",
        }
    }
}

impl List {
    fn new(project: &Snapshot, filter: &str, has_free: bool) -> Self {
        let allocation = project.allocation();
        let words: Vec<String> = filter.split_whitespace().map(str::to_lowercase).collect();
        let claims = claims(allocation);
        let used: BTreeSet<&str> = allocation.claims().map(|claim| claim.resource).collect();
        let of = |start: &str| {
            let own = claims.iter().filter(|claim| claim.name.starts_with(start));
            own.cloned().map(Line::Claim).collect::<Vec<_>>()
        };
        let mut groups = vec![
            // Most projects have none, and the user has to see one.
            ("Unused peripherals", unused(allocation)),
            ("Pins", of("pin_")),
            ("DMA streams", of("dma_")),
            ("Without pins", without_pins(allocation)),
        ];
        if has_free {
            let functions = project.resource_functions().into_iter();
            let free =
                functions.filter(|(name, _)| name.starts_with("pin_") && !used.contains(name));
            let mut free: Vec<Free> = free
                .map(|(name, functions)| Free {
                    name: name.to_owned(),
                    functions: functions
                        .iter()
                        .map(|found| match found.slot {
                            // The instance of a pin alone.
                            "pin" => found.instance.to_owned(),
                            slot => format!("{} {}", found.instance, short(slot)),
                        })
                        .collect(),
                })
                .collect();
            free.sort_by(|a, b| natural(&a.name, &b.name));
            groups.push(("Free pins", free.into_iter().map(Line::Free).collect()));
        }
        let mut lines = Vec::new();
        for (title, mut group) in groups {
            group.retain(|line| line.is_match(&words));
            if !group.is_empty() {
                lines.push(Line::Heading(format!("{title} ({})", group.len())));
                lines.extend(group);
            }
        }
        Self {
            version: project.version(),
            filter: filter.to_owned(),
            has_free,
            problems: problems(allocation),
            lines,
        }
    }
}

/// Returns a line per resource in use and block, sorted by the name of the resource.
fn claims(allocation: &Allocation) -> Vec<Claim> {
    let mut claims: Vec<Claim> = Vec::new();
    for claim in allocation.claims() {
        for user in users(claim.peripheral) {
            claims.push(Claim {
                name: claim.resource.to_owned(),
                place: format!("{} {}", claim.peripheral.tag, claim.slot),
                user,
                is_conflict: false,
            });
        }
    }
    claims.sort_by(|a, b| natural(&a.name, &b.name));
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for claim in &claims {
        *counts.entry(claim.name.clone()).or_default() += 1;
    }
    for claim in &mut claims {
        claim.is_conflict = counts[&claim.name] > 1;
    }
    claims
}

fn users(peripheral: &AllocatedPeripheral) -> Vec<User> {
    match peripheral.owner {
        PeripheralOwner::Device => vec![User::Device],
        PeripheralOwner::Board { .. } | PeripheralOwner::Project { .. } => {
            let uses = peripheral.uses().iter();
            uses.map(|found| User::Block(found.block.clone())).collect()
        }
    }
}

/// Returns the lines of the peripherals in use that have no resource: those with an error,
/// and those that need none.
fn without_pins(allocation: &Allocation) -> Vec<Line> {
    let peripherals = allocation.peripherals().iter();
    let empty = peripherals.filter(|p| p.is_used() && p.claims().next().is_none());
    let lines = empty.flat_map(|peripheral| {
        let place = match &peripheral.parts {
            Some(parts) => parts.instance.clone(),
            None => "error in hardware file".to_owned(),
        };
        users(peripheral).into_iter().map(move |user| {
            Line::Claim(Claim {
                name: peripheral.tag.clone(),
                place: place.clone(),
                user,
                is_conflict: peripheral.parts.is_none(),
            })
        })
    });
    lines.collect()
}

fn unused(allocation: &Allocation) -> Vec<Line> {
    let own = allocation
        .peripherals()
        .iter()
        .filter(|p| matches!(p.owner, PeripheralOwner::Project { .. }) && !p.is_used());
    let mut unused: Vec<Unused> = own
        .map(|peripheral| {
            let instance = peripheral
                .parts
                .as_ref()
                .map(|parts| parts.instance.as_str());
            let resources = peripheral.claims().map(|claim| claim.resource);
            let parts: Vec<&str> = instance.into_iter().chain(resources).collect();
            Unused {
                tag: peripheral.tag.clone(),
                parts: parts.join(" "),
            }
        })
        .collect();
    unused.sort_by(|a, b| natural(&a.tag, &b.tag));
    unused.into_iter().map(Line::Unused).collect()
}

/// Returns what the compiler or the firmware refuses, a sentence each.
fn problems(allocation: &Allocation) -> Vec<String> {
    let mut resources: BTreeMap<&str, usize> = BTreeMap::new();
    for claim in allocation.claims() {
        *resources.entry(claim.resource).or_default() += 1;
    }
    let shared = resources.into_iter().filter(|(_, count)| *count > 1);
    let mut shared: Vec<&str> = shared.map(|(name, _)| name).collect();
    shared.sort_by(|a, b| natural(a, b));
    let mut problems = Vec::new();
    if !shared.is_empty() {
        let count = counted(shared.len(), "conflict");
        problems.push(format!("{count}: {}", shared.join(", ")));
    }
    let mut instances: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for peripheral in allocation.peripherals().iter().filter(|p| p.is_used()) {
        if peripheral.uses().len() > 1 {
            let blocks = peripheral.uses().iter().map(|found| found.block.as_str());
            let blocks: Vec<&str> = blocks.collect();
            problems.push(format!(
                "{} is used by {}",
                peripheral.tag,
                blocks.join(" and ")
            ));
        }
        if let Some(parts) = &peripheral.parts {
            let tags = instances.entry(&parts.instance).or_default();
            tags.push(&peripheral.tag);
        }
    }
    for (instance, tags) in instances.iter().filter(|(_, tags)| tags.len() > 1) {
        let tags = tags.join(" and ");
        problems.push(format!(
            "{instance} is in {tags}. The firmware takes it once"
        ));
    }
    problems
}

/// Returns a slot without the prefix that every slot for a pin has.
fn short(slot: &str) -> &str {
    slot.strip_prefix("pin_").unwrap_or(slot)
}

impl PinPanel {
    /// Follows a change that the window makes for the user.
    pub fn applied(&mut self, before: Version, project: &Snapshot) {
        self.press.applied(before, project);
    }

    pub fn show(&mut self, ui: &mut Ui, view: &View<'_>, requests: &mut Vec<Request>) {
        let pointer = ui.input(|input| input.pointer.latest_pos());
        let is_there = |place: &Rect| pointer.is_some_and(|pointer| place.contains(pointer));
        self.clicked = self.clicked.filter(is_there);

        let field = TextEdit::singleline(&mut self.filter).hint_text("Filter");
        let field = ui.add(field.desired_width(f32::INFINITY));
        ui.ctx()
            .accesskit_node_builder(field.id, |node| node.set_label(FILTER));
        ui.checkbox(&mut self.has_free, FREE);

        let is_present = self.list.as_ref().is_some_and(|list| {
            list.version == view.project.version()
                && list.filter == self.filter
                && list.has_free == self.has_free
        });
        if !is_present {
            self.list = Some(List::new(view.project, &self.filter, self.has_free));
        }
        let Some(list) = self.list.take() else { return };
        for problem in &list.problems {
            let text = format!("{} {problem}", icon::WARNING_CIRCLE);
            let text = RichText::new(text).color(ui.visuals().error_fg_color);
            ui.add(Label::new(text).wrap());
        }
        if list.lines.is_empty() {
            ui.weak(if self.filter.is_empty() {
                "No pins in use"
            } else {
                "No match"
            });
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let count = list.lines.len();
        ScrollArea::vertical().auto_shrink(false).show_rows(
            ui,
            HEIGHT,
            count,
            |ui, range: Range<usize>| {
                for index in range {
                    let line = &list.lines[index];
                    keyed(ui, (index, name(line)), |ui| {
                        self.line(ui, view, line, requests)
                    });
                }
            },
        );
        self.list = Some(list);
    }

    fn line(&mut self, ui: &mut Ui, view: &View<'_>, line: &Line, requests: &mut Vec<Request>) {
        match line {
            Line::Heading(title) => heading(ui, title),
            Line::Claim(claim) => {
                let (block, is_selected) = match &claim.user {
                    User::Block(block) => {
                        let is_own =
                            |item: &ItemId| matches!(item, ItemId::Block(b) if **b == **block);
                        (Some(block), view.selected.iter().any(is_own))
                    }
                    User::Device => (None, false),
                };
                let style = Style {
                    is_selected,
                    is_error: claim.is_conflict,
                    sense: match block {
                        Some(_) => Sense::click(),
                        None => Sense::hover(),
                    },
                };
                let texts = [&claim.name, claim.user.text(), &claim.place];
                let response = row(ui, &name(line), texts, 0.0, style);
                let help = match block {
                    Some(block) => format!("Show block {block}"),
                    None => "Used by the device itself, in a file of the catalog".to_owned(),
                };
                let clicked = response.clicked();
                response.on_hover_text(format!("{}: {}\n{help}", claim.name, claim.place));
                if clicked && let Some(block) = block {
                    let block = block.clone();
                    requests.push(Request::View(ViewCommand::ShowHardware { block }));
                }
            }
            Line::Unused(unused) => self.unused(ui, view, unused, requests),
            Line::Free(free) => {
                let functions = free.functions.join(", ");
                let texts = [free.name.as_str(), "", &functions];
                let style = Style {
                    is_selected: false,
                    is_error: false,
                    sense: Sense::hover(),
                };
                let response = row(ui, &name(line), texts, 0.0, style);
                response.on_hover_text(format!("{}\n{}", free.name, free.functions.join("\n")));
            }
        }
    }

    fn unused(
        &mut self,
        ui: &mut Ui,
        view: &View<'_>,
        unused: &Unused,
        requests: &mut Vec<Request>,
    ) {
        const BUTTON: f32 = 28.0;
        let style = Style {
            is_selected: false,
            is_error: false,
            sense: Sense::hover(),
        };
        let texts = [unused.tag.as_str(), "", &unused.parts];
        let title = format!("Unused {}", unused.tag);
        let line = row(ui, &title, texts, BUTTON, style);
        let resting = self.clicked.is_some();
        let resting = resting.then_some("Move the pointer away before the next click");
        let barrier = view.barrier.or(resting);
        let place = Rect::from_min_max(
            pos2(line.rect.right() - BUTTON, line.rect.top()),
            line.rect.max,
        );
        let label = format!("Remove peripheral {}", unused.tag);
        let button = Button::new(icon::TRASH).small().frame_when_inactive(false);
        let response = ui
            .scope_builder(eframe::egui::UiBuilder::new().max_rect(place), |ui| {
                ui.centered_and_justified(|ui| ui.add_enabled(barrier.is_none(), button))
                    .inner
            })
            .inner;
        crate::bars::name(&response, &label);
        if let Some(project) = self.press.clicked(&label, &response, view.project)
            && let Some(tag) = Name::new(&unused.tag)
        {
            if response.clicked_by(eframe::egui::PointerButton::Primary) {
                self.clicked = Some(response.rect);
            }
            let change = project.remove_peripheral(&tag);
            let edit = Edit::new(label.clone(), change.commands, change.revisions);
            requests.push(Request::Hardware(edit));
        }
        match barrier {
            None => response.on_hover_text(label),
            Some(reason) => response.on_disabled_hover_text(format!("{label}\n{reason}")),
        };
    }
}

/// Returns the accessible name of a line. The parts of one can be the names of items of the
/// graph.
fn name(line: &Line) -> String {
    match line {
        Line::Heading(title) => title.clone(),
        Line::Claim(claim) => format!("{}, {}, {}", claim.name, claim.place, claim.user.text()),
        Line::Unused(unused) => format!("Unused {}", unused.tag),
        Line::Free(free) => format!("Free {}", free.name),
    }
}

/// Look of a line and what the pointer does with it.
struct Style {
    is_selected: bool,
    is_error: bool,
    sense: Sense,
}

fn heading(ui: &mut Ui, title: &str) {
    let size = vec2(ui.available_width(), HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, title));
    let place = rect.left_bottom() - vec2(0.0, 4.0);
    let color = ui.visuals().weak_text_color();
    let font = TextStyle::Body.resolve(ui.style());
    ui.painter()
        .text(place, Align2::LEFT_BOTTOM, title, font, color);
}

/// Shows a line: a name with its user at the right, and what belongs to them below. `space`
/// at the right stays free.
fn row(ui: &mut Ui, name: &str, texts: [&str; 3], space: f32, style: Style) -> Response {
    let size = vec2(ui.available_width(), HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, style.sense);
    let is_button = style.sense.senses_click();
    let role = if is_button { Role::Button } else { Role::Label };
    response.widget_info(|| WidgetInfo::selected(role, true, style.is_selected, name));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let visuals = ui.visuals();
    let inner = rect.shrink2(vec2(0.0, 1.0));
    let mut color = visuals.text_color();
    if style.is_selected {
        ui.painter()
            .rect_filled(inner, 3.0, visuals.selection.bg_fill);
        color = visuals.selection.stroke.color;
    } else if is_button && response.hovered() {
        ui.painter()
            .rect_filled(inner, 3.0, visuals.widgets.hovered.weak_bg_fill);
    }
    if response.has_focus() {
        let stroke = visuals.selection.stroke;
        ui.painter()
            .rect_stroke(inner, 3.0, stroke, StrokeKind::Inside);
    }
    let weak = if style.is_selected {
        color
    } else {
        visuals.weak_text_color()
    };
    let user_color = if is_button { color } else { weak };
    let strong = if style.is_error && !style.is_selected {
        visuals.error_fg_color
    } else {
        color
    };
    let [title, user, below] = texts;
    let width = rect.width() - 2.0 * MARGIN - space;
    let galley = |text: RichText, limit: f32| {
        let text = WidgetText::from(text);
        text.into_galley(
            ui,
            Some(TextWrapMode::Truncate),
            limit.max(0.0),
            TextStyle::Body,
        )
    };
    let title = galley(RichText::new(title).color(strong), width);
    let user = galley(
        RichText::new(user).color(user_color),
        width - title.size().x - 8.0,
    );
    let below = galley(RichText::new(below).small().color(weak), width);
    let left = rect.left() + MARGIN;
    let right = rect.right() - MARGIN - space;
    let top = rect.top() + 3.0;
    let bottom = rect.bottom() - 5.0 - below.size().y;
    let painter = ui.painter();
    let user_place = pos2(right - user.size().x, top);
    painter.galley(pos2(left, top), title, strong);
    painter.galley(user_place, user, color);
    painter.galley(pos2(left, bottom), below, weak);
    response
}
