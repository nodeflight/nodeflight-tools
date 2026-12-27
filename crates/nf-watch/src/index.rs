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

//! Directories and directory entries that decide what the targets lead to.

use std::collections::{BTreeMap, BTreeSet, btree_map};
use std::fs;
use std::path::{self, Component, Path, PathBuf};

use crate::Target;

/// Symbolic links in one path before it counts as a loop, as in Linux.
const LINKS: usize = 40;

/// Use of a watched directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Role {
    /// Leads to another directory. Without its watch, only a rename or a
    /// replacement of that directory goes unnoticed.
    Passage,
    /// Holds a target, or the first missing part of its path.
    Place,
}

/// State of the file system around the targets, as of its construction. Every
/// path of the operating system in it is free of symbolic links and `..`.
#[derive(Debug, Default)]
pub(crate) struct Index {
    directories: BTreeMap<PathBuf, Role>,
    /// From an entry on the way to targets to the paths of the targets.
    entries: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    /// From an existing directory to the targets that cover its files, as path
    /// and extension.
    listings: BTreeMap<PathBuf, BTreeSet<(PathBuf, String)>>,
}

impl Index {
    pub(crate) fn new(targets: &BTreeSet<Target>) -> Self {
        let mut index = Self::default();
        for target in targets {
            let trail = Trail::follow(target.path());
            let holders = trail.entries.iter().rev();
            let holders = holders.filter_map(|entry| entry.parent());
            for (distance, holder) in holders.enumerate() {
                let role = if distance == 0 {
                    Role::Place
                } else {
                    Role::Passage
                };
                index.add_directory(holder.to_owned(), role);
            }
            if let (Target::Directory { path, extension }, End::Directory(directory)) =
                (target, trail.end)
            {
                index.add_directory(directory.clone(), Role::Place);
                let listing = index.listings.entry(directory).or_default();
                listing.insert((path.clone(), extension.clone()));
            }
            for entry in trail.entries {
                let targets = index.entries.entry(entry).or_default();
                targets.insert(target.path().clone());
            }
        }
        index
    }

    fn add_directory(&mut self, path: PathBuf, role: Role) {
        let present = self.directories.entry(path).or_insert(role);
        *present = role.max(*present);
    }

    /// Returns the directories to watch, each after those that contain it.
    pub(crate) fn directories(&self) -> btree_map::Keys<'_, PathBuf, Role> {
        self.directories.keys()
    }

    pub(crate) fn role(&self, directory: &Path) -> Option<Role> {
        self.directories.get(directory).copied()
    }

    /// Returns the paths for the change when the directory entry `path` of the
    /// operating system changes.
    pub(crate) fn affected(&self, path: &Path) -> BTreeSet<PathBuf> {
        let mut affected = self.entries.get(path).cloned().unwrap_or_default();
        let listing = path.parent().and_then(|parent| self.listings.get(parent));
        if let (Some(listing), Some(name)) = (listing, path.file_name()) {
            let extension = path.extension();
            let covering = listing
                .iter()
                .filter(|(_, covered)| extension == Some(covered.as_ref()));
            affected.extend(covering.map(|(directory, _)| directory.join(name)));
        }
        affected
    }
}

/// Way from the root to what a path leads to.
#[derive(Debug, PartialEq, Eq)]
struct Trail {
    /// Every directory entry that is looked up, in order. The last one can be
    /// missing.
    entries: Vec<PathBuf>,
    end: End,
}

#[derive(Debug, PartialEq, Eq)]
enum End {
    Directory(PathBuf),
    /// A file, or nothing that can be reached.
    Other,
}

impl Trail {
    /// Follows a path as the operating system does: `..` after a symbolic link
    /// is the parent of what the link leads to.
    fn follow(path: &Path) -> Self {
        let mut entries = Vec::new();
        let end = Self::walk(path, &mut entries).unwrap_or(End::Other);
        Self { entries, end }
    }

    /// Returns `None` where the path leads no further.
    fn walk(path: &Path, entries: &mut Vec<PathBuf>) -> Option<End> {
        let mut rest = path::absolute(path).ok()?;
        let mut current = PathBuf::new();
        let mut links = 0;
        loop {
            let mut components = rest.components();
            let Some(component) = components.next() else {
                return Some(End::Directory(current));
            };
            let mut after = components.as_path().to_owned();
            match component {
                Component::Prefix(_) | Component::RootDir => current.push(component),
                Component::CurDir => {}
                Component::ParentDir => drop(current.pop()),
                Component::Normal(name) => {
                    let entry = current.join(name);
                    entries.push(entry.clone());
                    let kind = fs::symlink_metadata(&entry).ok()?.file_type();
                    if kind.is_symlink() {
                        links += 1;
                        if links > LINKS {
                            return None;
                        }
                        after = fs::read_link(&entry).ok()?.join(after);
                    } else if kind.is_dir() {
                        current = entry;
                    } else {
                        return None;
                    }
                }
            }
            rest = after;
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::{End, Index, Role, Trail};
    use crate::Target;
    use std::collections::BTreeSet;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};
    use tempfile::TempDir;

    /// Returns a directory and its path without symbolic links.
    fn scratch() -> (TempDir, PathBuf) {
        let directory = tempfile::tempdir().expect("directory is writable");
        let path = directory.path().canonicalize().expect("path exists");
        (directory, path)
    }

    /// Follows a path and returns the entries below `root`.
    fn follow(root: &Path, path: &str) -> (Vec<String>, End) {
        let trail = Trail::follow(&root.join(path));
        let below = trail.entries.iter().filter_map(|entry| {
            let entry = entry.strip_prefix(root).ok()?;
            (!entry.as_os_str().is_empty()).then(|| entry.display().to_string())
        });
        (below.collect(), trail.end)
    }

    #[test]
    fn a_trail_ends_at_the_first_missing_entry() {
        let (_directory, root) = scratch();
        fs::create_dir(root.join("a")).expect("directory is writable");
        fs::write(root.join("a/file"), "").expect("directory is writable");
        assert_eq!(
            follow(&root, "a"),
            (vec!["a".into()], End::Directory(root.join("a")))
        );
        let entries = vec!["a".into(), "a/file".into()];
        assert_eq!(follow(&root, "a/file"), (entries.clone(), End::Other));
        assert_eq!(follow(&root, "a/file/x"), (entries, End::Other));
        let entries = vec!["a".into(), "a/b".into()];
        assert_eq!(follow(&root, "a/b/../c"), (entries, End::Other));
    }

    #[test]
    fn a_trail_follows_links_before_parent_directories() {
        let (_directory, root) = scratch();
        fs::create_dir_all(root.join("far/deep")).expect("directory is writable");
        fs::write(root.join("far/file"), "").expect("directory is writable");
        symlink("far/deep", root.join("link")).expect("directory is writable");
        let entries = ["link", "far", "far/deep", "far/file"].map(String::from);
        assert_eq!(follow(&root, "link/../file"), (entries.into(), End::Other));
    }

    #[test]
    fn a_loop_of_links_ends() {
        let (_directory, root) = scratch();
        symlink("b", root.join("a")).expect("directory is writable");
        symlink("a", root.join("b")).expect("directory is writable");
        assert_eq!(follow(&root, "a").1, End::Other);
    }

    #[test]
    fn a_place_of_one_target_is_no_mere_passage_of_another() {
        let (_directory, root) = scratch();
        fs::create_dir_all(root.join("a/b")).expect("directory is writable");
        let file = |path: &str| Target::File(root.join(path));
        let index = Index::new(&BTreeSet::from([file("a/b/file"), file("a/file")]));
        assert_eq!(index.role(&root), Some(Role::Passage));
        assert_eq!(index.role(&root.join("a")), Some(Role::Place));
        assert_eq!(index.role(&root.join("a/b")), Some(Role::Place));
        assert_eq!(index.role(&root.join("a/b/file")), None);
    }
}
