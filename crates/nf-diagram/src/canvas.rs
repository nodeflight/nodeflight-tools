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

use std::convert::Infallible;

use egui_flowgraph::egui::Ui;
use egui_flowgraph::geom::{BlockOf, Diagram, PortRefOf, WireOf};
use egui_flowgraph::{Flowgraph, FlowgraphState};

/// Area with an empty diagram that the user can pan and zoom.
#[derive(Debug, Default)]
pub struct Canvas {
    state: FlowgraphState<Infallible, Infallible, Infallible>,
}

impl Canvas {
    /// Shows the area in the available space.
    pub fn show(&mut self, ui: &mut Ui) {
        // An empty diagram gives no event that changes it.
        Flowgraph::new(&Empty, &mut self.state).show(ui);
    }
}

/// Diagram without items.
struct Empty;

impl Diagram for Empty {
    type BlockId = Infallible;
    type PortId = Infallible;
    type WireId = Infallible;
    type PortType = ();

    fn blocks(&self) -> impl Iterator<Item = BlockOf<'_, Self>> {
        std::iter::empty()
    }

    fn wires(&self) -> impl Iterator<Item = WireOf<'_, Self>> {
        std::iter::empty()
    }

    fn can_connect(
        &self,
        _source: PortRefOf<'_, Self>,
        _target: PortRefOf<'_, Self>,
        _replaced: Option<&Self::WireId>,
    ) -> bool {
        false
    }
}
