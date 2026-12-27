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

//! Changes that others make to the files of an open project.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use nf_core::digest::Digest;
use nf_core::format::FileKind;
use nf_core::model::ProjectPath;
use nf_core::netlist::ReadError;

/// Content of a file in the storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Content {
    Missing,
    Unreadable,
    Bytes(Digest),
}

impl Content {
    pub(crate) fn of(read: &Result<Vec<u8>, ReadError>) -> Self {
        match read {
            Ok(bytes) => Self::Bytes(Digest::of(bytes)),
            Err(ReadError::Missing) => Self::Missing,
            Err(ReadError::Unreadable) => Self::Unreadable,
        }
    }

    pub(crate) fn of_known(bytes: Option<&[u8]>) -> Self {
        bytes.map_or(Self::Missing, |bytes| Self::Bytes(Digest::of(bytes)))
    }
}

/// Names in a directory whose suffix belongs to a file format, sorted; `None`
/// for a directory that cannot be read.
pub(crate) type Names = Option<BTreeSet<String>>;

/// Selects the names that a load can depend on.
pub(crate) fn known_names(listed: Result<Vec<String>, ReadError>) -> Names {
    let names = listed.ok()?.into_iter();
    Some(names.filter(|n| FileKind::of_path(n).is_some()).collect())
}

/// What a load has read from the storage beside the own files: libraries, the
/// catalog, and listed files that do not exist.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Reads {
    pub(crate) files: BTreeMap<String, Content>,
    pub(crate) directories: BTreeMap<String, Names>,
}

impl Reads {
    pub(crate) fn extend(&mut self, other: Self) {
        self.files.extend(other.files);
        self.directories.extend(other.directories);
    }
}

/// [`Reads`] while they grow behind the shared reference that a load has.
#[derive(Debug, Default)]
pub(crate) struct Recorder(RefCell<Reads>);

impl Recorder {
    pub(crate) fn file(&self, path: &str, read: &Result<Vec<u8>, ReadError>) {
        let mut reads = self.0.borrow_mut();
        reads.files.insert(path.to_owned(), Content::of(read));
    }

    pub(crate) fn directory(&self, path: &str, listed: &Result<Vec<String>, ReadError>) {
        let names = known_names(listed.clone());
        let mut reads = self.0.borrow_mut();
        reads.directories.insert(path.to_owned(), names);
    }

    pub(crate) fn finish(self) -> Reads {
        self.0.into_inner()
    }
}

/// Files whose content in the storage is no longer the one that the workspace
/// knows. Two values are equal when the storage has the same contents.
///
/// A choice of the user names the changes that it was made for:
/// [`Workspace::reload_from`](crate::Workspace::reload_from) and
/// [`Workspace::keep_present`](crate::Workspace::keep_present) refuse it when
/// the files have changed again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StorageChanges {
    pub(crate) own: BTreeMap<ProjectPath, Content>,
    pub(crate) foreign: BTreeMap<String, Content>,
    pub(crate) directories: BTreeMap<String, Names>,
}

impl StorageChanges {
    pub fn is_empty(&self) -> bool {
        self.own.is_empty() && self.foreign.is_empty() && self.directories.is_empty()
    }

    /// Returns the own files of the project among the changed ones, sorted.
    pub fn own(&self) -> impl ExactSizeIterator<Item = &ProjectPath> {
        self.own.keys()
    }

    /// Returns the paths of all changed files, sorted. A directory of a library
    /// or of the catalog is among them when its files have come or gone.
    pub fn paths(&self) -> Vec<&str> {
        let own = self.own.keys().map(ProjectPath::as_str);
        let foreign = self.foreign.keys().map(String::as_str);
        let directories = self.directories.keys().map(String::as_str);
        let mut paths: Vec<_> = own.chain(foreign).chain(directories).collect();
        paths.sort_unstable();
        paths
    }
}

/// Part of the storage that the project depends on.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dependency {
    /// Content and existence of the file at a project path.
    File(String),
    /// Names in the directory at a project path that belong to a file format.
    Directory(String),
}
