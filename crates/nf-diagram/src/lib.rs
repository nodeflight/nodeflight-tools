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

//! Diagrams of NodeFlight in a window.
//!
//! [`Canvas`] is the area of one graph, with its view. [`paint_stripe`] draws the
//! schedules of a block as the SVG drawings of `nf-layout` do.
//!
//! The ids of [`GraphDiagram`](nf_layout::GraphDiagram) borrow names from the
//! graph. The state of the widget keeps ids between frames, while an edit
//! replaces the graph, so the diagram of an editor needs ids of its own: owned
//! names, and the index of a note.

mod canvas;
mod stripe;

pub use canvas::Canvas;
pub use stripe::paint_stripe;
