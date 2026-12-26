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

//! Files of a device and where the host finds them.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

/// File to load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    /// Path of the file in diagnostics.
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Reason why a file has no content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    /// No file has the path.
    Missing,
    /// The path names a file that cannot be read.
    Unreadable,
}

/// Files of one directory, of the device or of a project.
///
/// A path is relative to the directory: components joined by `/`, none of
/// them empty or `.`. The path of a project file may start with `..`
/// components; no other path has them.
pub trait Files {
    /// Returns the path of a file in diagnostics.
    fn name(&self, path: &str) -> String;

    /// Reads a file.
    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError>;
}

/// Files in memory, by path.
impl Files for BTreeMap<String, Vec<u8>> {
    fn name(&self, path: &str) -> String {
        path.to_owned()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        self.get(path).cloned().ok_or(ReadError::Missing)
    }
}

/// Files of a directory of the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directory(pub PathBuf);

impl Files for Directory {
    fn name(&self, path: &str) -> String {
        self.0.join(path).display().to_string()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        let path = self.0.join(path);
        let error = |error: io::Error| match error.kind() {
            io::ErrorKind::NotFound
            | io::ErrorKind::NotADirectory
            | io::ErrorKind::InvalidFilename => ReadError::Missing,
            _ => ReadError::Unreadable,
        };
        // A device opens files only; a directory counts as missing.
        if !fs::metadata(&path).map_err(error)?.is_file() {
            return Err(ReadError::Missing);
        }
        fs::read(&path).map_err(error)
    }
}

/// Top directory of the device, the mount point of a file system: `/int`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DeviceDirectory(String);

impl DeviceDirectory {
    /// Checks `path`; `None` unless it is `/` and one component.
    pub fn new(path: &str) -> Option<Self> {
        let name = path.strip_prefix('/')?;
        let valid = !name.contains('/') && !matches!(name, "" | "." | "..");
        valid.then(|| Self(path.to_owned()))
    }

    /// Returns the directory of the internal files, `/int`.
    pub fn internal() -> Self {
        Self("/int".to_owned())
    }

    /// Returns the directory of the external storage, `/ext`.
    pub fn external() -> Self {
        Self("/ext".to_owned())
    }

    /// Returns the path of the directory.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Sources of the directories of the device.
#[derive(Default)]
pub struct PathMap<'a> {
    directories: BTreeMap<DeviceDirectory, Box<dyn Files + 'a>>,
}

/// Result of a look-up in a [`PathMap`].
pub(super) enum Located {
    Found(SourceFile),
    /// The directory of the path has a source, which does not have the file.
    Missing {
        directory: DeviceDirectory,
    },
    /// The directory of the path has no source.
    Unmapped {
        directory: DeviceDirectory,
    },
    /// The file cannot be read, or the path is not below a directory of the
    /// device.
    Unreadable,
}

impl<'a> PathMap<'a> {
    /// Serves `directory` from `files`, in place of its previous source.
    pub fn insert(&mut self, directory: DeviceDirectory, files: impl Files + 'a) {
        self.directories.insert(directory, Box::new(files));
    }

    /// Returns whether `directory` has a source.
    pub fn contains(&self, directory: &DeviceDirectory) -> bool {
        self.directories.contains_key(directory)
    }

    /// Reads the file at a path of the device.
    pub(super) fn locate(&self, path: &str) -> Located {
        let mut parts = path.splitn(3, '/');
        let (Some(""), Some(top), Some(rest)) = (parts.next(), parts.next(), parts.next()) else {
            return Located::Unreadable;
        };
        let Some(directory) = DeviceDirectory::new(&format!("/{top}")) else {
            return Located::Unreadable;
        };
        let Some(files) = self.directories.get(&directory) else {
            return Located::Unmapped { directory };
        };
        // The file system of the device skips repeated separators and has no
        // `.` and `..`. The host must not leave the directory through them.
        let components: Vec<&str> = rest.split('/').filter(|c| !c.is_empty()).collect();
        if components.is_empty() || components.iter().any(|c| matches!(*c, "." | "..")) {
            return Located::Missing { directory };
        }
        let path = components.join("/");
        match files.read(&path) {
            Ok(bytes) => Located::Found(SourceFile {
                name: files.name(&path),
                bytes,
            }),
            Err(ReadError::Missing) => Located::Missing { directory },
            Err(ReadError::Unreadable) => Located::Unreadable,
        }
    }
}
