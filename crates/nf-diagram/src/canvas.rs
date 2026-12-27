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

//! Area of one graph.

use std::sync::Arc;

use egui_flowgraph::egui::{Response, Ui};
use egui_flowgraph::geom::{Hit, Point};
use egui_flowgraph::{Event, Flowgraph, FlowgraphState, Selection, Viewport};

use crate::edit::{Edit, move_items};
use crate::paint;
use crate::picture::{ItemId, Picture, PortId, WireId};

/// Distance of the grid. Positions that `nf-layout` computes are multiples of it.
const GRID: f32 = 10.0;

type State = FlowgraphState<ItemId, PortId, WireId>;

/// View and selection of one graph.
#[derive(Debug, Default)]
pub struct Canvas {
    state: State,
    /// Picture of the last frame, whose items the selection names.
    shown: Option<Arc<Picture>>,
    /// A button was down on the canvas in the last frame, so that a drag can be
    /// in progress.
    is_pressed: bool,
}

/// Whether the user can change a graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Edit,
    ReadOnly,
}

/// Action of the user on a [`Canvas`].
#[derive(Debug, Clone, PartialEq)]
pub enum CanvasEvent {
    /// The user changed the graph. The picture does not follow by itself.
    Edit(Edit),
    /// The user tried to change a graph in [`Mode::ReadOnly`].
    Refused,
    /// The user opened a block by its name.
    Open(String),
}

impl Canvas {
    /// Shows the graph at the project path `graph` in the available space, and
    /// returns the actions of the user, which belong to `picture`.
    ///
    /// When the items of the picture differ from those of the last frame, a drag
    /// ends without an event: its items can be others by now.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        graph: &str,
        picture: &Arc<Picture>,
        mode: Mode,
    ) -> Vec<CanvasEvent> {
        self.follow(picture);
        let shown = Flowgraph::new(&**picture, &mut self.state)
            .appearance(&**picture)
            .grid(Some(GRID))
            .keys(false)
            .id_salt("graph")
            .show(ui);
        self.is_pressed = shown.response.is_pointer_button_down_on();
        paint::legend(ui, shown.response.rect, picture.legend());
        if let Some(pointer) = shown.response.hover_pos()
            && !self.is_pressed
        {
            let point = shown.transform.to_canvas(pointer);
            describe(shown.response, picture, shown.hovered.as_ref(), point);
        }
        let events = shown.events.into_iter();
        events
            .filter_map(|event| translate(graph, picture, mode, event))
            .collect()
    }

    /// Shows the whole graph.
    pub fn fit(&mut self) {
        self.state.viewport = Viewport::Fit;
    }

    /// Returns the selected items, sorted.
    pub fn selected(&self) -> Vec<&ItemId> {
        let mut items: Vec<_> = self.state.selection.blocks().collect();
        items.sort_unstable();
        items
    }

    /// Adapts the state to a picture.
    fn follow(&mut self, picture: &Arc<Picture>) {
        let last = self.shown.replace(picture.clone());
        let Some(last) = last.filter(|last| !Arc::ptr_eq(last, picture)) else {
            return;
        };
        if last.has_same_items(picture) {
            return;
        }
        let stays = |id: &ItemId| match id {
            ItemId::Note(_) => {
                let text = |picture: &Picture| picture.block(id).map(|note| note.name.clone());
                text(&last) == text(picture)
            }
            _ => true,
        };
        let selection = &self.state.selection;
        let blocks: Vec<ItemId> = selection.blocks().filter(|id| stays(id)).cloned().collect();
        let wires: Vec<WireId> = selection.wires().cloned().collect();
        self.state.selection = Selection::new(blocks, wires);
        if self.is_pressed {
            // The drag is private to the state, so a new state is the way to end it.
            let mut state = State::default();
            state.viewport = self.state.viewport;
            state.selection = std::mem::take(&mut self.state.selection);
            self.state = state;
        }
    }
}

/// Translates an event of the widget. `None` for one that changes nothing here.
fn translate(
    graph: &str,
    picture: &Picture,
    mode: Mode,
    event: Event<ItemId, PortId, WireId>,
) -> Option<CanvasEvent> {
    match (event, mode) {
        (Event::Move { .. }, Mode::ReadOnly) => Some(CanvasEvent::Refused),
        (
            Event::Move {
                blocks,
                offset,
                routes,
            },
            Mode::Edit,
        ) => move_items(graph, picture, &blocks, offset, &routes).map(CanvasEvent::Edit),
        (
            Event::Open {
                block: ItemId::Block(name),
            },
            _,
        ) => Some(CanvasEvent::Open(name.to_string())),
        _ => None,
    }
}

/// Shows the description of what is at `point` beside the pointer.
fn describe(
    response: Response,
    picture: &Picture,
    hovered: Option<&Hit<ItemId, PortId, WireId>>,
    point: Point,
) {
    let mut marks = picture.placed_marks();
    if let Some(mark) = marks.find(|mark| mark.rect().contains(point)) {
        response.on_hover_text_at_pointer(&mark.text);
        return;
    }
    let Some(Hit::Block(id)) = hovered else {
        return;
    };
    let Some(block) = picture.block(id) else {
        return;
    };
    let mut parts = block.stripe.iter();
    // A stripe is too thin to hit without a margin.
    let part = parts.find(|part| part.rect.expanded(2.0).contains(point));
    if let Some(part) = part {
        response.on_hover_text_at_pointer(format!("schedule {}", part.schedule));
    } else if !block.title.is_empty() {
        response.on_hover_text_at_pointer(&block.title);
    }
}
