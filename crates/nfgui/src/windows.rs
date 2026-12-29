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

//! Windows that stay open beside the work in the graph.

use eframe::egui::{Align2, Context, Id, Key, LayerId, Order, ScrollArea, Window};

use crate::catalog::CatalogView;
use crate::command::Request;
use crate::{settings, shortcuts};

/// Window that the user moves and closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideWindow {
    Shortcuts,
    Settings,
}

impl SideWindow {
    fn title(self) -> &'static str {
        match self {
            Self::Shortcuts => "Keyboard shortcuts",
            Self::Settings => "Settings",
        }
    }

    fn id(self) -> Id {
        Id::unique(self.title())
    }

    fn layer(self) -> LayerId {
        LayerId::new(Order::Middle, self.id())
    }
}

/// Open windows.
#[derive(Debug, Default)]
pub struct SideWindows {
    /// Each window once.
    open: Vec<SideWindow>,
    /// Window that comes to the front in the next frame.
    rising: Option<SideWindow>,
    /// A text field had the focus in the last frame. egui takes the focus away at the key
    /// Escape before the window sees the key.
    was_typing: bool,
}

impl SideWindows {
    /// Opens a window, or brings the open one to the front.
    pub fn open(&mut self, window: SideWindow) {
        if !self.open.contains(&window) {
            self.open.push(window);
        }
        self.rising = Some(window);
    }

    /// Shows the open windows. The key Escape closes the front one, unless a dialog or a text
    /// field has the key.
    pub fn show(
        &mut self,
        ctx: &Context,
        has_dialog: bool,
        view: CatalogView,
        requests: &mut Vec<Request>,
    ) {
        let was_typing = std::mem::replace(&mut self.was_typing, ctx.text_edit_focused());
        let is_free = !has_dialog && !was_typing;
        if is_free && ctx.input(|input| input.key_pressed(Key::Escape)) {
            let top = ctx.memory(|memory| memory.areas().top_layer_id(Order::Middle));
            let front = self.open.iter().position(|own| Some(own.layer()) == top);
            // egui also counts a window on top that is closed.
            if let Some(index) = front.or(self.open.len().checked_sub(1)) {
                self.open.remove(index);
            }
        }
        if let Some(window) = self.rising.take().filter(|own| self.open.contains(own)) {
            ctx.move_to_top(window.layer());
        }
        self.open.retain(|window| {
            let mut is_open = true;
            let frame = Window::new(window.title())
                .id(window.id())
                .open(&mut is_open)
                .collapsible(false)
                .pivot(Align2::CENTER_CENTER)
                .default_pos(ctx.content_rect().center());
            match window {
                SideWindow::Shortcuts => {
                    frame.default_size([500.0, 620.0]).show(ctx, |ui| {
                        ScrollArea::vertical().show(ui, shortcuts::content);
                    });
                }
                SideWindow::Settings => {
                    frame.resizable(false).show(ctx, |ui| {
                        settings::content(ui, view, requests);
                    });
                }
            }
            is_open
        });
    }
}
