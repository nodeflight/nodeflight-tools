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

//! Modules and graphs that a block can instantiate, as a list or as blocks.

use eframe::egui::{
    AtomExt as _, Button, DragAndDrop, Key, Label, Rect, Response, RichText, Role, ScrollArea,
    Sense, StrokeKind, TextEdit, TextWrapMode, Ui, UiBuilder, Vec2, WidgetInfo, vec2,
};
use egui_phosphor::regular as icon;
use nf_app::command::NewBlockKind;
use nf_app::{Part, Snapshot};
use nf_core::model::GraphReference;
use nf_diagram::{Addition, PartDrawing, Picture};
use serde::{Deserialize, Serialize};

use crate::command::{Request, ViewCommand};
use crate::focus;
use crate::tabs::graph_name;

/// Accessible name of the search field.
pub const SEARCH: &str = "Search catalog";

/// Least width of the search field with the buttons beside it.
const LEAST_FIELD: f32 = 60.0;
/// Scale of the blocks, unless the panel is too narrow for one.
const SCALE: f32 = 0.85;
/// Distance between a block and the edge of its cell, which shows hover and focus.
const PADDING: f32 = 5.0;
/// Distance between two cells.
const GAP: f32 = 4.0;

/// How the panel shows the parts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CatalogView {
    /// Names and descriptions.
    #[default]
    List,
    /// Parts as they appear in a diagram.
    Blocks,
}

impl CatalogView {
    pub const ALL: [Self; 2] = [Self::List, Self::Blocks];

    /// Returns the accessible name of the button.
    pub fn title(self) -> &'static str {
        match self {
            Self::List => "List",
            Self::Blocks => "Blocks",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::List => icon::LIST_BULLETS,
            Self::Blocks => icon::SQUARES_FOUR,
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::List => "Show names and descriptions",
            Self::Blocks => "Show blocks as in the graph",
        }
    }
}

/// Panel with a search field and the parts.
#[derive(Debug, Default)]
pub struct CatalogPanel {
    search: String,
    parts: Parts,
}

/// View of the parts with what it keeps between frames.
#[derive(Debug, Default)]
enum Parts {
    #[default]
    List,
    /// `None` before the first frame.
    Blocks(Option<Drawings>),
}

/// Drawings of all parts, computed once per state of the project and graph.
#[derive(Debug)]
struct Drawings {
    project: Snapshot,
    /// Project path of the graph that takes the blocks.
    path: String,
    /// In the order of [`Snapshot::parts`].
    drawings: Vec<Option<PartDrawing>>,
}

/// Parts below one heading.
struct Group<'a> {
    title: String,
    offers: Vec<Offer<'a>>,
}

/// Part that the search has found.
struct Offer<'a> {
    part: Part<'a>,
    /// Place in [`Snapshot::parts`].
    index: usize,
    state: Availability,
}

enum Availability {
    Available,
    /// The graph cannot have the part, for this reason.
    Unavailable(String),
}

impl CatalogPanel {
    pub fn new(view: CatalogView) -> Self {
        let mut panel = Self::default();
        panel.set_view(view);
        panel
    }

    pub fn view(&self) -> CatalogView {
        match self.parts {
            Parts::List => CatalogView::List,
            Parts::Blocks(_) => CatalogView::Blocks,
        }
    }

    pub fn set_view(&mut self, view: CatalogView) {
        self.parts = match view {
            CatalogView::List => Parts::List,
            CatalogView::Blocks => Parts::Blocks(None),
        };
    }

    /// Shows the parts whose name or description has every word of the search. The user
    /// drags one to the graph of `picture`; one with a double click or the key Enter is
    /// returned. A part that the compiler refuses in the graph is dimmed and has the reason.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        picture: &Picture,
        requests: &mut Vec<Request>,
    ) -> Option<Addition> {
        self.show_bar(ui, requests);
        ui.add_space(4.0);
        let words = self.search.split_whitespace().map(str::to_lowercase);
        let groups = groups(picture, &words.collect::<Vec<_>>());
        let area = ScrollArea::vertical().auto_shrink(false);
        // Each view has a position of its own.
        let shown = area.id_salt(self.view().title()).show(ui, |ui| {
            if groups.is_empty() {
                ui.weak("No match");
            }
            focus::revealing(ui, |ui| {
                let mut chosen = None;
                for (index, group) in groups.iter().enumerate() {
                    if index > 0 {
                        ui.add_space(6.0);
                    }
                    ui.weak(&group.title);
                    let of_group = match &mut self.parts {
                        Parts::List => list(ui, picture, &group.offers),
                        Parts::Blocks(drawings) => {
                            let drawings = Drawings::follow(drawings, picture);
                            blocks(ui, picture, &group.offers, drawings)
                        }
                    };
                    chosen = chosen.or(of_group);
                }
                chosen
            })
        });
        shown.inner
    }

    /// Shows the search field, and the choice of the view at its right, or below it in a
    /// narrow panel.
    fn show_bar(&mut self, ui: &mut Ui, requests: &mut Vec<Request>) {
        let present = self.view();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(2.0);
            let gap = ui.spacing().item_spacing.x;
            let side = ui.spacing().interact_size.y + 2.0;
            let buttons = CatalogView::ALL.len() as f32 * (side + gap);
            let (all, beside) = (ui.available_width(), ui.available_width() - buttons - 1.0);
            let width = if beside < LEAST_FIELD { all } else { beside };
            let field = TextEdit::singleline(&mut self.search).hint_text("Search");
            let field = ui.add(field.desired_width(width));
            let node = |node: &mut eframe::egui::accesskit::Node| node.set_label(SEARCH);
            ui.ctx().accesskit_node_builder(field.id, node);
            // The field takes its margin from the padding as well.
            ui.spacing_mut().button_padding.x = 0.0;
            for view in CatalogView::ALL {
                let is_present = view == present;
                let button = Button::selectable(is_present, view.icon());
                let button = ui.add(button.min_size(Vec2::splat(side)));
                button.widget_info(|| {
                    WidgetInfo::selected(Role::RadioButton, true, is_present, view.title())
                });
                let button = button.on_hover_text(view.description());
                if button.clicked() && !is_present {
                    requests.push(Request::View(ViewCommand::ShowCatalog(view)));
                }
            }
        });
    }
}

impl Drawings {
    /// Returns the drawings for the graph of `picture`. Draws the parts anew when `kept`
    /// belongs to another state.
    fn follow<'a>(kept: &'a mut Option<Self>, picture: &Picture) -> &'a Self {
        let (project, path) = (picture.project(), picture.path());
        let is_current = |own: &Self| own.project == *project && own.path == path;
        if !kept.as_ref().is_some_and(is_current) {
            *kept = None;
        }
        kept.get_or_insert_with(|| {
            let parts = project.parts();
            let drawings = parts.iter();
            let drawings = drawings.map(|part| PartDrawing::new(project, path, part));
            Self {
                project: project.clone(),
                path: path.to_owned(),
                drawings: drawings.collect(),
            }
        })
    }
}

/// Lists the parts for the graph of `picture` that have every word of a search.
fn groups<'a>(picture: &'a Picture, words: &[String]) -> Vec<Group<'a>> {
    let project = picture.project();
    let containers = project.containers(picture.path());
    let shown = graph_name(project, picture.path());
    let mut groups: Vec<Group<'_>> = Vec::new();
    let parts = project.parts().into_iter().enumerate();
    for (index, part) in parts.filter(|(_, part)| is_match(part, words)) {
        let path = project.part_path(picture.path(), &part.kind);
        let state = match path.filter(|path| containers.contains(path)) {
            None => match project.misplaced(picture.path(), &part.kind) {
                None => Availability::Available,
                Some(misplaced) => {
                    Availability::Unavailable(format!("Not available: {}", misplaced.reason()))
                }
            },
            Some(path) if path == picture.path() => {
                Availability::Unavailable("Not available: is the open graph".to_owned())
            }
            Some(_) => {
                Availability::Unavailable(format!("Not available: contains the open graph {shown}"))
            }
        };
        let title = group_of(&part);
        let offer = Offer { part, index, state };
        match groups.last_mut() {
            Some(group) if group.title == title => group.offers.push(offer),
            _ => groups.push(Group {
                title,
                offers: vec![offer],
            }),
        }
    }
    groups
}

fn is_match(part: &Part<'_>, words: &[String]) -> bool {
    let text = format!("{} {} {}", reference(part), part.name, part.doc).to_lowercase();
    words.iter().all(|word| text.contains(word))
}

fn group_of(part: &Part<'_>) -> String {
    match &part.kind {
        NewBlockKind::Module(_) => "Modules".to_owned(),
        NewBlockKind::Graph { reference, .. } => match reference {
            GraphReference::Own(_) => "Graphs of the project".to_owned(),
            GraphReference::Library { library, .. } => format!("Library {library}"),
        },
    }
}

/// Returns the name that a graph file uses for a part.
fn reference(part: &Part<'_>) -> String {
    match &part.kind {
        NewBlockKind::Module(name) => name.to_string(),
        NewBlockKind::Graph { reference, .. } => reference.to_string(),
    }
}

fn accessible_name(part: &Part<'_>) -> String {
    let danger = match &part.caution {
        Some(caution) if caution.is_dangerous => ", dangerous",
        _ => "",
    };
    format!("Block {}{danger}", reference(part))
}

/// Returns the text about a part beside the pointer: first what the user has to know.
fn hover_text(part: &Part<'_>) -> String {
    let help = "Drag to the graph, or add with a double click or Enter";
    let warning = part.caution.as_ref().map(|own| own.text.as_str());
    let texts = [warning.unwrap_or_default(), part.doc.trim(), help].into_iter();
    let texts = texts.filter(|text| !text.is_empty());
    texts.collect::<Vec<_>>().join("\n\n")
}

/// Gives an available part its name, its text and its actions in every view. `response`
/// senses clicks and drags. Returns the part when the user adds it by a double click or the
/// key Enter.
fn act(response: Response, picture: &Picture, part: &Part<'_>) -> Option<Addition> {
    crate::bars::name(&response, &accessible_name(part));
    // The addition keeps the files of this moment, so it is made once per drag.
    if response.drag_started() {
        DragAndDrop::set_payload(&response.ctx, Addition::new(picture, part));
    }
    let is_struck = || {
        response
            .ctx
            .input(|input| focus::is_struck(input, Key::Enter))
    };
    let is_added = response.double_clicked() || response.has_focus() && is_struck();
    response.on_hover_text(hover_text(part));
    is_added.then(|| Addition::new(picture, part))
}

/// Gives a part that the graph cannot have its name in every view.
fn refuse(response: &Response, part: &Part<'_>, reason: &str) {
    crate::bars::name(response, &format!("{}, {reason}", accessible_name(part)));
}

/// Shows a line per part.
fn list(ui: &mut Ui, picture: &Picture, offers: &[Offer<'_>]) -> Option<Addition> {
    let mut chosen = None;
    for Offer { part, state, .. } in offers {
        match state {
            Availability::Available => chosen = chosen.or(row(ui, picture, part)),
            Availability::Unavailable(reason) => unavailable(ui, part, reason),
        }
    }
    chosen
}

fn row(ui: &mut Ui, picture: &Picture, part: &Part<'_>) -> Option<Addition> {
    let button = described(ui, part).sense(Sense::click_and_drag());
    act(ui.add(button), picture, part)
}

/// Returns the line of a part with the begin of its description.
fn described<'a>(ui: &Ui, part: &Part<'a>) -> Button<'a> {
    let first = part.doc.lines().next().unwrap_or_default();
    let texts = (
        part.name,
        sign(ui, part),
        RichText::new(first).weak().small().atom_shrink(true),
    );
    Button::new(texts)
        .frame_when_inactive(false)
        .wrap_mode(TextWrapMode::Truncate)
}

/// Shows the line of a part that the graph cannot have. The reason is below the name of a
/// graph. That of a module is under the pointer, since many modules can have one.
fn unavailable(ui: &mut Ui, part: &Part<'_>, reason: &str) {
    if matches!(part.kind, NewBlockKind::Module(_)) {
        let button = described(ui, part);
        let response = ui.add_enabled(false, button);
        refuse(&response, part, reason);
        response.on_disabled_hover_text(reason);
        return;
    }
    let button = Button::new((part.name, sign(ui, part)))
        .frame_when_inactive(false)
        .wrap_mode(TextWrapMode::Truncate);
    refuse(&ui.add_enabled(false, button), part, reason);
    ui.indent(accessible_name(part), |ui| {
        ui.add(Label::new(RichText::new(reason).small()).wrap());
    });
}

/// Returns the sign of a dangerous module, or of a graph that contains one; an empty text
/// for the others.
fn sign(ui: &Ui, part: &Part<'_>) -> RichText {
    let is_dangerous = part.caution.as_ref().is_some_and(|own| own.is_dangerous);
    let sign = if is_dangerous { icon::WARNING } else { "" };
    RichText::new(sign).color(ui.visuals().warn_fg_color)
}

/// Shows the drawings of parts side by side, in as many rows as the width needs.
fn blocks(
    ui: &mut Ui,
    picture: &Picture,
    offers: &[Offer<'_>],
    drawings: &Drawings,
) -> Option<Addition> {
    let width = ui.available_width().max(1.0);
    let drawn = offers.iter().filter_map(|offer| {
        let drawing = drawings.drawings.get(offer.index)?.as_ref()?;
        // The estimate for a wide block can be too large by a fraction of a point.
        let room = (width - 2.0 * PADDING - 0.5).max(1.0);
        let scale = drawing.scale_to_fit(room, SCALE);
        Some((offer, drawing, scale))
    });
    let drawn: Vec<_> = drawn.collect();
    let sizes = drawn.iter();
    let sizes = sizes.map(|(_, drawing, scale)| drawing.size(*scale) + Vec2::splat(2.0 * PADDING));
    let (places, height) = flow(sizes, width);
    let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let mut chosen = None;
    for ((offer, drawing, scale), place) in drawn.into_iter().zip(places) {
        let cell = place.translate(area.min.to_vec2());
        // A graph of the project can have the name of a module.
        let key = (group_of(&offer.part), reference(&offer.part));
        let builder = UiBuilder::new().id_salt(key);
        let mut ui = ui.new_child(builder.max_rect(cell));
        if let Availability::Unavailable(_) = offer.state {
            ui.disable();
        }
        let response = ui.interact(cell, ui.scope_id().with("block"), Sense::click_and_drag());
        if ui.is_rect_visible(cell) {
            let is_marked =
                response.hovered() || response.has_focus() || response.is_pointer_button_down_on();
            if is_marked && ui.is_enabled() {
                let look = ui.style().interact(&response);
                let (fill, stroke) = (look.weak_bg_fill, look.bg_stroke);
                let radius = look.corner_radius;
                ui.painter()
                    .rect(cell, radius, fill, stroke, StrokeKind::Inside);
            }
            drawing.paint(ui.painter(), cell, scale, ui.visuals());
        }
        match &offer.state {
            Availability::Available => {
                chosen = chosen.or(act(response, picture, &offer.part));
            }
            Availability::Unavailable(reason) => {
                refuse(&response, &offer.part, reason);
                response.on_disabled_hover_text(reason);
            }
        }
    }
    chosen
}

/// Places cells side by side in rows of a width. Returns their places relative to the
/// first corner, and the height of all rows.
fn flow(sizes: impl IntoIterator<Item = Vec2>, width: f32) -> (Vec<Rect>, f32) {
    let mut places: Vec<Rect> = Vec::new();
    let (mut corner, mut bottom) = (Vec2::ZERO, 0.0_f32);
    for size in sizes {
        if corner.x > 0.0 && corner.x + size.x > width {
            corner = vec2(0.0, bottom + GAP);
        }
        places.push(Rect::from_min_size(corner.to_pos2(), size));
        bottom = bottom.max(corner.y + size.y);
        corner.x += size.x + GAP;
    }
    (places, bottom)
}

#[cfg(test)]
mod tests {
    use nf_core::model::Name;

    use super::*;

    #[test]
    fn a_search_finds_words_of_the_name_and_the_description() {
        let part = Part {
            kind: NewBlockKind::Module(Name::new("sub_f").expect("name is valid")),
            name: "sub_f",
            doc: "Difference of two values.",
            caution: None,
        };
        let finds = |search: &str| {
            let words: Vec<_> = search.split_whitespace().map(str::to_owned).collect();
            is_match(&part, &words)
        };
        assert!(finds("") && finds("sub") && finds("two diff") && finds("sub values"));
        assert!(!finds("add") && !finds("sub three"));
    }
}
