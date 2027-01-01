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

//! Comparison of the netlists on a device with the manifest beside them.
//!
//! A deployment that ends between two of its renames leaves files of two builds. The device
//! does not read the manifest, so it loads them together at its next start, and the load can be
//! complete.

use std::collections::BTreeSet;
use std::path::Path;

use nf_core::compile::MANIFEST_FILE;
use nf_core::digest::Digest;
use nf_core::model::Manifest;
use nf_core::netlist::{Instruction, Load, Netlist};
use nfcp::error::Failure as Refusal;
use nfcp::file::DevicePath;
use nfcp::identity::{Configuration, Identity, LoadEnd};
use nfcp::{Clock, Error, Session, Transport};

use crate::build;
use crate::configuration::{BOOT, External, load_from};
use crate::failure::{Failure, is_silent};

/// Manifest on a device, with what the device has of its files.
#[derive(Debug)]
pub struct Stored {
    /// Path of the manifest.
    pub path: DevicePath,
    /// `Err` with the reason when the manifest cannot be read.
    pub comparison: Result<StoredComparison, Failure>,
}

/// Comparison of a device with the manifest that it has.
#[derive(Debug)]
pub enum StoredComparison {
    /// Netlists of the manifest that are not known to be equal to it, in the order of loading.
    Different(Vec<StoredDifference>),
    /// The device has every netlist of the manifest.
    Equal(StoredRunning),
}

/// Netlist that is not known to be the one of the manifest.
#[derive(Debug)]
pub struct StoredDifference {
    pub path: DevicePath,
    pub kind: DifferenceKind,
}

#[derive(Debug)]
pub enum DifferenceKind {
    Content,
    Missing,
    /// The device did not give the file.
    NotChecked(Error),
}

/// What runs on a device whose netlists are those of its manifest.
#[derive(Debug)]
pub enum StoredRunning {
    /// The configuration of the manifest.
    Manifest,
    /// Another one. A restart loads the one of the manifest.
    BeforeRestart,
    /// Another one, also after a restart: `/int` is not the one of the build.
    OtherInternal,
    /// Another one. What a restart loads is not known, for this reason.
    NotChecked(Box<Failure>),
    /// A load that did not end, or that stopped.
    Incomplete,
}

impl StoredComparison {
    /// Reports whether the device has and runs what the manifest lists. An incomplete load is
    /// no difference.
    pub fn is_equal(&self) -> bool {
        matches!(
            self,
            Self::Equal(StoredRunning::Manifest | StoredRunning::Incomplete)
        )
    }
}

/// Compares the device with the manifests beside the netlists that [`BOOT`] includes. Returns
/// nothing for a device without a manifest.
///
/// Reads the files and changes nothing. A device that does not answer is an error.
pub fn compare<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    identity: &Identity,
) -> Result<Vec<Stored>, Failure> {
    let mut found = Vec::new();
    for path in manifests(session)? {
        let bytes = match read(session, &path)? {
            Ok(bytes) => bytes,
            Err(error) if is_missing(&error) => continue,
            Err(error) => {
                let comparison = Err(error.into());
                found.push(Stored { path, comparison });
                continue;
            }
        };
        let comparison = match build::parse_manifest(Path::new(path.as_str()), bytes) {
            Ok(manifest) => Ok(compare_with(session, identity, &manifest)?),
            Err(failure) => Err(failure),
        };
        found.push(Stored { path, comparison });
    }
    Ok(found)
}

/// Returns the places of the manifests. Only the start file counts: a damaged netlist of a
/// build must not hide its manifest.
fn manifests<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
) -> Result<BTreeSet<DevicePath>, Failure> {
    let boot = match read(session, &DevicePath::new(BOOT)?)? {
        Ok(bytes) => Netlist::parse(bytes),
        // The load status tells it already.
        Err(_) => return Ok(BTreeSet::new()),
    };
    let includes = boot
        .statements()
        .filter_map(|line| match line.instruction() {
            Ok(Instruction::Inc { path }) => path.value.rsplit_once('/'),
            _ => None,
        });
    let paths = includes.map(|(directory, _)| format!("{directory}/{MANIFEST_FILE}"));
    // The device opens no file with an invalid path.
    Ok(paths
        .filter_map(|path| DevicePath::new(path).ok())
        .collect())
}

fn compare_with<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    identity: &Identity,
    manifest: &Manifest,
) -> Result<StoredComparison, Failure> {
    let mut different = Vec::new();
    for file in &manifest.files {
        let path = DevicePath::new(file.path.to_string())?;
        let kind = match read(session, &path)? {
            Ok(bytes) if Digest::of(&bytes) == file.sha256 => continue,
            Ok(_) => DifferenceKind::Content,
            Err(error) if is_missing(&error) => DifferenceKind::Missing,
            Err(error) => DifferenceKind::NotChecked(error),
        };
        different.push(StoredDifference { path, kind });
    }
    Ok(if different.is_empty() {
        StoredComparison::Equal(running(session, identity, manifest)?)
    } else {
        StoredComparison::Different(different)
    })
}

fn running<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    identity: &Identity,
    manifest: &Manifest,
) -> Result<StoredRunning, Failure> {
    let Configuration::Loaded {
        end: LoadEnd::Complete,
        config_digest,
        ..
    } = &identity.configuration
    else {
        return Ok(StoredRunning::Incomplete);
    };
    if config_digest.0 == *manifest.config_digest.as_bytes() {
        return Ok(StoredRunning::Manifest);
    }
    Ok(match load_from(session, External::Device) {
        Ok(Load::Complete(loaded)) if loaded.config_digest() == manifest.config_digest => {
            StoredRunning::BeforeRestart
        }
        Ok(_) => StoredRunning::OtherInternal,
        Err(Failure::Device(error)) if is_silent(&error) => return Err(error.into()),
        Err(failure) => StoredRunning::NotChecked(Box::new(failure)),
    })
}

/// Reads a file. The inner error is an answer of the device.
fn read<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    path: &DevicePath,
) -> Result<Result<Vec<u8>, Error>, Failure> {
    match session.read_file(path) {
        Err(error) if is_silent(&error) || matches!(error, Error::SessionRestarted) => {
            Err(error.into())
        }
        result => Ok(result),
    }
}

fn is_missing(error: &Error) -> bool {
    error.failure() == Some(Refusal::NotFound)
}
