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

//! Samples as a CSV table, with a line per sample.
//!
//! The columns are `number`, the time since the first sample, and the channels.
//! A table to read may leave out `number`, and give the time as `time_us` or as
//! `time` in seconds.

mod number;
mod read;
mod rows;
mod write;

pub use number::float_text;
pub use read::{Position, TableError, TableProblem, TableReader};
pub use write::TableWriter;
