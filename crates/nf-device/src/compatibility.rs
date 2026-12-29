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

//! Check of a build against the firmware and the `/int` files of a device.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use nf_core::catalog::{Descriptions, Listing, Modules};
use nf_core::digest::Digest;
use nf_core::netlist::{Directory, Files, Load, Loaded, SourceFile};
use nfcp::file::DevicePath;
use nfcp::identity::{BuildId, Identity};
use nfcp::{Clock, Session, Transport};

use crate::build::Build;
use crate::configuration::{self, BOOT, External};
use crate::descriptions::{Cause, ModuleFiles};
use crate::failure::Failure;

/// Firmware that a build is compatible with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Firmware {
    /// The one of the manifest.
    Same,
    /// Another one with compatible modules.
    Other {
        /// Build ID of the device.
        build_id: BuildId,
        /// Number of modules that the build uses.
        modules: usize,
    },
}

/// Reason why a build does not fit a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incompatible {
    /// The device has no start file.
    MissingBoot,
    /// The files of the device include a file that does not exist.
    MissingFile { path: String },
    /// The start file of the device does not include the one of the build.
    NotIncluded { main: DevicePath },
    /// The device computes another digest than the manifest has.
    OtherDigest {
        /// Files of `/int` that the build did not have.
        internal: Vec<OtherInternal>,
        expected: Digest,
        found: Digest,
    },
    /// The device has other firmware than the build, and no descriptions of its
    /// modules.
    UnknownModules(Cause),
    /// The firmware does not have these modules.
    MissingModules(Vec<String>),
    /// The firmware describes these modules in another way than the build. The
    /// comparison needs the catalog of the build.
    ChangedModules(Vec<String>),
    /// The catalog has no description of these modules.
    CatalogModules {
        catalog: PathBuf,
        names: Vec<String>,
    },
    /// A file of the catalog differs from the one of the build.
    CatalogFile { name: String },
}

/// File of `/int` that differs from the catalog of a build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OtherInternal {
    /// The catalog does not have the file.
    Unexpected { path: String },
    /// `source` of the catalog has another content.
    Changed { path: String, source: String },
}

impl Incompatible {
    pub(crate) fn messages(&self) -> Vec<String> {
        let headline = match self {
            Self::MissingBoot => format!("Missing {BOOT} on device"),
            Self::MissingFile { path } => {
                format!("Missing {path}, included by configuration of device")
            }
            Self::NotIncluded { main } => format!("Missing inc {main} in {BOOT} of device"),
            Self::OtherDigest {
                internal,
                expected,
                found,
            } => {
                let last = format!(
                    "[compatibility error]: Expected config digest {expected}, found {found} \
                     with /int of device"
                );
                let files = internal.iter().map(OtherInternal::message);
                return files.chain([last]).collect();
            }
            Self::UnknownModules(cause) => {
                format!("{cause}, needs update of /int or build of running firmware")
            }
            Self::MissingModules(names) => {
                let message =
                    |name| format!("[compatibility error]: Missing module {name} on device");
                return names.iter().map(message).collect();
            }
            Self::ChangedModules(names) => {
                let message = |name| {
                    format!(
                        "[compatibility error]: Changed description of module {name} on device, \
                         comparison needs catalog"
                    )
                };
                return names.iter().map(message).collect();
            }
            Self::CatalogModules { catalog, names } => {
                let catalog = catalog.display();
                let message = |name| format!("[catalog error]: Missing module {name} in {catalog}");
                return names.iter().map(message).collect();
            }
            Self::CatalogFile { name } => {
                let headline = format!("Changed file {name}, other than in manifest");
                return vec![format!("[catalog error]: {headline}")];
            }
        };
        vec![format!("[compatibility error]: {headline}")]
    }
}

impl OtherInternal {
    fn message(&self) -> String {
        match self {
            Self::Unexpected { path } => format!(
                "[compatibility error]: Unexpected {path} on device, not in catalog of build"
            ),
            Self::Changed { path, source } => format!(
                "[compatibility error]: Changed {path} on device, other than {source} of build"
            ),
        }
    }
}

/// Checks that the device computes the digests of the manifest once it has the
/// files of the build, and has the modules that they use. Writes nothing.
///
/// The files of `/int` are checked for the same firmware as well: the build ID
/// does not cover them.
pub fn check<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    identity: &Identity,
    build: &Build,
    catalog: Option<&Path>,
) -> Result<Firmware, Failure> {
    check_digests(session, build)?;
    if identity.build_id.to_string() == build.manifest.firmware.build_id.as_str() {
        return Ok(Firmware::Same);
    }
    let files = match ModuleFiles::read(session, &identity.build_id)? {
        ModuleFiles::Running(files) => files,
        ModuleFiles::Unknown(cause) => return Err(Incompatible::UnknownModules(cause).into()),
    };
    let modules = check_modules(&files, build, catalog)?;
    let build_id = identity.build_id.clone();
    Ok(Firmware::Other { build_id, modules })
}

/// Loads the files of the build with those of `/int` of the device, and checks
/// that the digests are those of the manifest. Returns the configuration.
pub(crate) fn check_digests<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    build: &Build,
) -> Result<Loaded, Failure> {
    let loaded = match configuration::load_from(session, External::Build(build))? {
        Load::Complete(loaded) => loaded,
        Load::Stopped { path, .. } => return Err(Incompatible::MissingFile { path }.into()),
        Load::Failed(diagnostics) => return Err(Failure::Diagnostics(diagnostics)),
    };
    let main = &build.main().path;
    if !configuration::loads(&loaded, main) {
        let main = main.clone();
        return Err(Incompatible::NotIncluded { main }.into());
    }
    let manifest = &build.manifest;
    let found = loaded.config_digest();
    if found == manifest.config_digest && loaded.param_digest() == manifest.param_digest {
        return Ok(loaded);
    }
    let reason = Incompatible::OtherDigest {
        internal: other_internal(&loaded, build),
        expected: manifest.config_digest,
        found,
    };
    Err(reason.into())
}

/// Returns the files of `/int` that the build did not have.
fn other_internal(loaded: &Loaded, build: &Build) -> Vec<OtherInternal> {
    let mut others = Vec::new();
    for file in loaded.files() {
        let path = file.device_path.as_deref().unwrap_or(BOOT);
        let Some(inner) = path.strip_prefix('/').filter(|p| p.starts_with("int/")) else {
            continue;
        };
        let mut sources = build.manifest.sources.iter();
        let source = sources.find(|source| source.path.ends_with(&format!("/{inner}")));
        match source {
            None => others.push(OtherInternal::Unexpected {
                path: path.to_owned(),
            }),
            Some(source) if source.sha256 != Digest::of(file.netlist.source()) => {
                others.push(OtherInternal::Changed {
                    path: path.to_owned(),
                    source: source.path.to_string(),
                });
            }
            Some(_) => {}
        }
    }
    others
}

/// Compares the modules that the build uses with those that the files of the
/// device describe. Returns their number.
///
/// A module with the same description file is the same. For another file, the
/// manifest has the digest only, so the comparison needs the catalog.
fn check_modules(
    files: &[SourceFile],
    build: &Build,
    catalog: Option<&Path>,
) -> Result<usize, Failure> {
    let found = modules(files)?;
    let known: BTreeSet<[u8; 32]> = build
        .manifest
        .sources
        .iter()
        .filter(|source| source.path.ends_with(".nfmod"))
        .map(|source| *source.sha256.as_bytes())
        .collect();
    let digests: BTreeMap<&str, Digest> = files
        .iter()
        .map(|file| (file.name.as_str(), Digest::of(&file.bytes)))
        .collect();

    let types = build.module_types();
    let mut missing = Vec::new();
    let mut changed = Vec::new();
    for name in &types {
        match found.get(name) {
            None => missing.push(name.clone()),
            Some(module) => {
                let digest = digests.get(module.location.path.as_ref());
                if !digest.is_some_and(|digest| known.contains(digest.as_bytes())) {
                    changed.push(name.clone());
                }
            }
        }
    }
    if !missing.is_empty() {
        return Err(Incompatible::MissingModules(missing).into());
    }
    if changed.is_empty() {
        return Ok(types.len());
    }
    let Some(catalog) = catalog else {
        return Err(Incompatible::ChangedModules(changed).into());
    };
    let expected = catalog_modules(catalog, &known)?;
    let missing = changed.iter().filter(|name| expected.get(name).is_none());
    let names: Vec<String> = missing.cloned().collect();
    if !names.is_empty() {
        let catalog = catalog.to_owned();
        return Err(Incompatible::CatalogModules { catalog, names }.into());
    }
    let changed = || changed.iter().map(String::as_str);
    let mut errors = expected.check_compatible(&found, changed());
    errors.extend(expected.check_quantities(&found, changed()));
    nf_core::diagnostic::sort(&mut errors);
    if errors.is_empty() {
        Ok(types.len())
    } else {
        Err(Failure::Diagnostics(errors))
    }
}

fn modules(files: &[SourceFile]) -> Result<Modules, Failure> {
    let descriptions = Descriptions::read(files).map_err(Failure::Diagnostics)?;
    let catalog = descriptions.into_catalog(None);
    let modules = catalog.as_ref().and_then(|catalog| catalog.modules());
    Ok(modules.cloned().unwrap_or_default())
}

/// Reads the modules of a catalog, whose files are those of the build.
fn catalog_modules(catalog: &Path, known: &BTreeSet<[u8; 32]>) -> Result<Modules, Failure> {
    let directory = Directory(catalog.to_owned());
    let place = catalog.join("modules");
    let unreadable = |_| Failure::Directory(place.clone());
    let mut files = Vec::new();
    for name in directory.list("modules").map_err(unreadable)? {
        if !name.ends_with(".nfmod") {
            continue;
        }
        let path = format!("modules/{name}");
        let bytes = directory.read(&path).map_err(unreadable)?;
        let name = directory.name(&path);
        if !known.contains(Digest::of(&bytes).as_bytes()) {
            return Err(Incompatible::CatalogFile { name }.into());
        }
        files.push(SourceFile { name, bytes });
    }
    modules(&files)
}
