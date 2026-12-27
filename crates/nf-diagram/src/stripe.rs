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

//! Painting of the schedules of a block.

use egui_flowgraph::Transform;
use egui_flowgraph::egui::{Color32, Painter};
use nf_layout::{Background, StripePart};

/// Paints the stripe of a block, which
/// [`GraphDiagram::stripe`](nf_layout::GraphDiagram::stripe) places.
pub fn paint_stripe(painter: &Painter, transform: &Transform, parts: &[StripePart<'_>]) {
    for part in parts {
        let [red, green, blue] = part.style.colour(Background::Light);
        let colour = Color32::from_rgb(red, green, blue);
        for mark in part.style.pattern().marks(part.rect) {
            painter.rect_filled(transform.rect_to_screen(mark), 0.0, colour);
        }
    }
}
