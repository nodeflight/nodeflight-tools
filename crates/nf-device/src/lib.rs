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

//! Work with a NodeFlight device over the client of [`nfcp`], for `nfdevice`
//! and the graphical editor.
//!
//! Functions return data and typed failures. They print nothing and know no
//! command line.

pub mod build;
pub mod cancel;
pub mod compatibility;
pub mod configuration;
pub mod connect;
pub mod deploy;
pub mod descriptions;
pub mod difference;
pub mod failure;
pub mod live;
pub mod load;
pub mod local;
pub mod monitor;
pub mod observer;
pub mod parameters;
pub mod partial;
pub mod port;
pub mod remove;
pub mod restart;
pub mod running;
pub mod serial;
pub mod show;
pub mod signals;
pub mod since_start;
pub mod state;
pub mod stored;
pub mod update;
pub mod values;

pub use build::Build;
pub use connect::{ConnectError, Connector, Port};
pub use failure::Failure;
