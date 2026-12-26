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

//! Catalog directory that the firmware build writes.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::slice;

use super::board::{self, Board};
use super::hardware::Hardware;
use super::index::Index;
use super::module::Modules;
use super::units::{self, Units};
use super::{Catalog, finish, parse_all, read_chips, read_modules, read_peripheral_types};
use crate::diagnostic::{Diagnostic, at_start};
use crate::format::{FileKind, Format};
use crate::netlist::{Directory, Files, ReadError, SourceFile};
use crate::reader::{CATALOG, IO, Location, ParsedFile, diagnostic};
use crate::schema;

/// Name of the index in a catalog directory.
pub const INDEX_FILE: &str = "catalog.nfcat";

/// Content of a catalog directory.
#[derive(Debug, Clone, PartialEq)]
pub struct Export {
    pub index: Index,
    pub board: Option<Board>,
    pub units: Units,
    pub modules: Modules,
    pub hardware: Hardware,
    /// Boot file of the device.
    pub boot: SourceFile,
    /// `per` lines of the board that a configuration starts from.
    pub defaults: Option<SourceFile>,
}

/// Files of a directory tree that can be listed.
pub trait Listing: Files {
    /// Returns the names of the files directly in `directory`, in any order.
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError>;
}

impl Listing for BTreeMap<String, Vec<u8>> {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        let below: Vec<&str> = if directory.is_empty() {
            self.keys().map(String::as_str).collect()
        } else {
            let inner = |path: &'_ String| -> Option<usize> {
                let rest = path.strip_prefix(directory)?;
                rest.starts_with('/').then_some(directory.len() + 1)
            };
            let paths = self.keys();
            paths
                .filter_map(|path| inner(path).map(|start| &path[start..]))
                .collect()
        };
        if below.is_empty() && !directory.is_empty() {
            return Err(ReadError::Missing);
        }
        let names = below.into_iter().filter(|path| !path.contains('/'));
        Ok(names.map(str::to_owned).collect())
    }
}

impl Listing for Directory {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        let error = |error: io::Error| match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => ReadError::Missing,
            _ => ReadError::Unreadable,
        };
        let mut names = Vec::new();
        for entry in fs::read_dir(self.0.join(directory)).map_err(error)? {
            let entry = entry.map_err(error)?;
            // A name that is not UTF-8 is not one of a catalog.
            if entry.path().is_file()
                && let Ok(name) = entry.file_name().into_string()
            {
                names.push(name);
            }
        }
        Ok(names)
    }
}

/// Files of a catalog, as the table of the format lists them.
pub(crate) struct Sources {
    index: SourceFile,
    board: Option<SourceFile>,
    boot: SourceFile,
    defaults: Option<SourceFile>,
    units: SourceFile,
    modules: Vec<SourceFile>,
    types: Vec<SourceFile>,
    chip: SourceFile,
}

/// Parsed [`Sources`].
pub(crate) struct ParsedSources<'s> {
    sources: &'s Sources,
    index: ParsedFile<'s>,
    board: Option<ParsedFile<'s>>,
    units: ParsedFile<'s>,
    modules: Vec<ParsedFile<'s>>,
    types: Vec<ParsedFile<'s>>,
    chip: ParsedFile<'s>,
}

/// Items of a project file that name a catalog.
#[derive(Debug)]
pub(crate) struct Origin {
    /// Place of a missing file.
    pub(crate) node: Location,
    /// Place of an unreadable file.
    pub(crate) path: Location,
}

impl Catalog {
    /// Reads a catalog directory. Other files of the directory are ignored.
    pub fn export(files: &impl Listing) -> Result<Self, Vec<Diagnostic>> {
        let sources = Sources::collect(files, None)?;
        let export = sources.parse()?.read()?;
        Ok(Self::Export(Box::new(export)))
    }
}

impl Sources {
    /// Returns every file.
    pub(crate) fn files(&self) -> impl Iterator<Item = &SourceFile> {
        let single = [&self.index, &self.boot, &self.units, &self.chip];
        let optional = self.board.iter().chain(&self.defaults);
        let lists = self.modules.iter().chain(&self.types);
        single.into_iter().chain(optional).chain(lists)
    }

    /// Parses the description files.
    pub(crate) fn parse(&self) -> Result<ParsedSources<'_>, Vec<Diagnostic>> {
        let mut errors = Vec::new();
        let [index, units, chip] =
            [&self.index, &self.units, &self.chip].map(|file| parse_all([file], &mut errors).pop());
        let board = parse_all(&self.board, &mut errors).pop();
        let modules = parse_all(&self.modules, &mut errors);
        let types = parse_all(&self.types, &mut errors);
        let parsed = match (index, units, chip) {
            (Some(index), Some(units), Some(chip)) => Some(ParsedSources {
                sources: self,
                index,
                board,
                units,
                modules,
                types,
                chip,
            }),
            _ => None,
        };
        finish(parsed, errors)
    }
}

impl ParsedSources<'_> {
    /// Checks and reads the nodes of the files.
    pub(crate) fn read(&self) -> Result<Export, Vec<Diagnostic>> {
        let mut errors = Vec::new();
        let index: Option<Index> = schema::read(&self.index, &mut errors);
        let board = self.board.as_ref();
        let board = board.and_then(|file| board::read(file, &mut errors));
        let units = units::read(&self.units, &mut errors);
        let modules = read_modules(&self.modules, units.as_ref(), &mut errors);
        let types = read_peripheral_types(&self.types, &mut errors);
        let (Some(index), Some(units), true) = (index, units, errors.is_empty()) else {
            return finish(None, errors);
        };

        let target = &index.target;
        if let Some((board, place)) = &board
            && *target != board.target.as_str()
        {
            let headline = format!(
                "Expected target {target}, found {}",
                nf_kdl::Shown(&board.target)
            );
            errors.push(diagnostic(place, CATALOG, headline));
        }
        let read = read_chips(slice::from_ref(&self.chip), &types, &mut errors);
        let hardware = read.iter().find_map(|file| file.hardware(target));
        if hardware.is_none() && !read.is_empty() {
            let headline = format!("Unknown chip {target}");
            errors.push(diagnostic(&self.chip.location(), CATALOG, headline));
        }
        let export = hardware.map(|hardware| Export {
            index,
            board: board.map(|(board, _)| board),
            units,
            modules,
            hardware,
            boot: self.sources.boot.clone(),
            defaults: self.sources.defaults.clone(),
        });
        finish(export, errors)
    }
}

impl Sources {
    /// Reads the files. Errors of the directory are reported at `origin`, or
    /// without one at the start of the file at fault or of the index.
    pub(crate) fn collect(
        files: &impl Listing,
        origin: Option<&Origin>,
    ) -> Result<Self, Vec<Diagnostic>> {
        let mut collector = Collector {
            files,
            origin,
            errors: Vec::new(),
        };
        let index = collector.required(INDEX_FILE);
        let board = collector.optional("board.nfboard");
        let boot = collector.required("int/boot.nfnet");
        let defaults = collector.optional("int/defaults.nfnet");
        let units = collector.required("units.nfunits");
        let modules = collector.all("modules", Format::Modules);
        if modules.is_empty() {
            collector.missing("modules/*.nfmod");
        }
        let types = collector.all("hw", Format::Peripherals);
        let mut chips = collector.all("hw", Format::Chip);
        match chips.len() {
            0 => collector.missing("hw/*.nfchip"),
            1 => {}
            count => {
                let headline = format!("Expected one .nfchip file, found {count}");
                collector.error(headline);
            }
        }
        let errors = collector.errors;
        let sources = match (index, boot, units, chips.pop()) {
            (Some(index), Some(boot), Some(units), Some(chip)) => Some(Self {
                index,
                board,
                boot,
                defaults,
                units,
                modules,
                types,
                chip,
            }),
            _ => None,
        };
        finish(sources, errors)
    }
}

struct Collector<'a, F> {
    files: &'a F,
    origin: Option<&'a Origin>,
    errors: Vec<Diagnostic>,
}

impl<F: Listing> Collector<'_, F> {
    /// Reports an error of the directory.
    fn error(&mut self, headline: String) {
        self.errors.push(match self.origin {
            Some(origin) => diagnostic(&origin.node, CATALOG, headline),
            None => at_start(self.files.name(INDEX_FILE), CATALOG, headline),
        });
    }

    fn missing(&mut self, path: &str) {
        self.error(format!("Missing file {path}"));
    }

    fn unreadable(&mut self, path: &str) {
        let path = self.files.name(path);
        let headline = format!("Cannot read {}", nf_kdl::Shown(&path));
        self.errors.push(match self.origin {
            Some(origin) => diagnostic(&origin.path, IO, headline),
            None => at_start(path, IO, headline),
        });
    }

    fn optional(&mut self, path: &str) -> Option<SourceFile> {
        match self.files.read(path) {
            Ok(bytes) => Some(SourceFile {
                name: self.files.name(path),
                bytes,
            }),
            Err(ReadError::Missing) => None,
            Err(ReadError::Unreadable) => {
                self.unreadable(path);
                None
            }
        }
    }

    fn required(&mut self, path: &str) -> Option<SourceFile> {
        let errors = self.errors.len();
        let file = self.optional(path);
        if file.is_none() && self.errors.len() == errors {
            self.missing(path);
        }
        file
    }

    /// Returns the files of a directory in a format, sorted by name.
    fn all(&mut self, directory: &str, format: Format) -> Vec<SourceFile> {
        let mut names = match self.files.list(directory) {
            Ok(names) => names,
            Err(ReadError::Missing) => Vec::new(),
            Err(ReadError::Unreadable) => {
                self.unreadable(directory);
                Vec::new()
            }
        };
        names.retain(|name| FileKind::of_path(name) == Some(FileKind::Kdl(format)));
        names.sort_unstable();
        let mut files = Vec::new();
        for name in names {
            files.extend(self.optional(&format!("{directory}/{name}")));
        }
        files
    }
}
