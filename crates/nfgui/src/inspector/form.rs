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

//! Widgets of the inspector.

use std::sync::Arc;

use eframe::egui::{
    Align, Align2, Button, Event, Id, Key as Press, Label, Layout, Rect, Response, RichText, Role,
    Sense, Stroke, StrokeKind, TextEdit, TextStyle, TextWrapMode, Ui, WidgetInfo, WidgetText,
    accesskit, vec2,
};
use nf_core::compile::Computed;
use nf_diagram::Picture;

use super::device::{DeviceValue, Side};
use super::dropdown::{self, Lines};
use super::entry::{Outcome, Target};
use super::shown::{self, Mark};
use super::{Area, Change, End, Field, Focus, Goal, Held, Inspector, Key, Owner, Sight, Sought};
use crate::bars::keyed;
use crate::device::Write;
use crate::reason::Reason;

/// Width of the names beside the fields.
const CAPTION: f32 = 92.0;

/// Panel while it is drawn.
pub(super) struct Form<'a> {
    pub(super) inspector: &'a mut Inspector,
    pub(super) picture: &'a Arc<Picture>,
    pub(super) area: Area,
    pub(super) is_editable: bool,
    pub(super) computed: Option<&'a Computed>,
    /// Instances of the graph with values to show. The top graph is the empty name.
    pub(super) scopes: Vec<String>,
    /// Number of further instances.
    pub(super) omitted: usize,
    /// Side of the device; `None` without one that has the configuration of the project.
    pub(super) device: Option<Side<'a>>,
}

/// List of a value in a frame.
pub(super) struct Choice<T> {
    /// Place of the open list.
    pub(super) list: Option<Rect>,
    /// Chosen value, with the picture in which the list was opened.
    pub(super) chosen: Option<(Arc<Picture>, T)>,
}

/// Words beside and under a field.
#[derive(Default)]
pub(super) struct Hints<'a> {
    pub(super) caption: &'a str,
    /// Unit behind the field.
    pub(super) unit: &'a str,
    /// Description under the pointer.
    pub(super) doc: &'a str,
    /// Type, range and default.
    pub(super) details: String,
    /// The compiler needs a value, and there is none.
    pub(super) is_missing: bool,
    /// The value differs from the one beside it.
    pub(super) is_other: bool,
    /// Box beside the caption, for a value that a block can show.
    pub(super) mark: Option<Mark>,
}

/// Line of a list.
pub(super) struct Entry<T> {
    pub(super) text: String,
    /// Shown behind the text.
    pub(super) note: String,
    /// `None` for one that is not available, for the reason in the note.
    pub(super) value: Option<T>,
}

/// Form of a text field.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Shape {
    Line,
    /// `Enter` starts a line.
    Paragraph,
}

impl Form<'_> {
    /// Returns whether the picture shows the top graph.
    pub(super) fn is_top_graph(&self) -> bool {
        self.picture.path() == self.picture.project().project().top().path()
    }

    fn key(&self, name: &str) -> Key {
        Key {
            area: self.area.clone(),
            name: name.to_owned(),
        }
    }

    /// Shows a field for a text with its caption. `name` is the accessible name.
    pub(super) fn text(
        &mut self,
        ui: &mut Ui,
        name: &str,
        target: Target,
        shape: Shape,
        hints: Hints<'_>,
    ) {
        self.text_alone(ui, name, target, shape, hints);
        self.refusal(ui, name);
    }

    /// Shows a field as [`text`](Self::text) does, without the reason of a refusal.
    pub(super) fn text_alone(
        &mut self,
        ui: &mut Ui,
        name: &str,
        target: Target,
        shape: Shape,
        hints: Hints<'_>,
    ) {
        let goal = Goal::Project(target);
        self.text_if(ui, name, goal, shape, hints, self.is_editable);
    }

    /// Shows a field for a value of the device. A change of it does not need a project that can
    /// be changed.
    pub(super) fn device_text(
        &mut self,
        ui: &mut Ui,
        name: &str,
        value: DeviceValue,
        hints: Hints<'_>,
        is_editable: bool,
    ) {
        let goal = Goal::Device(Box::new(value));
        self.text_if(ui, name, goal, Shape::Line, hints, is_editable);
    }

    fn text_if(
        &mut self,
        ui: &mut Ui,
        name: &str,
        goal: Goal,
        shape: Shape,
        hints: Hints<'_>,
        is_editable: bool,
    ) {
        let key = self.key(name);
        let mark = row(ui, &hints, is_editable, |ui| {
            let present = goal.present(self.picture);
            if is_editable {
                self.field(ui, &key, goal, present, shape)
            } else {
                fixed(ui, name, &present)
            }
        });
        self.marked(ui, &hints, mark);
    }

    fn field(
        &mut self,
        ui: &mut Ui,
        key: &Key,
        goal: Goal,
        present: String,
        shape: Shape,
    ) -> Response {
        let id = ui.scope_id().with(key);
        if self.inspector.follow(key, &goal) {
            // The next keys would change the value of the new run.
            ui.memory_mut(|memory| memory.surrender_focus(id));
        }
        let mut text = match &mut self.inspector.field {
            Field::Typing {
                key: own,
                text,
                is_drawn,
                ..
            } if own == key => {
                *is_drawn = true;
                text.clone()
            }
            Field::Refused { refusal, .. } if refusal.key == *key => {
                refusal.text().map_or(present, str::to_owned)
            }
            _ => present,
        };
        let widget = match shape {
            Shape::Line => TextEdit::singleline(&mut text),
            Shape::Paragraph => TextEdit::multiline(&mut text).desired_rows(2),
        };
        let widget = widget.id(id).desired_width(ui.available_width());
        let response = ui.add(widget);
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_label(key.name.as_str()));

        let is_entered = response.lost_focus() && ui.input(|input| input.key_pressed(Press::Enter));
        let is_repeated = ui.input(|input| {
            let is_repeat = |event: &Event| {
                matches!(
                    event,
                    Event::Key {
                        key: Press::Enter,
                        repeat: true,
                        ..
                    }
                )
            };
            input.events.iter().any(is_repeat)
        });
        // The user goes on with a refused text, for the state that is shown now. One for the
        // device needs a change or `Enter`: a click into the field and out again sends nothing.
        let is_resumed = match &mut self.inspector.field {
            Field::Refused { refusal, focus, .. }
                if refusal.key == *key && refusal.text.is_some() =>
            {
                let has_returned = *focus == Focus::Left
                    && response.gained_focus()
                    && matches!(goal, Goal::Project(_));
                if is_entered && is_repeated {
                    // The user holds the key, and has not seen the reason.
                    *focus = Focus::Due(response.id);
                } else if response.lost_focus() {
                    *focus = Focus::Left;
                }
                has_returned || is_entered && !is_repeated
            }
            _ => false,
        };
        if response.changed() || is_resumed {
            self.typed(key, goal.clone(), text);
        }
        let is_typing =
            matches!(&self.inspector.field, Field::Typing { key: own, .. } if own == key);
        if response.lost_focus() && ui.input(|input| input.key_pressed(Press::Escape)) {
            let is_refused = matches!(&self.inspector.field, Field::Refused { refusal, .. } if refusal.key == *key);
            if is_typing || is_refused {
                self.inspector.field = Field::None;
            }
        } else if is_typing {
            // egui ends the entry with the release of the button. The press can begin
            // the next action already, which has to find the text in the project.
            let is_pressed_elsewhere = ui.input(|input| {
                let position = input.pointer.interact_pos();
                input.pointer.any_pressed() && !position.is_some_and(|p| response.rect.contains(p))
            });
            if response.lost_focus() || is_pressed_elsewhere {
                let end = if is_entered {
                    End::Enter(response.id)
                } else {
                    End::Elsewhere
                };
                self.inspector.commit(end, Some(&goal));
            }
        }
        response
    }

    /// Keeps a text that differs from the project. The first change fixes the picture
    /// that it belongs to.
    fn typed(&mut self, key: &Key, goal: Goal, new: String) {
        match &mut self.inspector.field {
            Field::Typing { key: own, text, .. } if own == key => *text = new,
            _ => {
                // The entry in another field ends with the press or the key that leads
                // here, so there is none to lose.
                self.inspector.commit(End::Elsewhere, None);
                self.inspector.answer(key);
                self.inspector.set_field(Field::Typing {
                    key: key.clone(),
                    goal,
                    picture: self.picture.clone(),
                    text: new,
                    is_drawn: true,
                });
            }
        }
    }

    /// Shows a list of values, which `options` gives with their texts when the list
    /// is open. `edit` makes the edit for the chosen one, in the picture that the list
    /// was opened in.
    pub(super) fn choice<T>(
        &mut self,
        ui: &mut Ui,
        name: &str,
        present: &str,
        hints: Hints<'_>,
        options: impl FnOnce(&Picture) -> Vec<(String, T)>,
        edit: impl FnOnce(&Picture, T) -> Outcome,
    ) {
        self.choice_alone(ui, name, present, hints, options, edit);
        self.refusal(ui, name);
    }

    /// Shows a list as [`choice`](Self::choice) does, without the reason of a refusal.
    pub(super) fn choice_alone<T>(
        &mut self,
        ui: &mut Ui,
        name: &str,
        present: &str,
        hints: Hints<'_>,
        options: impl FnOnce(&Picture) -> Vec<(String, T)>,
        edit: impl FnOnce(&Picture, T) -> Outcome,
    ) {
        let entries = |picture: &Picture| {
            let entry = |(text, value)| Entry {
                text,
                note: String::new(),
                value: Some(value),
            };
            options(picture).into_iter().map(entry).collect()
        };
        self.list_alone(ui, name, present, hints, entries, edit);
    }

    /// Shows a list as [`choice`](Self::choice) does, whose entries can be unavailable. A
    /// long one has a field that filters it.
    pub(super) fn list<T>(
        &mut self,
        ui: &mut Ui,
        name: &str,
        present: &str,
        hints: Hints<'_>,
        options: impl FnOnce(&Picture) -> Vec<Entry<T>>,
        edit: impl FnOnce(&Picture, T) -> Outcome,
    ) {
        self.list_alone(ui, name, present, hints, options, edit);
        self.refusal(ui, name);
    }

    fn list_alone<T>(
        &mut self,
        ui: &mut Ui,
        name: &str,
        present: &str,
        hints: Hints<'_>,
        options: impl FnOnce(&Picture) -> Vec<Entry<T>>,
        edit: impl FnOnce(&Picture, T) -> Outcome,
    ) {
        let choice = self.list_if(ui, name, present, hints, options, self.is_editable);
        if let Some((picture, value)) = choice.chosen {
            self.send(self.key(name), edit(&picture, value));
        }
    }

    /// Shows a list for a value of the device, as [`device_text`](Self::device_text) shows a
    /// field.
    pub(super) fn device_choice<T>(
        &mut self,
        ui: &mut Ui,
        name: &str,
        present: &str,
        hints: Hints<'_>,
        options: Vec<(String, T)>,
        is_editable: bool,
    ) -> Choice<T> {
        let entry = |(text, value)| Entry {
            text,
            note: String::new(),
            value: Some(value),
        };
        let entries = |_: &Picture| options.into_iter().map(entry).collect();
        self.list_if(ui, name, present, hints, entries, is_editable)
    }

    fn list_if<T>(
        &mut self,
        ui: &mut Ui,
        name: &str,
        present: &str,
        hints: Hints<'_>,
        options: impl FnOnce(&Picture) -> Vec<Entry<T>>,
        is_editable: bool,
    ) -> Choice<T> {
        let key = self.key(name);
        let filter = ui.scope_id().with((&key, "filter"));
        let mut choice = Choice {
            list: None,
            chosen: None,
        };
        let mark = row(ui, &hints, is_editable, |ui| {
            if !is_editable {
                return fixed(ui, name, present);
            }
            // The filter has a text, empty at first, while its list is open.
            let is_filtered = ui.data(|data| data.get_temp::<String>(filter).is_some());
            let lines = if is_filtered {
                Lines::Filtered
            } else {
                Lines::Fixed
            };
            let shown = dropdown::show(ui, &key, present, lines, |ui| {
                let picture = self.hold(&key);
                let entries = filtered(ui, filter, name, options(&picture));
                let mut chosen = None;
                for entry in entries {
                    let is_present = entry.text == present;
                    if line(ui, &entry, is_present).clicked() {
                        ui.close();
                        chosen = entry.value.filter(|_| !is_present);
                    }
                }
                chosen.map(|value| (picture, value))
            });
            ui.ctx().accesskit_node_builder(shown.response.id, |node| {
                node.set_label(name);
            });
            match shown.list {
                Some((chosen, place)) => {
                    if chosen.is_some() {
                        self.release(&key);
                    }
                    choice = Choice {
                        list: Some(place),
                        chosen,
                    };
                }
                None => {
                    ui.data_mut(|data| data.remove::<String>(filter));
                    self.release(&key);
                }
            }
            shown.response
        });
        self.marked(ui, &hints, mark);
        choice
    }

    /// Shows a button. `edit` makes the edit in the picture that the button was
    /// pressed in. [`refusal`](Self::refusal) shows a refusal.
    pub(super) fn button(
        &mut self,
        ui: &mut Ui,
        text: &str,
        name: &str,
        is_possible: bool,
        edit: impl FnOnce(&Picture) -> Outcome,
    ) -> Response {
        let key = self.key(name);
        let is_enabled = self.is_editable && is_possible;
        let button = Button::new(text).frame_when_inactive(text == name);
        let response = keyed(ui, &key, |ui| ui.add_enabled(is_enabled, button));
        let response = response.on_hover_text(name);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, is_enabled, name));
        self.press(key, &response, edit);
        response
    }

    /// Shows a box with the name of its value in a line of its own.
    pub(super) fn mark_line(&mut self, ui: &mut Ui, mark: &Mark) {
        let response = mark.show(ui, None, self.is_editable);
        self.press_mark(ui, mark, &response);
    }

    /// Takes a click on the box of a row.
    fn marked(&mut self, ui: &mut Ui, hints: &Hints<'_>, response: Option<Response>) {
        if let (Some(mark), Some(response)) = (&hints.mark, response) {
            self.press_mark(ui, mark, &response);
        }
    }

    fn press_mark(&mut self, ui: &mut Ui, mark: &Mark, response: &Response) {
        let label = mark.label();
        let key = self.key(&label);
        self.press(key, response, |picture| mark.toggled(picture));
        self.refusal(ui, &label);
    }

    /// Makes the edit of a button when it is clicked.
    fn press(&mut self, key: Key, response: &Response, edit: impl FnOnce(&Picture) -> Outcome) {
        if response.clicked() {
            // A key has no press before the click.
            let picture = self.hold(&key);
            self.release(&key);
            let outcome = edit(&picture);
            self.send(key, outcome);
        } else if response.is_pointer_button_down_on() {
            self.hold(&key);
        } else {
            self.release(&key);
        }
    }

    fn send(&mut self, key: Key, outcome: Outcome) {
        let label = match &outcome {
            Ok(Some(edit)) => edit.label.clone(),
            Ok(None) | Err(_) => key.name.clone(),
        };
        let change = outcome.map(|edit| edit.map(|edit| Change::Edit(Box::new(edit))));
        self.inspector
            .send(key, Owner::Project, label, None, End::Elsewhere, change);
    }

    /// Sends a change of the device from the widget with an accessible name.
    pub(super) fn send_write(&mut self, name: &str, label: String, write: Option<Write>) {
        let key = self.key(name);
        let change = Ok(write.map(Change::Device));
        self.inspector
            .send(key, Owner::Device, label, None, End::Elsewhere, change);
    }

    /// Returns the picture in which the use of a widget began, which is the present
    /// one at first.
    fn hold(&mut self, key: &Key) -> Arc<Picture> {
        match &self.inspector.held {
            Some(held) if held.key == *key => held.picture.clone(),
            _ => {
                self.inspector.held = Some(Held {
                    key: key.clone(),
                    picture: self.picture.clone(),
                });
                self.picture.clone()
            }
        }
    }

    fn release(&mut self, key: &Key) {
        if self
            .inspector
            .held
            .as_ref()
            .is_some_and(|held| held.key == *key)
        {
            self.inspector.held = None;
        }
    }

    /// Shows why the change of a button was refused.
    pub(super) fn refusal(&mut self, ui: &mut Ui, name: &str) {
        let Some((reason, _)) = self.reason(name) else {
            return;
        };
        if let Some(site) = reason.show(ui) {
            self.inspector.wanted = Some(site);
            // The user has read the reason, so no message repeats it.
            self.inspector.field = Field::None;
        }
    }

    /// Returns the reason why the change of a widget was refused, for a text in this
    /// frame, and whether it is the first one.
    pub(super) fn reason(&mut self, name: &str) -> Option<(&Reason, bool)> {
        let key = self.key(name);
        match &mut self.inspector.field {
            Field::Refused { refusal, sight, .. } if refusal.key == key => {
                let is_first = std::mem::replace(sight, Sight::Now) == Sight::Unseen;
                Some((&refusal.reason, is_first))
            }
            _ => None,
        }
    }

    /// Scrolls to the place of the next widget when the window seeks it.
    pub(super) fn reveal(&mut self, ui: &Ui, place: &Sought) {
        if self.inspector.sought.as_ref() == Some(place) {
            self.inspector.sought = None;
            ui.scroll_to_cursor(Some(Align::TOP));
        }
    }
}

/// Shows a filter above a long list, and returns the entries that match it.
fn filtered<T>(ui: &mut Ui, id: Id, name: &str, entries: Vec<Entry<T>>) -> Vec<Entry<T>> {
    /// Entries that are on the window at once.
    const SHORT: usize = 10;
    if entries.len() <= SHORT {
        return entries;
    }
    let stored = ui.data(|data| data.get_temp::<String>(id));
    let is_new = stored.is_none();
    let mut text = stored.unwrap_or_default();
    let field = TextEdit::singleline(&mut text).hint_text("Filter");
    let response = ui.add(field.desired_width(f32::INFINITY));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(format!("Filter of {name}"));
    });
    if is_new {
        response.request_focus();
    }
    let words = text.to_lowercase();
    ui.data_mut(|data| data.insert_temp(id, text));
    let is_match = |entry: &Entry<T>| {
        let line = format!("{} {}", entry.text, entry.note).to_lowercase();
        words.split_whitespace().all(|word| line.contains(word))
    };
    let entries: Vec<_> = entries.into_iter().filter(is_match).collect();
    if entries.is_empty() {
        ui.weak("No match");
    }
    entries
}

/// Shows a line of a list, dimmed when it is not available.
fn line<T>(ui: &mut Ui, entry: &Entry<T>, is_present: bool) -> Response {
    let is_available = entry.value.is_some();
    let mut button = Button::selectable(is_present, &entry.text).wrap_mode(TextWrapMode::Extend);
    if !entry.note.is_empty() {
        let note = RichText::new(&entry.note).small();
        // An unavailable line is dimmed as a whole already, and its reason has to be read. The
        // secondary colour is hard to read on the fill of the present line.
        let is_weak = is_available && !is_present;
        button = button.right_text(if is_weak { note.weak() } else { note });
    }
    let response = ui.add_enabled(is_available, button);
    response
        .widget_info(|| WidgetInfo::selected(Role::Button, is_available, is_present, &entry.text));
    if !entry.note.is_empty() {
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_description(entry.note.as_str());
        });
    }
    response
}

/// Shows a caption with a control, and the details under them. A caption that is too long for
/// its place has a line of its own above the control.
/// Returns the box of the caption, if there is one.
fn row(
    ui: &mut Ui,
    hints: &Hints<'_>,
    is_editable: bool,
    control: impl FnOnce(&mut Ui) -> Response,
) -> Option<Response> {
    let mut mark = None;
    // The box takes its space from the caption, so that all fields have one place.
    let taken = hints.mark.as_ref().map_or(0.0, |_| shown::BOX);
    let caption = |ui: &mut Ui, text: &str, width: Option<f32>, limit: f32| {
        let text = RichText::new(text).color(ui.visuals().weak_text_color());
        let caption = unnamed(ui, text, width, limit);
        // The panel can be narrower than a name.
        let text = format!("{}\n{}", hints.caption, hints.doc);
        caption.on_hover_text(text.trim_end())
    };
    let beside = if text_width(ui, hints.caption) > CAPTION - taken {
        let limit = ui.available_width();
        caption(ui, hints.caption, None, limit);
        ""
    } else {
        hints.caption
    };
    ui.horizontal_top(|ui| {
        if !hints.caption.is_empty() {
            let area = caption(ui, beside, Some(CAPTION), CAPTION - taken).rect;
            if let Some(own) = &hints.mark {
                let rect = area.with_min_x(area.max.x - shown::BOX + shown::BOX_GAP);
                mark = Some(own.show(ui, Some(rect), is_editable));
            }
        }
        let layout = Layout::right_to_left(Align::Min);
        ui.with_layout(layout, |ui| {
            if !hints.unit.is_empty() {
                unnamed(ui, RichText::new(hints.unit), None, f32::INFINITY);
            }
            let response = control(ui);
            if hints.is_missing || hints.is_other {
                let stroke = Stroke::new(1.5, ui.visuals().warn_fg_color);
                let rect = response.rect.expand(1.0);
                ui.painter()
                    .rect_stroke(rect, 2.0, stroke, StrokeKind::Outside);
            }
            if !hints.doc.is_empty() {
                response.on_hover_text(hints.doc);
            }
        });
    });
    if hints.is_missing {
        let text = format!("Missing: {}", hints.details);
        note(ui, RichText::new(text).color(ui.visuals().warn_fg_color));
    } else if !hints.details.is_empty() {
        note(ui, RichText::new(&hints.details).weak());
    }
    mark
}

fn note(ui: &mut Ui, text: RichText) {
    ui.add(Label::new(text.small()).wrap());
}

/// Returns the width of a text in one line.
fn text_width(ui: &Ui, text: &str) -> f32 {
    let text = WidgetText::from(text);
    let galley = text.into_galley(
        ui,
        Some(TextWrapMode::Extend),
        f32::INFINITY,
        TextStyle::Body,
    );
    galley.size().x
}

/// Paints a text beside a widget. A label would repeat the accessible name of the
/// widget, and could be taken for an item of the graph with the same name.
/// `width` is the one of the area, that of the text by default, and `limit` the one from
/// which on the text is cut.
fn unnamed(ui: &mut Ui, text: RichText, width: Option<f32>, limit: f32) -> Response {
    let text = WidgetText::from(text);
    let galley = text.into_galley(ui, Some(TextWrapMode::Truncate), limit, TextStyle::Body);
    let size = vec2(
        width.unwrap_or(galley.size().x),
        ui.spacing().interact_size.y.max(galley.size().y),
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let place = Align2::LEFT_CENTER.align_size_within_rect(galley.size(), rect);
    let color = ui.visuals().text_color();
    ui.painter().galley(place.min, galley, color);
    response
}

/// Shows a value that the user cannot change.
pub(super) fn fixed(ui: &mut Ui, name: &str, value: &str) -> Response {
    let text = if value.is_empty() { "-" } else { value };
    // The height is that of the text, not that of the panel.
    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
    let layout = Layout::top_down(Align::Min);
    let response = ui
        .allocate_ui_with_layout(size, layout, |ui| {
            ui.add_space(2.0);
            ui.add(Label::new(text).selectable(true).wrap())
        })
        .inner;
    ui.ctx().accesskit_node_builder(response.id, |node| {
        // The value is no name, which an item of the graph can have as well.
        node.set_role(accesskit::Role::TextInput);
        node.set_read_only();
        node.set_label(name);
        node.set_value(value);
    });
    response
}

/// Shows a value of the compiler or of another file with its caption.
pub(super) fn fact(ui: &mut Ui, caption: &str, name: &str, value: &str) {
    let hints = Hints {
        caption,
        ..Hints::default()
    };
    row(ui, &hints, false, |ui| fixed(ui, name, value));
}

/// Shows the title of a part of the panel.
pub(super) fn section(ui: &mut Ui, title: &str) {
    ui.add_space(6.0);
    ui.separator();
    ui.weak(title);
}

/// Shows a description that belongs to another file.
pub(super) fn description(ui: &mut Ui, doc: &str) {
    if !doc.is_empty() {
        ui.add(Label::new(RichText::new(doc).weak()).wrap());
    }
}
