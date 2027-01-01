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
//! Tools of the Model Context Protocol for one project.
//!
//! [`Server`] offers the queries and the edit commands of `nf-app` to an AI
//! client. It depends neither on the transport nor on who owns the open project:
//! a [`Host`] gives access to the [`Workspace`](nf_app::Workspace), and decides
//! when changes come from the disk and go there. `nfmcp` is a host without user
//! interface, on stdin and stdout. An [`Editor`] is a host with a window, and its server has
//! tools for what the window shows as well.
//!
//! With the feature `http`, the module [`http`] serves the project of a program to the
//! clients on the same computer.
//!
//! # Access
//!
//! The tools have no access to the workspace. They get a
//! [`View`](nf_app::View) of [`Origin::Ai`](nf_app::Origin::Ai), and apply, undo
//! and redo as this origin; the module `project` is the only one that uses the
//! host. The host sets the consent of the user on its workspace.

mod answer;
mod arguments;
mod device;
mod editor;
mod host;
#[cfg(feature = "http")]
pub mod http;
mod project;
mod schema;
mod server;

pub use device::{
    DeviceAnswer, DeviceError, DeviceLog, DeviceParam, DeviceParams, DeviceQuestion, DeviceReport,
    DeviceState, DeviceValue, DeviceValues, GapCause, Heap, LogContent, LogLine, LogRange, Micros,
    PendingValues, RefusedSource, ScheduleReport, ValueGap, ValueSample, ValueSource,
    ValuesQuestion,
};
pub use editor::{
    ActiveGraph, Busy, Editor, Item, OpenGraph, OpenInstance, Panel, Picture, PictureError,
    Question, Sight, Target, ViewError,
};
pub use host::{EditError, Held, Host, Unavailable};
pub use server::Server;
