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

//! State of the window.

use eframe::egui::{CentralPanel, Frame, Ui};
use egui_tiles::Tree;

use crate::dock::{self, Behavior, Pane};

/// Editor with its panes.
pub struct App {
    panes: Tree<Pane>,
}

impl Default for App {
    fn default() -> Self {
        Self {
            panes: dock::layout(),
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        CentralPanel::default()
            .frame(Frame::NONE)
            .show(ui, |ui| self.panes.ui(&mut Behavior, ui));
    }
}
