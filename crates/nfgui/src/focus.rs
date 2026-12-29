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

//! Focus of the keyboard: the parts of the window that take it as a whole, and its way back
//! after a menu, a window or a dialog.

use eframe::egui::style::ScrollAnimation;
use eframe::egui::{
    Context, Event, Id, InputState, Key, LayerId, Modifiers, Order, Painter, Popup, Rect, Response,
    Role, Sense, StrokeKind, Ui, WidgetInfo, vec2,
};

use crate::dock::PanelKind;
use crate::windows::SideWindow;

/// Part of the window that takes the focus as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Button bar, and the status bar, which has no place of its own.
    Bar,
    Panel(PanelKind),
    /// The graph with its tabs, or what the window shows in its place.
    Graph,
    Window(SideWindow),
}

impl Part {
    /// Returns the accessible name. The entry of the menu for a panel has another one.
    fn name(self) -> String {
        match self {
            Self::Bar => "Button bar".to_owned(),
            Self::Panel(kind) => format!("{} panel", kind.title()),
            Self::Graph => "Graph area".to_owned(),
            Self::Window(window) => format!("{} window", window.title()),
        }
    }

    fn id(self) -> Id {
        Id::unique(("part", self.name()))
    }

    /// Returns the place in the order of the keys. Parts with the same one follow the order
    /// of drawing.
    fn rank(self) -> u8 {
        match self {
            Self::Bar => 0,
            Self::Panel(_) => 1,
            Self::Graph => 2,
            Self::Window(_) => 3,
        }
    }
}

/// Way through the parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Next,
    Previous,
}

/// Whether a dialog keeps the focus from the rest of the window.
#[derive(Debug, Default)]
enum Cover {
    #[default]
    None,
    Dialog {
        /// Widget that had the focus before the dialog.
        before: Option<Id>,
    },
}

/// Parts of the window, and the one with the focus.
#[derive(Debug, Default)]
pub struct Focus {
    /// Parts of the last frame, each once, in the order of drawing.
    drawn: Vec<Part>,
    /// Part with the focus in the last frame.
    holder: Option<Part>,
    /// Part that takes the focus when it is drawn.
    due: Option<Part>,
    /// Widget of the graph in the last frame.
    graph: Option<Id>,
    cover: Cover,
}

impl Focus {
    /// Begins a frame.
    pub fn begin(&mut self) {
        self.drawn.clear();
        self.holder = None;
    }

    /// Ends the drawing of the parts. One that is not on the window does not get the focus
    /// later.
    pub fn end(&mut self) {
        self.due = self.due.filter(|part| self.drawn.contains(part));
    }

    /// Gives a part the focus with the next frame.
    pub fn go(&mut self, part: Part) {
        self.due = Some(part);
    }

    /// Gives the focus to the part after the present one, or before it. Without one, the
    /// graph is the first.
    pub fn step(&mut self, step: Step) {
        let mut order = self.drawn.clone();
        order.sort_by_key(|part| part.rank());
        let place = order.iter().position(|part| Some(*part) == self.holder);
        self.due = match place {
            None => Some(Part::Graph),
            Some(place) => {
                let distance = match step {
                    Step::Next => 1,
                    Step::Previous => order.len() - 1,
                };
                Some(order[(place + distance) % order.len()])
            }
        };
    }

    pub fn is_due(&self, part: Part) -> bool {
        self.due == Some(part)
    }

    /// Returns whether a part gets the focus now. A window that egui measures cannot keep it.
    pub fn take(&mut self, ui: &Ui, part: Part) -> bool {
        let is_due = self.is_due(part) && !ui.is_sizing_pass();
        if is_due {
            self.due = None;
            ui.ctx().request_repaint();
        }
        is_due
    }

    /// Adds the place that takes the focus for a part, before its first widget. Returns
    /// whether it has the focus.
    pub fn place(&mut self, ui: &Ui, part: Part, rect: Rect) -> bool {
        let place = ui.interact(rect, part.id(), Sense::focusable_noninteractive());
        place.widget_info(|| WidgetInfo::labeled(Role::Pane, true, part.name()));
        if self.take(ui, part) {
            place.request_focus();
        }
        place.has_focus()
    }

    /// Adds the place of a part, with a frame while it has the focus.
    pub fn framed(&mut self, ui: &Ui, part: Part, rect: Rect) {
        if self.place(ui, part, rect) {
            frame(ui.painter(), rect);
        }
    }

    /// Ends a part. The widgets since the last one belong to it.
    pub fn end_part(&mut self, ctx: &Context, part: Part) {
        if !self.drawn.contains(&part) {
            self.drawn.push(part);
        }
        let is_drawn = |id| ctx.viewport(|viewport| viewport.this_pass.widgets.contains(id));
        if self.holder.is_none() && focused(ctx).is_some_and(is_drawn) {
            self.holder = Some(part);
        }
    }

    /// Takes note of the widget of the graph. The focus goes over from the graph that was
    /// there before.
    pub fn show_graph(&mut self, ctx: &Context, graph: Option<Id>) {
        let last = std::mem::replace(&mut self.graph, graph);
        if let Some(graph) = graph
            && last.is_some_and(|last| last != graph)
            && focused(ctx) == last
        {
            ctx.memory_mut(|memory| memory.request_focus(graph));
            ctx.request_repaint();
        }
    }

    /// Returns whether the graph has the focus.
    pub fn is_on_graph(&self, ctx: &Context) -> bool {
        self.graph.is_some() && focused(ctx) == self.graph
    }

    /// Gives the focus back after a dialog. Called before the dialog is drawn.
    pub fn cover(&mut self, ctx: &Context, has_dialog: bool) {
        match self.cover {
            Cover::None if has_dialog => {
                let before = focused(ctx);
                self.cover = Cover::Dialog { before };
            }
            Cover::Dialog { before } if !has_dialog => {
                // egui keeps the focus from the widgets behind the dialog of the last frame.
                if ctx.memory(|memory| memory.top_modal_layer().is_some()) {
                    return ctx.request_repaint();
                }
                self.cover = Cover::None;
                give_back(ctx, before);
            }
            Cover::None | Cover::Dialog { .. } => {}
        }
    }
}

/// Returns the widget with the focus.
pub fn focused(ctx: &Context) -> Option<Id> {
    ctx.memory(|memory| memory.focused())
}

/// Gives the focus to the widget that had it before, unless another one has it or the widget
/// is gone.
pub fn give_back(ctx: &Context, before: Option<Id>) {
    let is_drawn = |id: &Id| ctx.viewport(|viewport| viewport.this_pass.widgets.contains(*id));
    if let Some(before) = before.filter(is_drawn)
        && focused(ctx).is_none()
    {
        ctx.memory_mut(|memory| memory.request_focus(before));
        ctx.request_repaint();
    }
}

/// Returns whether a widget of a layer has the focus.
pub fn is_in(ctx: &Context, layer: LayerId) -> bool {
    focused(ctx).is_some_and(|id| was_in(ctx, id, layer))
}

/// Returns whether a layer had a widget in the last frame.
fn was_in(ctx: &Context, id: Id, layer: LayerId) -> bool {
    let place = ctx.viewport(|viewport| viewport.prev_pass.widgets.order(id));
    place.is_some_and(|(own, _)| own == layer)
}

/// Lets the focus go from a window that closes to the widget that had it before. A widget
/// outside of the window keeps it, also when the key Escape has just taken it away.
pub fn leave(ctx: &Context, window: LayerId, before: Option<Id>) {
    let last = focused(ctx).or_else(|| {
        let ids: Vec<Id> = ctx.viewport(|viewport| {
            let layers = viewport.prev_pass.widgets.layers();
            let widgets = layers.flat_map(|(_, widgets)| widgets);
            widgets.map(|widget| widget.id).collect()
        });
        ctx.memory(|memory| { ids.into_iter() }.find(|id| memory.had_focus_last_frame(*id)))
    });
    let last = last.filter(|id| !was_in(ctx, *id, window));
    if last.is_none()
        && let Some(own) = focused(ctx)
    {
        ctx.memory_mut(|memory| memory.surrender_focus(own));
    }
    give_back(ctx, last.or(before));
}

/// Draws the frame of a part with the focus.
pub fn frame(painter: &Painter, rect: Rect) {
    let stroke = painter.ctx().global_style().visuals.selection.stroke;
    painter.rect_stroke(rect, 2.0, stroke, StrokeKind::Inside);
}

/// Gives the focus back to the button of a menu that the user has closed by keyboard in this
/// frame. `was_open` is the state before the menu with the identity `menu` was drawn.
pub fn leave_menu(button: &Response, menu: Id, was_open: bool) {
    let ctx = &button.ctx;
    let is_closed = was_open && !Popup::is_id_open(ctx, menu);
    if !is_closed || ctx.input(|input| input.pointer.any_click()) {
        return;
    }
    // A submenu has a layer of its own.
    let mut inside: Vec<Id> = ctx.viewport(|viewport| {
        let layers = viewport.prev_pass.widgets.layers();
        let layers = layers.filter(|(layer, _)| layer.order == Order::Foreground);
        let widgets = layers.flat_map(|(_, widgets)| widgets);
        widgets.map(|widget| widget.id).collect()
    });
    inside.push(button.id);
    let was_inside = ctx.memory(|memory| inside.iter().any(|id| memory.had_focus_last_frame(*id)));
    if was_inside && focused(ctx).is_none_or(|id| inside.contains(&id)) {
        button.request_focus();
        ctx.request_repaint();
    }
}

/// Shows a part of the content of a scroll area, which scrolls to a widget that gets the
/// focus by keyboard.
pub fn revealing<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let layer = ui.layer_id();
    let count = |ui: &Ui| {
        ui.ctx()
            .viewport(|viewport| viewport.this_pass.widgets.get_layer(layer).count())
    };
    let before = count(ui);
    let inner = add(ui);
    let is_pointer = ui.input(|input| input.pointer.any_pressed() || input.pointer.any_released());
    let gained = focused(ui.ctx())
        .filter(|id| !is_pointer && !ui.memory(|memory| memory.had_focus_last_frame(*id)));
    let place = gained.and_then(|id| {
        ui.ctx().viewport(|viewport| {
            let widgets = &viewport.this_pass.widgets;
            let (own, index) = widgets.order(id)?;
            let is_inside = own == layer && index >= before;
            widgets.get(id).filter(|_| is_inside).map(|own| own.rect)
        })
    });
    if let Some(rect) = place {
        // A list draws only the rows in view, and the key Tab has to find the next one.
        let rect = rect.expand2(vec2(0.0, rect.height()));
        ui.scroll_to_rect_animation(rect, None, ScrollAnimation::none());
    }
    inner
}

/// Returns whether an arrow key is down.
pub fn is_arrow_down(input: &InputState) -> bool {
    let arrows = [
        Key::ArrowLeft,
        Key::ArrowRight,
        Key::ArrowUp,
        Key::ArrowDown,
    ];
    arrows.iter().any(|key| input.key_down(*key))
}

/// Returns whether a key goes down. The repeats of a held key do not count.
pub fn is_struck(input: &InputState, key: Key) -> bool {
    let is_struck = |event: &Event| {
        matches!(
            event,
            Event::Key { key: own, pressed: true, repeat: false, modifiers: Modifiers::NONE, .. }
                if *own == key
        )
    };
    input.events.iter().any(is_struck)
}
