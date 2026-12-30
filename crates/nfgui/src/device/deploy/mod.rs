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

//! Deployment of the project to the connected device, and its restart, from the question to the
//! end.
//!
//! A look at the device comes first, and the user confirms what it has found. The thread with
//! the port then compares the device with the look before it changes anything.

mod assignment;
mod device;
mod errand;
mod state;

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;

use nf_device::build::Build;
use nf_device::deploy::Look;
use nf_device::parameters::Listing;
use nfcp::state::ChipId;

pub use assignment::{Assignment, Deployment, Failed, Fault, Report, Unfinished, Unstarted};
pub use device::Confirmed;
pub use errand::{Errand, Looked, look};
pub use state::{Cause, Deployments, Dropped, End, Outcome, Phase, Question};

/// Build of the project with the catalog that it was compiled with.
#[derive(Debug, Clone)]
pub struct Source {
    pub build: Arc<Build>,
    pub catalog: PathBuf,
}

/// What the user wants to do with the device.
#[derive(Debug, Clone)]
pub enum Purpose {
    Deployment(Source),
    /// Has the build of the project, if there is one: the question compares the values that the
    /// restart drops with it.
    Restart(Option<Arc<Build>>),
}

/// Device as a look has found it, with the purpose of the look.
#[derive(Debug, Clone)]
pub enum Subject {
    Deployment {
        source: Source,
        look: Arc<Look>,
    },
    Restart {
        project: Option<Arc<Build>>,
        seen: Arc<Seen>,
    },
}

/// What a restart compares.
#[derive(Debug)]
pub struct Seen {
    /// `None` for a device without an ID.
    pub chip: Option<ChipId>,
    pub parameters: Listing,
}

impl Purpose {
    /// Returns the build of the project.
    pub fn build(&self) -> Option<&Arc<Build>> {
        match self {
            Self::Deployment(source) => Some(&source.build),
            Self::Restart(build) => build.as_ref(),
        }
    }

    /// Returns the same purpose for the present project; `None` for a deployment without a
    /// build.
    fn with(&self, present: Option<&Source>) -> Option<Self> {
        match self {
            Self::Deployment(_) => present.cloned().map(Self::Deployment),
            Self::Restart(_) => Some(Self::Restart(present.map(|own| own.build.clone()))),
        }
    }

    /// Returns whether the project still has the same build.
    fn is_of(&self, present: Option<&Source>) -> bool {
        match (self.build(), present) {
            (Some(own), Some(present)) => Arc::ptr_eq(own, &present.build),
            (None, None) => true,
            _ => false,
        }
    }
}

impl Subject {
    pub fn purpose(&self) -> Purpose {
        match self {
            Self::Deployment { source, .. } => Purpose::Deployment(source.clone()),
            Self::Restart { project, .. } => Purpose::Restart(project.clone()),
        }
    }
}
