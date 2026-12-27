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

//! `nfutil catalog import`, and catalogs that a command copies.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use nf_core::Shown;
use nf_core::catalog::{Catalog, Export, INDEX_FILE, Listing, Location};
use nf_core::diagnostic::{self, Diagnostic, Severity, at_start};
use nf_core::model::ProjectPath;
use nf_core::netlist::{self, DeviceDirectory, Directory, PathMap, ReadError, SourceFile};

use crate::check::print_text;
use crate::cli::CatalogImportArgs;
use crate::tree::{self, CatalogTarget, Files};
use crate::{Failure, Status};

/// Checks the source, and replaces the catalog of the project by a copy. Warnings
/// about its symbols do not refuse it.
pub fn run(arguments: &CatalogImportArgs) -> Result<Status, Failure> {
    let target = &arguments.directory;
    let source = match read(&arguments.source)? {
        Ok(source) => source,
        Err(diagnostics) => {
            print_text(&diagnostics)?;
            return Ok(Status::Findings);
        }
    };
    match tree::read_catalog_target(target)? {
        CatalogTarget::Free => tree::create(target, &source.files)?,
        CatalogTarget::Catalog(old) => {
            if old != source.files {
                tree::replace_catalog(target, &old, &source.files)?;
            }
            print_text(&changes(target, old, source.files))?;
        }
    }
    print_text(source.export.symbol_findings())?;
    Ok(Status::Success)
}

/// Catalog without errors.
pub struct Source {
    pub export: Export,
    /// The files of the catalog, as they were checked.
    pub files: Files,
}

/// Reads and checks a catalog directory: its description files, and the
/// load of `/int`. The inner result holds its errors.
pub fn read(directory: &Path) -> Result<Result<Source, Vec<Diagnostic>>, Failure> {
    if !directory.is_dir() {
        return Err(Failure::Input(directory.to_owned()));
    }
    if !directory.join(INDEX_FILE).exists() && directory.join("boot.nfnet").exists() {
        let index = directory.join(INDEX_FILE).display().to_string();
        let headline = "Expected catalog of firmware build, found /int of device".to_owned();
        return Ok(Err(vec![at_start(index, "catalog error", headline)]));
    }
    let recorder = Recorder {
        directory: Directory(directory.to_owned()),
        read: RefCell::default(),
    };
    let catalog = match Catalog::export(&recorder) {
        Ok(catalog) => catalog,
        Err(errors) => return Ok(Err(errors)),
    };
    let files = Copy {
        directory: directory.to_owned(),
        files: recorder.read.into_inner(),
    };
    let mut errors = check_names(&files);
    errors.extend(check_internal(&files, &catalog));
    diagnostic::sort(&mut errors);
    Ok(match catalog {
        Catalog::Export(export) if errors.is_empty() => Ok(Source {
            export: *export,
            files: files.files,
        }),
        _ => Err(errors),
    })
}

/// Reports the files whose names a project cannot have.
fn check_names(files: &Copy) -> Vec<Diagnostic> {
    let paths = files.files.keys();
    let invalid = paths.filter(|path| ProjectPath::new(path).is_none());
    let errors = invalid.map(|path| {
        let path = netlist::Files::name(files, path);
        let headline = format!("Invalid file name {}", Shown(&path));
        at_start(path, "path error", headline)
    });
    errors.collect()
}

/// Checks the netlists of the device in a catalog.
fn check_internal(files: &Copy, catalog: &Catalog) -> Vec<Diagnostic> {
    let mut map = PathMap::default();
    map.insert(DeviceDirectory::internal(), files.internal());
    let mut errors = Vec::new();
    if let Some(bytes) = files.files.get("int/boot.nfnet") {
        let boot = SourceFile {
            name: netlist::Files::name(files, "int/boot.nfnet"),
            bytes: bytes.clone(),
        };
        errors = netlist::check(boot, &map, Some(catalog));
    }
    if files.files.contains_key("int/defaults.nfnet") {
        // The device loads other files before. The first line stands for them:
        // names that they may define are no error.
        let start = SourceFile {
            name: String::new(),
            bytes: b"inc /ext/nf/main.nfnet\ninc /int/defaults.nfnet\n".to_vec(),
        };
        errors.extend(netlist::check(start, &map, Some(catalog)));
    }
    errors.retain(|found| found.severity == Severity::Error);
    errors
}

/// Describes how the modules of a catalog differ from those of the one that it
/// replaces.
fn changes(target: &Path, old: Files, new: Files) -> Vec<Diagnostic> {
    let read = |files| {
        let files = Copy {
            directory: target.to_owned(),
            files,
        };
        Catalog::export(&files)
    };
    let index = target.join(INDEX_FILE).display().to_string();
    let info = |headline| Diagnostic {
        severity: Severity::Info,
        ..at_start(index.clone(), "compatibility info", headline)
    };
    let (Ok(old), Ok(new)) = (read(old), read(new)) else {
        // The new catalog has been checked.
        return vec![info("Invalid previous catalog, not compared".to_owned())];
    };
    let (Some(old), Some(new)) = (old.modules(), new.modules()) else {
        return Vec::new();
    };
    let at = |place: &Location, headline| Diagnostic {
        path: place.path.to_string(),
        position: place.position,
        ..info(headline)
    };
    let added = new.iter().filter(|module| old.get(&module.name).is_none());
    let added = added.map(|module| at(&module.location, format!("Added module {}", module.name)));
    let mut changes: Vec<_> = added.collect();
    for module in old.iter() {
        match new.get(&module.name) {
            None => changes.push(info(format!("Removed module {}", module.name))),
            Some(now) => {
                let findings = old.check_compatible(new, [module.name.as_str()]);
                let findings = findings.into_iter();
                changes.extend(findings.map(|found| at(&now.location, found.headline)));
            }
        }
    }
    diagnostic::sort(&mut changes);
    changes
}

/// Directory that keeps what is read from it, so that a command writes the
/// bytes that were checked.
struct Recorder {
    directory: Directory,
    read: RefCell<Files>,
}

impl netlist::Files for Recorder {
    fn name(&self, path: &str) -> String {
        self.directory.name(path)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        let bytes = self.directory.read(path)?;
        let mut read = self.read.borrow_mut();
        read.insert(path.to_owned(), bytes.clone());
        Ok(bytes)
    }
}

impl Listing for Recorder {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        self.directory.list(directory)
    }
}

/// Files in memory with their place on the host.
#[derive(Clone)]
pub struct Copy {
    pub directory: PathBuf,
    pub files: Files,
}

impl Copy {
    /// Returns the files of `/int`.
    pub fn internal(&self) -> Self {
        let files = self.files.iter();
        let files = files.filter_map(|(path, bytes)| {
            let path = path.strip_prefix("int/")?;
            Some((path.to_owned(), bytes.clone()))
        });
        Self {
            directory: self.directory.join("int"),
            files: files.collect(),
        }
    }
}

impl netlist::Files for Copy {
    fn name(&self, path: &str) -> String {
        self.directory.join(path).display().to_string()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        self.files.read(path)
    }
}

impl Listing for Copy {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        self.files.list(directory)
    }
}
