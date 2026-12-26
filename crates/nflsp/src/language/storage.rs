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

//! Files below the open documents.

use std::collections::BTreeMap;
use std::fs;
use std::io;

use nf_core::netlist::ReadError;

use super::path;

/// Item of a directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub kind: EntryKind,
}

/// Kind of an [`Entry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Directory,
    /// Symbolic link to a directory. A search does not follow it, so that it
    /// ends and finds a file once.
    LinkedDirectory,
}

/// Source of the files that no editor has open. Nothing writes to it.
pub trait Storage: Send + Sync {
    /// Reads the file at an absolute path.
    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError>;

    /// Returns the items of a directory, in any order.
    fn list(&self, path: &str) -> Result<Vec<Entry>, ReadError>;
}

/// File system of the host.
#[derive(Debug, Clone, Copy, Default)]
pub struct Disk;

/// Files in memory, by absolute path.
pub type Memory = BTreeMap<String, Vec<u8>>;

fn read_error(error: &io::Error) -> ReadError {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory | io::ErrorKind::InvalidFilename => {
            ReadError::Missing
        }
        _ => ReadError::Unreadable,
    }
}

impl Storage for Disk {
    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        let metadata = fs::metadata(path).map_err(|error| read_error(&error))?;
        // Opening a pipe would wait for its writer.
        if !metadata.is_file() {
            return Err(ReadError::Missing);
        }
        fs::read(path).map_err(|error| read_error(&error))
    }

    fn list(&self, path: &str) -> Result<Vec<Entry>, ReadError> {
        let entries = fs::read_dir(path).map_err(|error| read_error(&error))?;
        let entry = |entry: io::Result<fs::DirEntry>| {
            let entry = entry.ok()?;
            let kind = entry.file_type().ok()?;
            let is_directory = if kind.is_symlink() {
                fs::metadata(entry.path()).ok()?.is_dir()
            } else {
                kind.is_dir()
            };
            Some(Entry {
                name: entry.file_name().into_string().ok()?,
                kind: match (is_directory, kind.is_symlink()) {
                    (false, _) => EntryKind::File,
                    (true, false) => EntryKind::Directory,
                    (true, true) => EntryKind::LinkedDirectory,
                },
            })
        };
        Ok(entries.filter_map(entry).collect())
    }
}

impl Storage for Memory {
    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        self.get(path).cloned().ok_or(ReadError::Missing)
    }

    fn list(&self, directory: &str) -> Result<Vec<Entry>, ReadError> {
        let mut entries: Vec<Entry> = Vec::new();
        for file in self.keys() {
            let Some(rest) = path::below(directory, file) else {
                continue;
            };
            let (name, kind) = match rest.split_once('/') {
                Some((name, _)) => (name, EntryKind::Directory),
                None => (rest, EntryKind::File),
            };
            if entries.last().is_none_or(|last| last.name != name) {
                let name = name.to_owned();
                entries.push(Entry { name, kind });
            }
        }
        if entries.is_empty() {
            return Err(ReadError::Missing);
        }
        Ok(entries)
    }
}
