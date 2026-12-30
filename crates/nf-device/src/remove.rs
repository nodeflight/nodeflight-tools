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

//! Removal of a file that the configuration of the device does not use.

use nf_core::compile::MANIFEST_FILE;
use nf_core::netlist::Load;
use nfcp::error::Failure as Refusal;
use nfcp::file::{DevicePath, Directory, EntryName, Kind};
use nfcp::{Clock, Error, Session, Transport};

use crate::compatibility::Incompatible;
use crate::configuration::{BOOT, External, load_from};
use crate::failure::{Failure, is_silent};
use crate::restart;

/// Files that a removal accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accepted {
    /// Those that the device does not need at its next start.
    Unused,
    Any,
}

/// File that is gone from the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removed {
    /// Path as the device lists it.
    pub path: DevicePath,
    /// Size in bytes.
    pub size: u32,
}

/// Reason why a file was not removed.
#[derive(Debug)]
pub enum RemoveError {
    /// The device lists no such file.
    Missing(DevicePath),
    Directory(DevicePath),
    /// The configuration of the device uses the file.
    Used(DevicePath),
    /// The files that the configuration uses cannot be told, for this reason.
    UnknownUse {
        path: DevicePath,
        reason: Box<Failure>,
    },
    /// A request failed. After a request without a reply, the file can be gone.
    Device(Error),
}

impl From<Error> for RemoveError {
    fn from(error: Error) -> Self {
        Self::Device(error)
    }
}

/// Removes one file. The configuration uses the netlists that the device reads at its next
/// start, and the manifest beside one of them.
pub fn remove<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    path: &DevicePath,
    accepted: Accepted,
) -> Result<Removed, RemoveError> {
    // The device removes no file during a load.
    restart::wait_loaded(session)?;
    let Some((path, kind)) = find(session, path)? else {
        return Err(RemoveError::Missing(path.clone()));
    };
    let Kind::File { size } = kind else {
        return Err(RemoveError::Directory(path));
    };
    if accepted == Accepted::Unused && is_used(session, &path)? {
        return Err(RemoveError::Used(path));
    }
    match session.remove(&path) {
        Ok(()) => {}
        // The reply to the first request was lost: the file was there before.
        Err(error) if error.failure() == Some(Refusal::NotFound) => {}
        Err(error) => return Err(error.into()),
    }
    Ok(Removed { path, size })
}

/// Looks for a path in the lists of its directories. The device also opens a file by its
/// short 8.3 name, which no netlist has and no list shows. Such a name is not found, so it
/// cannot hide the use of a file.
fn find<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    path: &DevicePath,
) -> Result<Option<(DevicePath, Kind)>, Error> {
    let mut found: Option<(DevicePath, Kind)> = None;
    for name in path.as_str().split('/').skip(1) {
        let (entries, parent) = match &found {
            None => (session.list(Directory::Root)?, String::new()),
            Some((path, Kind::Directory)) => (session.list(path)?, path.to_string()),
            Some((_, Kind::File { .. })) => return Ok(None),
        };
        let is_volume = found.is_none();
        let entry = entries.into_iter().find_map(|entry| match entry.name {
            EntryName::Whole(own) if own == name || !is_volume && folded(&own) == folded(name) => {
                Some((own, entry.attributes.kind))
            }
            _ => None,
        });
        let Some((name, kind)) = entry else {
            return Ok(None);
        };
        found = Some((DevicePath::new(format!("{parent}/{name}"))?, kind));
    }
    Ok(found)
}

/// Returns a path in the form that all its spellings share: the file systems ignore the case
/// and skip repeated separators.
fn folded(path: &str) -> String {
    let names = path.split('/').filter(|name| !name.is_empty());
    let names: Vec<String> = names.map(str::to_lowercase).collect();
    names.join("/")
}

fn is_used<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    path: &DevicePath,
) -> Result<bool, RemoveError> {
    let unknown = |reason: Failure| RemoveError::UnknownUse {
        path: path.clone(),
        reason: Box::new(reason),
    };
    let loaded = match load_from(session, External::Device) {
        Ok(Load::Complete(loaded)) => loaded,
        Ok(Load::Stopped { path, .. }) => {
            return Err(unknown(Incompatible::MissingFile { path }.into()));
        }
        Ok(Load::Failed(diagnostics)) => return Err(unknown(Failure::Diagnostics(diagnostics))),
        Err(Failure::Device(error))
            if is_silent(&error) || matches!(error, Error::SessionRestarted) =>
        {
            return Err(error.into());
        }
        Err(failure) => return Err(unknown(failure)),
    };
    let files = loaded.files().iter();
    let netlists = files.filter_map(|file| file.device_path.as_deref());
    let mut netlists = netlists.chain([BOOT]).map(folded);
    let path = folded(path.as_str());
    Ok(match path.rsplit_once('/') {
        Some((directory, MANIFEST_FILE)) => netlists
            .any(|netlist| netlist.rsplit_once('/').map(|(parent, _)| parent) == Some(directory)),
        _ => netlists.any(|netlist| netlist == path),
    })
}
