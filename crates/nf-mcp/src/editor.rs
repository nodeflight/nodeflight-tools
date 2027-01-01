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
//! Window of an editor with the open project.

use std::convert::Infallible;

use nf_app::command::Command;
use nf_app::{Additions, Revisions, Workspace};
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use crate::device::{DeviceAnswer, DeviceError, DeviceQuestion, PendingValues, ValuesQuestion};
use crate::host::{EditError, Host, Unavailable};

/// Host with a window, which clients look at and point the user to items in.
///
/// The window stays as it is while the user is in the middle of something. It neither comes to
/// the front nor takes the keyboard for a client.
pub trait Editor: Host {
    /// Calls `visit` with what the window shows, and the project of the same moment.
    fn sight<T>(
        &mut self,
        visit: impl FnOnce(&Workspace<Self::Storage>, &Sight) -> T,
    ) -> Result<T, Unavailable>;

    /// Shows what `find` returns for the present project. When the project changes in the
    /// meantime, the editor calls `find` again with the new state.
    fn show<E>(
        &mut self,
        find: impl Fn(&Workspace<Self::Storage>) -> Result<Target, E>,
    ) -> Result<(), ViewError<E>>;

    /// Opens a panel and brings it in front of those at the same place, or closes it.
    fn set_panel(&mut self, panel: Panel, is_open: bool) -> Result<(), ViewError<Infallible>>;

    /// Lets the window ask the user the question that `find` returns for the present
    /// project, and does not wait for the answer. When the project changes in the meantime,
    /// the editor calls `find` again with the new state. Refuses with
    /// [`Held::Confirmation`](crate::Held::Confirmation) while the user has such a question.
    ///
    /// Only an answer in the window counts as consent. The editor applies the edit then, as
    /// a step of the client.
    fn ask<E>(
        &mut self,
        find: impl Fn(&Workspace<Self::Storage>) -> Result<Question, E>,
    ) -> Result<(), EditError<E>>;

    /// Takes a picture of the content of the window, in a state that is at least as new as
    /// the last answer to a client. The user sees nothing of it.
    fn screenshot(&mut self) -> Result<Picture, PictureError>;

    /// Reads what the window has of the connected device, with the variant of the question.
    /// Without the permission of the user for the device, each question has
    /// [`DeviceError::Denied`], also when there is no device.
    fn read_device(&mut self, question: DeviceQuestion) -> Result<DeviceAnswer, DeviceError>;

    /// Begins a read of live values, under the same permission. The caller waits for the values
    /// with the result, while the host is free for other calls.
    fn begin_values(&mut self, question: ValuesQuestion) -> Result<PendingValues, DeviceError>;
}

/// Picture of the content of a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// File in the format PNG.
    pub png: Vec<u8>,
    /// Width and height of the picture in pixels.
    pub size: [u32; 2],
    /// Width and height of the window in pixels of the screen. The picture shows all of it.
    pub window: [u32; 2],
}

/// Reason why there is no picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureError {
    Unavailable(Unavailable),
    /// The window is minimized or covered, so it has no frames.
    Hidden,
    /// The window has given no picture in time.
    Silent,
}

/// Edit of a client that adds blocks of modules with a warning, for the user to decide.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub label: String,
    pub commands: Vec<Command>,
    /// Files that the client has read for the edit.
    pub revisions: Revisions,
    pub additions: Additions,
}

/// What a window shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Sight {
    /// Open graphs in the order of their tabs.
    pub open: Vec<OpenGraph>,
    /// The graph in front; `None` when no graph is open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<ActiveGraph>,
    /// Open panels, also those behind another one.
    pub panel: Vec<Panel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenGraph {
    /// Project path.
    #[serde(rename = "in")]
    pub path: String,
    /// `None` for a graph that is open by itself.
    #[serde(flatten)]
    pub instance: Option<OpenInstance>,
}

/// Instance through which the user has reached a graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenInstance {
    /// Project path of the graph that the way starts at.
    pub root: String,
    /// Names of the blocks on the way, joined by `/`.
    pub instance: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActiveGraph {
    /// Index in the open graphs.
    pub open: usize,
    /// Selected items. A wire is the one with the input that it ends at.
    pub selection: Vec<Item>,
}

/// Item of a graph, by the names in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Item {
    Block(String),
    /// Input of a block, with the wire that ends there.
    Input {
        block: String,
        input: String,
    },
    Inport(String),
    Outport(String),
    Label(String),
    Tag {
        label: String,
        tag: String,
    },
    /// Index in the notes of the graph.
    Note(usize),
    Param(String),
    Schedule(String),
}

/// Items of a graph to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// Project path.
    pub graph: String,
    pub items: Vec<Item>,
}

/// Panel of the window beside the graphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Panel {
    Project,
    Catalog,
    Stages,
    Pins,
    Inspector,
    Problems,
    Variables,
    Changes,
}

/// What the user is in the middle of, so that the view stays as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    /// A dialog waits for an answer.
    Dialog,
    /// A field has the keyboard, or a text that the project has not taken.
    Text,
    Menu,
    /// A drag, a button or a key that is down, or a paste.
    Action,
}

/// Reason why the view is as before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewError<E> {
    Unavailable(Unavailable),
    Busy(Busy),
    /// The window has not answered in time, and does nothing later.
    Silent,
    /// The project was another one after each attempt.
    Restless,
    /// The window does not have what it has to show. The text is one for the user.
    Unknown(String),
    /// The error of the client itself.
    Refused(E),
}
