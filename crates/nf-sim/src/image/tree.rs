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

//! Files of an image as a tree of directories.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use super::ImageError;
use super::name;

/// Directory whose entries are sorted by name in upper case, which is how the
/// file system compares names.
#[derive(Default)]
pub(super) struct Directory<'a> {
    pub(super) entries: BTreeMap<String, Item<'a>>,
}

/// Entry of a directory with its name as given.
pub(super) struct Item<'a> {
    pub(super) name: &'a str,
    pub(super) node: Node<'a>,
}

pub(super) enum Node<'a> {
    File(&'a [u8]),
    Directory(Directory<'a>),
}

impl<'a> Directory<'a> {
    /// Adds a file and the missing directories of its path.
    pub(super) fn insert(&mut self, path: &'a str, content: &'a [u8]) -> Result<(), ImageError> {
        if !path.split('/').all(name::is_valid) {
            return Err(ImageError::Path(path.to_owned()));
        }
        let duplicate = || ImageError::Duplicate(path.to_owned());
        let (parents, file) = match path.rsplit_once('/') {
            Some((parents, file)) => (Some(parents), file),
            None => (None, path),
        };
        let mut directory = self;
        for name in parents.into_iter().flat_map(|parents| parents.split('/')) {
            let entry = directory.entries.entry(name.to_ascii_uppercase());
            let item = entry.or_insert_with(|| Item {
                name,
                node: Node::Directory(Directory::default()),
            });
            directory = match &mut item.node {
                Node::Directory(inner) => inner,
                Node::File(_) => return Err(duplicate()),
            };
        }
        match directory.entries.entry(file.to_ascii_uppercase()) {
            Entry::Occupied(_) => Err(duplicate()),
            Entry::Vacant(entry) => {
                entry.insert(Item {
                    name: file,
                    node: Node::File(content),
                });
                Ok(())
            }
        }
    }
}
