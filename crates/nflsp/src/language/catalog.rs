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

//! Catalog of a file.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use nf_core::catalog::{
    Catalog, Descriptions, INDEX_FILE, Module, PeripheralType, family_depth, read_board,
};
use nf_core::diagnostic::Diagnostic;
use nf_core::format::{FileKind, Format};
use nf_core::netlist::SourceFile;
use nf_kdl::Node;

use super::document::Document;
use super::path;
use super::project::first_text;
use super::snapshot::Snapshot;
use super::symbol::FamilyType;

/// Name of the metadata of a board, in a deployment and in a catalog.
const BOARD_FILE: &str = "board.nfboard";

/// Place of a catalog.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum CatalogSource {
    /// Directory that the firmware build writes.
    Export(String),
    /// Description files, sorted, with the target that a board or the settings
    /// name.
    Descriptions {
        files: Vec<String>,
        target: Option<String>,
    },
}

/// Content of a catalog.
#[derive(Debug)]
pub struct CatalogSet {
    documents: Vec<Arc<Document>>,
    state: State,
    targets: Vec<String>,
}

#[derive(Debug)]
enum State {
    Valid(Catalog),
    Faulty {
        errors: Vec<Diagnostic>,
        /// Content of the files without errors.
        rest: Option<Catalog>,
    },
}

impl State {
    const UNKNOWN: Self = Self::Faulty {
        errors: Vec::new(),
        rest: None,
    };
}

/// Returns whether a path has the suffix of a description file.
fn is_description(path: &str) -> bool {
    let suffix = path.rsplit_once('.').map_or("", |(_, suffix)| suffix);
    Descriptions::SUFFIXES.contains(&suffix)
}

impl CatalogSource {
    /// Finds the catalog of the file at `path`, the first of:
    ///
    /// 1. the exported catalog that contains the file
    /// 2. the catalog of the project that contains the file, for a netlist of
    ///    the project file above it, and for a scenario and its graphs the one
    ///    of the scenario
    /// 3. the one of the settings
    /// 4. the description files of the repository or workspace folder
    pub fn find(snapshot: &Snapshot, path: &str) -> Option<Self> {
        let export = path::ancestors(path).find(|directory| snapshot.is_export(directory));
        if let Some(directory) = export {
            return Some(Self::Export(directory.to_owned()));
        }
        let projects = snapshot.projects_of(path);
        let above = || match FileKind::of_path(path) {
            Some(FileKind::Netlist) => snapshot.projects_above(path).next(),
            _ => None,
        };
        let project = projects.first().cloned();
        let scenario = || Some(Arc::clone(&snapshot.scenarios_of(path).first()?.project));
        let project = project.or_else(scenario);
        let project = project.or_else(|| Some(snapshot.view(&above()?)));
        let directory = project.and_then(|project| project.catalog.clone());
        if let Some(directory) = directory.filter(|d| snapshot.is_export(d)) {
            return Some(Self::Export(directory));
        }
        let setting = snapshot.settings().catalog.as_deref();
        let files = match setting {
            Some(setting) if snapshot.is_export(setting) => {
                return Some(Self::Export(path::normalize(setting)));
            }
            Some(setting) if is_description(setting) => vec![path::normalize(setting)],
            Some(setting) => snapshot.descriptions_below(&path::normalize(setting)),
            None => {
                let files = snapshot.neighbours(path).into_iter();
                files.filter(|path| is_description(path)).collect()
            }
        };
        let files = without_copies(snapshot, files);
        if files.is_empty() {
            return None;
        }
        Some(Self::Descriptions {
            files,
            target: target(snapshot, path),
        })
    }

    /// Returns the files that the catalog depends on, in a fixed order.
    pub fn documents(&self, snapshot: &Snapshot) -> Vec<Arc<Document>> {
        let paths = match self {
            Self::Export(directory) => {
                let mut paths = Vec::new();
                for (inner, suffixes) in [
                    ("", &["nfcat", "nfboard", "nfunits"][..]),
                    ("int", &["nfnet"]),
                    ("modules", &["nfmod", "nfsym"]),
                    ("hw", &["nfperiph", "nfchip"]),
                ] {
                    let directory = path::join(directory, inner);
                    let names = snapshot.list(&directory).unwrap_or_default().into_iter();
                    let names = names.filter(|name| {
                        let suffix = name.rsplit_once('.').map(|(_, suffix)| suffix);
                        suffix.is_some_and(|suffix| suffixes.contains(&suffix))
                    });
                    paths.extend(names.map(|name| path::join(&directory, &name)));
                }
                paths
            }
            Self::Descriptions { files, .. } => files.clone(),
        };
        let documents = paths.iter().filter_map(|path| snapshot.document(path).ok());
        documents.collect()
    }
}

/// Leaves out files with the name and the content of an earlier one.
fn without_copies(snapshot: &Snapshot, files: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let is_new = |file: &String| {
        let document = snapshot.document(file).ok();
        document.is_some_and(|d| seen.insert((path::name(file).to_owned(), d.bytes().to_vec())))
    };
    files.into_iter().filter(is_new).collect()
}

/// Returns the target of the nearest board, or the one of the settings.
fn target(snapshot: &Snapshot, path: &str) -> Option<String> {
    let folder = snapshot.folder(path);
    let directories = path::ancestors(path)
        .take_while(|d| folder.is_none_or(|f| *d == f || path::below(f, d).is_some()));
    let mut boards = directories.filter_map(|directory| {
        let document = snapshot.document(&path::join(directory, BOARD_FILE)).ok()?;
        Some(read_board(&document.source()).ok()?.target)
    });
    boards.next().or_else(|| snapshot.settings().target.clone())
}

impl Snapshot {
    /// Returns the description files in and below a directory, sorted.
    fn descriptions_below(&self, directory: &str) -> Vec<String> {
        // The path of a file decides which directory is searched.
        let scan = self.scan(directory);
        let files = scan.files().iter().filter(|path| is_description(path));
        files.cloned().collect()
    }
}

impl CatalogSet {
    pub fn read(
        snapshot: &Snapshot,
        source: &CatalogSource,
        documents: Vec<Arc<Document>>,
    ) -> Self {
        let files: Vec<SourceFile> = documents
            .iter()
            .filter(|document| is_description(document.path()))
            .map(|document| document.source())
            .collect();
        let (state, targets) = match source {
            CatalogSource::Export(directory) => {
                let state = match Catalog::export(&snapshot.tree(directory)) {
                    Ok(catalog) => State::Valid(catalog),
                    Err(errors) => {
                        let index = documents
                            .iter()
                            .find(|d| path::name(d.path()) == INDEX_FILE);
                        let target = index.and_then(|index| {
                            let mut nodes = index.nodes().iter();
                            let node = nodes.find(|n| n.name().value.as_str() == "target")?;
                            first_text(node)
                        });
                        let rest = valid_part(files, target.as_deref());
                        State::Faulty {
                            errors,
                            rest: rest.map(|(catalog, _)| catalog),
                        }
                    }
                };
                (state, Vec::new())
            }
            CatalogSource::Descriptions { target, .. } => match Descriptions::read(&files) {
                Ok(descriptions) => match select(descriptions, target.as_deref()) {
                    Some((catalog, targets)) => (State::Valid(catalog), targets),
                    None => (State::UNKNOWN, Vec::new()),
                },
                Err(errors) => {
                    let rest = valid_part(files, target.as_deref());
                    let (rest, targets) = rest.unzip();
                    let state = State::Faulty { errors, rest };
                    (state, targets.unwrap_or_default())
                }
            },
        };
        Self {
            documents,
            state,
            targets,
        }
    }

    /// Returns whether the catalog was read from these documents.
    pub fn is_of(&self, documents: &[Arc<Document>]) -> bool {
        let pairs = self.documents.iter().zip(documents);
        self.documents.len() == documents.len() && pairs.into_iter().all(|(a, b)| Arc::ptr_eq(a, b))
    }

    /// Returns the catalog for checks; `None` when it has errors, since the
    /// part that is left would give wrong findings.
    pub fn valid(&self) -> Option<&Catalog> {
        match &self.state {
            State::Valid(catalog) => Some(catalog),
            State::Faulty { .. } => None,
        }
    }

    /// Returns what is known of the catalog.
    pub fn known(&self) -> Option<&Catalog> {
        match &self.state {
            State::Valid(catalog) => Some(catalog),
            State::Faulty { rest, .. } => rest.as_ref(),
        }
    }

    /// Returns the errors, or the warnings of a catalog without errors.
    pub fn findings(&self) -> &[Diagnostic] {
        match &self.state {
            State::Valid(catalog) => catalog.symbol_findings(),
            State::Faulty { errors, .. } => errors,
        }
    }

    pub fn module(&self, name: &str) -> Option<&Module> {
        self.known()?.modules()?.get(name)
    }

    /// Returns the paths of the files.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.documents.iter().map(|document| document.path())
    }

    /// Returns the names of the targets of description files.
    pub fn targets(&self) -> &[String] {
        &self.targets
    }

    /// Returns the documents of one format.
    pub fn of_format(&self, format: Format) -> impl Iterator<Item = &Arc<Document>> {
        let documents = self.documents.iter();
        documents.filter(move |document| document.format() == Some(format))
    }

    /// Returns the peripheral types by name, for a chip file or a file of peripheral
    /// types at `path`. Several families can describe a type with one name, and the result
    /// has that of the family of the file.
    pub fn peripheral_types(&self, path: &str) -> BTreeMap<String, DescribedType<'_>> {
        let chips: Vec<&str> = self.of_format(Format::Chip).map(|d| d.path()).collect();
        let mut nearest: BTreeMap<String, (usize, DescribedType<'_>)> = BTreeMap::new();
        for document in self.of_format(Format::Peripherals) {
            let chips = chips.iter().copied();
            let Some(depth) = family_depth(path, chips, document.path()) else {
                continue;
            };
            for (name, node) in types_in(document) {
                if nearest.get(&name).is_none_or(|(other, _)| *other < depth) {
                    let file = document.path();
                    nearest.insert(name, (depth, DescribedType { file, node }));
                }
            }
        }
        let types = nearest.into_iter();
        types
            .map(|(name, (_, described))| (name, described))
            .collect()
    }

    /// Returns the path of the file that describes the type of a peripheral of the target.
    pub fn file_of_type(&self, peripheral: &PeripheralType) -> Option<&str> {
        // The paths in an exported catalog start at its directory.
        let location = &*peripheral.location.path;
        let mut paths = self.of_format(Format::Peripherals).map(|d| d.path());
        paths.find(|path| path.ends_with(location))
    }

    /// Returns the node of a peripheral type in the file that describes it.
    pub fn described_type(&self, described: &FamilyType) -> Option<&Node> {
        let file = described.file.as_deref()?;
        let mut files = self.of_format(Format::Peripherals);
        let document = files.find(|document| document.path() == file)?;
        let (_, node) = types_in(document).find(|(name, _)| *name == described.name)?;
        Some(node)
    }
}

/// Node that describes a peripheral type.
pub struct DescribedType<'a> {
    /// Path of its file.
    pub file: &'a str,
    pub node: &'a Node,
}

/// Returns the peripheral types that a file describes, by name.
fn types_in(document: &Document) -> impl Iterator<Item = (String, &Node)> {
    let nodes = document.nodes().iter();
    let nodes = nodes.filter(|node| node.name().value.as_str() == "peripheral");
    nodes.filter_map(|node| Some((first_text(node)?, node)))
}

/// Selects a target. An unknown one gives the catalog without peripherals.
fn select(descriptions: Descriptions, target: Option<&str>) -> Option<(Catalog, Vec<String>)> {
    let targets: Vec<String> = descriptions
        .targets()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let target = match target {
        Some(target) => targets.iter().find(|name| *name == target),
        // Without a choice, the target is certain.
        None => targets.first().filter(|_| targets.len() == 1),
    };
    let catalog = descriptions.into_catalog(target.map(String::as_str))?;
    Some((catalog, targets))
}

/// Reads the files without errors. A file with an error can hide errors of
/// others, so files are left out until none has any.
fn valid_part(mut files: Vec<SourceFile>, target: Option<&str>) -> Option<(Catalog, Vec<String>)> {
    while !files.is_empty() {
        match Descriptions::read(&files) {
            Ok(descriptions) => return select(descriptions, target),
            Err(errors) => {
                let faulty: BTreeSet<&str> = errors.iter().map(|e| e.path.as_str()).collect();
                let count = files.len();
                files.retain(|file| !faulty.contains(file.name.as_str()));
                if files.len() == count {
                    return None;
                }
            }
        }
    }
    None
}
