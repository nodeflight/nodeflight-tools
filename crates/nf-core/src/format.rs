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

//! File formats, their suffixes and their format nodes.

use crate::diagnostic::{Diagnostic, at_start};
use nf_kdl::Shown;

/// Kind of a file, which its suffix gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileKind {
    /// File in the KDL subset.
    Kdl(Format),
    /// Netlist, `.nfnet`.
    Netlist,
}

/// Format in the KDL subset, which the format node of a file names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Format {
    Project,
    Library,
    Graph,
    Hardware,
    Variables,
    Manifest,
    /// Index of a catalog.
    Catalog,
    Scenario,
    /// Module descriptions.
    Modules,
    /// Symbols of modules.
    Symbols,
    Units,
    /// Peripheral types.
    Peripherals,
    /// Chip family.
    Chip,
    Board,
}

impl FileKind {
    /// Every kind of file.
    pub const ALL: [Self; 15] = [
        Self::Kdl(Format::Project),
        Self::Kdl(Format::Library),
        Self::Kdl(Format::Graph),
        Self::Kdl(Format::Hardware),
        Self::Kdl(Format::Variables),
        Self::Kdl(Format::Manifest),
        Self::Kdl(Format::Catalog),
        Self::Kdl(Format::Scenario),
        Self::Kdl(Format::Modules),
        Self::Kdl(Format::Symbols),
        Self::Kdl(Format::Units),
        Self::Kdl(Format::Peripherals),
        Self::Kdl(Format::Chip),
        Self::Kdl(Format::Board),
        Self::Netlist,
    ];

    /// Returns the kind of the file at `path`; `None` when its suffix belongs
    /// to no format.
    pub fn of_path(path: &str) -> Option<Self> {
        let suffix = suffix(path);
        let mut kinds = Self::ALL.into_iter();
        kinds.find(|kind| Some(kind.suffix()) == suffix)
    }

    /// Returns the suffix without its dot.
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Kdl(format) => format.suffix(),
            Self::Netlist => "nfnet",
        }
    }
}

impl Format {
    /// Returns the suffix without its dot.
    pub const fn suffix(self) -> &'static str {
        self.names().0
    }

    /// Returns the name of the format node.
    pub const fn node(self) -> &'static str {
        self.names().1
    }

    /// Returns the newest version that the readers know. They know every version
    /// from 1.
    pub const fn newest_version(self) -> i32 {
        match self {
            Self::Modules => 2,
            Self::Project
            | Self::Library
            | Self::Graph
            | Self::Hardware
            | Self::Variables
            | Self::Manifest
            | Self::Catalog
            | Self::Scenario
            | Self::Symbols
            | Self::Units
            | Self::Peripherals
            | Self::Chip
            | Self::Board => 1,
        }
    }

    /// Returns the format with the format node `name`.
    pub fn of_node(name: &str) -> Option<Self> {
        let mut formats = FileKind::ALL.into_iter().filter_map(|kind| match kind {
            FileKind::Kdl(format) => Some(format),
            FileKind::Netlist => None,
        });
        formats.find(|format| format.node() == name)
    }

    const fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Project => ("nfproj", "nodeflight-project"),
            Self::Library => ("nflib", "nodeflight-library"),
            Self::Graph => ("nfgraph", "nodeflight-graph"),
            Self::Hardware => ("nfhw", "nodeflight-hw"),
            Self::Variables => ("nfvars", "nodeflight-vars"),
            Self::Manifest => ("nfman", "nodeflight-manifest"),
            Self::Catalog => ("nfcat", "nodeflight-catalog"),
            Self::Scenario => ("nfscen", "nodeflight-scenario"),
            Self::Modules => ("nfmod", "nodeflight-modules"),
            Self::Symbols => ("nfsym", "nodeflight-symbols"),
            Self::Units => ("nfunits", "nodeflight-units"),
            Self::Peripherals => ("nfperiph", "nodeflight-peripherals"),
            Self::Chip => ("nfchip", "nodeflight-hardware"),
            Self::Board => ("nfboard", "nodeflight-board"),
        }
    }
}

/// Returns the text after the last dot of the file name; `None` without one,
/// and for a file name that starts with its only dot.
pub fn suffix(path: &str) -> Option<&str> {
    let name = path.rsplit('/').next()?;
    let (stem, suffix) = name.rsplit_once('.')?;
    (!stem.is_empty()).then_some(suffix)
}

/// Builds the error of a file whose suffix belongs to no format.
pub fn unknown_suffix(path: &str) -> Diagnostic {
    suffix_error(path, "Unknown")
}

/// Builds the error of a file whose format a command does not take.
pub fn unsupported_suffix(path: &str) -> Diagnostic {
    suffix_error(path, "Unsupported")
}

fn suffix_error(path: &str, condition: &str) -> Diagnostic {
    let suffix = suffix(path).map_or("nothing".to_owned(), |text| format!(".{}", Shown(text)));
    let headline = format!("{condition} suffix {suffix}");
    at_start(path.to_owned(), "format error", headline)
}

#[cfg(test)]
mod tests {
    use super::{FileKind, Format};

    #[test]
    fn suffixes_and_format_nodes_name_one_format() {
        for kind in FileKind::ALL {
            let path = format!("a.b/c.{}", kind.suffix());
            assert_eq!(FileKind::of_path(&path), Some(kind));
            if let FileKind::Kdl(format) = kind {
                assert_eq!(Format::of_node(format.node()), Some(format));
            }
        }
        for path in ["", "nfnet", ".nfnet", "a/.nfproj", "a.nfnet/b", "a.nfnet~"] {
            assert_eq!(FileKind::of_path(path), None, "{path}");
        }
    }
}
