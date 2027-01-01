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

//! Peripheral types of each chip file in a source tree with several families.

use std::collections::BTreeSet;
use std::path::Path;

use super::peripheral::{self, Declaration, Declarations};
use crate::diagnostic::Diagnostic;
use crate::reader::{CATALOG, ParsedFile, diagnostic};

/// Types of every family, and the chip files that they are for.
pub(super) struct TypesOfFamilies<'a> {
    types: Vec<Declaration>,
    /// Paths of the chip files.
    chips: Vec<&'a str>,
    /// Places of the types that are already reported as duplicates.
    reported: BTreeSet<usize>,
}

impl<'a> TypesOfFamilies<'a> {
    /// Reads the types of all files, sorted by path.
    pub(super) fn read(
        types: &[ParsedFile<'_>],
        chips: Vec<&'a str>,
        errors: &mut Vec<Diagnostic>,
    ) -> Self {
        let read = |file| peripheral::read(file, errors).unwrap_or_default();
        Self {
            types: types.iter().flat_map(read).collect(),
            chips,
            reported: BTreeSet::new(),
        }
    }

    /// Returns the types for the chip file at the path `chip`.
    ///
    /// Of several types with one name, the one with the greatest [`family_depth`] counts,
    /// and two at the same depth are an error.
    pub(super) fn of_chip(&mut self, chip: &str, errors: &mut Vec<Diagnostic>) -> Declarations {
        let mut result = Declarations::new();
        for (index, declaration) in self.types.iter().enumerate() {
            let location = &declaration.peripheral.location;
            let chips = self.chips.iter().copied();
            let Some(depth) = family_depth(chip, chips, &location.path) else {
                continue;
            };
            let name = &declaration.peripheral.name;
            let other = result
                .get(name)
                .map(|other| &other.peripheral.location.path);
            let Some(other) = other else {
                result.insert(name.clone(), declaration.clone());
                continue;
            };
            let other_depth = common_depth(chip, other);
            if other_depth < depth {
                result.insert(name.clone(), declaration.clone());
            } else if other_depth == depth && self.reported.insert(index) {
                let headline = format!("Duplicate peripheral {name}, also {other}");
                errors.push(diagnostic(location, CATALOG, headline));
            }
        }
        result
    }
}

/// Returns how near the peripheral types of the file `types` are to the file `path`, as the
/// number of directories that contain both.
///
/// Types that are nearer to one of the chip files `chips` than to `path` belong to the
/// family of that one and give `None`. Of several types with one name, the one with the
/// greatest depth is the type of the family.
pub fn family_depth<'a>(
    path: &str,
    chips: impl IntoIterator<Item = &'a str>,
    types: &str,
) -> Option<usize> {
    let depth = common_depth(path, types);
    let mut depths = chips.into_iter().map(|chip| common_depth(chip, types));
    depths.all(|other| other <= depth).then_some(depth)
}

/// Returns the number of directories from the start of two paths that contain both files.
fn common_depth(a: &str, b: &str) -> usize {
    let directories = |path| Path::new(path).parent().map(Path::components);
    let (Some(a), Some(b)) = (directories(a), directories(b)) else {
        return 0;
    };
    a.zip(b).take_while(|(a, b)| a == b).count()
}
