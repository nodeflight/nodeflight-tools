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

//! Description files without the index of a catalog.

use super::chip::ChipFile;
use super::module::Modules;
use super::nearest::TypesOfFamilies;
use super::units::{self, Units};
use super::{Catalog, Loose, finish, parse_all, read_chips, read_modules};
use crate::diagnostic::{Diagnostic, at_start};
use crate::format::Format;
use crate::netlist::SourceFile;
use crate::reader::{CATALOG, FORMAT, ParsedFile, diagnostic};

/// Content of description files, for every target.
#[derive(Debug)]
pub struct Descriptions {
    units: Option<Units>,
    modules: Option<Modules>,
    chips: Vec<ChipFile>,
}

impl Descriptions {
    /// Suffixes of the files, without the dot.
    pub const SUFFIXES: [&str; 4] = [
        Format::Modules.suffix(),
        Format::Units.suffix(),
        Format::Peripherals.suffix(),
        Format::Chip.suffix(),
    ];

    /// Reads description files, such as those below the source directory of
    /// the firmware or in `/int/modules` of a device. The suffix of a name
    /// gives the format.
    ///
    /// Without a units file, the names of quantities are not checked. The files of several
    /// families can describe peripheral types of one name: a chip file uses those of the
    /// deepest directory that contains it and them, and none that are nearer to another
    /// chip file.
    pub fn read(files: &[SourceFile]) -> Result<Self, Vec<Diagnostic>> {
        let mut files: Vec<&SourceFile> = files.iter().collect();
        files.sort_by(|a, b| a.name.cmp(&b.name));
        let suffix = |file: &SourceFile| {
            let parts = file.name.rsplit_once('.');
            parts.map_or(String::new(), |(_, suffix)| suffix.to_owned())
        };
        let mut errors = Vec::new();
        for file in &files {
            let suffix = suffix(file);
            if !Self::SUFFIXES.contains(&suffix.as_str()) {
                let headline = format!("Unknown suffix .{}", nf_kdl::Shown(&suffix));
                errors.push(at_start(file.name.clone(), FORMAT, headline));
            }
        }
        let [modules, units, types, chips] = Self::SUFFIXES.map(|kind| {
            let of_kind = files.iter().copied().filter(|file| suffix(file) == kind);
            parse_all(of_kind, &mut errors)
        });
        if let Some(second) = units.get(1) {
            let headline = format!("Expected one .nfunits file, found {}", units.len());
            errors.push(diagnostic(&second.location(), CATALOG, headline));
        }
        if !errors.is_empty() {
            return finish(None, errors);
        }

        let units = units.first().map(|file| units::read(file, &mut errors));
        // The names of a file with an error are not known.
        let units = units.flatten();
        let modules = read_modules(&modules, units.as_ref(), &mut errors);
        let paths = chips.iter().map(ParsedFile::path).collect();
        let mut types = TypesOfFamilies::read(&types, paths, &mut errors);
        let types: Vec<_> = chips
            .iter()
            .map(|chip| types.of_chip(chip.path(), &mut errors))
            .collect();
        if !errors.is_empty() {
            return finish(None, errors);
        }
        let chips = read_chips(chips.iter().zip(&types), &mut errors);
        let result = Self {
            units,
            modules: (!modules.is_empty()).then_some(modules),
            chips,
        };
        finish(Some(result), errors)
    }

    /// Returns the names of the targets, sorted.
    pub fn targets(&self) -> Vec<&str> {
        let chips = self.chips.iter().flat_map(ChipFile::targets);
        let mut targets: Vec<&str> = chips.map(|(name, _)| name).collect();
        targets.sort_unstable();
        targets
    }

    /// Returns the catalog for one target, or without the peripherals for
    /// `None`. Returns `None` for an unknown target.
    pub fn into_catalog(self, target: Option<&str>) -> Option<Catalog> {
        let hardware = match target {
            Some(target) => Some(self.chips.iter().find_map(|file| file.hardware(target))?),
            None => None,
        };
        Some(Catalog::Loose(Loose {
            units: self.units,
            modules: self.modules,
            hardware,
        }))
    }
}
