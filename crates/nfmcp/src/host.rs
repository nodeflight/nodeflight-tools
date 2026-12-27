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
use nf_mcp::{EditError, Host, Unavailable};

/// Project whose state is the one on the disk. A call takes up the changes of
/// others first, and an edit is saved before the call ends.
pub struct Headless<S> {
    workspace: Workspace<S>,
}

impl<S: Storage> Headless<S> {
    /// Opens the project file `name` with the consent of the user.
    pub fn open(storage: S, name: &str, consent: Access) -> Result<Self, Error> {
        let mut workspace = Workspace::open(storage, name)?;
        workspace.set_ai_consent(consent);
        let host = Self { workspace };
        print(&host.obstacles());
        Ok(host)
    }

    /// Takes up the files on the disk. After an error, the next call tries
    /// again.
    fn reload(&mut self) -> Result<(), Unavailable> {
        let before = self.obstacles();
        match self.workspace.reload() {
            Ok(_) => {
                let after = self.obstacles();
                if after != before {
                    print(&after);
                }
                Ok(())
            }
            Err(error) => {
                eprintln!("{error}");
                Err(Unavailable)
            }
        }
    }

    /// Returns why AI clients have no access, for the user; nothing while they
    /// have access. The errors can quote the files, so a client does not get
    /// them.
    fn obstacles(&self) -> Vec<String> {
        let Err(error) = self.workspace.view(Origin::Ai).check_access() else {
            return Vec::new();
        };
        let mut lines = vec![error.to_string()];
        if self.workspace.loaded().is_none() {
            let errors = self.workspace.diagnostics();
            lines.extend(errors.iter().map(ToString::to_string));
        }
        lines
    }
}

fn print(lines: &[String]) {
    for line in lines {
        eprintln!("{line}");
    }
}

impl<S: Storage + Clone + Send + 'static> Host for Headless<S> {
    type Storage = S;

    fn read<T>(&mut self, visit: impl FnOnce(&Workspace<S>) -> T) -> Result<T, Unavailable> {
        self.reload()?;
        Ok(visit(&self.workspace))
    }

    fn edit<T, E>(
        &mut self,
        edit: impl FnOnce(&mut Workspace<S>) -> Result<T, E>,
    ) -> Result<T, EditError<E>> {
        self.reload()
            .map_err(|Unavailable| EditError::Unavailable)?;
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
