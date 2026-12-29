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

//! Features of the language server as functions of a [`Snapshot`], paths and
//! byte offsets, without the protocol.
//!
//! [`Snapshot`]: snapshot::Snapshot

pub mod analysis;
pub mod catalog;
pub mod complete;
mod describe;
pub mod diagnostics;
pub mod document;
pub mod edit;
pub mod hint;
pub mod hover;
mod label;
mod left_out;
pub mod load;
mod memo;
pub mod navigate;
pub mod outline;
pub mod path;
pub mod project;
pub mod rename;
pub mod scan;
mod shown;
pub mod snapshot;
pub mod storage;
pub mod symbol;
pub mod tokens;
pub mod uses;
