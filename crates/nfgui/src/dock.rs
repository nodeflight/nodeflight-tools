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

//! Arrangement of the panes.

use std::sync::Arc;

use eframe::egui::{Id, Ui, WidgetText};
use egui_tiles::{SimplificationOptions, TileId, Tiles, Tree, UiResponse};
use nf_diagram::{Canvas, Mode};

/// Content of a tab.
#[derive(Debug)]
pub enum Pane {
    Graph(Canvas),
}

/// Returns the panes of a new window.
pub fn layout() -> Tree<Pane> {
    let mut tiles = Tiles::default();
    let graph = tiles.insert_pane(Pane::Graph(Canvas::default()));
    let root = tiles.insert_tab_tile(vec![graph]);
    Tree::new(Id::unique("panes"), root, tiles)
}

/// Drawing of the panes and their tabs.
pub struct Behavior;

impl egui_tiles::Behavior<Pane> for Behavior {
    fn pane_ui(&mut self, ui: &mut Ui, _tile: TileId, pane: &mut Pane) -> UiResponse {
        match pane {
            Pane::Graph(canvas) => {
                canvas.show(ui, "", &Arc::default(), Mode::ReadOnly);
            }
        }
        UiResponse::None
    }

    fn tab_title_for_pane(&mut self, pane: &Pane) -> WidgetText {
        match pane {
            Pane::Graph(_) => "Graph".into(),
        }
    }

    fn simplification_options(&self) -> SimplificationOptions {
        SimplificationOptions {
            // The tab is the title and the drag handle of its pane.
            all_panes_must_have_tabs: true,
            ..Default::default()
        }
    }
}
