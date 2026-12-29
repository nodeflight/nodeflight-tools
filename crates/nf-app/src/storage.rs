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

//! Place of the files of a project.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use nf_core::catalog::Listing;
use nf_core::netlist::{Directory, Files, ReadError};

/// Files of the directory that holds a project file, by project path.
///
/// Implemented for [`Directory`], a directory of the host, and for a map from
/// project paths to contents.
pub trait Storage: Listing {
    /// Returns the absolute path of the file or directory that `path` leads
    /// to, with `/` between the components, every symbolic link followed and
    /// the case as stored. Two paths of one file give the same text. Of a path
    /// that does not exist, the existing part is resolved. The empty path is
    /// the directory of the project file.
    fn resolve(&self, path: &str) -> io::Result<String>;

    /// Returns the names of the directories directly in `directory`, in any order.
    /// A symbolic link is none, so that a search ends. The empty path is the directory
    /// of the project file.
    fn directories(&self, directory: &str) -> Result<Vec<String>, ReadError>;

    /// Writes a new file and creates its directories. An existing file is an
    /// error and stays as it is.
    fn create(&mut self, path: &str, bytes: &[u8]) -> io::Result<()>;

    /// Replaces the content of an existing file. Readers see the old or the
    /// new content, never a part.
    fn replace(&mut self, path: &str, bytes: &[u8]) -> io::Result<()>;

    /// Removes a file.
    fn remove(&mut self, path: &str) -> io::Result<()>;
}

impl Storage for Directory {
    fn resolve(&self, path: &str) -> io::Result<String> {
        let mut existing = self.root().join(path);
        let mut missing: Vec<OsString> = Vec::new();
        let mut resolved = loop {
            match fs::canonicalize(&existing) {
                Ok(resolved) => break resolved,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    // A link to nothing exists, and what it leads to cannot be
                    // told.
                    if fs::symlink_metadata(&existing).is_ok() {
                        return Err(error);
                    }
                    let Some(Component::Normal(name)) = existing.components().next_back() else {
                        return Err(error);
                    };
                    missing.push(name.to_owned());
                    if !existing.pop() {
                        return Err(error);
                    }
                    if existing.as_os_str().is_empty() {
                        existing.push(".");
                    }
                }
                Err(error) => return Err(error),
            }
        };
        resolved.extend(missing.iter().rev());
        let mut text = String::new();
        for component in resolved.components() {
            let name = match component {
                Component::RootDir => continue,
                Component::Prefix(prefix) => prefix.as_os_str(),
                other => other.as_os_str(),
            };
            let name = name.to_str().ok_or(io::ErrorKind::InvalidData)?;
            text.push('/');
            text.push_str(name);
        }
        Ok(text)
    }

    fn directories(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        let error = |error: io::Error| match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => ReadError::Missing,
            _ => ReadError::Unreadable,
        };
        let entries = fs::read_dir(self.root().join(directory)).map_err(error)?;
        let names = entries.filter_map(|entry| {
            let entry = entry.ok()?;
            // The type is the one of a link itself.
            let is_directory = entry.file_type().ok()?.is_dir();
            is_directory.then(|| entry.file_name().into_string().ok())?
        });
        Ok(names.collect())
    }

    fn create(&mut self, path: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.root().join(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut options = OpenOptions::new();
        let mut file = options.write(true).create_new(true).open(&path)?;
        let result = file.write_all(bytes).and_then(|()| file.sync_all());
        if result.is_err() {
            // The first error is the one to report.
            let _ = fs::remove_file(&path);
        }
        result
    }

    fn replace(&mut self, path: &str, bytes: &[u8]) -> io::Result<()> {
        // A symbolic link stays one.
        let path = fs::canonicalize(self.root().join(path))?;
        let permissions = fs::metadata(&path)?.permissions();
        let mut name = OsString::from(".");
        name.push(path.file_name().unwrap_or_default());
        name.push(format!(".{}.tmp", std::process::id()));
        let temporary = path.with_file_name(name);
        let mut options = OpenOptions::new();
        let mut file = options.write(true).create_new(true).open(&temporary)?;
        let write = || {
            // First the permissions: a private file stays private.
            file.set_permissions(permissions)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            fs::rename(&temporary, &path)
        };
        let result = write();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    fn remove(&mut self, path: &str) -> io::Result<()> {
        fs::remove_file(self.root().join(path))
    }
}

/// Storage that the program chooses at run time.
impl Storage for Box<dyn Storage> {
    fn resolve(&self, path: &str) -> io::Result<String> {
        (**self).resolve(path)
    }

    fn directories(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        (**self).directories(directory)
    }

    fn create(&mut self, path: &str, bytes: &[u8]) -> io::Result<()> {
        (**self).create(path, bytes)
    }

    fn replace(&mut self, path: &str, bytes: &[u8]) -> io::Result<()> {
        (**self).replace(path, bytes)
    }

    fn remove(&mut self, path: &str) -> io::Result<()> {
        (**self).remove(path)
    }
}

impl Files for Box<dyn Storage> {
    fn name(&self, path: &str) -> String {
        (**self).name(path)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        (**self).read(path)
    }
}

impl Listing for Box<dyn Storage> {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        (**self).list(directory)
    }
}

/// Access to the path of a [`Directory`].
trait Root {
    fn root(&self) -> PathBuf;
}

impl Root for Directory {
    /// Returns the path of the directory, `.` for the empty one.
    fn root(&self) -> PathBuf {
        if self.0.as_os_str().is_empty() {
            return Path::new(".").to_owned();
        }
        self.0.clone()
    }
}

/// Directory of the project file in the paths that a map resolves.
const MEMORY_ROOT: &str = "/project";

impl Storage for BTreeMap<String, Vec<u8>> {
    fn resolve(&self, path: &str) -> io::Result<String> {
        let mut parts: Vec<&str> = Vec::new();
        for part in MEMORY_ROOT.split('/').chain(path.split('/')) {
            match part {
                "" | "." => {}
                ".." => drop(parts.pop()),
                part => parts.push(part),
            }
        }
        Ok(format!("/{}", parts.join("/")))
    }

    fn directories(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        let below = |path: &'_ String| -> Option<usize> {
            if directory.is_empty() {
                return Some(0);
            }
            let rest = path.strip_prefix(directory)?;
            rest.starts_with('/').then_some(directory.len() + 1)
        };
        let paths = self.keys();
        let paths = paths.filter_map(|path| Some(&path[below(path)?..]));
        let mut paths = paths.peekable();
        if paths.peek().is_none() && !directory.is_empty() {
            return Err(ReadError::Missing);
        }
        let names = paths.filter_map(|path| path.split_once('/').map(|(name, _)| name));
        let names: BTreeSet<&str> = names.filter(|name| *name != "..").collect();
        Ok(names.into_iter().map(str::to_owned).collect())
    }

    fn create(&mut self, path: &str, bytes: &[u8]) -> io::Result<()> {
        if self.contains_key(path) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        self.insert(path.to_owned(), bytes.to_vec());
        Ok(())
    }

    fn replace(&mut self, path: &str, bytes: &[u8]) -> io::Result<()> {
        let old = self.get_mut(path).ok_or(io::ErrorKind::NotFound)?;
        *old = bytes.to_vec();
        Ok(())
    }

    fn remove(&mut self, path: &str) -> io::Result<()> {
        let removed = BTreeMap::remove(self, path);
        removed.map(drop).ok_or(io::ErrorKind::NotFound.into())
    }
}
