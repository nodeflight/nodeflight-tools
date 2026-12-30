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

//! Reads that send one request at a time, so that a caller can do other work in the session
//! between two of them.

use nfcp::client::FileRead;
use nfcp::file::DevicePath;
use nfcp::{Clock, Error, Session, Transport};

use crate::failure::is_silent;

/// State of a read after a step.
#[derive(Debug)]
pub enum Progress<P, R> {
    Partial(P),
    Complete(R),
}

/// File that is read in parts. The device has one open file, so no other one can be opened
/// while [`is_open`](Self::is_open).
#[derive(Debug)]
pub struct PartialFile {
    path: DevicePath,
    open: Option<FileRead>,
    data: Vec<u8>,
}

impl PartialFile {
    pub fn new(path: DevicePath) -> Self {
        Self {
            path,
            open: None,
            data: Vec::new(),
        }
    }

    pub fn path(&self) -> &DevicePath {
        &self.path
    }

    /// Returns whether the file is open on the device.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Opens the file, reads its next part or closes it. Returns the content after the close.
    /// A file that cannot be read is closed as well.
    pub fn advance<T: Transport, C: Clock>(
        mut self,
        session: &mut Session<'_, T, C>,
    ) -> Result<Progress<Self, Vec<u8>>, Error> {
        let Some(mut file) = self.open.take() else {
            self.open = Some(session.open_file(&self.path)?);
            return Ok(Progress::Partial(self));
        };
        if file.is_complete() {
            session.close_file(file)?;
            return Ok(Progress::Complete(self.data));
        }
        match session.read_part(&mut file) {
            Ok(part) => {
                self.data.extend(part);
                self.open = Some(file);
                Ok(Progress::Partial(self))
            }
            Err(error) => {
                if !is_silent(&error) {
                    // The reason of the read tells more than one of the close.
                    let _ = session.close_file(file);
                }
                Err(error)
            }
        }
    }
}
