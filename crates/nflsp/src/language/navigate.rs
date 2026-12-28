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

//! Definitions and references of names.

use std::collections::BTreeSet;

use nf_core::Span;
use nf_core::format::FileKind;

use super::document::span;
use super::snapshot::Snapshot;
use super::symbol::{self, Role, Symbol};

/// Place in a file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub path: String,
    pub span: PlaceSpan,
}

/// Range of bytes that sorts by its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlaceSpan {
    pub start: usize,
    pub end: usize,
}

impl Place {
    pub fn new(path: &str, span: Span) -> Self {
        Self {
            path: path.to_owned(),
            span: PlaceSpan {
                start: span.start,
                end: span.end,
            },
        }
    }

    pub fn range(&self) -> Span {
        span(self.span.start, self.span.end)
    }
}

/// Returns the places that define the name at `offset`.
pub fn definition(snapshot: &Snapshot, path: &str, offset: usize) -> Vec<Place> {
    let mut places = BTreeSet::new();
    for occurrence in symbol::at(snapshot, path, offset) {
        // A word that names something leads there, any other one to the
        // argument whose value it is.
        if occurrence.role == Role::Value && !places.is_empty() {
            break;
        }
        places.extend(definitions(snapshot, path, &occurrence.symbol));
    }
    places.into_iter().collect()
}

/// Returns the places that define a symbol, as the file `path` uses it.
pub fn definitions(snapshot: &Snapshot, path: &str, symbol: &Symbol) -> Vec<Place> {
    let files: Vec<String> = match symbol {
        Symbol::File(file) => {
            let exists = snapshot.document(file).is_ok();
            return exists
                .then(|| Place::new(file, span(0, 0)))
                .into_iter()
                .collect();
        }
        Symbol::Local(local) if is_netlist(&local.scope) => {
            let load = snapshot.load_of(path);
            load.files().into_iter().map(str::to_owned).collect()
        }
        Symbol::Local(local) => vec![local.scope.clone()],
        Symbol::Tag(tag) => vec![tag.scope.clone()],
        _ => {
            let catalog = snapshot.catalog_of(path);
            catalog.map_or_else(Vec::new, |c| c.paths().map(str::to_owned).collect())
        }
    };
    places(snapshot, &files, symbol, |role| role == Role::Definition)
}

/// Returns the places that use the name at `offset`, with its definitions when
/// `with_definition` is set.
pub fn references(
    snapshot: &Snapshot,
    path: &str,
    offset: usize,
    with_definition: bool,
) -> Vec<Place> {
    let symbols = symbol::named(snapshot, path, offset);
    if symbols.is_empty() {
        return Vec::new();
    }
    let files = related_files(snapshot, path);
    let places = symbols.iter().flat_map(|symbol| {
        places(snapshot, &files, symbol, |role| {
            with_definition || role != Role::Definition
        })
    });
    let places: BTreeSet<Place> = places.collect();
    places.into_iter().collect()
}

/// Returns the places of the same symbol in one file.
pub fn highlights(snapshot: &Snapshot, path: &str, offset: usize) -> Vec<(Span, Role)> {
    let symbols = symbol::named(snapshot, path, offset);
    let occurrences = snapshot.occurrences(path);
    let same = occurrences.iter().filter(|o| symbols.contains(&o.symbol));
    let mut same: Vec<(Span, Role)> = same.map(|o| (o.span, o.role)).collect();
    same.dedup();
    same
}

fn is_netlist(path: &str) -> bool {
    FileKind::of_path(path) == Some(FileKind::Netlist)
}

/// Returns every file that can use the names of `path`: those of the
/// repository or workspace folder, and of the projects, the load and the
/// catalog of the file.
pub fn related_files(snapshot: &Snapshot, path: &str) -> Vec<String> {
    let mut files: BTreeSet<String> = snapshot.neighbours(path).into_iter().collect();
    files.extend(snapshot.open_documents().map(|d| d.path().to_owned()));
    for scope in snapshot.scopes_of(path) {
        files.extend(scope.own_files().into_iter().cloned());
        let project = scope.project().into_iter();
        files.extend(project.flat_map(|project| project.library_files().cloned()));
    }
    if is_netlist(path) {
        let load = snapshot.load_of(path);
        files.extend(load.files().into_iter().map(str::to_owned));
    }
    if let Some(catalog) = snapshot.catalog_of(path) {
        files.extend(catalog.paths().map(str::to_owned));
    }
    files.into_iter().collect()
}

/// Returns the places of a symbol in `files`, sorted.
pub fn places(
    snapshot: &Snapshot,
    files: &[String],
    symbol: &Symbol,
    accepts: impl Fn(Role) -> bool,
) -> Vec<Place> {
    let mut places = BTreeSet::new();
    for file in files {
        let occurrences = snapshot.occurrences(file);
        let same = occurrences.iter();
        let same = same.filter(|o| o.symbol == *symbol && accepts(o.role));
        places.extend(same.map(|o| Place::new(file, o.span)));
    }
    places.into_iter().collect()
}
