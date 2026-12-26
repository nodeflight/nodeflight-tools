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
use std::path::Path;

use nf_core::catalog::{Descriptions, Listing, Modules};
use nf_core::digest::Digest;
use nf_core::netlist::{Directory, Files, Load, Loaded, SourceFile};
use nfcp::error::Failure as Refusal;
use nfcp::file::{DevicePath, EntryName, Kind};
use nfcp::identity::Identity;
use nfcp::{Clock, Session, Transport};

use crate::build::Build;
use crate::configuration::{self, External};
use crate::failure::Failure;

/// Directory of the module descriptions on a device.
const MODULES: &str = "/int/modules";

/// Firmware that a build is compatible with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Firmware {
    /// The one of the manifest.
    Same,
    /// Another one with compatible modules.
    Other { modules: usize },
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
    let modules = check_modules(session, build, catalog)?;
    Ok(Firmware::Other { modules })
}

/// Loads the files of the build with those of `/int` of the device, and checks
/// that the digests are those of the manifest. Returns the configuration.
pub fn check_digests<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    build: &Build,
) -> Result<Loaded, Failure> {
    let loaded = match configuration::load_from(session, External::Build(build))? {
        Load::Complete(loaded) => loaded,
        Load::Stopped { path, .. } => {
            return Err(Failure::refused(format!(
                "[compatibility error]: Missing {path}, included by configuration of device"
            )));
        }
        Load::Failed(diagnostics) => return Err(Failure::Diagnostics(diagnostics)),
    };
    let main = &build.main().path;
    if !configuration::loads(&loaded, main) {
        let boot = configuration::BOOT;
        let message = format!("[compatibility error]: Missing inc {main} in {boot} of device");
        return Err(Failure::refused(message));
    }
    let manifest = &build.manifest;
    let found = loaded.config_digest();
    if found == manifest.config_digest && loaded.param_digest() == manifest.param_digest {
        return Ok(loaded);
    }
    let mut messages = changed_internal(&loaded, build);
    messages.push(format!(
        "[compatibility error]: Expected config digest {}, found {found} with /int of device",
        manifest.config_digest
    ));
    Err(Failure::Refused(messages))
}

/// Names the files of `/int` that the build did not have.
fn changed_internal(loaded: &Loaded, build: &Build) -> Vec<String> {
    let mut messages = Vec::new();
    for file in loaded.files() {
        let path = file.device_path.as_deref().unwrap_or(configuration::BOOT);
        let Some(inner) = path.strip_prefix('/').filter(|p| p.starts_with("int/")) else {
            continue;
        };
        let mut sources = build.manifest.sources.iter();
        let source = sources.find(|source| source.path.ends_with(&format!("/{inner}")));
        match source {
            None => messages.push(format!(
                "[compatibility error]: Unexpected {path} on device, not in catalog of build"
            )),
            Some(source) if source.sha256 != Digest::of(file.netlist.source()) => {
                messages.push(format!(
                    "[compatibility error]: Changed {path} on device, other than {} of build",
                    source.path
                ));
            }
            Some(_) => {}
        }
    }
    messages
}

/// Compares the modules that the build uses with those of the device. Returns
/// their number.
///
/// A module with the same description file is the same. For another file, the
/// manifest has the digest only, so the comparison needs the catalog.
fn check_modules<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    build: &Build,
    catalog: Option<&Path>,
) -> Result<usize, Failure> {
    let files = read_descriptions(session)?;
    let found = modules(&files)?;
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
    let mut changed: Vec<&str> = Vec::new();
    for name in &types {
        match found.get(name) {
            None => missing.push(format!(
                "[compatibility error]: Missing module {name} on device"
            )),
            Some(module) => {
                let digest = digests.get(module.location.path.as_ref());
                if !digest.is_some_and(|digest| known.contains(digest.as_bytes())) {
                    changed.push(name);
                }
            }
        }
    }
    if !missing.is_empty() {
        return Err(Failure::Refused(missing));
    }
    if changed.is_empty() {
        return Ok(types.len());
    }
    let Some(catalog) = catalog else {
        let messages = changed.iter().map(|name| {
            format!(
                "[compatibility error]: Changed description of module {name} on device, \
                 comparison needs --catalog"
            )
        });
        return Err(Failure::Refused(messages.collect()));
    };
    let expected = catalog_modules(catalog, &known)?;
    let missing = changed.iter().filter(|name| expected.get(name).is_none());
    let missing: Vec<String> = missing
        .map(|name| {
            let catalog = catalog.display();
            format!("[catalog error]: Missing module {name} in {catalog}")
        })
        .collect();
    if !missing.is_empty() {
        return Err(Failure::Refused(missing));
    }
    let mut errors = expected.check_compatible(&found, changed.iter().copied());
    errors.extend(expected.check_quantities(&found, changed.iter().copied()));
    nf_core::diagnostic::sort(&mut errors);
    if errors.is_empty() {
        Ok(types.len())
    } else {
        Err(Failure::Diagnostics(errors))
    }
}

/// Reads the module descriptions of the device, with their quantities.
fn read_descriptions<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
) -> Result<Vec<SourceFile>, Failure> {
    let directory = DevicePath::new(MODULES)?;
    let entries = match session.list(&directory) {
        Err(error) if error.failure() == Some(Refusal::NotFound) => {
            return Err(Failure::refused(format!(
                "[compatibility error]: Missing {MODULES} on device, firmware not comparable"
            )));
        }
        entries => entries?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let EntryName::Whole(name) = &entry.name else {
            continue;
        };
        let is_file = matches!(entry.attributes.kind, Kind::File { .. });
        if is_file && (name.ends_with(".nfmod") || name.ends_with(".nfunits")) {
            let path = directory.join(name)?;
            files.push(SourceFile {
                bytes: session.read_file(&path)?,
                name: path.to_string(),
            });
        }
    }
    Ok(files)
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
            return Err(Failure::refused(format!(
                "[catalog error]: Changed file {name}, other than in manifest"
            )));
        }
        files.push(SourceFile { name, bytes });
    }
    modules(&files)
}
