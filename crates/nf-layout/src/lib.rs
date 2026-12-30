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

//! Geometry and drawings of the diagrams of NodeFlight.
//!
//! [`Shape`] is the size of a block with the places of its ports, by the rules
//! of the graph format. [`place`] gives the nodes of a graph without layout
//! their positions. [`GraphDiagram`] lists a graph for the router and the
//! widget of `egui_flowgraph`, and [`render_svg`] draws it.
//! [`GraphDiagram::bodies`], [`place_marks`] and [`GraphDiagram::legend`] give the
//! places and texts of that drawing to any other one. [`Connections`] tells which
//! wires a graph could have.

mod annotations;
mod body;
mod caution;
mod connections;
mod diagram;
mod dot;
mod figure;
mod flag;
mod layers;
mod place;
mod shape;
mod shown;
mod stripe;
mod svg;
mod text;

pub use annotations::{Annotations, Mark, MarkKind};
pub use body::{
    Body, LegendEntry, Outline, PlacedMark, ScheduleLook, ScheduleMark, place_marks, text_areas,
};
pub use caution::{ArmingWire, Caution, DANGER, DANGER_INK, DangerSign};
pub use connections::Connections;
pub use diagram::{GraphDiagram, NodeId, PortId, WireId};
pub use dot::{DotPart, ScheduleDot};
pub use egui_flowgraph_geom::CanConnect;
pub use figure::{Area, Bubble, Drawn, Figure};
pub use flag::Flag;
pub use place::place;
pub use shape::{Interface, Port, Rectangle, Shape};
pub use shown::{ParamState, Values};
pub use stripe::{Background, ScheduleStyle, StripePart, StripePattern};
pub use svg::render_svg;
pub use text::{Ink, Text};
