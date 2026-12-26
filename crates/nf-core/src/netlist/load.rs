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

//! Load of a configuration: a start file and the files that it includes.

use std::collections::{BTreeSet, VecDeque};

use nf_kdl::{LineIndex, Span};

use super::MAX_QUEUED_FILES;
use super::check::Checker;
use super::fault::{Fault, FaultKind};
use super::files::{DeviceDirectory, Located, PathMap, SourceFile};
use super::instruction::{Instruction, VarValue};
use super::parser::{Netlist, Word};
use crate::catalog::Catalog;
use crate::diagnostic::{self, Diagnostic};
use crate::digest::Digest;

/// Outcome of a load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Load {
    /// Every file loaded.
    Complete(Loaded),
    /// The device cannot open the file `path`, which an `inc` line names. It
    /// loads no further file; the files before are in `loaded`.
    Stopped { loaded: Loaded, path: String },
    /// The configuration has errors, sorted for output.
    Failed(Vec<Diagnostic>),
}

/// Files of a load without errors, in the order of the load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    files: Vec<LoadedFile>,
}

/// File of a load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedFile {
    /// Path of the file in diagnostics.
    pub name: String,
    /// Path on the device, as the `inc` line has it; `None` for the start file.
    pub device_path: Option<String>,
    pub netlist: Netlist,
}

impl Loaded {
    /// Returns the files. A file that is included twice is there twice.
    pub fn files(&self) -> &[LoadedFile] {
        &self.files
    }

    /// Returns the canonical stream of the executed lines.
    pub fn canonical_stream(&self) -> String {
        let streams = self.files.iter().map(|f| f.netlist.canonical_stream());
        streams.collect()
    }

    /// Computes the digest that the device reports for its configuration.
    pub fn config_digest(&self) -> Digest {
        Digest::of(self.canonical_stream())
    }

    /// Returns name and value of every `var` line, in the order of the load.
    pub fn vars(&self) -> impl Iterator<Item = (&str, VarValue)> {
        let statements = self.files.iter().flat_map(|f| f.netlist.statements());
        statements.filter_map(|statement| match statement.instruction() {
            Ok(Instruction::Var { name, value }) => Some((name.value.as_str(), value)),
            _ => None,
        })
    }

    /// Returns the module types that the configuration uses.
    pub fn module_types(&self) -> BTreeSet<&str> {
        let statements = self.files.iter().flat_map(|f| f.netlist.statements());
        let types = statements.filter_map(|statement| match statement.instruction() {
            Ok(Instruction::Mod { module, .. }) => Some(module.value.as_str()),
            _ => None,
        });
        types.collect()
    }

    /// Computes the digest that the device reports for its parameters until
    /// a value changes.
    pub fn param_digest(&self) -> Digest {
        let mut vars: Vec<_> = self.vars().collect();
        vars.sort_by_key(|(name, _)| *name);
        let mut data = Vec::new();
        for (name, value) in vars {
            let (kind, bytes) = value.encode();
            data.extend_from_slice(name.as_bytes());
            data.extend_from_slice(&[0, kind]);
            data.extend_from_slice(&bytes);
        }
        Digest::of(data)
    }
}

/// Loads a configuration from its start file, as the device does.
///
/// A missing file below `/int` is an error, since the firmware image holds
/// these files. The load stops at a file below `/ext` that has no source, and
/// at a missing file of any other directory. A directory other than `/ext`
/// without a source is an error.
pub fn load(start: SourceFile, map: &PathMap<'_>) -> Load {
    let walk = walk(start, map, Unavailable::EndsLoad, None);
    let loaded = Loaded { files: walk.files };
    match walk.end {
        _ if !walk.diagnostics.is_empty() => Load::Failed(walk.diagnostics),
        End::QueueEmpty => Load::Complete(loaded),
        End::At(path) => Load::Stopped { loaded, path },
    }
}

/// Checks a start file and the files that it includes. Returns the
/// diagnostics, sorted for output.
///
/// A missing file is an error. A file of a directory without a source is left
/// out, and the check continues with the next one.
///
/// With a catalog, module types, their arguments, peripherals, resources,
/// links and schedules are checked as well, as far as the catalog describes
/// them. After a file that is left out, a name that no line defines is not an
/// error.
pub fn check(start: SourceFile, map: &PathMap<'_>, catalog: Option<&Catalog>) -> Vec<Diagnostic> {
    inspect(start, map, catalog).diagnostics
}

/// Files of a load that may have errors, with what [`check`] finds in them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inspection {
    /// Files that were read, in the order of the load. A file that is included
    /// twice is there twice.
    pub files: Vec<LoadedFile>,
    /// Sorted for output.
    pub diagnostics: Vec<Diagnostic>,
}

/// Checks a start file as [`check`] does, and returns the files as well.
pub fn inspect(start: SourceFile, map: &PathMap<'_>, catalog: Option<&Catalog>) -> Inspection {
    let walk = walk(start, map, Unavailable::Skipped, catalog);
    Inspection {
        files: walk.files,
        diagnostics: walk.diagnostics,
    }
}

/// Meaning of a file that is not available.
#[derive(Clone, Copy)]
enum Unavailable {
    EndsLoad,
    Skipped,
}

/// Result of [`walk`].
struct Walk {
    files: Vec<LoadedFile>,
    /// Sorted for output.
    diagnostics: Vec<Diagnostic>,
    end: End,
}

/// End of a [`walk`].
enum End {
    QueueEmpty,
    /// Path of the file at which the device stops.
    At(String),
}

/// `inc` line whose file waits in the queue.
struct Include {
    path: String,
    /// Of the path in the including file.
    span: Span,
    /// Index of the including file.
    parent: usize,
}

/// Loads the files breadth first, as the queue of the loader does.
fn walk(
    start: SourceFile,
    map: &PathMap<'_>,
    unavailable: Unavailable,
    catalog: Option<&Catalog>,
) -> Walk {
    let mut checker = Checker::new(catalog);
    let mut files: Vec<LoadedFile> = Vec::new();
    // Per file the line that includes it; `None` for the start file.
    let mut origins: Vec<Option<Include>> = Vec::new();
    let mut faults: Vec<(usize, Fault)> = Vec::new();
    let mut queue: VecDeque<Include> = VecDeque::new();
    let mut next = Some((start, None));
    let mut end = End::QueueEmpty;

    loop {
        if let Some((source, origin)) = next.take() {
            let index = files.len();
            let device_path = origin
                .as_ref()
                .map(|include: &Include| include.path.clone());
            origins.push(origin);
            let netlist = Netlist::parse(source.bytes);
            let mut found = Vec::new();
            checker.file(&netlist, &mut found, |path| {
                // Without this check, a file that includes itself loads forever.
                if includes(&origins, index, &path.value) {
                    return Err(path.fault(FaultKind::RecursiveInclude));
                }
                if queue.len() == MAX_QUEUED_FILES {
                    return Err(path.fault(|_| FaultKind::QueueFull));
                }
                queue.push_back(Include::new(path, index));
                Ok(())
            });
            faults.extend(found.into_iter().map(|fault| (index, fault)));
            files.push(LoadedFile {
                name: source.name,
                device_path,
                netlist,
            });
        }
        let Some(include) = queue.pop_front() else {
            break;
        };
        let is_error = match (map.locate(&include.path), unavailable) {
            (Located::Found(source), _) => {
                next = Some((source, Some(include)));
                continue;
            }
            (Located::Unreadable, _) | (Located::Missing { .. }, Unavailable::Skipped) => true,
            (Located::Unmapped { .. }, Unavailable::Skipped) => false,
            (Located::Missing { directory }, Unavailable::EndsLoad)
                if directory != DeviceDirectory::internal() =>
            {
                end = End::At(include.path);
                break;
            }
            (Located::Unmapped { directory }, Unavailable::EndsLoad)
                if directory == DeviceDirectory::external() =>
            {
                end = End::At(include.path);
                break;
            }
            (Located::Missing { .. } | Located::Unmapped { .. }, Unavailable::EndsLoad) => true,
        };
        checker.skip_file();
        if is_error {
            let fault = Fault {
                kind: FaultKind::CannotRead(include.path),
                span: include.span,
            };
            faults.push((include.parent, fault));
        }
    }

    Walk {
        diagnostics: diagnostics(&files, &faults),
        files,
        end,
    }
}

impl Include {
    fn new(path: &Word, parent: usize) -> Self {
        Self {
            path: path.value.clone(),
            span: path.span,
            parent,
        }
    }
}

/// Returns whether `path` is the file `index` or one of the files through
/// which it was included.
fn includes(origins: &[Option<Include>], index: usize, path: &str) -> bool {
    let mut current = origins[index].as_ref();
    while let Some(include) = current {
        if include.path == path {
            return true;
        }
        current = origins[include.parent].as_ref();
    }
    false
}

fn diagnostics(files: &[LoadedFile], faults: &[(usize, Fault)]) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::with_capacity(faults.len());
    for (index, file) in files.iter().enumerate() {
        let lines = LineIndex::new(file.netlist.source());
        let own = faults.iter().filter(|(of, _)| *of == index);
        diagnostics.extend(own.map(|(_, fault)| fault.to_diagnostic(&file.name, &lines)));
    }
    diagnostic::sort(&mut diagnostics);
    diagnostics
}
