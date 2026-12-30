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

//! Difference between a device and what the user has seen of it before a deployment or a
//! restart.

use nfcp::file::DevicePath;
use nfcp::state::{ChipId, LoadStatus};

use crate::failure::Failure;
use crate::show;

/// First difference that a deployment finds since the look that it is based on. A restart
/// finds `Chip` and `Parameters` only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Changed {
    /// The look was one for another build.
    Build,
    /// Another chip answers.
    Chip {
        seen: Option<ChipId>,
        found: Option<ChipId>,
    },
    /// The load of the configuration has another end.
    Load { seen: LoadStatus, found: LoadStatus },
    /// The device has another firmware.
    Firmware,
    /// These files of the build are on the device since then, are gone, or have another
    /// content.
    Files(Vec<DevicePath>),
    /// The directory of the build has other unused files.
    UnusedFiles,
    /// The device runs another configuration than then, such as the build.
    Configuration,
    /// The parameters have other values, or the device tells them only at one of both times.
    Parameters,
}

impl Changed {
    /// Compares the chip ID that the user has seen with the one that answers.
    pub(crate) fn check_chip(seen: Option<&ChipId>, found: Option<&ChipId>) -> Result<(), Failure> {
        if seen == found {
            return Ok(());
        }
        let (seen, found) = (seen.cloned(), found.cloned());
        Err(Self::Chip { seen, found }.into())
    }

    pub(crate) fn messages(&self) -> Vec<String> {
        let headline = match self {
            Self::Build => "Expected build of look, found other build".to_owned(),
            Self::Chip { seen, found } => {
                let id = |chip: &Option<ChipId>| match chip {
                    Some(chip) => chip.to_string(),
                    None => "none".to_owned(),
                };
                format!("Expected chip ID {}, found {}", id(seen), id(found))
            }
            Self::Load { seen, found } => {
                let (seen, found) = (show::load(seen), show::load(found));
                format!("Changed load since look: {seen}, now {found}")
            }
            Self::Firmware => "Changed firmware since look".to_owned(),
            Self::Files(paths) => {
                let message =
                    |path| format!("[device error]: Changed file {path} on device since look");
                return paths.iter().map(message).collect();
            }
            Self::UnusedFiles => "Changed unused files since look".to_owned(),
            Self::Configuration => "Changed configuration since look".to_owned(),
            Self::Parameters => "Changed parameters since look".to_owned(),
        };
        vec![format!("[device error]: {headline}")]
    }
}

impl From<Changed> for Failure {
    fn from(changed: Changed) -> Self {
        Self::Changed(Box::new(changed))
    }
}
