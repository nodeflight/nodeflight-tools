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

//! Jobs of the window that take the port of the device from the connection.

use super::{deploy, update};

/// Job with the way for its reports.
#[derive(Debug)]
pub enum Assignment {
    Update(Box<update::Assignment>),
    Deployment(Box<deploy::Assignment>),
}

impl Assignment {
    pub fn kind(&self) -> Kind {
        match self {
            Self::Update(_) => Kind::Update,
            Self::Deployment(_) => Kind::Deployment,
        }
    }
}

/// Kind of a job, with its names for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Update,
    Deployment,
}

impl Kind {
    /// Returns the name at the start of a sentence.
    pub fn title(self) -> &'static str {
        match self {
            Self::Update => "Firmware update",
            Self::Deployment => "Deployment",
        }
    }

    /// Returns the name within a sentence.
    pub fn name(self) -> &'static str {
        match self {
            Self::Update => "firmware update",
            Self::Deployment => "deployment",
        }
    }

    /// Returns why something else is not possible while the job runs.
    pub fn barrier(self) -> &'static str {
        match self {
            Self::Update => "Firmware update runs",
            Self::Deployment => "Deployment runs",
        }
    }
}
