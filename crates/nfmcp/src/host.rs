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
//! Owner of a project without user interface.

use nf_app::{Access, Error, Origin, Storage, Workspace};
use nf_mcp::{EditError, Host, HostKind, Unavailable};

/// Project whose state is the one on the disk. A call takes up the changes of
/// others first, and an edit is saved before the call ends.
pub struct Headless<S> {
    workspace: Workspace<S>,
}

impl<S: Storage> Headless<S> {
    /// Opens the project file `name` with the consent of the user.
    pub fn open(storage: S, name: &str, consent: Access) -> Result<Self, Error> {
        let mut workspace = Workspace::open(storage, name)?;
        workspace.set_ai_consent(Some(consent));
        Ok(Self { workspace })
    }

    /// Takes up the files on the disk. After an error, the next call tries
    /// again.
    fn reload(&mut self) -> Result<(), Unavailable> {
        match self.workspace.reload() {
            Ok(_) => Ok(()),
            Err(error) => {
                eprintln!("{error}");
                Err(Unavailable::Unreadable)
            }
        }
    }
}

impl<S: Storage + Clone + Send + 'static> Host for Headless<S> {
    const KIND: HostKind = HostKind::Headless;

    type Storage = S;

    fn read<T>(&mut self, visit: impl FnOnce(&Workspace<S>) -> T) -> Result<T, Unavailable> {
        self.reload()?;
        Ok(visit(&self.workspace))
    }

    fn edit<T, E>(
        &mut self,
        edit: impl Fn(&mut Workspace<S>) -> Result<T, E>,
    ) -> Result<T, EditError<E>> {
        self.reload().map_err(EditError::Unavailable)?;
        let mut trial = self.workspace.clone();
        let value = edit(&mut trial).map_err(EditError::Refused)?;
        match trial.save(Origin::Ai) {
            Ok(_) => {
                self.workspace = trial;
                Ok(value)
            }
            Err(error) => {
                eprintln!("{error}");
                // Some files can be written. The next call reports an error of
                // the reload.
                let _ = self.reload();
                Err(EditError::NotSaved(error))
            }
        }
    }
}

#[cfg(test)]
mod tests;
