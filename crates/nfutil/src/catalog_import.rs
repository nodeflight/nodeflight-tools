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

//! `nfutil catalog import`.

use std::path::Path;

use nf_app::create::catalog::{self, Copy};
use nf_app::create::{self, Files};
use nf_core::catalog::{Catalog, INDEX_FILE, Location};
use nf_core::diagnostic::{self, Diagnostic, Severity, at_start};

use crate::check::print_text;
use crate::cli::CatalogImportArgs;
use crate::tree::{self, CatalogTarget};
use crate::{Failure, Status};

/// Checks the source, and replaces the catalog of the project by a copy. Warnings
/// about its symbols do not refuse it.
pub fn run(arguments: &CatalogImportArgs) -> Result<Status, Failure> {
    let target = &arguments.directory;
    let source = match catalog::read(&arguments.source)? {
        Ok(source) => source,
        Err(diagnostics) => {
            print_text(&diagnostics)?;
            return Ok(Status::Findings);
        }
    };
    match tree::read_catalog_target(target)? {
        CatalogTarget::Free => create::create(target, &source.files)?,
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
