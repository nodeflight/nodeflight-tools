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

//! Output of `nfbuild`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use nf_core::compile::{Compiled, MANIFEST_FILE};
use nf_core::digest::Digest;
use nf_core::model::Manifest;
use nf_core::netlist::{Content, Instruction, Netlist, SourceFile};
use nfcp::file::DevicePath;
use nfcp::param::Value;

use crate::failure::Failure;
use crate::values;

const START_FILE: &str = "main.nfnet";

/// Netlists of a build with their manifest. Every netlist matches its digest
/// in the manifest.
#[derive(Debug)]
pub struct Build {
    /// Manifest of the build.
    pub manifest: Manifest,
    /// Start file of the netlist, which includes the others.
    main: BuildFile,
    others: Vec<BuildFile>,
    manifest_file: BuildFile,
    /// Directory of the files on the device.
    pub directory: DevicePath,
}

/// File with its place on the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildFile {
    /// Path on the device.
    pub path: DevicePath,
    /// Path on the device until the file is complete. No two files of a build
    /// have the same.
    pub temporary: DevicePath,
    /// Content of the file.
    pub bytes: Vec<u8>,
}

/// Reason why files are no build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildError {
    /// The output of the compiler for `project` has no file `name`.
    MissingOutput { name: String, project: PathBuf },
    /// The manifest has a file that is no netlist of the build.
    UnexpectedFile { path: String, manifest: PathBuf },
    /// The manifest has no start file.
    MissingStart { manifest: PathBuf },
    /// These files differ from their digests in the manifest.
    ChangedFiles(Vec<PathBuf>),
}

impl BuildError {
    pub(crate) fn messages(&self) -> Vec<String> {
        vec![match self {
            Self::MissingOutput { name, project } => {
                let project = project.display();
                format!("[manifest error]: Missing file {name} of {project}")
            }
            Self::UnexpectedFile { path, manifest } => {
                let manifest = manifest.display();
                format!("[manifest error]: Unexpected file {path} in {manifest}")
            }
            Self::MissingStart { manifest } => {
                let manifest = manifest.display();
                format!("[manifest error]: Missing file {START_FILE} in {manifest}")
            }
            Self::ChangedFiles(paths) => {
                let message = |path: &PathBuf| {
                    let path = path.display();
                    format!("[digest error]: Changed file {path}, other than in {MANIFEST_FILE}")
                };
                return paths.iter().map(message).collect();
            }
        }]
    }
}

/// Item of a project that a line of a netlist comes from: the words of the
/// annotation `#@ origin`. `Display` writes them as they are in the netlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin(Vec<String>);

/// Node of a project file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OriginItem<'a> {
    /// Block of a graph.
    Block(&'a str),
    /// Param of a graph.
    Param(&'a str),
    /// Peripheral of a hardware file, by its tag.
    Peripheral(&'a str),
}

impl Origin {
    /// Returns the file of the item, such as `system.nfgraph` or
    /// `nf-wave/lowpass1.nfgraph` for a graph of a library.
    pub fn file(&self) -> Option<&str> {
        self.0.first().map(String::as_str)
    }

    /// Returns the item; `None` for an annotation of another kind.
    pub fn item(&self) -> Option<OriginItem<'_>> {
        let (key, name) = self.0.get(1)?.split_once('=')?;
        match key {
            "block" => Some(OriginItem::Block(name)),
            "param" => Some(OriginItem::Param(name)),
            "peripheral" => Some(OriginItem::Peripheral(name)),
            _ => None,
        }
    }

    /// Returns the instance of the graph that the line belongs to; `None` in the
    /// graph of the system.
    pub fn instance(&self) -> Option<&str> {
        self.0.get(2)?.strip_prefix("instance=")
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join(" "))
    }
}

/// Reads a local file.
fn read(path: &Path) -> Result<Vec<u8>, Failure> {
    fs::read(path).map_err(|error| Failure::Read(path.to_owned(), error))
}

/// Reads a manifest: `path` names the file, or the directory of a build.
pub fn read_manifest(path: &Path) -> Result<Manifest, Failure> {
    let path = if path.is_dir() {
        path.join(MANIFEST_FILE)
    } else {
        path.to_owned()
    };
    parse_manifest(&path, read(&path)?)
}

/// Parses the content of a manifest. `path` is its place in messages.
pub fn parse_manifest(path: &Path, bytes: Vec<u8>) -> Result<Manifest, Failure> {
    let name = path.display().to_string();
    Manifest::parse(&SourceFile { name, bytes }).map_err(Failure::Diagnostics)
}

impl Build {
    /// Reads the output directory of `nfbuild`, and compares every netlist
    /// with its digest.
    pub fn read(directory: &Path) -> Result<Self, Failure> {
        let manifest_path = directory.join(MANIFEST_FILE);
        let manifest = read(&manifest_path)?;
        Self::assemble(directory, manifest, |name| read(&directory.join(name)))
    }

    /// Takes the output of the compiler for the project at `project`.
    pub fn of_project(project: &Path, compiled: &Compiled) -> Result<Self, Failure> {
        let read = |name: &str| {
            let file = compiled.files.iter().find(|file| file.name == name);
            let missing = || BuildError::MissingOutput {
                name: name.to_owned(),
                project: project.to_owned(),
            };
            Ok(file.map(|file| file.bytes.clone()).ok_or_else(missing)?)
        };
        Self::assemble(project, read(MANIFEST_FILE)?, read)
    }

    /// Reads the files that a manifest lists. `place` holds them in messages.
    fn assemble(
        place: &Path,
        manifest_bytes: Vec<u8>,
        read: impl Fn(&str) -> Result<Vec<u8>, Failure>,
    ) -> Result<Self, Failure> {
        let manifest_path = place.join(MANIFEST_FILE);
        let manifest = parse_manifest(&manifest_path, manifest_bytes.clone())?;

        let mut files = Vec::new();
        let mut names = BTreeSet::new();
        let mut changed = Vec::new();
        let mut device_directory: Option<&str> = None;
        for listed in &manifest.files {
            let (parent, name) = listed.path.rsplit_once('/').unwrap_or_default();
            // The file systems of the device compare names without case.
            let is_expected = name.ends_with(".nfnet")
                && names.insert(name.to_ascii_lowercase())
                && *device_directory.get_or_insert(parent) == parent;
            if !is_expected {
                let error = BuildError::UnexpectedFile {
                    path: listed.path.to_string(),
                    manifest: manifest_path,
                };
                return Err(error.into());
            }
            let bytes = read(name)?;
            if Digest::of(&bytes) != listed.sha256 {
                changed.push(place.join(name));
            }
            let path = DevicePath::new(listed.path.as_str())?;
            let temporary = path.temporary()?;
            files.push(BuildFile {
                path,
                temporary,
                bytes,
            });
        }
        if !changed.is_empty() {
            return Err(BuildError::ChangedFiles(changed).into());
        }
        let main = files
            .iter()
            .position(|f| f.path.as_str().ends_with(&format!("/{START_FILE}")));
        let (Some(main), Some(parent)) = (main, device_directory) else {
            let manifest = manifest_path;
            return Err(BuildError::MissingStart { manifest }.into());
        };
        let device_directory = DevicePath::new(parent)?;
        let path = device_directory.join(MANIFEST_FILE)?;
        Ok(Self {
            main: files.remove(main),
            others: files,
            manifest_file: BuildFile {
                // `.tmp` is the one of the start file, which differs in the
                // suffix only.
                temporary: path.with_suffix(".new")?,
                path,
                bytes: manifest_bytes,
            },
            directory: device_directory,
            manifest,
        })
    }

    /// Returns the files in the order in which they get their names on the
    /// device. The manifest is first: the device does not load it, so it does
    /// not belong between the netlists. The start file is last, since the
    /// device loads the others through it.
    pub fn files(&self) -> impl Iterator<Item = &BuildFile> {
        [&self.manifest_file].into_iter().chain(self.netlists())
    }

    fn netlists(&self) -> impl Iterator<Item = &BuildFile> {
        self.others.iter().chain([&self.main])
    }

    /// Returns the parsed netlists.
    pub(crate) fn parsed(&self) -> Vec<Netlist> {
        let files = self.netlists();
        files
            .map(|file| Netlist::parse(file.bytes.as_slice()))
            .collect()
    }

    /// Returns the start file of the netlist.
    pub(crate) fn main(&self) -> &BuildFile {
        &self.main
    }

    /// Returns the netlists by their path below the volume.
    pub(crate) fn volume_files(&self) -> BTreeMap<String, Vec<u8>> {
        let files = self.netlists().filter_map(|file| {
            let (_, path) = file.path.as_str().strip_prefix('/')?.split_once('/')?;
            Some((path.to_owned(), file.bytes.clone()))
        });
        files.collect()
    }

    /// Returns the volume of the files, such as `/ext`.
    pub fn volume(&self) -> &str {
        let path = self.directory.as_str();
        let end = path[1..].find('/').map_or(path.len(), |at| at + 1);
        &path[..end]
    }

    /// Returns the values of the `var` lines by name.
    pub fn vars(&self) -> BTreeMap<String, Value> {
        let mut vars = BTreeMap::new();
        for file in self.netlists() {
            let netlist = Netlist::parse(file.bytes.as_slice());
            for statement in netlist.statements() {
                if let Ok(Instruction::Var { name, value }) = statement.instruction() {
                    vars.insert(name.value.clone(), values::of_var(value));
                }
            }
        }
        vars
    }

    /// Returns the module types that the netlists use.
    pub fn module_types(&self) -> BTreeSet<String> {
        let mut types = BTreeSet::new();
        for file in self.netlists() {
            let netlist = Netlist::parse(file.bytes.as_slice());
            for statement in netlist.statements() {
                if let Ok(Instruction::Mod { module, .. }) = statement.instruction() {
                    types.insert(module.value.clone());
                }
            }
        }
        types
    }

    /// Returns where a line of a netlist comes from. `None` for another file, or
    /// a line without the annotation.
    pub fn origin(&self, path: &str, line: u32) -> Option<Origin> {
        let file = self.netlists().find(|file| file.path.as_str() == path)?;
        let netlist = Netlist::parse(file.bytes.as_slice());
        let above = netlist.lines().get(..(line as usize).checked_sub(1)?)?;
        // The annotations of a line are directly above it.
        let mut comments = above.iter().rev().map_while(|line| match &line.content {
            Content::Comment(comment) => Some(comment),
            Content::Blank | Content::Statement(_) => None,
        });
        comments.find_map(|comment| match comment.annotation()? {
            [kind, words @ ..] if kind.value == "origin" => {
                let words = words.iter().map(|word| word.value.clone());
                Some(Origin(words.collect()))
            }
            _ => None,
        })
    }
}
