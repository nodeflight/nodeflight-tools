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

//! Comparison of the catalog of a project with the one of a firmware build.

use std::collections::{BTreeMap, BTreeSet};

use super::export::{INDEX_FILE, Listing};
use super::index::Index;
use crate::format::{FileKind, Format};
use crate::netlist::SourceFile;
use crate::schema::types::{CommitTime, Word};

/// Descriptions that a newer firmware build has in place of those of a catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewerDescriptions {
    /// Time of the commit of the build.
    build: CommitTime,
    /// The same for the catalog. Firmware before the time was recorded has none.
    catalog: Option<CommitTime>,
    differences: BTreeMap<Part, BTreeSet<String>>,
}

/// Part of the descriptions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Modules,
    Symbols,
    Hardware,
    Quantities,
}

impl Part {
    /// Returns the name for the user.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Modules => "modules",
            Self::Symbols => "symbols",
            Self::Hardware => "hardware",
            Self::Quantities => "quantities",
        }
    }

    /// Returns the part that a file of a catalog belongs to; `None` for a file without
    /// descriptions.
    fn of(name: &str) -> Option<Self> {
        match FileKind::of_path(name)? {
            FileKind::Kdl(Format::Modules) => Some(Self::Modules),
            FileKind::Kdl(Format::Symbols) => Some(Self::Symbols),
            FileKind::Kdl(Format::Peripherals | Format::Chip) => Some(Self::Hardware),
            FileKind::Kdl(Format::Units) => Some(Self::Quantities),
            _ => None,
        }
    }
}

impl NewerDescriptions {
    /// Compares a catalog with the one that a firmware build has for its deployment, which
    /// `build` returns.
    ///
    /// `None` when the build is not newer or has the same descriptions. The same holds for a
    /// build without a time, since nothing tells its age, and for a catalog with a part that
    /// cannot be read, such as that of a build that runs.
    pub fn find<C: Listing, B: Listing>(
        catalog: &C,
        build: impl FnOnce(&Word) -> B,
    ) -> Option<Self> {
        let index = read_index(catalog)?;
        let build = build(&index.deployment);
        let newer = read_index(&build)?;
        let time = newer.time?;
        let is_same = index.commit == newer.commit || index.deployment != newer.deployment;
        if is_same || index.time.as_ref().is_some_and(|own| *own >= time) {
            return None;
        }
        let differences = differences(&descriptions(catalog)?, &descriptions(&build)?);
        (!differences.is_empty()).then_some(Self {
            build: time,
            catalog: index.time,
            differences,
        })
    }

    /// Returns the headline of a finding.
    pub fn headline(&self) -> String {
        let build = &self.build;
        let Some(catalog) = &self.catalog else {
            let build = build.day();
            return format!(
                "Newer descriptions in firmware build of {build}, catalog without date"
            );
        };
        if build.day() == catalog.day() {
            let (day, build, catalog) = (build.day(), build.time_of_day(), catalog.time_of_day());
            return format!(
                "Newer descriptions in firmware build of {day} {build} UTC, catalog of {catalog} UTC"
            );
        }
        format!(
            "Newer descriptions in firmware build of {}, catalog of {}",
            build.day(),
            catalog.day()
        )
    }

    /// Returns the files that differ or that only one side has, by their names without the
    /// suffix.
    pub fn differences(&self) -> impl Iterator<Item = (Part, &BTreeSet<String>)> {
        self.differences.iter().map(|(part, names)| (*part, names))
    }
}

/// Files of descriptions by their paths in the catalog.
type Contents = BTreeMap<String, Vec<u8>>;

fn read_index(files: &impl Listing) -> Option<Index> {
    let bytes = files.read(INDEX_FILE).ok()?;
    let name = INDEX_FILE.to_owned();
    Index::parse(&SourceFile { name, bytes }).ok()
}

fn descriptions(files: &impl Listing) -> Option<Contents> {
    let mut paths = vec!["units.nfunits".to_owned()];
    for directory in ["modules", "hw"] {
        let names = files.list(directory).ok()?.into_iter();
        let names = names.filter(|name| Part::of(name).is_some());
        paths.extend(names.map(|name| format!("{directory}/{name}")));
    }
    let read = |path: String| {
        let bytes = files.read(&path).ok()?;
        Some((path, bytes))
    };
    paths.into_iter().map(read).collect()
}

fn differences(a: &Contents, b: &Contents) -> BTreeMap<Part, BTreeSet<String>> {
    let mut found: BTreeMap<Part, BTreeSet<String>> = BTreeMap::new();
    let paths: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    for path in paths
        .into_iter()
        .filter(|path| a.get(*path) != b.get(*path))
    {
        let name = path.rsplit('/').next().unwrap_or_default();
        let stem = name.split_once('.').map_or(name, |(stem, _)| stem);
        if let Some(part) = Part::of(path) {
            found.entry(part).or_default().insert(stem.to_owned());
        }
    }
    found
}
