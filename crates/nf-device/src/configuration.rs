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

//! Configuration of a device, loaded from its files as the device does.

use std::cell::RefCell;

use nf_core::netlist::{
    DeviceDirectory, Files, Load, Loaded, PathMap, ReadError, SourceFile, load,
};
use nfcp::error::Failure as Refusal;
use nfcp::file::{DevicePath, Directory, EntryName, Kind};
use nfcp::{Clock, Error, Session, Transport};

use crate::build::Build;
use crate::compatibility::Incompatible;
use crate::failure::{Failure, is_silent};
use crate::update::Internal;

/// File that the load of a device starts from.
pub const BOOT: &str = "/int/boot.nfnet";

/// Source of the files beside those of `/int`.
#[derive(Clone, Copy)]
pub(crate) enum External<'a> {
    /// The device itself.
    Device,
    /// A build in place of the files of the device.
    Build(&'a Build),
}

/// Volume of a device that serves the loader of `nf-core`.
struct Volume<'v, 's, 'c, T, C> {
    /// Path of the volume, `/int`.
    path: String,
    session: &'v RefCell<&'s mut Session<'c, T, C>>,
    /// First failure other than a missing file, after which no file is read.
    failure: &'v RefCell<Option<Unreadable>>,
}

/// Failure to read a file of a device, other than a missing one.
#[derive(Debug)]
pub struct Unreadable {
    /// The file that cannot be read.
    pub path: DevicePath,
    /// The answer of the device.
    pub error: Error,
}

impl<T: Transport, C: Clock> Files for Volume<'_, '_, '_, T, C> {
    fn name(&self, path: &str) -> String {
        format!("{}/{path}", self.path)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        // The device opens no file with an invalid path.
        let path = DevicePath::new(self.name(path)).map_err(|_| ReadError::Missing)?;
        let mut failure = self.failure.borrow_mut();
        if failure.is_some() {
            return Err(ReadError::Unreadable);
        }
        match self.session.borrow_mut().read_file(&path) {
            Ok(bytes) => Ok(bytes),
            Err(error) => match error.failure() {
                Some(Refusal::NotFound | Refusal::Denied) => Err(ReadError::Missing),
                _ => {
                    *failure = Some(Unreadable { path, error });
                    Err(ReadError::Unreadable)
                }
            },
        }
    }
}

/// Files of a build below their volume.
struct BuildVolume<'a> {
    build: &'a Build,
    files: std::collections::BTreeMap<String, Vec<u8>>,
}

impl Files for BuildVolume<'_> {
    fn name(&self, path: &str) -> String {
        format!("{}/{path}", self.build.volume())
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        self.files.read(path)
    }
}

/// Calls `inspect` with the disks of the device, and `internal` in place of its
/// `/int`. A file that the device cannot read takes the place of the result. A
/// device that does not answer is a failure.
pub fn with_disks<T: Transport, C: Clock, R>(
    session: &mut Session<'_, T, C>,
    internal: impl Files,
    inspect: impl FnOnce(&PathMap<'_>) -> R,
) -> Result<Result<R, Unreadable>, Failure> {
    let volumes = session.list(Directory::Root)?;
    let session = RefCell::new(session);
    let failure = RefCell::new(None);
    let mut map = PathMap::default();
    map.insert(DeviceDirectory::internal(), internal);
    for entry in &volumes {
        if let (EntryName::Whole(name), Kind::Directory) = (&entry.name, entry.attributes.kind)
            && let Some(directory) = DeviceDirectory::new(&format!("/{name}"))
            && directory != DeviceDirectory::internal()
        {
            let path = directory.as_str().to_owned();
            let (session, failure) = (&session, &failure);
            let files = Volume {
                path,
                session,
                failure,
            };
            map.insert(directory, files);
        }
    }
    let result = inspect(&map);
    drop(map);
    match failure.into_inner() {
        Some(Unreadable { error, .. }) if is_silent(&error) => Err(error.into()),
        Some(unreadable) => Ok(Err(unreadable)),
        None => Ok(Ok(result)),
    }
}

/// Loads the configuration that starts at [`BOOT`] of the device.
pub(crate) fn load_from<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    external: External<'_>,
) -> Result<Load, Failure> {
    let volumes = match external {
        External::Device => session.list(Directory::Root)?,
        External::Build(_) => Vec::new(),
    };
    let session = RefCell::new(session);
    let failure = RefCell::new(None);
    let volume = |path: &str| Volume {
        path: path.to_owned(),
        session: &session,
        failure: &failure,
    };
    let internal = volume(DeviceDirectory::internal().as_str());
    let boot = internal.read("boot.nfnet");
    let mut map = PathMap::default();
    map.insert(DeviceDirectory::internal(), internal);
    for entry in &volumes {
        if let (EntryName::Whole(name), Kind::Directory) = (&entry.name, entry.attributes.kind)
            && let Some(directory) = DeviceDirectory::new(&format!("/{name}"))
        {
            let files = volume(directory.as_str());
            map.insert(directory, files);
        }
    }
    if let External::Build(build) = external
        && let Some(directory) = DeviceDirectory::new(build.volume())
    {
        let files = build.volume_files();
        map.insert(directory, BuildVolume { build, files });
    }
    let result = boot.map(|bytes| {
        let name = BOOT.to_owned();
        load(SourceFile { name, bytes }, &map)
    });
    drop(map);
    match (failure.into_inner(), result) {
        (Some(Unreadable { error, .. }), _) => Err(error.into()),
        (None, Ok(load)) => Ok(load),
        (None, Err(_)) => Err(Incompatible::MissingBoot.into()),
    }
}

/// Loads the configuration that a device with the files `internal` in `/int` has with the
/// files of a build.
pub(crate) fn load_build(internal: &Internal, build: &Build) -> Result<Load, Failure> {
    let boot = internal.file("boot.nfnet");
    let bytes = boot.ok_or(Incompatible::MissingBoot)?.clone();
    let mut map = PathMap::default();
    map.insert(DeviceDirectory::internal(), internal);
    if let Some(directory) = DeviceDirectory::new(build.volume()) {
        let files = build.volume_files();
        map.insert(directory, BuildVolume { build, files });
    }
    let name = BOOT.to_owned();
    Ok(load(SourceFile { name, bytes }, &map))
}

/// Reports whether a load includes the file `path` of the device.
pub(crate) fn loads(loaded: &Loaded, path: &DevicePath) -> bool {
    // The file system skips repeated separators.
    let components = |path: &str| -> Vec<String> {
        let parts = path.split('/').filter(|part| !part.is_empty());
        parts.map(str::to_owned).collect()
    };
    let wanted = components(path.as_str());
    let mut paths = loaded
        .files()
        .iter()
        .filter_map(|f| f.device_path.as_deref());
    paths.any(|path| components(path) == wanted)
}
