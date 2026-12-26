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

//! Loads of the device that contain a netlist.

use std::collections::BTreeSet;
use std::sync::Arc;

use nf_core::diagnostic::Diagnostic;
use nf_core::format::FileKind;
use nf_core::netlist::{DeviceDirectory, Files, Inspection, PathMap, ReadError, inspect};

use super::catalog::CatalogSource;
use super::path;
use super::snapshot::{Snapshot, Tree};

/// Boot file in the internal files of a device.
const BOOT_FILE: &str = "boot.nfnet";
/// First netlist that the compiler writes.
const MAIN_FILE: &str = "main.nfnet";

/// Everything that a load depends on besides the content of files.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct LoadKey {
    /// Path of the first file.
    pub start: String,
    pub device: Device,
    pub catalog: Option<CatalogSource>,
}

/// Local directories of the directories of a device.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Device {
    internal: Option<String>,
    external: Option<External>,
}

/// Local directory of a directory below `/ext`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct External {
    /// Path on the device below `/ext`; empty for `/ext` itself.
    prefix: String,
    directory: String,
}

/// Files of a load with their findings.
#[derive(Debug)]
pub struct LoadView {
    pub start: String,
    inspection: Inspection,
}

impl LoadView {
    pub fn read(snapshot: &Snapshot, key: &LoadKey) -> Self {
        let mut map = PathMap::default();
        if let Some(directory) = &key.device.internal {
            map.insert(DeviceDirectory::internal(), snapshot.tree(directory));
        }
        if let Some(external) = &key.device.external {
            let files = ExternalFiles {
                prefix: &external.prefix,
                tree: snapshot.tree(&external.directory),
            };
            map.insert(DeviceDirectory::external(), files);
        }
        let catalog = key.catalog.as_ref().map(|source| snapshot.catalog(source));
        let catalog = catalog.as_ref().and_then(|catalog| catalog.valid());
        let inspection = match snapshot.document(&key.start) {
            Ok(document) => inspect(document.source(), &map, catalog),
            Err(_) => Inspection {
                files: Vec::new(),
                diagnostics: Vec::new(),
            },
        };
        Self {
            start: key.start.clone(),
            inspection,
        }
    }

    /// Returns the paths of the files, each once, in the order of the load.
    pub fn files(&self) -> Vec<&str> {
        let mut seen = BTreeSet::new();
        let names = self.inspection.files.iter().map(|file| file.name.as_str());
        names.filter(|name| seen.insert(*name)).collect()
    }

    pub fn contains(&self, path: &str) -> bool {
        self.inspection.files.iter().any(|file| file.name == path)
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.inspection.diagnostics
    }
}

impl Device {
    /// Finds the directories of the device to which a netlist belongs:
    ///
    /// - a directory `int` or `ext` above the file: copy of a device or a card
    /// - a project file above it: output of the project, in its output
    ///   directory
    /// - a boot file beside it: internal files of a deployment
    ///
    /// The internal files that are missing are those of the catalog.
    fn find(snapshot: &Snapshot, file: &str, catalog: Option<&CatalogSource>) -> Self {
        let existing = |directory: String| Some(directory).filter(|d| snapshot.has_directory(d));
        let of_catalog = || match catalog? {
            CatalogSource::Export(directory) => existing(path::join(directory, "int")),
            CatalogSource::Descriptions { .. } => None,
        };
        let is_top = |directory: &&str| matches!(path::name(directory), "int" | "ext");
        if let Some(top) = path::ancestors(file).find(is_top) {
            let external = existing_tree(snapshot, path::join(top, "../ext"), file);
            return Self {
                internal: existing(path::join(top, "../int")).or_else(of_catalog),
                external: external.map(|directory| External {
                    prefix: String::new(),
                    directory,
                }),
            };
        }
        let directory = path::parent(file).unwrap_or("/");
        if snapshot.document(&path::join(directory, BOOT_FILE)).is_ok() {
            return Self {
                internal: Some(directory.to_owned()),
                external: None,
            };
        }
        let Some(project) = snapshot.projects_above(file).next() else {
            return Self::default();
        };
        let output = snapshot.view(&project).output.clone();
        let output = output.as_deref().and_then(|path| {
            let rest = path.strip_prefix("/ext")?;
            (rest.is_empty() || rest.starts_with('/')).then(|| rest.trim_matches('/').to_owned())
        });
        Self {
            internal: of_catalog(),
            external: output.map(|prefix| External {
                prefix,
                directory: directory.to_owned(),
            }),
        }
    }

    /// Returns the files that a load of the device can start with, the one
    /// that a device starts with first.
    fn starts(&self, snapshot: &Snapshot, file: &str) -> Vec<String> {
        let boot = self.internal.iter().map(|d| path::join(d, BOOT_FILE));
        let main = path::join(path::parent(file).unwrap_or("/"), MAIN_FILE);
        let candidates = boot.chain([main]);
        let mut starts: Vec<String> = candidates
            .filter(|start| start != file && snapshot.document(start).is_ok())
            .collect();
        // A boot file is not a part of the load of another file.
        if self.internal.as_deref() == path::parent(file) && path::name(file) == BOOT_FILE {
            starts.clear();
        }
        starts.push(file.to_owned());
        starts
    }
}

/// Returns `directory` when it is above `file` or has files.
fn existing_tree(snapshot: &Snapshot, directory: String, file: &str) -> Option<String> {
    let exists = path::below(&directory, file).is_some() || snapshot.has_directory(&directory);
    exists.then_some(directory)
}

impl Snapshot {
    /// Returns the load to which a netlist belongs: the first possible one
    /// that contains the file, else the one that starts with it.
    pub fn load_of(&self, file: &str) -> Arc<LoadView> {
        let catalog = self.catalog_source(file);
        let device = Device::find(self, file, catalog.as_ref());
        let load = |start| {
            self.load(&LoadKey {
                start,
                device: device.clone(),
                catalog: catalog.clone(),
            })
        };
        let mut loads = device.starts(self, file).into_iter().map(load);
        loads
            .find(|load| load.contains(file))
            .unwrap_or_else(|| load(file.to_owned()))
    }
}

impl Snapshot {
    /// Returns the local path of a path on the device, as the netlist `file`
    /// uses it; `None` when its directory is not known.
    pub fn device_file(&self, file: &str, path: &str) -> Option<String> {
        let device = Device::find(self, file, self.catalog_source(file).as_ref());
        if let Some(rest) = path.strip_prefix("/int/") {
            return Some(path::join(device.internal.as_deref()?, rest));
        }
        let external = device.external?;
        let inner = path::below("/ext", path)?;
        let inner = if external.prefix.is_empty() {
            inner
        } else {
            path::below(&external.prefix, inner)?
        };
        Some(path::join(&external.directory, inner))
    }

    /// Returns the paths on the device of the netlists that `file` can
    /// include, sorted.
    pub fn device_files(&self, file: &str) -> Vec<String> {
        let device = Device::find(self, file, self.catalog_source(file).as_ref());
        let internal = device
            .internal
            .map(|directory| ("/int".to_owned(), directory));
        let external = device.external.map(|external| {
            let prefix = match external.prefix.as_str() {
                "" => "/ext".to_owned(),
                prefix => format!("/ext/{prefix}"),
            };
            (prefix, external.directory)
        });
        let mut files = Vec::new();
        for (prefix, directory) in internal.into_iter().chain(external) {
            for (path, name) in self.netlists_below(&directory) {
                if path != file {
                    files.push(format!("{prefix}/{name}"));
                }
            }
        }
        files.sort();
        files
    }

    /// Returns the netlists in a directory and in those directly below it,
    /// with their paths relative to it.
    fn netlists_below(&self, directory: &str) -> Vec<(String, String)> {
        let mut directories = vec![String::new()];
        directories.extend(self.directories(directory).into_iter().map(|d| d + "/"));
        let mut files = Vec::new();
        for inner in directories {
            for name in self
                .list(&path::join(directory, &inner))
                .unwrap_or_default()
            {
                if FileKind::of_path(&name) == Some(FileKind::Netlist) {
                    let name = format!("{inner}{name}");
                    files.push((path::join(directory, &name), name));
                }
            }
        }
        files
    }
}

/// Files of a device below `/ext`, of which one directory is known.
struct ExternalFiles<'k> {
    prefix: &'k str,
    tree: Tree<'k>,
}

impl ExternalFiles<'_> {
    fn inner<'p>(&self, file: &'p str) -> Option<&'p str> {
        if self.prefix.is_empty() {
            return Some(file);
        }
        path::below(self.prefix, file)
    }
}

impl Files for ExternalFiles<'_> {
    fn name(&self, path: &str) -> String {
        match self.inner(path) {
            Some(path) => self.tree.name(path),
            None => format!("/ext/{path}"),
        }
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        self.tree.read(self.inner(path).ok_or(ReadError::Missing)?)
    }
}
