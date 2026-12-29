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

//! Output of the firmware build for a board: the content of the flash and the
//! catalog.

use std::fs;
use std::path::Path;

use nf_core::catalog::{Catalog, Export};
use nf_core::netlist::Directory;
use nf_dfu::Layout;

use super::flash;
use super::hex;
use super::internal::Internal;
use super::refused::{DeploymentError, Inconsistency, Part};
use crate::failure::Failure;

/// Name of the family of chips with this boot loader, at the start of a target.
const FAMILY: &str = "stm32";

/// Content of a deployment directory whose parts belong to one build.
pub struct Deployment {
    catalog: Catalog,
    pub(super) layout: Layout,
    /// Content of the whole flash. Bytes without data are erased.
    flash: Vec<u8>,
    /// Place of the region of `/int` in the flash, which ends with it.
    split: usize,
    /// Files in the region of `/int`.
    pub(super) internal: Internal,
}

impl Deployment {
    /// Reads `flash.hex` and `catalog` of a directory, and checks that they are
    /// of the same build and that the firmware loads its `/int`.
    pub fn read(path: &Path) -> Result<Self, Failure> {
        let catalog = Directory(path.join("catalog"));
        let catalog = Catalog::export(&catalog).map_err(Failure::Diagnostics)?;
        let hex_path = path.join("flash.hex");
        let text = fs::read(&hex_path).map_err(|error| Failure::Read(hex_path.clone(), error))?;
        let records = hex::parse(&text).map_err(|headline| DeploymentError::Hex {
            path: hex_path.clone(),
            headline,
        })?;

        let export = export(&catalog);
        let target = export.index.target.as_str();
        let owned = || target.to_owned();
        let description = export.hardware.flash();
        let description = description.filter(|_| target.starts_with(FAMILY));
        let description =
            description.ok_or_else(|| DeploymentError::WithoutBootLoader { target: owned() })?;
        let layout = u32::try_from(description.range().start).ok();
        let layout = layout.and_then(|origin| Layout::new(origin, description.sectors()).ok());
        let layout = layout.ok_or_else(|| DeploymentError::InvalidFlash { target: owned() })?;
        // The region of `/int` is a part of the range, whose size fits.
        let split = (description.internal().start - description.range().start) as usize;
        let flash = place(&records, &layout, &hex_path)?;

        let build_id = export.index.build_id.as_str();
        let differs = |part: Part, found: Option<String>| match found {
            Some(found) if found == build_id => None,
            Some(found) => Some(Inconsistency::OtherBuildId {
                part,
                expected: build_id.to_owned(),
                found,
            }),
            None => Some(Inconsistency::MissingBuildId(part)),
        };
        let mut errors = Vec::new();
        if !flash::has_start(&flash) {
            let path = hex_path.clone();
            errors.push(Inconsistency::MissingStart { path });
        }
        errors.extend(differs(Part::Program, flash::build_id(&flash[..split])));
        let internal = Internal::from_flash(&flash[split..])?;
        let internal = internal.ok_or(DeploymentError::MissingInternal { path: hex_path })?;
        errors.extend(differs(Part::Modules, internal.build_id()));
        for (name, file) in export.netlists() {
            if internal.file(name) != Some(&file.bytes) {
                errors.push(Inconsistency::Netlist(name.to_owned()));
            }
        }
        if internal.board() != export.board {
            errors.push(Inconsistency::Board);
        }
        if !errors.is_empty() {
            return Err(DeploymentError::Inconsistent(errors).into());
        }
        let unusable = DeploymentError::UnusableInternal;
        internal.check(&catalog).map_err(unusable)?;
        Ok(Self {
            catalog,
            layout,
            flash,
            split,
            internal,
        })
    }

    pub(super) fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// Returns the target of the firmware, such as `stm32f746xg`.
    pub fn target(&self) -> &str {
        export(&self.catalog).index.target.as_str()
    }

    /// Returns the build ID of the program.
    pub fn build_id(&self) -> &str {
        export(&self.catalog).index.build_id.as_str()
    }

    /// Returns the name of the board, if the deployment has one.
    pub fn board(&self) -> Option<&str> {
        let board = export(&self.catalog).board.as_ref();
        board.map(|board| board.name.as_str())
    }

    /// Returns the content of the region of `/int` in a flash with the layout.
    pub(super) fn internal_region<'a>(&self, flash: &'a [u8]) -> &'a [u8] {
        &flash[self.split..]
    }

    /// Returns the content of the flash after an update that replaces `/int`.
    pub(super) fn whole(&self) -> Vec<u8> {
        self.flash.clone()
    }

    /// Returns the content of the flash after an update that keeps the region
    /// of `/int` of `current`.
    pub(super) fn with_internal_of(&self, current: &[u8]) -> Vec<u8> {
        [&self.flash[..self.split], self.internal_region(current)].concat()
    }
}

fn export(catalog: &Catalog) -> &Export {
    match catalog {
        Catalog::Export(export) => export,
        Catalog::Loose(_) => unreachable!("catalog directory was read"),
    }
}

/// Returns the content of the flash from the records of the file `path`.
fn place(records: &hex::Records, layout: &Layout, path: &Path) -> Result<Vec<u8>, DeploymentError> {
    let mut flash: Vec<Option<u8>> = vec![None; layout.size()];
    for (address, data) in records {
        let address = *address;
        let outside = || DeploymentError::OutsideFlash {
            path: path.to_owned(),
            address,
        };
        let start = address.checked_sub(layout.origin()).ok_or_else(outside)? as usize;
        let part = flash
            .get_mut(start..start + data.len())
            .ok_or_else(outside)?;
        for (place, &byte) in part.iter_mut().zip(data) {
            if place.replace(byte).is_some() {
                let path = path.to_owned();
                return Err(DeploymentError::RepeatedData { path, address });
            }
        }
    }
    Ok(flash.into_iter().map(|byte| byte.unwrap_or(0xff)).collect())
}
