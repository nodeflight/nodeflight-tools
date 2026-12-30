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

//! What an update writes to the flash.

use std::path::Path;

use nf_core::digest::Digest;
use nf_dfu::Layout;
use nfcp::state::ChipId;

use super::backup::{Backup, BackupError};
use super::deployment::Deployment;
use super::event::{ChipUnknown, Event};
use super::flash;
use super::internal::Internal;
use super::refused::{Refused, Source};
use super::tell;
use crate::failure::Failure;
use crate::observer::{Observer, Reason};

/// What the flash gets. Holds a program that starts.
pub struct Content(pub(super) Kind);

pub(super) enum Kind {
    Deployment {
        deployment: Box<Deployment>,
        internal: InternalFiles,
        /// Accepts a board with another name, or without one.
        any_board: bool,
    },
    Backup {
        backup: Box<Backup>,
        any_chip: bool,
    },
}

/// Treatment of the region of `/int`, which is never mixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InternalFiles {
    /// The files of the device stay.
    Keep,
    /// The device gets the files of the deployment.
    Replace,
}

impl Content {
    /// Reads the output directory of a firmware build, and checks that its parts
    /// belong together. `any_board` accepts a board with another name, or without
    /// one.
    pub fn deployment(
        path: &Path,
        internal: InternalFiles,
        any_board: bool,
    ) -> Result<Self, Failure> {
        Ok(Self(Kind::Deployment {
            deployment: Box::new(Deployment::read(path)?),
            internal,
            any_board,
        }))
    }

    /// Takes the content of a backup file. `any_chip` accepts a backup of another
    /// chip of the same target.
    pub fn backup(file: &[u8], any_chip: bool) -> Result<Self, BackupError> {
        let backup = Backup::parse(file)?;
        if !flash::has_start(&backup.flash) {
            return Err(BackupError::IncompleteProgram);
        }
        Ok(Self(Kind::Backup {
            backup: Box::new(backup),
            any_chip,
        }))
    }

    /// Returns the target that the content is for.
    pub fn target(&self) -> &str {
        match &self.0 {
            Kind::Deployment { deployment, .. } => deployment.target(),
            Kind::Backup { backup, .. } => &backup.target,
        }
    }

    pub(super) fn layout(&self) -> &Layout {
        match &self.0 {
            Kind::Deployment { deployment, .. } => &deployment.layout,
            Kind::Backup { backup, .. } => &backup.layout,
        }
    }

    /// Returns the build ID of the program; `None` for another firmware.
    pub fn build_id(&self) -> Option<String> {
        match &self.0 {
            Kind::Deployment { deployment, .. } => Some(deployment.build_id().to_owned()),
            Kind::Backup { backup, .. } => backup.build_id(),
        }
    }

    /// Returns the digest of the whole flash in a deployment or a backup, also of a
    /// `/int` that is not written. Tells whether a later read has the same content.
    pub fn digest(&self) -> Digest {
        match &self.0 {
            Kind::Deployment { deployment, .. } => Digest::of(deployment.whole()),
            Kind::Backup { backup, .. } => Digest::of(&backup.flash),
        }
    }

    /// Returns the content of the flash that has `current` now.
    pub(super) fn wanted(&self, current: &[u8]) -> Vec<u8> {
        match &self.0 {
            Kind::Deployment {
                deployment,
                internal: InternalFiles::Keep,
                ..
            } => deployment.with_internal_of(current),
            Kind::Deployment { deployment, .. } => deployment.whole(),
            Kind::Backup { backup, .. } => backup.flash.clone(),
        }
    }

    pub(super) fn check_target(&self, found: &str) -> Result<(), Refused> {
        let expected = self.target();
        if found == expected {
            return Ok(());
        }
        Err(Refused::Target {
            found: found.to_owned(),
            expected: expected.to_owned(),
            source: match self.0 {
                Kind::Deployment { .. } => Source::Deployment,
                Kind::Backup { .. } => Source::Backup,
            },
        })
    }

    pub(super) fn check_board(&self, found: Option<&str>) -> Result<(), Refused> {
        let Kind::Deployment {
            deployment,
            any_board: false,
            ..
        } = &self.0
        else {
            return Ok(());
        };
        Err(match (found, deployment.board()) {
            (Some(found), Some(expected)) if found == expected => return Ok(()),
            (Some(found), Some(expected)) => Refused::Board {
                found: found.to_owned(),
                expected: expected.to_owned(),
            },
            (None, _) => Refused::MissingBoard,
            (Some(_), None) => Refused::MissingBoardInDeployment,
        })
    }

    /// Checks that a backup is of the chip.
    pub(super) fn check_chip<O: Observer<Event>>(
        &self,
        found: Option<&ChipId>,
        observer: &mut O,
    ) -> Result<(), Reason<O::Stop>> {
        let Kind::Backup { backup, any_chip } = &self.0 else {
            return Ok(());
        };
        let (Some(expected), Some(found)) = (&backup.chip_id, found) else {
            return tell(observer, Event::ChipNotCompared(ChipUnknown::Missing));
        };
        let found = found.to_string();
        if *any_chip || found == *expected {
            return Ok(());
        }
        let expected = expected.clone();
        Err(Refused::Chip { found, expected }.into())
    }

    /// Checks files of `/int` that stay against the new firmware, and reports
    /// what differs from the deployment.
    pub(super) fn check_kept<O: Observer<Event>>(
        &self,
        kept: &Internal,
        observer: &mut O,
    ) -> Result<(), Reason<O::Stop>> {
        let Kind::Deployment {
            deployment,
            internal: InternalFiles::Keep,
            ..
        } = &self.0
        else {
            return Ok(());
        };
        let unusable = Refused::KeptInternal;
        kept.check(deployment.catalog()).map_err(unusable)?;
        for difference in kept.differences(&deployment.internal) {
            tell(observer, Event::KeptFile(difference))?;
        }
        if kept.build_id().as_deref() != Some(deployment.build_id()) {
            tell(observer, Event::KeptModules)?;
        }
        Ok(())
    }
}
