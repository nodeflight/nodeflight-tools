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

//! Catalogs: what a firmware offers to configurations.
//!
//! Readers of the description files of `nodeflight-fw` with the checks of its
//! build, and of the index of an exported catalog. The errors are diagnostics
//! at the item at fault; one run reports every error that does not follow
//! from another.
//!
//! ```
//! use nf_core::catalog::Descriptions;
//! use nf_core::netlist::SourceFile;
//!
//! let file = SourceFile {
//!     name: "gain.nfmod".to_owned(),
//!     bytes: br#"
//! nodeflight-modules version=1
//! module gain {
//!     doc "Scales a value"
//!     arg k kind=const type=float quantity="1" { doc "Factor" }
//!     output y type=float quantity="1" { doc "Scaled value" }
//! }
//! "#
//!     .to_vec(),
//! };
//! let descriptions = Descriptions::read(&[file]).expect("description is valid");
//! let catalog = descriptions.into_catalog(None).expect("no target is asked for");
//! let modules = catalog.modules().expect("a module is described");
//! assert_eq!(modules.get("gain").map(|m| m.arguments.len()), Some(1));
//! ```

mod board;
mod chip;
mod compare;
mod export;
mod family;
mod hardware;
mod index;
mod loose;
mod measure;
mod memory;
mod module;
mod nearest;
mod newer;
mod peripheral;
mod quantity;
mod range;
mod resource;
mod sharing;
pub mod symbol;
mod units;

use std::collections::BTreeMap;

pub use board::Board;
pub(crate) use export::components;
pub use export::{Export, INDEX_FILE, Listing};
pub(crate) use export::{Origin, Sources};
pub use hardware::{Hardware, Instance, Resource, Shared};
pub use index::Index;
pub use loose::Descriptions;
pub(crate) use measure::ANGULAR_VELOCITY;
pub use measure::{DisplayUnit, EntryError, Measure};
pub use memory::Flash;
pub use module::{
    Argument, ArgumentKind, Class, Constant, DIVIDER_FACTOR, DIVIDER_MODULE, Direction, Divider,
    Least, LinkType, Module, Modules, Numeric, Omission, Operand, Output, PeripheralFilter,
    PeripheralRequest, Presence, PulseMode, PulseRate, PulseRequest, Rate, RateSource,
    SchedulePort, Signal, TopRole, ValueType, VectorSize,
};
pub use nearest::family_depth;
pub use newer::{NewerDescriptions, Part};
pub use peripheral::{InterfaceType, PeripheralType, ResourceKind, Slot};
pub use quantity::{Factor, Quantity};
pub use range::{Bounds, Number};
pub(crate) use sharing::Usage;
pub use sharing::{Demand, Mismatch};
pub use units::{Unit, Units};

pub use crate::reader::Location;

use crate::diagnostic::Diagnostic;
use crate::netlist::{SourceFile, Version};
use crate::reader::{self, ParsedFile, diagnostic};
use chip::ChipFile;
use peripheral::Declarations;
use symbol::{ParamLinks, Symbol};

/// What is known of a firmware.
#[derive(Debug, Clone, PartialEq)]
pub enum Catalog {
    /// Catalog directory that the firmware build writes.
    Export(Box<Export>),
    /// Description files, of a source tree or from a device.
    Loose(Loose),
}

/// Content of description files. A part is `None` when no file has it.
#[derive(Debug, Clone, PartialEq)]
pub struct Loose {
    units: Option<Units>,
    modules: Option<Modules>,
    hardware: Option<Hardware>,
}

impl Catalog {
    /// Returns the module types.
    pub fn modules(&self) -> Option<&Modules> {
        match self {
            Self::Export(export) => Some(&export.modules),
            Self::Loose(loose) => loose.modules.as_ref(),
        }
    }

    /// Returns the quantities.
    pub fn units(&self) -> Option<&Units> {
        match self {
            Self::Export(export) => Some(&export.units),
            Self::Loose(loose) => loose.units.as_ref(),
        }
    }

    /// Returns the peripherals of the target.
    pub fn hardware(&self) -> Option<&Hardware> {
        match self {
            Self::Export(export) => Some(&export.hardware),
            Self::Loose(loose) => loose.hardware.as_ref(),
        }
    }

    /// Returns the symbol of a block of the module `module` with `links`. `None`
    /// for a rectangle, as [`Export::symbol`]; description files without a catalog
    /// directory have no symbols.
    pub fn symbol(&self, module: &str, links: ParamLinks) -> Option<&Symbol> {
        match self {
            Self::Export(export) => export.symbol(module, links),
            Self::Loose(_) => None,
        }
    }

    /// Returns the warnings about the symbols, sorted.
    pub fn symbol_findings(&self) -> &[Diagnostic] {
        match self {
            Self::Export(export) => export.symbol_findings(),
            Self::Loose(_) => &[],
        }
    }

    /// Returns the newest version of a `begin` line that the firmware accepts.
    pub fn format_version(&self) -> Option<Version> {
        match self {
            Self::Export(export) => Some(export.index.format),
            Self::Loose(_) => None,
        }
    }
}

/// Reads the metadata of a board from an `.nfboard` file.
pub fn read_board(file: &SourceFile) -> Result<Board, Vec<Diagnostic>> {
    let file = ParsedFile::parse(file).map_err(|error| vec![error])?;
    let mut errors = Vec::new();
    let board = board::read(&file, &mut errors);
    finish(board.map(|(board, _)| board), errors)
}

/// Returns `result`, or the errors, sorted for output, when there are any.
fn finish<T>(result: Option<T>, mut errors: Vec<Diagnostic>) -> Result<T, Vec<Diagnostic>> {
    crate::diagnostic::sort(&mut errors);
    match result {
        Some(result) if errors.is_empty() => Ok(result),
        _ => Err(errors),
    }
}

fn parse_all<'s>(
    files: impl IntoIterator<Item = &'s SourceFile>,
    errors: &mut Vec<Diagnostic>,
) -> Vec<ParsedFile<'s>> {
    let mut result = Vec::new();
    for file in files {
        match ParsedFile::parse(file) {
            Ok(file) => result.push(file),
            Err(error) => errors.push(error),
        }
    }
    result
}

fn read_modules(
    files: &[ParsedFile<'_>],
    units: Option<&Units>,
    errors: &mut Vec<Diagnostic>,
) -> Modules {
    let mut result = Modules::default();
    for file in files {
        for module in module::read(file, units, errors).unwrap_or_default() {
            let place = module.location.clone();
            if let Err(other) = result.insert(module) {
                let (name, path) = (&other.name, &other.location.path);
                let headline = format!("Duplicate module {name}, also {path}");
                errors.push(diagnostic(&place, reader::CATALOG, headline));
            }
        }
    }
    result
}

fn read_peripheral_types(files: &[ParsedFile<'_>], errors: &mut Vec<Diagnostic>) -> Declarations {
    let mut result = Declarations::new();
    for file in files {
        for declaration in peripheral::read(file, errors).unwrap_or_default() {
            let peripheral = &declaration.peripheral;
            if let Some(other) = result.get(&peripheral.name) {
                let (name, path) = (&peripheral.name, &other.peripheral.location.path);
                let headline = format!("Duplicate peripheral {name}, also {path}");
                errors.push(diagnostic(&peripheral.location, reader::CATALOG, headline));
            } else {
                result.insert(peripheral.name.clone(), declaration);
            }
        }
    }
    result
}

/// Reads chip files, each with its peripheral types.
fn read_chips<'f>(
    files: impl IntoIterator<Item = (&'f ParsedFile<'f>, &'f Declarations)>,
    errors: &mut Vec<Diagnostic>,
) -> Vec<ChipFile> {
    let mut result = Vec::new();
    let mut chips: BTreeMap<String, Location> = BTreeMap::new();
    for (file, types) in files {
        let Some(file) = chip::read(file, types, errors) else {
            continue;
        };
        for (name, place) in file.targets() {
            if let Some(other) = chips.get(name) {
                let headline = format!("Duplicate chip {name}, also {}", other.path);
                errors.push(diagnostic(place, reader::CATALOG, headline));
            } else {
                chips.insert(name.to_owned(), place.clone());
            }
        }
        result.push(file);
    }
    result
}
