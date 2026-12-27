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
    fn edit<T, E>(
        &mut self,
        edit: impl FnOnce(&mut Workspace<Self::Storage>) -> Result<T, E>,
    ) -> Result<T, EditError<E>>;
}

/// The project cannot be read. The reason is for the user, since it can
/// describe the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unavailable;

/// Reason why a project is unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError<E> {
    Unavailable,
    /// The error of the edit itself.
    Refused(E),
    /// The host could not write the files. After an error of the storage, some
    /// can be written.
    NotSaved(nf_app::Error),
}
