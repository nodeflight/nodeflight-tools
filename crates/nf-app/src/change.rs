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

//! Differences between two states of the files of a project.
//!
//! A [`Change`] holds the bytes that it removes beside those that it inserts,
//! so its inverse exists without the command that led to it and restores every
//! byte. An inverse command would not: it cannot name the comments and the
//! layout of a node that is gone.

use std::collections::BTreeMap;

use nf_core::model::ProjectPath;

/// Change of a set of files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Change(BTreeMap<ProjectPath, FileChange>);

#[derive(Debug, Clone, PartialEq, Eq)]
enum FileChange {
    Created(Vec<u8>),
    Removed(Vec<u8>),
    Spliced(Splice),
}

/// Replacement of a part of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Splice {
    at: usize,
    removed: Vec<u8>,
    inserted: Vec<u8>,
}

/// Direction in which a [`Change`] applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Forward,
    Backward,
}

impl FileChange {
    /// Returns the change from `old` to `new`; `None` for equal contents.
    fn between(old: Option<&[u8]>, new: Option<&[u8]>) -> Option<Self> {
        let (old, new) = match (old, new) {
            (None, None) => return None,
            (None, Some(new)) => return Some(Self::Created(new.to_vec())),
            (Some(old), None) => return Some(Self::Removed(old.to_vec())),
            (Some(old), Some(new)) if old == new => return None,
            (Some(old), Some(new)) => (old, new),
        };
        let at = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let (old, new) = (&old[at..], &new[at..]);
        let pairs = old.iter().rev().zip(new.iter().rev());
        let tail = pairs.take_while(|(a, b)| a == b).count();
        Some(Self::Spliced(Splice {
            at,
            removed: old[..old.len() - tail].to_vec(),
            inserted: new[..new.len() - tail].to_vec(),
        }))
    }

    /// Returns the content after the change of `text`; `None` for a text that
    /// the change was not made for.
    fn applied(&self, text: Option<&[u8]>, direction: Direction) -> Option<Option<Vec<u8>>> {
        let is_forward = direction == Direction::Forward;
        match (self, text) {
            (Self::Created(new), None) if is_forward => Some(Some(new.clone())),
            (Self::Removed(old), None) if !is_forward => Some(Some(old.clone())),
            (Self::Created(old), Some(text)) if !is_forward => (text == old).then_some(None),
            (Self::Removed(old), Some(text)) if is_forward => (text == old).then_some(None),
            (Self::Spliced(splice), Some(text)) => {
                let (from, to) = if is_forward {
                    (&splice.removed, &splice.inserted)
                } else {
                    (&splice.inserted, &splice.removed)
                };
                let (head, rest) = text.split_at_checked(splice.at)?;
                let tail = rest.strip_prefix(from.as_slice())?;
                Some(Some([head, to, tail].concat()))
            }
            _ => None,
        }
    }
}

impl Change {
    /// Collects the changes of files, each with its old and its new content.
    pub(crate) fn between<'a>(
        files: impl IntoIterator<Item = (&'a ProjectPath, Option<&'a [u8]>, Option<&'a [u8]>)>,
    ) -> Self {
        let files = files.into_iter();
        let changes = files
            .filter_map(|(path, old, new)| Some((path.clone(), FileChange::between(old, new)?)));
        Self(changes.collect())
    }

    /// Returns the change as bytes. Different changes give different ones.
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (path, change) in &self.0 {
            let (kind, at, parts) = match change {
                FileChange::Created(new) => (0, 0, [&[][..], new]),
                FileChange::Removed(old) => (1, 0, [&old[..], &[]]),
                FileChange::Spliced(splice) => {
                    (2, splice.at, [&splice.removed[..], &splice.inserted])
                }
            };
            bytes.push(kind);
            bytes.extend(at.to_le_bytes());
            for part in [path.as_bytes(), parts[0], parts[1]] {
                bytes.extend(part.len().to_le_bytes());
                bytes.extend(part);
            }
        }
        bytes
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn paths(&self) -> impl Iterator<Item = &ProjectPath> {
        self.0.keys()
    }

    /// Returns whether the change in a direction creates the file at `path`.
    pub(crate) fn creates(&self, path: &ProjectPath, direction: Direction) -> bool {
        match self.0.get(path) {
            Some(FileChange::Created(_)) => direction == Direction::Forward,
            Some(FileChange::Removed(_)) => direction == Direction::Backward,
            _ => false,
        }
    }

    /// Returns the contents after the change. `read` gives the present ones.
    /// `None` when they are not those that the change was made for.
    pub(crate) fn applied<'a>(
        &self,
        read: impl Fn(&ProjectPath) -> Option<&'a [u8]>,
        direction: Direction,
    ) -> Option<BTreeMap<ProjectPath, Option<Vec<u8>>>> {
        let files = self.0.iter();
        let files = files.map(|(path, change)| {
            let text = change.applied(read(path), direction)?;
            Some((path.clone(), text))
        });
        files.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Change, Direction, FileChange};

    #[test]
    fn splices_restore_both_texts() {
        let texts = [
            None,
            Some(""),
            Some("a"),
            Some("aa"),
            Some("aba"),
            Some("ba"),
            Some("aaa"),
        ];
        for old in texts.map(|text| text.map(str::as_bytes)) {
            for new in texts.map(|text| text.map(str::as_bytes)) {
                let Some(change) = FileChange::between(old, new) else {
                    assert_eq!(old, new);
                    continue;
                };
                let owned = |text: Option<&[u8]>| Some(text.map(<[u8]>::to_vec));
                assert_eq!(change.applied(old, Direction::Forward), owned(new));
                assert_eq!(change.applied(new, Direction::Backward), owned(old));
            }
        }
    }

    #[test]
    fn a_change_does_not_apply_to_another_text() {
        let change = FileChange::between(Some(b"one two"), Some(b"one three two"));
        let change = change.expect("texts differ");
        assert_eq!(change.applied(Some(b"on"), Direction::Forward), None);
        assert_eq!(change.applied(Some(b"one two"), Direction::Backward), None);
        assert_eq!(change.applied(None, Direction::Forward), None);
        assert!(Change::default().is_empty());
    }
}
