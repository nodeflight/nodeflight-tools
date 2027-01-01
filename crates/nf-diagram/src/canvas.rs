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

use std::cell::RefCell;
use std::sync::Arc;

use egui_flowgraph::egui::{
    self, Align, Area, Button, Context, Id, InputState, Key, Label, LayerId, Layout, Modifiers,
    Order, Popup, PopupAnchor, PopupCloseBehavior, PopupKind, Pos2, Rect, Response, RichText, Role,
    ScrollArea, Stroke, StrokeKind, TextEdit, Ui, ViewportCommand, WidgetInfo, pos2, vec2,
};
use egui_flowgraph::geom::{self, Hit, Point, Scene, Vec2};
use egui_flowgraph::{Event, Flowgraph, FlowgraphState, Selection, Transform, View, Viewport};
use nf_app::{GraphItem, Revisions, Site};
use nf_core::model::WireReference;

use crate::act::{Act, Copied, Labelling, Pasted, Subsystem};
use crate::edit::{self, Action, Addition, Edit, Refusal, Translated};
use crate::menu::{self, Choice, Entry, Line};
use crate::paint;
use crate::picture::{Block, ItemId, Picture, PortId, WireId};
use crate::values::{self, Trace, WireValues};

/// Distance of the grid. Positions that `nf-layout` computes are multiples of it.
pub(crate) const GRID: f32 = GRID_STEP as f32;
/// Distance of the lines in the units of the file.
pub(crate) const GRID_STEP: i32 = 10;

/// Accessible name of the button that takes a message away.
pub const DISMISS: &str = "Dismiss";
/// Width of a message, and the least width of a field for a name.
const MESSAGE_WIDTH: f32 = 360.0;
const FIELD_WIDTH: f32 = 120.0;
/// Greatest height of the entries behind one line of a menu.
const GROUP_HEIGHT: f32 = 320.0;

type State = FlowgraphState<ItemId, PortId, WireId>;

/// View and selection of one graph.
#[derive(Debug, Default)]
pub struct Canvas {
    state: State,
    /// Picture of the last frame, whose items the selection names.
    shown: Option<Arc<Picture>>,
    /// Widget of the last frame.
    id: Option<Id>,
    /// The graph takes the focus of the keyboard in the next frame.
    is_due: bool,
    /// A button was down on the canvas in the last frame, or an arrow key with the focus
    /// there, so that a drag or a movement can be in progress.
    is_pressed: bool,
    overlay: Overlay,
    /// Items of the last edit, which the next picture has when the edit applies.
    awaited: Vec<ItemId>,
    /// Paste that waits for the text of the clipboard.
    paste: Option<AwaitedPaste>,
    /// Files after an edit of the user that another part of the window has made.
    own: Option<Revisions>,
    /// Stage whose blocks have a frame.
    stage: Option<String>,
    /// Items and wires that the next frame brings into view.
    sought: Sought,
}

/// Paste from a menu. The text arrives as an input of a later frame.
#[derive(Debug)]
struct AwaitedPaste {
    at: Point,
    /// Picture that the user pasted into.
    picture: Arc<Picture>,
    /// Number of the frame with the request.
    frame: u64,
}

/// Frames in which the text of the clipboard arrives.
const PASTE_FRAMES: u64 = 10;

/// What is open over the graph.
#[derive(Debug, Default)]
enum Overlay {
    #[default]
    None,
    Menu {
        at: Point,
        /// Picture that the menu was opened in. Its lines belong to it.
        picture: Arc<Picture>,
        lines: Vec<Line>,
        /// No entry has got the focus of the keyboard yet.
        is_new: bool,
    },
    Rename(Rename),
    /// Reason why an action had no effect.
    Message {
        at: Point,
        message: Message,
    },
}

/// Text over the graph.
#[derive(Debug)]
struct Message {
    text: String,
    /// Item of the graph that the reader can go to.
    item: Option<ItemId>,
}

/// What the user does with a message.
enum Reply {
    Dismiss,
    Show(ItemId),
}

/// Field for the name of an item or the text of a note.
#[derive(Debug)]
struct Rename {
    /// Picture that the field was opened in.
    picture: Arc<Picture>,
    item: ItemId,
    text: String,
    /// The field has not been drawn yet.
    is_new: bool,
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
    /// The user changed the graph. The picture does not follow by itself. When the
    /// edit does not apply, [`Canvas::report`] shows the reason at the place.
    Edit { edit: Edit, at: Point },
    /// The user copied items. The text belongs on the clipboard.
    Copy(Copied),
    /// The user cut items. The text belongs on the clipboard once the edit applies.
    Cut {
        edit: Edit,
        copied: Copied,
        at: Point,
    },
    /// The user pasted or duplicated items.
    Paste {
        edit: Edit,
        pasted: Box<Pasted>,
        at: Point,
    },
    /// The user asked for a graph from the selected blocks, which needs a name.
    Subsystem(Subsystem),
    /// The user asked for a label, which needs a name.
    Label(Labelling),
    /// The user asked for the signal of the wires from this start over time.
    Plot(WireReference),
    /// The user asked for the signal of the wires from this start in the record of a simulation.
    Record(WireReference),
    /// The user asked for a simulation of these blocks.
    Simulate(Vec<Arc<str>>),
    /// The user tried to change a graph in [`Mode::ReadOnly`].
    Refused { at: Point },
    /// The user opened a block by its name.
    Open(String),
    /// The user asked for the list of modules and graphs.
    OpenCatalog,
    /// The user pressed the key for the name of the selected item. [`Canvas::rename`] opens
    /// the field.
    Rename { item: ItemId, at: Point },
    /// The user pressed the key for the selection of every item, which
    /// [`Canvas::select_all`] carries out.
    SelectAll,
    /// The user pressed the key for an empty selection, which [`Canvas::deselect`] carries
    /// out.
    SelectNone,
    /// The user pressed the key that leads to the fields of the selection.
    Inspect,
}

/// Result of [`Canvas::show_with`].
#[derive(Debug)]
pub struct Shown {
    /// Actions of the user.
    pub events: Vec<CanvasEvent>,
    /// Places of the values on the screen.
    pub places: Vec<Rect>,
    /// Whether the description at the pointer has a value.
    pub describes_value: bool,
    /// Places of the legend and of the buttons for the view.
    pub controls: Vec<Rect>,
}

/// Items and wires with a place in the graph.
#[derive(Debug, Default)]
struct Sought {
    items: Vec<ItemId>,
    wires: Vec<WireId>,
}

/// Least distance between the end of a long wire and the edge of the view.
const WIRE_END: f32 = 30.0;

impl Canvas {
    /// Shows the graph in the available space, and returns the actions of the user.
    ///
    /// When the files or the items of the picture differ from those of the last
    /// frame, a drag ends without an event: its items can be others by now. An open
    /// menu or field stays, and its edit names the earlier files.
    pub fn show(&mut self, ui: &mut Ui, picture: &Arc<Picture>, mode: Mode) -> Vec<CanvasEvent> {
        let shown = self.show_with(ui, picture, mode, &WireValues::new());
        shown.events
    }

    /// Shows the graph as [`show`](Self::show) does, with values at the starts of its wires.
    pub fn show_with(
        &mut self,
        ui: &mut Ui,
        picture: &Arc<Picture>,
        mode: Mode,
        values: &WireValues,
    ) -> Shown {
        self.follow(picture);
        let sought = std::mem::take(&mut self.sought);
        self.reveal(picture, &sought, ui.available_size());
        let pasted = self.receive(ui, mode);
        let labels = self.state.selection.blocks().filter_map(ItemId::label);
        let look = paint::Look {
            picture,
            stage: self.stage.as_deref(),
            labels: labels.cloned().collect(),
            shortened: RefCell::default(),
            values,
            trace: (!values.is_empty()).then(Trace::default),
        };
        let is_covered = matches!(self.overlay, Overlay::Menu { .. } | Overlay::Rename(_));
        let shown = Flowgraph::new(&**picture, &mut self.state)
            .appearance(&look)
            .grid(Some(GRID))
            .focusable(true)
            // An open menu or field gets the focus some frames later.
            .keys(!is_covered)
            .id_salt("graph")
            .show(ui);
        let shortened = look.shortened.into_inner();
        let (response, transform) = (shown.response, shown.transform);
        let places = look.trace.map_or_else(Vec::new, |trace| {
            let painter = ui.painter_at(response.rect);
            values::paint(&painter, &transform, ui.visuals(), values, trace)
        });
        self.id = Some(response.id);
        if std::mem::take(&mut self.is_due) {
            response.request_focus();
            ui.ctx().request_repaint();
        }
        let has_focus = response.has_focus();
        let was_pressed = self.is_pressed;
        self.is_pressed =
            response.is_pointer_button_down_on() || has_focus && ui.input(is_arrow_down);
        // A menu that closes gives the focus back in this frame, and its key is not one for
        // the graph.
        let takes_keys = !is_covered
            && !Popup::is_any_open(ui.ctx())
            && match ui.memory(|memory| memory.focused()) {
                Some(_) => has_focus,
                None => response.contains_pointer(),
            };
        let legend = paint::legend(ui, response.rect, picture.legend());
        let controls = legend.into_iter().chain(shown.view_panel).collect();
        let pointer = response
            .hover_pos()
            .map(|pointer| transform.to_canvas(pointer));
        let at = pointer.unwrap_or_else(|| transform.to_canvas(response.rect.center()));

        let mut events = Vec::new();
        // The same press can end a field, whose message comes while the button is down.
        if self.is_pressed && !was_pressed && matches!(self.overlay, Overlay::Message { .. }) {
            self.overlay = Overlay::None;
        }
        events.extend(pasted);
        self.show_overlay(ui, &response, &transform, mode, &mut events);
        self.accept(ui, &response, &transform, picture, mode, &mut events);
        for event in shown.events {
            self.take(ui.ctx(), picture, mode, event, at, &mut events);
        }
        if takes_keys && ui.input(|input| input.key_pressed(Key::F2)) {
            let selected: Vec<ItemId> = self.selected().into_iter().cloned().collect();
            if let [item] = selected.as_slice() {
                let item = item.clone();
                events.push(CanvasEvent::Rename { item, at });
            }
        }
        // The longer combination first, since egui ignores a further Shift.
        let shifted = Modifiers::COMMAND | Modifiers::SHIFT;
        if takes_keys && ui.input_mut(|input| input.consume_key(shifted, Key::A)) {
            events.push(CanvasEvent::SelectNone);
        }
        if takes_keys && ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::A)) {
            events.push(CanvasEvent::SelectAll);
        }
        if takes_keys && has_focus && ui.input(is_enter_struck) {
            events.push(CanvasEvent::Inspect);
        }
        let mut describes_value = false;
        if let Some(point) = pointer
            && !self.is_pressed
            && matches!(self.overlay, Overlay::None)
        {
            let scale = transform.scale();
            let hovered = shown.hovered.as_ref();
            let value = match hovered {
                Some(Hit::Wire { wire, .. }) => picture.source(wire),
                _ => None,
            };
            let value = value.and_then(|start| values.get(start)?.full_text());
            let value = value.as_deref();
            describes_value = describe(response, picture, &shortened, hovered, value, point, scale);
        }
        Shown {
            events,
            places,
            describes_value,
            controls,
        }
    }

    /// Shows the whole graph.
    pub fn fit(&mut self) {
        self.state.viewport = Viewport::Fit;
    }

    /// Selects an item, and brings it into view with the next frame.
    pub fn select(&mut self, item: ItemId) {
        self.select_these(vec![item], Vec::new());
    }

    /// Selects items and wires of a picture, and brings them into view with the next frame.
    /// The canvas can have shown an earlier picture last.
    pub fn select_in(&mut self, picture: &Arc<Picture>, items: Vec<ItemId>, wires: Vec<WireId>) {
        // A note of the earlier picture can have the index of another one here.
        self.follow(picture);
        self.select_these(items, wires);
    }

    fn select_these(&mut self, items: Vec<ItemId>, wires: Vec<WireId>) {
        self.awaited = Vec::new();
        self.state.selection = Selection::new(items.iter().cloned(), wires.iter().cloned());
        self.sought = Sought { items, wires };
    }

    /// Selects every item of the graph. The wires follow their items.
    pub fn select_all(&mut self, picture: &Picture) {
        self.awaited = Vec::new();
        let items = picture.blocks.iter().map(|item| item.id.clone());
        self.state.selection = Selection::new(items, []);
    }

    /// Opens the field for the name of an item at its place. `at` is the place for a refusal.
    pub fn rename(
        &mut self,
        picture: &Arc<Picture>,
        mode: Mode,
        item: ItemId,
        at: Point,
    ) -> Option<CanvasEvent> {
        self.follow(picture);
        let mut events = Vec::new();
        self.open_rename(picture, mode, item, at, &mut events);
        events.pop()
    }

    /// Returns the widget of the last frame, which can have the focus of the keyboard.
    pub fn id(&self) -> Option<Id> {
        self.id
    }

    /// Gives the graph the focus of the keyboard with the next frame.
    pub fn focus(&mut self) {
        self.is_due = true;
    }

    /// Closes an open menu without a choice.
    pub fn close_menu(&mut self) {
        if matches!(self.overlay, Overlay::Menu { .. }) {
            self.overlay = Overlay::None;
        }
    }

    /// Selects nothing.
    pub fn deselect(&mut self) {
        self.select_these(Vec::new(), Vec::new());
    }

    /// Returns whether the user is in the middle of an action on the graph: a button or an
    /// arrow key is down, a menu or a field is open, or a paste waits for the clipboard.
    pub fn is_in_use(&self) -> bool {
        let is_open = matches!(self.overlay, Overlay::Menu { .. } | Overlay::Rename(_));
        self.is_pressed || is_open || self.paste.is_some()
    }

    /// Moves the view to what a widget of the size `size` does not show as a whole. Several
    /// parts that do not fit show with the whole graph.
    fn reveal(&mut self, picture: &Picture, sought: &Sought, size: egui::Vec2) {
        let Viewport::View(view) = self.state.viewport else {
            // The whole graph is on the window.
            return;
        };
        let rect = |item: &ItemId| picture.block(item).map(|block| block.rect);
        let size = size / view.zoom();
        let half = size / 2.0;
        let of_wire = |wire: &WireId| {
            let target = rect(&wire.block)?;
            let source = picture.source(wire).and_then(|source| rect(&source.block));
            let both = source.map(|source| target.union(&source));
            let both = both.filter(|both| both.size().x <= size.x && both.size().y <= size.y);
            // Of a long wire, the end is shown.
            let place = || Some(Scene::new(picture).anchor(wire).ok()?.position);
            let end = || place().map(|at| geom::Rect::from_corners(at, at).expanded(WIRE_END));
            Some(both.or_else(end).unwrap_or(target))
        };
        let areas = sought.items.iter().filter_map(rect);
        let areas = areas.chain(sought.wires.iter().filter_map(of_wire));
        let all = areas.reduce(|all, area| all.union(&area));
        let Some(rect) = all else {
            return;
        };
        let is_large = rect.size().x > size.x || rect.size().y > size.y;
        if is_large && sought.items.len() + sought.wires.len() > 1 {
            self.state.viewport = Viewport::Fit;
            return;
        }
        let distance = rect.center() - view.center();
        let is_shown = distance.x.abs() + rect.size().x / 2.0 <= half.x
            && distance.y.abs() + rect.size().y / 2.0 <= half.y;
        if !is_shown {
            self.state.viewport = Viewport::View(View::new(rect.center(), view.zoom()));
        }
    }

    /// Puts a frame around the blocks of a stage, in place of those of another one.
    pub fn mark_stage(&mut self, stage: Option<String>) {
        self.stage = stage;
    }

    /// Returns the selected items, sorted.
    pub fn selected(&self) -> Vec<&ItemId> {
        let mut items: Vec<_> = self.state.selection.blocks().collect();
        items.sort_unstable();
        items
    }

    /// Returns the selected items of a picture, sorted. For a part of the window that is
    /// drawn before the canvas, which has not seen the picture yet.
    pub fn selected_in(&mut self, picture: &Arc<Picture>) -> Vec<ItemId> {
        self.follow(picture);
        let items = self.selected().into_iter();
        items.filter(|item| picture.has(item)).cloned().collect()
    }

    /// Returns the selected wires, sorted.
    pub fn selected_wires(&self) -> Vec<&WireId> {
        let mut wires: Vec<_> = self.state.selection.wires().collect();
        wires.sort_unstable_by_key(|wire| (&wire.block, &wire.port));
        wires
    }

    /// Takes note of an edit of the user that has applied, whose result `picture`
    /// shows. Its item becomes the selection. A press on the canvas can end
    /// the entry of a text there, and the drag that begins with it goes on when the
    /// drawing stays.
    pub fn applied(&mut self, edit: &Edit, picture: &Picture) {
        self.awaited = edit.select.clone();
        self.own = Some(picture.revisions().clone());
    }

    /// Forgets the items of an edit that the user has taken back before it applied.
    pub fn withdrawn(&mut self) {
        self.awaited = Vec::new();
    }

    /// Shows why an action had no effect, at a place of the graph.
    pub fn report(&mut self, text: impl ToString, at: Point) {
        let (text, item) = (text.to_string(), None);
        self.show_message(Message { text, item }, at);
    }

    /// Shows why the project has not taken an edit of this graph, with a way to the item
    /// that has a refused name.
    pub fn report_error(&mut self, error: &nf_app::Error, at: Point) {
        let item = match error.name_holder() {
            Some(Site::Graph { item, .. }) => match item {
                GraphItem::Block(name) => Some(ItemId::Block(name.as_str().into())),
                GraphItem::Label(name) => Some(ItemId::Label(name.as_str().into())),
                _ => None,
            },
            _ => None,
        };
        let text = error.to_string();
        self.show_message(Message { text, item }, at);
    }

    fn show_message(&mut self, message: Message, at: Point) {
        self.overlay = Overlay::Message { at, message };
        self.awaited = Vec::new();
    }

    /// Carries out an action of a menu beside the canvas on the selection. The items
    /// of a paste go to the middle of the view.
    pub fn act(
        &mut self,
        ctx: &Context,
        picture: &Arc<Picture>,
        mode: Mode,
        act: Act,
    ) -> Option<CanvasEvent> {
        self.follow(picture);
        let items: Vec<ItemId> = self.selected().into_iter().cloned().collect();
        let at = self.middle(picture);
        self.act_on(ctx, picture, mode, act, &items, at)
    }

    fn middle(&self, picture: &Picture) -> Point {
        match self.state.viewport {
            Viewport::View(view) => view.center(),
            Viewport::Fit => {
                let all = picture.rects().reduce(|all, rect| all.union(&rect));
                all.map_or(Point::new(0.0, 0.0), |rect| rect.center())
            }
        }
    }

    /// Carries out an action on items of a picture. A message appears at `at`.
    fn act_on(
        &mut self,
        ctx: &Context,
        picture: &Arc<Picture>,
        mode: Mode,
        act: Act,
        items: &[ItemId],
        at: Point,
    ) -> Option<CanvasEvent> {
        if act != Act::Copy && mode == Mode::ReadOnly {
            return Some(CanvasEvent::Refused { at });
        }
        if let Some(missing) = act.missing(items) {
            self.report(Refusal::Selection(missing), at);
            return None;
        }
        let event = match act {
            Act::Copy => edit::copy(picture, items).map(CanvasEvent::Copy),
            Act::Cut => edit::cut(picture, items).map(|(edit, copied)| CanvasEvent::Cut {
                edit,
                copied,
                at,
            }),
            Act::Duplicate => {
                edit::duplicate(picture, items).map(|(edit, pasted)| CanvasEvent::Paste {
                    edit,
                    pasted: Box::new(pasted),
                    at,
                })
            }
            Act::Subsystem => Ok(CanvasEvent::Subsystem(Subsystem::new(picture, items))),
            Act::Align(_) | Act::Distribute(_) => {
                return self.answer(Ok(edit::arrange(picture, items, act)), at);
            }
            Act::Paste => {
                ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
                self.paste = Some(AwaitedPaste {
                    at,
                    picture: picture.clone(),
                    frame: ctx.cumulative_frame_nr(),
                });
                return None;
            }
        };
        self.conclude(event, at)
    }

    /// Takes the text of the clipboard that a menu has asked for, before the widget
    /// and the text fields see it.
    fn receive(&mut self, ui: &Ui, mode: Mode) -> Option<CanvasEvent> {
        let paste = self.paste.take()?;
        let age = ui.ctx().cumulative_frame_nr() - paste.frame;
        // The canvas can have been hidden in between, and the text is another one then.
        if age > PASTE_FRAMES + 1 {
            return None;
        }
        let text = ui.input_mut(|input| {
            let is_paste = |event: &egui::Event| matches!(event, egui::Event::Paste(_));
            let index = input.events.iter().position(is_paste)?;
            match input.events.remove(index) {
                egui::Event::Paste(text) => Some(text),
                _ => None,
            }
        });
        match text {
            Some(text) => self.paste_text(&paste.picture, mode, &text, paste.at),
            None if age > PASTE_FRAMES => {
                self.report("[copy error]: Missing text in clipboard", paste.at);
                None
            }
            None => {
                self.paste = Some(paste);
                ui.ctx().request_repaint();
                None
            }
        }
    }

    fn paste_text(
        &mut self,
        picture: &Picture,
        mode: Mode,
        text: &str,
        at: Point,
    ) -> Option<CanvasEvent> {
        if mode == Mode::ReadOnly {
            return Some(CanvasEvent::Refused { at });
        }
        let pasted = edit::paste(picture, text, at);
        let event = pasted.map(|(edit, pasted)| CanvasEvent::Paste {
            edit,
            pasted: Box::new(pasted),
            at,
        });
        self.conclude(event, at)
    }

    /// Returns an event, whose items become the selection, or shows why there is none.
    fn conclude(&mut self, event: Result<CanvasEvent, Refusal>, at: Point) -> Option<CanvasEvent> {
        match event {
            Ok(event) => {
                if let CanvasEvent::Paste { edit, .. } | CanvasEvent::Cut { edit, .. } = &event {
                    self.awaited = edit.select.clone();
                }
                if matches!(self.overlay, Overlay::Message { .. }) {
                    self.overlay = Overlay::None;
                }
                Some(event)
            }
            Err(refusal) => {
                self.report(refusal, at);
                None
            }
        }
    }

    /// Adds a block near the middle of the view, as a drop there does.
    pub fn add(
        &mut self,
        picture: &Picture,
        mode: Mode,
        addition: &Addition,
    ) -> Option<CanvasEvent> {
        let at = self.middle(picture);
        self.drop(picture, mode, addition, at)
    }

    fn drop(
        &mut self,
        picture: &Picture,
        mode: Mode,
        addition: &Addition,
        at: Point,
    ) -> Option<CanvasEvent> {
        if mode == Mode::ReadOnly {
            return Some(CanvasEvent::Refused { at });
        }
        let placed = addition.place(picture, at, GRID);
        self.answer(placed.map(|(edit, _)| Some(edit)), at)
    }

    /// Adapts the state to a picture.
    fn follow(&mut self, picture: &Arc<Picture>) {
        let own = self.own.take();
        let last = self.shown.replace(picture.clone());
        let Some(last) = last.filter(|last| !Arc::ptr_eq(last, picture)) else {
            return;
        };
        // An addition of a panel can wait here for a frame until its result is there.
        let awaited = std::mem::take(&mut self.awaited);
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
        let is_there = !awaited.is_empty() && awaited.iter().all(|id| picture.has(id));
        self.state.selection = if is_there {
            Selection::new(awaited, [])
        } else {
            Selection::new(blocks, wires)
        };
        let is_own = own.is_some_and(|own| own == *picture.revisions());
        if self.is_pressed && !(is_own && last.has_same_drawing(picture)) {
            // The drag is private to the state, so a new state is the way to end it.
            let mut state = State::default();
            state.viewport = self.state.viewport;
            state.selection = std::mem::take(&mut self.state.selection);
            self.state = state;
        }
    }

    /// Returns the event of a translated action, or shows why there is none.
    fn answer(&mut self, translated: Translated, at: Point) -> Option<CanvasEvent> {
        match translated {
            Ok(edit) => {
                let edit = edit?;
                self.awaited = edit.select.clone();
                if matches!(self.overlay, Overlay::Message { .. }) {
                    self.overlay = Overlay::None;
                }
                Some(CanvasEvent::Edit { edit, at })
            }
            Err(refusal) => {
                self.report(refusal, at);
                None
            }
        }
    }

    /// Carries out an action of the widget in the picture that it belongs to.
    fn take(
        &mut self,
        ctx: &Context,
        picture: &Arc<Picture>,
        mode: Mode,
        action: Action,
        at: Point,
        events: &mut Vec<CanvasEvent>,
    ) {
        if edit::is_change(&action) {
            events.extend(match mode {
                Mode::ReadOnly => Some(CanvasEvent::Refused { at }),
                Mode::Edit => self.answer(edit::translate(picture, &action), at),
            });
            return;
        }
        let act = match &action {
            Event::Copy { blocks, .. } => Some((Act::Copy, blocks)),
            Event::Cut { blocks, .. } => Some((Act::Cut, blocks)),
            Event::Duplicate { blocks, .. } => Some((Act::Duplicate, blocks)),
            _ => None,
        };
        if let Some((act, blocks)) = act {
            events.extend(self.act_on(ctx, picture, mode, act, blocks, at));
            return;
        }
        match action {
            Event::Paste { text, position } => {
                events.extend(self.paste_text(picture, mode, &text, position));
            }
            Event::Open {
                block: ItemId::Block(name),
            } => events.push(CanvasEvent::Open(name.to_string())),
            // A tag leads to its label, which can be out of the view.
            Event::Open {
                block: ItemId::Tag { label, .. },
            } => {
                self.select(ItemId::Label(label));
                ctx.request_repaint();
            }
            Event::Open { block: item } => self.open_rename(picture, mode, item, at, events),
            Event::ContextMenu { target, position } => {
                self.overlay = Overlay::Menu {
                    at: position,
                    picture: picture.clone(),
                    lines: menu::lines(picture, target.as_ref(), &self.state.selection, position),
                    is_new: true,
                };
            }
            _ => {}
        }
    }

    fn open_rename(
        &mut self,
        picture: &Arc<Picture>,
        mode: Mode,
        item: ItemId,
        at: Point,
        events: &mut Vec<CanvasEvent>,
    ) {
        if mode == Mode::ReadOnly {
            events.push(CanvasEvent::Refused { at });
            return;
        }
        if let Some(block) = picture.block(&item) {
            self.overlay = Overlay::Rename(Rename {
                text: block.name.clone(),
                picture: picture.clone(),
                item,
                is_new: true,
            });
        }
    }

    fn show_overlay(
        &mut self,
        ui: &Ui,
        canvas: &Response,
        transform: &Transform,
        mode: Mode,
        events: &mut Vec<CanvasEvent>,
    ) {
        match std::mem::take(&mut self.overlay) {
            Overlay::None => {}
            Overlay::Menu {
                at,
                picture,
                lines,
                mut is_new,
            } => {
                let mut is_open = true;
                let mut chosen = None;
                popup(ui, canvas, "menu", transform.to_screen(at))
                    .kind(PopupKind::Menu)
                    .open_bool(&mut is_open)
                    .layout(Layout::top_down_justified(Align::Min))
                    .show(|ui| chosen = show_menu(ui, &lines, &mut is_new));
                if let Some(choice) = chosen {
                    canvas.request_focus();
                    self.choose(ui.ctx(), &picture, mode, choice, at, events);
                } else if is_open {
                    self.overlay = Overlay::Menu {
                        at,
                        picture,
                        lines,
                        is_new,
                    };
                } else {
                    take_escape(ui);
                    return_focus(ui, canvas);
                }
            }
            Overlay::Rename(mut rename) => {
                let Some(block) = rename.picture.block(&rename.item) else {
                    return;
                };
                let rect = transform.rect_to_screen(block.rect);
                match show_rename(ui, canvas, &mut rename, rect) {
                    Field::Open => self.overlay = Overlay::Rename(rename),
                    Field::Cancelled => {
                        take_escape(ui);
                        return_focus(ui, canvas);
                    }
                    Field::Done => {
                        return_focus(ui, canvas);
                        let Rename {
                            picture,
                            item,
                            text,
                            ..
                        } = &rename;
                        let at = transform.to_canvas(rect.left_bottom());
                        let edit = picture.rename(item, text);
                        events.extend(self.answer(edit, at));
                    }
                }
            }
            Overlay::Message { at, message } => {
                let (mut is_open, mut reply) = (true, None);
                let shown = self.shown.as_deref();
                let has = |item: &ItemId| shown.is_some_and(|shown| shown.has(item));
                popup(ui, canvas, "message", transform.to_screen(at))
                    .close_behavior(PopupCloseBehavior::IgnoreClicks)
                    .open_bool(&mut is_open)
                    .show(|ui| {
                        reply = show_message(ui, &message, has);
                        if reply.is_some() {
                            ui.close();
                        }
                    });
                if let Some(Reply::Show(item)) = reply {
                    self.select(item);
                    canvas.request_focus();
                    ui.ctx().request_repaint();
                } else if is_open {
                    self.overlay = Overlay::Message { at, message };
                } else {
                    // The key has taken the focus from the graph as well.
                    let is_own = ui.memory(|memory| memory.had_focus_last_frame(canvas.id));
                    if take_escape(ui) && is_own || reply.is_some() {
                        canvas.request_focus();
                    }
                }
            }
        }
    }

    fn choose(
        &mut self,
        ctx: &Context,
        picture: &Arc<Picture>,
        mode: Mode,
        choice: Choice,
        at: Point,
        events: &mut Vec<CanvasEvent>,
    ) {
        let edit = match choice {
            Choice::Items(act, items) => {
                events.extend(self.act_on(ctx, picture, mode, act, &items, at));
                return;
            }
            Choice::Do(action) => return self.take(ctx, picture, mode, action, at, events),
            Choice::Rename(item) => {
                // The label of an output can be out of the view.
                if mode == Mode::Edit && !self.state.selection.contains_block(&item) {
                    self.select(item.clone());
                    ctx.request_repaint();
                }
                return self.open_rename(picture, mode, item, at, events);
            }
            Choice::Open(block) => return events.push(CanvasEvent::Open(block)),
            Choice::Fit => return self.fit(),
            Choice::Plot(start) => return events.push(CanvasEvent::Plot(start)),
            Choice::Record(start) => return events.push(CanvasEvent::Record(start)),
            Choice::Simulate(blocks) => return events.push(CanvasEvent::Simulate(blocks)),
            Choice::Show(item) => {
                self.select(item);
                return ctx.request_repaint();
            }
            Choice::Note
            | Choice::Label(_)
            | Choice::Tag(_)
            | Choice::TagBeside(_)
            | Choice::Connect { .. }
            | Choice::Tags { .. }
            | Choice::Wires(_)
                if mode == Mode::ReadOnly =>
            {
                return events.push(CanvasEvent::Refused { at });
            }
            Choice::Label(subject) => {
                let labelling = Labelling::new(picture, subject);
                return events.push(CanvasEvent::Label(labelling));
            }
            Choice::Tag(label) => edit::add_tag(picture, &label, at),
            Choice::TagBeside(flag) => edit::add_tag_beside(picture, &flag),
            Choice::Connect { label, target } => edit::connect_label(picture, &label, &target),
            Choice::Tags { source, reader } => {
                edit::wires_to_tags(picture, &source, reader.as_ref())
            }
            Choice::Wires(label) => edit::label_to_wires(picture, &label),
            Choice::Note => picture.add_note(Some(at)),
            Choice::Catalog => return events.push(CanvasEvent::OpenCatalog),
            Choice::DefaultSize(_) | Choice::Side { .. } if mode == Mode::ReadOnly => {
                return events.push(CanvasEvent::Refused { at });
            }
            Choice::DefaultSize(block) => edit::default_size(picture, &block),
            Choice::Side {
                is_present: true, ..
            } => None,
            Choice::Side { port, side, .. } => edit::set_side(picture, &port, side),
        };
        events.extend(self.answer(Ok(edit), at));
    }

    /// Takes a block that is dragged over the canvas or dropped on it.
    fn accept(
        &mut self,
        ui: &Ui,
        canvas: &Response,
        transform: &Transform,
        picture: &Picture,
        mode: Mode,
        events: &mut Vec<CanvasEvent>,
    ) {
        let Some(pointer) = ui.ctx().pointer_interact_pos() else {
            return;
        };
        let at = transform.to_canvas(pointer);
        if let Some(addition) = canvas.dnd_release_payload::<Addition>() {
            // The keys after the drag are meant for the graph.
            canvas.request_focus();
            events.extend(self.drop(picture, mode, &addition, at));
        } else if let Some(addition) = canvas.dnd_hover_payload::<Addition>()
            && mode == Mode::Edit
            && let Ok((_, rect)) = addition.place(picture, at, GRID)
        {
            let stroke = Stroke::new(1.5, ui.visuals().selection.stroke.color);
            let fill = ui.visuals().selection.bg_fill.gamma_multiply(0.3);
            let painter = ui.painter_at(canvas.rect);
            let rect = transform.rect_to_screen(rect);
            painter.rect(rect, 3.0, fill, stroke, StrokeKind::Middle);
        }
    }
}

/// Gives the graph the focus after a menu or a field over it, unless another widget has it
/// or the user has clicked beside the graph.
fn return_focus(ui: &Ui, canvas: &Response) {
    let is_elsewhere = ui.input(|input| {
        let position = input.pointer.interact_pos();
        input.pointer.any_click() && !position.is_some_and(|p| canvas.rect.contains(p))
    });
    if !is_elsewhere && ui.memory(|memory| memory.focused().is_none()) {
        canvas.request_focus();
        ui.ctx().request_repaint();
    }
}

/// Takes the key Escape out of the input, so that it closes nothing else. Returns whether it
/// was pressed.
fn take_escape(ui: &Ui) -> bool {
    ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
}

fn is_arrow_down(input: &InputState) -> bool {
    let arrows = [
        Key::ArrowLeft,
        Key::ArrowRight,
        Key::ArrowUp,
        Key::ArrowDown,
    ];
    arrows.iter().any(|key| input.key_down(*key))
}

/// Returns whether the key Enter goes down. The repeats of a held key belong to the widget
/// that had the focus before.
fn is_enter_struck(input: &InputState) -> bool {
    let is_struck = |event: &egui::Event| {
        matches!(
            event,
            egui::Event::Key {
                key: Key::Enter,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
                ..
            }
        )
    };
    input.events.iter().any(is_struck)
}

fn popup<'a>(ui: &Ui, canvas: &Response, name: &str, at: Pos2) -> Popup<'a> {
    // Over the graph, also when its place has left the view.
    let at = at.clamp(canvas.rect.min, canvas.rect.max);
    let layer = LayerId::new(Order::Foreground, canvas.id);
    Popup::new(
        canvas.id.with(name),
        ui.ctx().clone(),
        PopupAnchor::Position(at),
        layer,
    )
}

/// Shows the lines of a menu. The first entry gets the focus of the keyboard while `is_new`,
/// which ends with that.
fn show_menu(ui: &mut Ui, lines: &[Line], is_new: &mut bool) -> Option<Choice> {
    ui.set_width(200.0);
    let mut chosen = None;
    // No widget keeps the focus in the pass that measures the menu.
    let mut greet = |ui: &Ui, line: &Response| {
        if !ui.is_sizing_pass() && std::mem::take(is_new) {
            line.request_focus();
            ui.ctx().request_repaint();
        }
    };
    for line in lines {
        let of_line = match line {
            Line::Entry(entry) => {
                let button = show_entry(ui, entry);
                greet(ui, &button);
                button.clicked().then(|| entry.choice.clone())
            }
            Line::Group { label, entries } => {
                let shown = ui.menu_button(*label, |ui| {
                    ui.set_width(200.0);
                    let list = ScrollArea::vertical().max_height(GROUP_HEIGHT);
                    let shown = list.show(ui, |ui| {
                        let mut chosen = None;
                        for entry in entries {
                            let button = show_entry(ui, entry);
                            if button.gained_focus() {
                                button.scroll_to_me(None);
                            }
                            if button.clicked() {
                                chosen = Some(entry.choice.clone());
                            }
                        }
                        chosen
                    });
                    shown.inner
                });
                greet(ui, &shown.response);
                shown.inner.flatten()
            }
            Line::Dimmed { label, reason } => {
                let button = ui.add_enabled(false, Button::selectable(false, label));
                button.widget_info(|| WidgetInfo::labeled(Role::Button, false, label));
                button.on_disabled_hover_text(reason);
                None
            }
        };
        chosen = chosen.or(of_line);
    }
    chosen
}

/// Shows the button of an entry.
fn show_entry(ui: &mut Ui, entry: &Entry) -> Response {
    let is_present = matches!(
        entry.choice,
        Choice::Side {
            is_present: true,
            ..
        }
    );
    let mut button = Button::selectable(is_present, &entry.label);
    if let Some(key) = &entry.key {
        button = button.shortcut_text(key);
    }
    let button = ui.add(button);
    button.widget_info(|| WidgetInfo::labeled(Role::Button, true, &entry.label));
    button
}

/// Shows a message. `has` tells whether the graph still has an item.
fn show_message(ui: &mut Ui, message: &Message, has: impl Fn(&ItemId) -> bool) -> Option<Reply> {
    ui.set_max_width(MESSAGE_WIDTH);
    ui.horizontal_top(|ui| {
        let dismiss = ui.small_button("\u{00d7}").on_hover_text(DISMISS);
        dismiss.widget_info(|| WidgetInfo::labeled(Role::Button, true, DISMISS));
        let text = RichText::new(&message.text).color(ui.visuals().error_fg_color);
        let reply = ui.vertical(|ui| {
            ui.add(Label::new(text).wrap());
            let item = message.item.as_ref()?;
            let name = match item {
                ItemId::Block(name) => format!("block {name}"),
                item => edit::named(item),
            };
            let text = format!("Show {name}");
            let show = ui.add_enabled(has(item), Button::new(text).small());
            let show = show.on_disabled_hover_text("No longer in graph");
            show.clicked().then(|| Reply::Show(item.clone()))
        });
        let dismissed = dismiss.clicked().then_some(Reply::Dismiss);
        reply.inner.or(dismissed)
    })
    .inner
}

/// State of the field after a frame.
enum Field {
    Open,
    Cancelled,
    Done,
}

/// Shows the field over the item, which has the place `rect` on the screen.
fn show_rename(ui: &Ui, canvas: &Response, rename: &mut Rename, rect: Rect) -> Field {
    let id: Id = canvas.id.with("rename");
    let is_note = matches!(rename.item, ItemId::Note(_));
    let area = Area::new(id)
        .order(Order::Foreground)
        .fixed_pos(pos2(rect.left(), rect.top()));
    let shown = area.show(ui.ctx(), |ui| {
        let width = rect.width().max(FIELD_WIDTH);
        let field = if is_note {
            TextEdit::multiline(&mut rename.text).desired_rows(2)
        } else {
            TextEdit::singleline(&mut rename.text)
        };
        let field = field.desired_width(width).margin(vec2(4.0, 3.0));
        let field = ui.add(field.id(id.with("field")));
        let name = match &rename.item {
            ItemId::Note(_) => "Text of note".to_owned(),
            item => format!("Name of {}", edit::named(item)),
        };
        ui.ctx()
            .accesskit_node_builder(field.id, |node| node.set_label(name));
        field
    });
    let field = shown.inner;
    if std::mem::take(&mut rename.is_new) {
        field.request_focus();
        return Field::Open;
    }
    if !field.lost_focus() {
        return Field::Open;
    }
    if ui.input(|input| input.key_pressed(Key::Escape)) {
        Field::Cancelled
    } else {
        Field::Done
    }
}

/// Shows the description of what is at `point` beside the pointer. Returns whether it has
/// `value`, the one of the hovered wire.
fn describe(
    response: Response,
    picture: &Picture,
    shortened: &[(ItemId, PortId)],
    hovered: Option<&Hit<ItemId, PortId, WireId>>,
    value: Option<&str>,
    point: Point,
    scale: f32,
) -> bool {
    // The sign is beside its block.
    let is_sign = |block: &&Block| {
        let sign = block.sign.as_ref();
        let sign = sign.map(|sign| paint::shown_sign(sign, scale, Vec2::default()));
        sign.is_some_and(|sign| sign.rect().contains(point))
    };
    if let Some(block) = picture.blocks.iter().rev().find(is_sign) {
        response.on_hover_text_at_pointer(&block.title);
        return false;
    }
    let faults = picture.blocks.iter().rev();
    let mut faults = faults.filter_map(|block| block.fault.as_ref());
    if let Some(fault) = faults.find(|f| f.rect(scale, Vec2::default()).contains(point)) {
        response.on_hover_text_at_pointer(&fault.text);
        return false;
    }
    let mut marks = picture.placed_marks();
    if let Some(mark) = marks.find(|mark| mark.rect().contains(point)) {
        response.on_hover_text_at_pointer(&mark.text);
        return false;
    }
    if let Some(Hit::Wire { wire, .. }) = hovered
        && let Some(quantity) = picture.quantity(wire)
    {
        let vector = picture.vector(wire);
        let vector = vector.map(|vector| format!(", {vector}"));
        let vector = vector.unwrap_or_default();
        let fault = picture.wire_fault(wire);
        let fault = fault.map(|fault| format!("{fault}\n")).unwrap_or_default();
        let label = picture.wire_label(wire);
        let label = label.map(|label| format!("label {label}\n"));
        let label = label.unwrap_or_default();
        let range = picture.range(wire);
        let range = range.map(|range| format!("\nvalues {range}"));
        let range = range.unwrap_or_default();
        let present = value.map(|value| format!("\nvalue {value}"));
        let present = present.unwrap_or_default();
        let text = format!("{fault}{label}quantity {quantity}{vector}{range}{present}");
        response.on_hover_text_at_pointer(text);
        return value.is_some();
    }
    // The port of a flag is a part of the flag for the user.
    let port = match hovered {
        Some(Hit::Port(port)) if port.block.label().is_none() => Some(port),
        _ => None,
    };
    if let Some(port) = port {
        let block = picture.block(&port.block);
        let is_shortened = { shortened.iter() }.any(|(b, p)| (b, p) == (&port.block, &port.port));
        if let Some(name) = block.and_then(|block| block.hidden_name(&port.port, is_shortened)) {
            response.on_hover_text_at_pointer(name);
        }
        return false;
    }
    // The dot is beside its block.
    let mut blocks = picture.blocks.iter().rev();
    if let Some(schedule) = blocks.find_map(|block| block.schedules.at(point)) {
        response.on_hover_text_at_pointer(format!("schedule {schedule}"));
        return false;
    }
    let id = match hovered {
        Some(Hit::Block(id)) => id,
        Some(Hit::Port(port)) => &port.block,
        _ => return false,
    };
    let Some(block) = picture.block(id) else {
        return false;
    };
    let fault = block.fault.as_ref().map(|fault| fault.text.as_str());
    let uses = match id {
        ItemId::Label(label) => uses(picture, label),
        _ => None,
    };
    let peripherals = picture.peripherals(id);
    let peripherals = peripherals.iter().map(String::as_str);
    let texts = [Some(block.title.as_str()), uses.as_deref()];
    let texts = texts.into_iter().flatten();
    let texts = texts.chain(peripherals).chain(fault);
    let texts: Vec<&str> = texts.filter(|text| !text.is_empty()).collect();
    if !texts.is_empty() {
        response.on_hover_text_at_pointer(texts.join("\n"));
    }
    false
}

/// Returns the numbers of the tags and of the readers of a label.
fn uses(picture: &Picture, label: &str) -> Option<String> {
    let tags = picture.graph()?.labels.get(label)?.tags.iter().count();
    let readers = picture.readers(label).into_iter();
    let readers = readers.map(|(_, readers)| readers.len()).sum();
    let counted = |count: usize, noun: &str| match count {
        1 => format!("1 {noun}"),
        count => format!("{count} {noun}s"),
    };
    let (tags, readers) = (counted(tags, "tap"), counted(readers, "reader"));
    Some(format!("{tags}, {readers}"))
}
