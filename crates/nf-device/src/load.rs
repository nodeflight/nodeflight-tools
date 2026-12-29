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

//! Load of a configuration that the device did not complete.

use std::num::NonZeroU32;

use nfcp::mgmt::LogMessage;
use nfcp::state::LoadStatus;

use crate::build::{Build, Origin};
use crate::show;

/// Load of a build that stopped, with what the device wrote to its log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoppedLoad {
    /// Place and reason.
    pub stop: Stop,
    /// Log lines since the device took the new session.
    pub logs: Vec<LogMessage>,
}

/// Place and reason of the stop of a load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// The file could not be opened.
    AtFile { path: String, reason: String },
    /// The line was rejected.
    AtLine {
        path: String,
        line: NonZeroU32,
        reason: String,
        /// Item of the project that the line comes from; `None` for a line that
        /// is not of the build or names none.
        origin: Option<Origin>,
    },
    /// A link does not resolve at the end of its stage.
    AtLink { reason: String },
    /// A schedule has no period source at the end of its stage.
    AtSchedule { reason: String },
}

impl Stop {
    /// Returns the stop of a load of `build`; `None` for one that did not stop.
    pub(crate) fn of(status: LoadStatus, build: &Build) -> Option<Self> {
        Some(match status {
            LoadStatus::Loading | LoadStatus::Complete => return None,
            LoadStatus::StoppedAtFile { path, reason } => Self::AtFile { path, reason },
            LoadStatus::StoppedAtLine { path, line, reason } => Self::AtLine {
                origin: build.origin(&path, line.get()),
                path,
                line,
                reason,
            },
            LoadStatus::StoppedAtLink { reason } => Self::AtLink { reason },
            LoadStatus::StoppedAtSchedule { reason } => Self::AtSchedule { reason },
        })
    }

    /// Returns the status as the device reported it.
    pub fn status(&self) -> LoadStatus {
        match self.clone() {
            Self::AtFile { path, reason } => LoadStatus::StoppedAtFile { path, reason },
            Self::AtLine {
                path, line, reason, ..
            } => LoadStatus::StoppedAtLine { path, line, reason },
            Self::AtLink { reason } => LoadStatus::StoppedAtLink { reason },
            Self::AtSchedule { reason } => LoadStatus::StoppedAtSchedule { reason },
        }
    }
}

impl StoppedLoad {
    pub(crate) fn messages(&self) -> Vec<String> {
        let load = show::load(&self.stop.status());
        let mut messages = vec![format!("[load error]: Load {load}")];
        if let Stop::AtLine {
            origin: Some(origin),
            ..
        } = &self.stop
        {
            messages.push(format!("origin: {origin}"));
        }
        let logs = self.logs.iter();
        messages.extend(logs.map(|message| format!("log: {}", show::log(message))));
        messages
    }
}
