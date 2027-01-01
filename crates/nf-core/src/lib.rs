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

//! Netlists, catalogs, project models and the compiler of NodeFlight.

pub mod catalog;
pub mod compile;
pub mod diagnostic;
pub mod diff;
pub mod digest;
pub mod format;
pub mod model;
pub mod netlist;
pub mod output;
mod reader;
pub mod replace;
mod schema;

pub use schema::vocabulary;

pub use nf_kdl::{LineIndex, Position, Shown, Span, Utf16Position};
