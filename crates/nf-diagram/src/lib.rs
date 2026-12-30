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
//! A [`Picture`] is the drawing of a graph with ids and texts of its own, made once
//! per change. A [`Canvas`] shows it in every frame with the view and the selection of
//! the user, and translates what the user does into an [`Edit`]: a batch of commands of
//! `nf-app` with a label. The canvas changes nothing by itself. The program applies the
//! commands and shows the next picture, or gives the canvas the reason why they do not
//! apply.
//!
//! An edit names the revisions of the files that the user saw. An open menu, an open
//! field for a name and an [`Addition`] from a list keep those of the moment when they
//! began.
//!
//! A canvas can show the present values of a device at the wires, as [`WireValues`]. They are
//! no part of the picture, and it tells the program where they are on the screen.
//!
//! The look is the one of the SVG drawings of `nf-layout`, in the colours of the theme.

// The helpers of the tests name the library as the other test binaries do.
#[cfg(test)]
extern crate self as nf_diagram;

mod act;
mod canvas;
mod edit;
mod fault;
mod fill;
mod menu;
mod paint;
mod part;
mod picture;
mod quantity;
#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod support;
mod values;

pub use egui_flowgraph::geom::{Alignment, Axis, Point};

pub use act::{ARRANGE, Act, Copied, Labelling, Missing, NewGraph, Pasted, Subsystem};
pub use canvas::{Canvas, CanvasEvent, DISMISS, Mode, Shown};
pub use edit::{Addition, Edit, Refusal, Translated, free_name};
pub use part::PartDrawing;
pub use picture::{ItemId, Picture, PortId, WireId};
pub use quantity::WireQuantity;
pub use values::{WireValue, WireValues};
