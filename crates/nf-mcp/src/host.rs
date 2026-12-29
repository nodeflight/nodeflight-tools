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
//! Owner of the open project.

use nf_app::{Storage, Workspace};

/// Owner of the open project that the tools work on.
///
/// The [`Server`](crate::Server) calls one method at a time. Neither method may
/// call back into the server.
pub trait Host: Send + 'static {
    /// What the texts of the server tell the client about the project.
    const KIND: HostKind;

    /// Clones of it lead to the same files. A dry run works on one and writes
    /// nothing.
    type Storage: Storage + Clone;

    /// Calls `visit` with the project as it is at present.
    fn read<T>(
        &mut self,
        visit: impl FnOnce(&Workspace<Self::Storage>) -> T,
    ) -> Result<T, Unavailable>;

    /// Calls `edit` with the project as it is at present, and keeps the change.
    /// After an error, the project is as if `edit` was not called.
    ///
    /// A host whose project changes in the meantime drops the result and calls `edit`
    /// again with the new state.
    fn edit<T, E>(
        &mut self,
        edit: impl Fn(&mut Workspace<Self::Storage>) -> Result<T, E>,
    ) -> Result<T, EditError<E>>;
}

/// Surroundings of the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostKind {
    /// The project is the one on the disk, and an edit is saved at once.
    Headless,
    /// The user edits the project in a window, and saves it.
    Editor,
}

/// Reason why a client does not reach the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    /// The project cannot be read. The reason is for the user, since it can
    /// describe the computer.
    Unreadable,
    /// The user has ended the access.
    Ended,
}

/// Reason why an editor takes no edit of a client at present.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// Files have changed on the disk, and the user has not chosen what happens.
    ChangedFiles,
    /// The user is asked whether the present changes are saved.
    Question,
    /// The window has not answered in time.
    Silent,
    /// The project was another one after each attempt.
    Restless,
}

/// Reason why a project is unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError<E> {
    Unavailable(Unavailable),
    Held(Held),
    /// The error of the edit itself.
    Refused(E),
    /// The host could not write the files. After an error of the storage, some
    /// can be written.
    NotSaved(nf_app::Error),
}
