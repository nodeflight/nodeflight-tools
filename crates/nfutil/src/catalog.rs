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

//! Catalogs of the command line.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use nf_core::Shown;
use nf_core::catalog::{Catalog, Descriptions, INDEX_FILE};
use nf_core::diagnostic::Diagnostic;
use nf_core::netlist::Directory;

use crate::Failure;
use crate::cli::CatalogArgs;
use crate::input;

/// Reads the catalog that the command line names, `None` without one. The
/// inner result holds the errors of its files.
pub fn read(arguments: &CatalogArgs) -> Result<Result<Option<Catalog>, Vec<Diagnostic>>, Failure> {
    let paths = &arguments.paths;
    if let Some(path) = paths.iter().find(|path| is_export(path)) {
        let shown = path.display().to_string();
        let other = match (&paths[..], &arguments.target) {
            ([_], None) => return Ok(read_export(path).map(Some)),
            ([_], Some(_)) => "--target",
            _ => "further --catalog",
        };
        let headline = format!(
            "Unexpected {other} with catalog directory {}",
            Shown(&shown)
        );
        return Err(Failure::Usage(headline));
    }
    if paths.is_empty() {
        return Ok(Ok(None));
    }

    let mut files = Vec::new();
    let mut errors = Vec::new();
    for path in find(paths)? {
        match input::read(&path) {
            Ok(file) => files.push(file),
            Err(error) => errors.push(error),
        }
    }
    if !errors.is_empty() {
        return Ok(Err(errors));
    }
    let descriptions = match Descriptions::read(&files) {
        Ok(descriptions) => descriptions,
        Err(errors) => return Ok(Err(errors)),
    };
    let targets = descriptions.targets().join(", ");
    let target = arguments.target.as_deref();
    let Some(catalog) = descriptions.into_catalog(target) else {
        let target = Shown(target.unwrap_or_default());
        let expected = if targets.is_empty() {
            "expected .nfchip file in --catalog".to_owned()
        } else {
            format!("expected one of {targets}")
        };
        let headline = format!("Unknown target {target}, {expected}");
        return Err(Failure::Usage(headline));
    };
    Ok(Ok(Some(catalog)))
}

/// Reads the catalog directory that the command line names. The inner result
/// holds the errors of its files, such as a missing index.
pub fn read_directory(path: &Path) -> Result<Result<Catalog, Vec<Diagnostic>>, Failure> {
    if !path.is_dir() {
        return Err(Failure::Input(path.to_owned()));
    }
    Ok(read_export(path))
}

/// Returns whether `path` names a catalog directory or its index.
fn is_export(path: &Path) -> bool {
    path.join(INDEX_FILE).is_file() || (path.ends_with(INDEX_FILE) && path.is_file())
}

fn read_export(path: &Path) -> Result<Catalog, Vec<Diagnostic>> {
    let directory = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(Path::new(""))
    };
    Catalog::export(&Directory(directory.to_owned()))
}

/// Returns the description files that `paths` name or contain, each once.
fn find(paths: &[PathBuf]) -> Result<Vec<PathBuf>, Failure> {
    let mut result = Vec::new();
    let mut seen = BTreeSet::new();
    for path in paths {
        let unreadable = |_: io::Error| Failure::Input(path.clone());
        let mut files = Vec::new();
        if fs::metadata(path).map_err(unreadable)?.is_dir() {
            search(path, &mut files)?;
            if files.is_empty() {
                let shown = path.display().to_string();
                let headline = format!("Missing description files in {}", Shown(&shown));
                return Err(Failure::Usage(headline));
            }
        } else {
            files.push(path.clone());
        }
        for file in files {
            // Two arguments may contain the same file.
            if seen.insert(fs::canonicalize(&file).map_err(unreadable)?) {
                result.push(file);
            }
        }
    }
    Ok(result)
}

/// Adds the description files below `directory`. Links to directories are not
/// followed, since they may form a loop.
fn search(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), Failure> {
    let unreadable = |_: io::Error| Failure::Input(directory.to_owned());
    for entry in fs::read_dir(directory).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        let path = entry.path();
        if entry.file_type().map_err(unreadable)?.is_dir() {
            search(&path, files)?;
        } else if path
            .extension()
            .is_some_and(|suffix| Descriptions::SUFFIXES.iter().any(|known| suffix == *known))
        {
            files.push(path);
        }
    }
    Ok(())
}
