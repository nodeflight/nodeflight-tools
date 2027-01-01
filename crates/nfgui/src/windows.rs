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

use std::path::Path;

use eframe::egui::{Align2, Context, Id, Key, LayerId, Order, Rect, ScrollArea, Ui, Window, vec2};

use crate::catalog::CatalogView;
use crate::command::Request;
use crate::focus::{self, Focus, Part};
use crate::{device, settings, shortcuts};

/// Window that the user moves and closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideWindow {
    Shortcuts,
    Settings,
    /// File of the device.
    File,
    /// Update of the firmware of a board.
    Firmware,
}

impl SideWindow {
    pub fn title(self) -> &'static str {
        match self {
            Self::Shortcuts => "Keyboard shortcuts",
            Self::Settings => "Settings",
            Self::File => "File of the device",
            Self::Firmware => "Update firmware",
        }
    }

    /// Returns whether the window shows a device, which AI clients do not see.
    fn is_private(self) -> bool {
        match self {
            Self::Shortcuts | Self::Settings => false,
            Self::File | Self::Firmware => true,
        }
    }

    /// Returns what follows when the user closes the window.
    fn end(self) -> Option<device::Act> {
        match self {
            Self::Shortcuts | Self::Settings => None,
            Self::File => Some(device::Act::CloseFile),
            Self::Firmware => Some(device::Act::Update(device::UpdateAct::Close)),
        }
    }

    fn id(self) -> Id {
        Id::unique(self.title())
    }

    fn layer(self) -> LayerId {
        LayerId::new(Order::Middle, self.id())
    }
}

/// Open window.
#[derive(Debug)]
struct Open {
    window: SideWindow,
    /// Widget that the window has taken the focus from.
    before: Option<Id>,
}

/// What the windows show.
pub struct Shown<'a> {
    pub catalog: CatalogView,
    pub device: &'a mut device::Device,
    /// Native firmware for simulations.
    pub firmware: Option<&'a Path>,
    /// Output directory of the firmware.
    pub firmware_builds: Option<&'a Path>,
    /// Gets the places that AI clients do not see.
    pub private: &'a mut Vec<Rect>,
}

/// Open windows.
#[derive(Debug, Default)]
pub struct SideWindows {
    /// Each window once.
    open: Vec<Open>,
    /// A text field had the focus in the last frame. egui takes the focus away at the key
    /// Escape before the window sees the key.
    was_typing: bool,
}

impl SideWindows {
    /// Opens a window. The focus brings one to the front.
    pub fn open(&mut self, window: SideWindow, focus: &mut Focus) {
        if !self.open.iter().any(|own| own.window == window) {
            let before = None;
            self.open.push(Open { window, before });
        }
        focus.go(Part::Window(window));
    }

    pub fn is_open(&self, window: SideWindow) -> bool {
        self.open.iter().any(|own| own.window == window)
    }

    /// Closes a window for a button in it.
    pub fn close(&mut self, ctx: &Context, window: SideWindow) {
        if let Some(index) = self.open.iter().position(|own| own.window == window) {
            let Open { before, .. } = self.open.remove(index);
            focus::leave(ctx, window.layer(), before);
        }
    }

    /// Shows the open windows. The key Escape closes the front one, unless a dialog, a menu, a
    /// text field or a drag has the key, which `is_covered` tells of the first two.
    pub fn show(
        &mut self,
        ctx: &Context,
        is_covered: bool,
        mut shown: Shown<'_>,
        focus: &mut Focus,
        requests: &mut Vec<Request>,
    ) {
        let was_typing = std::mem::replace(&mut self.was_typing, ctx.text_edit_focused());
        let is_free = !is_covered && !was_typing;
        let is_free = is_free && !ctx.input(|input| input.pointer.any_down());
        let mut closing = None;
        if is_free && ctx.input(|input| input.key_pressed(Key::Escape)) {
            let top = ctx.memory(|memory| memory.areas().top_layer_id(Order::Middle));
            let layers = self.open.iter().map(|own| own.window);
            let front = { layers }.find(|own| Some(own.layer()) == top);
            // egui also counts a window on top that is closed.
            closing = front.or(self.open.last().map(|own| own.window));
        }
        self.open.retain_mut(|Open { window, before }| {
            let part = Part::Window(*window);
            let layer = window.layer();
            let mut is_open = closing != Some(*window);
            if is_open {
                if focus.is_due(part) {
                    ctx.move_to_top(layer);
                }
                let has_focus = show(
                    ctx,
                    *window,
                    before,
                    &mut is_open,
                    &mut shown,
                    focus,
                    requests,
                );
                let place = ctx.memory(|memory| memory.area_rect(window.id()));
                if window.is_private() {
                    shown.private.extend(place);
                }
                focus.end_part(ctx, part);
                if has_focus && let Some(rect) = place {
                    focus::frame(&ctx.layer_painter(layer), rect);
                }
            }
            if !is_open {
                requests.extend(window.end().map(Request::Device));
                focus::leave(ctx, layer, *before);
            }
            is_open
        });
    }
}

/// Shows a window. `before` takes the widget with the focus when the window gets it. Returns
/// whether the window has the focus as a whole.
fn show(
    ctx: &Context,
    window: SideWindow,
    before: &mut Option<Id>,
    is_open: &mut bool,
    shown: &mut Shown<'_>,
    focus: &mut Focus,
    requests: &mut Vec<Request>,
) -> bool {
    let part = Part::Window(window);
    let mut place = |ui: &Ui| {
        let is_new = focus.is_due(part) && !ui.is_sizing_pass();
        if is_new && !focus::is_in(ctx, window.layer()) {
            *before = focus::focused(ctx);
        }
        focus.place(ui, part, ui.max_rect())
    };
    let frame = Window::new(window.title())
        .id(window.id())
        .open(is_open)
        .collapsible(false)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center());
    let shown = match window {
        SideWindow::Shortcuts => frame.default_size([500.0, 620.0]).show(ctx, |ui| {
            let has_focus = place(ui);
            ScrollArea::vertical().show(ui, |ui| {
                if has_focus {
                    turn_pages(ui);
                }
                shortcuts::content(ui);
            });
            has_focus
        }),
        SideWindow::Settings => frame.resizable(false).show(ctx, |ui| {
            let has_focus = place(ui);
            let paths = settings::Paths {
                firmware: shown.firmware,
                firmware_builds: shown.firmware_builds,
            };
            let places = settings::content(ui, shown.catalog, paths, requests);
            shown.private.extend(places);
            has_focus
        }),
        SideWindow::File => frame.default_size([640.0, 480.0]).show(ctx, |ui| {
            let has_focus = place(ui);
            device::show_file(ui, shown.device.file(), requests);
            has_focus
        }),
        SideWindow::Firmware => {
            // The height follows the content. With the pivot in the center, each change would
            // move the fields under the pointer.
            let size = vec2(460.0, 520.0);
            let frame = frame.pivot(Align2::LEFT_TOP).default_size(size);
            let frame = frame.default_pos(ctx.content_rect().center() - size / 2.0);
            frame.show(ctx, |ui| {
                let has_focus = place(ui);
                let act = shown.device.updates_mut().show(ui);
                requests.extend(act.map(device::Act::Update).map(Request::Device));
                has_focus
            })
        }
    };
    shown.and_then(|shown| shown.inner) == Some(true)
}

/// Scrolls a text without widgets that could take the focus.
fn turn_pages(ui: &Ui) {
    let page = ui.clip_rect().height() * 0.9;
    let count = |key| ui.input(|input| input.num_presses(key)) as f32;
    let distance = page * (count(Key::PageUp) - count(Key::PageDown));
    if distance != 0.0 {
        ui.scroll_with_delta(vec2(0.0, distance));
    }
}
