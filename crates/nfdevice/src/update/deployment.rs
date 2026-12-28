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

use std::path::{Path, PathBuf};

use nf_core::catalog::{Catalog, Export};
use nf_core::netlist::Directory;
use nf_dfu::Layout;

use super::flash;
use super::hex;
use super::internal::Internal;
use crate::failure::Failure;
use crate::local;

/// Name of the family of chips with this boot loader, at the start of a target.
const FAMILY: &str = "stm32";

/// Content of a deployment directory whose parts belong to one build.
pub struct Deployment {
    pub path: PathBuf,
    catalog: Catalog,
    pub layout: Layout,
    /// Content of the whole flash. Bytes without data are erased.
    flash: Vec<u8>,
    /// Place of the region of `/int` in the flash, which ends with it.
    split: usize,
    /// Files in the region of `/int`.
    pub internal: Internal,
}

fn refused(headline: impl std::fmt::Display) -> Failure {
    Failure::refused(format!("[deployment error]: {headline}"))
}

impl Deployment {
    /// Reads `flash.hex` and `catalog` of a directory, and checks that they are
    /// of the same build and that the firmware loads its `/int`.
    pub fn read(path: &Path) -> Result<Self, Failure> {
        let catalog = Directory(path.join("catalog"));
        let catalog = Catalog::export(&catalog).map_err(Failure::Diagnostics)?;
        let hex_path = path.join("flash.hex");
        let shown = hex_path.display();
        let records = hex::parse(&local::read(&hex_path)?);
        let records = records.map_err(|headline| refused(format!("{headline} of {shown}")))?;

        let export = export(&catalog);
        let target = export.index.target.as_str();
        let description = export.hardware.flash();
        let description = description.filter(|_| target.starts_with(FAMILY));
        let description = description
            .ok_or_else(|| refused(format!("Target {target} without USB boot loader")))?;
        let layout = u32::try_from(description.range().start).ok();
        let layout = layout.and_then(|origin| Layout::new(origin, description.sectors()).ok());
        let layout = layout.ok_or_else(|| refused(format!("Invalid flash of target {target}")))?;
        // The region of `/int` is a part of the range, whose size fits.
        let split = (description.internal().start - description.range().start) as usize;
        let flash =
            place(&records, &layout).map_err(|what| refused(format!("{what} in {shown}")))?;

        let build_id = export.index.build_id.as_str();
        let differs = |what: &str, found: Option<String>| match found {
            Some(found) if found == build_id => None,
            Some(found) => Some(format!(
                "Expected build ID {build_id} of catalog, found {found} in {what}"
            )),
            None => Some(format!("Missing build ID in {what}")),
        };
        let mut errors = Vec::new();
        if !flash::has_start(&flash) {
            errors.push(format!("Missing start of program in {shown}"));
        }
        errors.extend(differs("program", flash::build_id(&flash[..split])));
        let internal = Internal::from_flash(&flash[split..])?;
        let internal = internal.ok_or_else(|| refused(format!("Missing /int in {shown}")))?;
        errors.extend(differs("/int/modules/build.id", internal.build_id()));
        for (name, file) in export.netlists() {
            if internal.file(name) != Some(&file.bytes) {
                errors.push(format!("Expected /int/{name} as in catalog"));
            }
        }
        if internal.board() != export.board {
            errors.push("Expected /int/board.nfboard as in catalog".to_owned());
        }
        if !errors.is_empty() {
            let errors = errors.into_iter();
            return Err(Failure::Refused(
                errors
                    .map(|text| format!("[deployment error]: {text}"))
                    .collect(),
            ));
        }
        internal.check(&catalog).map_err(|mut messages| {
            messages.push("[deployment error]: Unusable /int in deployment".to_owned());
            Failure::Refused(messages)
        })?;
        Ok(Self {
            path: path.to_owned(),
            catalog,
            layout,
            flash,
            split,
            internal,
        })
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    pub fn target(&self) -> &str {
        export(&self.catalog).index.target.as_str()
    }

    pub fn build_id(&self) -> &str {
        export(&self.catalog).index.build_id.as_str()
    }

    /// Returns the name of the board, if the deployment has one.
    pub fn board(&self) -> Option<&str> {
        let board = export(&self.catalog).board.as_ref();
        board.map(|board| board.name.as_str())
    }

    /// Returns the content of the region of `/int` in a flash with the layout.
    pub fn internal_region<'a>(&self, flash: &'a [u8]) -> &'a [u8] {
        &flash[self.split..]
    }

    /// Returns the content of the flash after an update that replaces `/int`.
    pub fn whole(&self) -> Vec<u8> {
        self.flash.clone()
    }

    /// Returns the content of the flash after an update that keeps the region
    /// of `/int` of `current`.
    pub fn with_internal_of(&self, current: &[u8]) -> Vec<u8> {
        [&self.flash[..self.split], self.internal_region(current)].concat()
    }
}

fn export(catalog: &Catalog) -> &Export {
    match catalog {
        Catalog::Export(export) => export,
        Catalog::Loose(_) => unreachable!("catalog directory was read"),
    }
}

/// Returns the content of the flash. The error is the start of a headline.
fn place(records: &hex::Records, layout: &Layout) -> Result<Vec<u8>, String> {
    let mut flash: Vec<Option<u8>> = vec![None; layout.size()];
    for (address, data) in records {
        let outside = || format!("Data at 0x{address:08x} outside of flash");
        let start = address.checked_sub(layout.origin()).ok_or_else(outside)? as usize;
        let part = flash
            .get_mut(start..start + data.len())
            .ok_or_else(outside)?;
        for (place, &byte) in part.iter_mut().zip(data) {
            if place.replace(byte).is_some() {
                return Err(format!("Repeated data at 0x{address:08x}"));
            }
        }
    }
    Ok(flash.into_iter().map(|byte| byte.unwrap_or(0xff)).collect())
}
