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

//! Window with the keys and the gestures.

use eframe::egui::{Align2, Context, Grid, Key, RichText, ScrollArea, Ui, Window};

use crate::command::Action;

const TITLE: &str = "Keyboard shortcuts";

/// Keys that the graph takes by itself, beside those of [`Action`].
const GRAPH: &[(&str, &str)] = &[
    ("Delete, Backspace", "Delete the selection"),
    ("R", "Rotate the selected blocks"),
    ("F", "Flip the selected blocks"),
    ("F2", "Rename a block, a port or a label, edit a note"),
    ("Escape", "Cancel a drag"),
    ("Space + drag, middle button", "Move the view"),
    ("Alt during a drag", "Move without the grid"),
];

const POINTER: &[(&str, &str)] = &[
    (
        "Shift + click",
        "Add an item to the selection, or take it away",
    ),
    ("Drag from an empty place", "Select the items in a frame"),
    ("Drag from a port", "Draw a wire"),
    (
        "Drag of an end of a wire",
        "Move the end to another port, or disconnect",
    ),
    ("Drag of a segment", "Draw the route of a wire"),
    ("Double click on an instance", "Open its graph"),
    ("Double click on a tag", "Go to the label"),
    ("Double click in the catalog", "Add a block"),
    ("Right click", "Open the context menu"),
    ("Scroll", "Move the view"),
];

/// Window that the user moves and closes, beside the work in the graph.
#[derive(Debug, Default)]
pub struct ShortcutWindow {
    is_open: bool,
    /// A text field had the focus in the last frame. egui takes the focus away at the key
    /// Escape before the window sees the key.
    was_typing: bool,
}

impl ShortcutWindow {
    pub fn open(&mut self) {
        self.is_open = true;
    }

    /// Shows the window. The key Escape closes it, unless a dialog or a text field has the
    /// key.
    pub fn show(&mut self, ctx: &Context, has_dialog: bool) {
        if !self.is_open {
            return;
        }
        let was_typing = std::mem::replace(&mut self.was_typing, ctx.text_edit_focused());
        let is_free = !has_dialog && !was_typing;
        if is_free && ctx.input(|input| input.key_pressed(Key::Escape)) {
            self.is_open = false;
            return;
        }
        Window::new(TITLE)
            .open(&mut self.is_open)
            .collapsible(false)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .default_size([500.0, 620.0])
            .show(ctx, |ui| {
                ScrollArea::vertical().show(ui, content);
            });
    }
}

fn content(ui: &mut Ui) {
    let (graph, window): (Vec<_>, Vec<_>) = { Action::ALL.into_iter() }
        .filter(|action| !action.shortcuts().is_empty())
        .partition(|action| action.is_of_graph());
    let of_actions = |ui: &Ui, actions: Vec<Action>| -> Vec<(String, String)> {
        let line = |action: Action| (keys(ui.ctx(), action), action.label().to_owned());
        actions.into_iter().map(line).collect()
    };
    let owned = |lines: &[(&str, &str)]| -> Vec<(String, String)> {
        let lines = lines.iter();
        lines
            .map(|(keys, effect)| ((*keys).to_owned(), (*effect).to_owned()))
            .collect()
    };
    group(ui, "Window", &of_actions(ui, window));
    let lines = [of_actions(ui, graph), owned(GRAPH)].concat();
    group(ui, "Graph under the pointer", &lines);
    let zoom = ui.ctx().format_modifiers(eframe::egui::Modifiers::COMMAND);
    let zoom = (format!("{zoom} + scroll"), "Zoom at the pointer".to_owned());
    group(ui, "Pointer", &[owned(POINTER), vec![zoom]].concat());
}

/// Returns every shortcut of an action.
fn keys(ctx: &Context, action: Action) -> String {
    let shortcuts = action.shortcuts();
    let shortcuts = shortcuts.iter().map(|own| ctx.format_shortcut(own));
    shortcuts.collect::<Vec<_>>().join(", ")
}

fn group(ui: &mut Ui, title: &str, lines: &[(String, String)]) {
    ui.add_space(6.0);
    ui.label(RichText::new(title).strong());
    let grid = Grid::new(title).num_columns(2).min_col_width(200.0);
    grid.show(ui, |ui| {
        for (keys, effect) in lines {
            ui.label(keys);
            ui.label(effect);
            ui.end_row();
        }
    });
}
