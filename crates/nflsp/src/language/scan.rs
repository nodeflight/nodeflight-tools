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

//! Search for the files of a workspace folder.

use std::collections::BTreeSet;

use nf_core::catalog::INDEX_FILE;
use nf_core::format::FileKind;

use super::path;
use super::storage::{Entry, EntryKind, Storage};

/// Directories that hold output or packages, never sources.
const SKIPPED: [&str; 3] = ["build", "node_modules", "out"];

/// File in a directory that a program can fill again, such as the output of cargo.
const CACHE_TAG: &str = "CACHEDIR.TAG";

/// Limit of a search, for a workspace folder such as a home directory.
const MAX_DIRECTORIES: usize = 20_000;

/// Files of NodeFlight below a directory, without copies and output.
#[derive(Debug, Default)]
pub struct Scan {
    /// Directories whose files count.
    directories: BTreeSet<String>,
    files: Vec<String>,
}

impl Scan {
    /// Searches `root` and the directories below it. Leaves out:
    ///
    /// - hidden directories, those of [`SKIPPED`], and symbolic links
    /// - directories with the file [`CACHE_TAG`]
    /// - directories that a `.gitignore` above them names, without patterns
    /// - other repositories
    /// - exported catalogs, which hold copies of the descriptions
    pub fn read(storage: &dyn Storage, root: &str) -> Self {
        let mut scan = Self::default();
        let mut pending = vec![(root.to_owned(), Vec::new())];
        while let Some((directory, mut ignored)) = pending.pop() {
            if scan.directories.len() == MAX_DIRECTORIES {
                break;
            }
            let Ok(mut entries) = storage.list(&directory) else {
                continue;
            };
            entries.sort_by(|a, b| a.name.cmp(&b.name));
            let has = |name: &str| entries.iter().any(|entry| entry.name == name);
            if has(INDEX_FILE) || has(CACHE_TAG) || (directory != root && has(".git")) {
                continue;
            }
            if has(".gitignore")
                && let Ok(text) = storage.read(&path::join(&directory, ".gitignore"))
            {
                ignored.extend(Ignored::parse(&directory, &String::from_utf8_lossy(&text)));
            }
            for Entry { name, kind } in entries {
                let path = path::join(&directory, &name);
                match kind {
                    EntryKind::File if FileKind::of_path(&name).is_some() => {
                        scan.files.push(path);
                    }
                    EntryKind::Directory
                        if !name.starts_with('.')
                            && !SKIPPED.contains(&name.as_str())
                            && !ignored.iter().any(|rule| rule.matches(&path)) =>
                    {
                        pending.push((path, ignored.clone()));
                    }
                    _ => {}
                }
            }
            scan.directories.insert(directory);
        }
        scan.files.sort_unstable();
        scan
    }

    /// Returns the files, sorted.
    pub fn files(&self) -> &[String] {
        &self.files
    }

    /// Returns whether the search looked into the directory of `path`.
    pub fn covers(&self, path: &str) -> bool {
        path::parent(path).is_some_and(|directory| self.directories.contains(directory))
    }
}

/// Line of a `.gitignore` without wildcards.
#[derive(Debug, Clone)]
enum Ignored {
    /// Directory at one place.
    Path(String),
    /// Every directory of the name below `directory`.
    Name { directory: String, name: String },
}

impl Ignored {
    fn parse(directory: &str, text: &str) -> Vec<Self> {
        let rule = |line: &str| {
            let line = line.trim();
            if line.is_empty() || line.starts_with(['#', '!']) || line.contains(['*', '?', '[']) {
                return None;
            }
            let line = line.trim_end_matches('/');
            Some(if line.contains('/') {
                Self::Path(path::join(directory, line))
            } else {
                Self::Name {
                    directory: directory.to_owned(),
                    name: line.to_owned(),
                }
            })
        };
        text.lines().filter_map(rule).collect()
    }

    fn matches(&self, path: &str) -> bool {
        match self {
            Self::Path(ignored) => ignored == path,
            Self::Name { directory, name } => {
                path::name(path) == name && path::below(directory, path).is_some()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Scan;
    use crate::language::storage::Memory;

    #[test]
    fn copies_and_output_are_not_found() {
        let paths = [
            "/w/.gitignore",
            "/w/a.nfmod",
            "/w/src/b.nfmod",
            "/w/src/notes.txt",
            "/w/out/t/modules/a.nfmod",
            "/w/src/build/a.nfmod",
            "/w/.cache/a.nfmod",
            "/w/assets/a.nfmod",
            "/w/src/assets/c.nfmod",
            "/w/src/gen/a.nfmod",
            "/w/export/catalog.nfcat",
            "/w/export/modules/a.nfmod",
            "/w/target/CACHEDIR.TAG",
            "/w/target/debug/a.nfmod",
            "/w/src/target/d.nfmod",
            "/w/vendor/.git",
            "/w/vendor/a.nfmod",
        ];
        let mut storage: Memory = paths.map(|path| (path.to_owned(), Vec::new())).into();
        let ignore = b"# output\n/assets\ngen/\n*.o\n".to_vec();
        storage.insert("/w/.gitignore".to_owned(), ignore);
        let scan = Scan::read(&storage, "/w");
        let expected = [
            "/w/a.nfmod",
            "/w/src/assets/c.nfmod",
            "/w/src/b.nfmod",
            "/w/src/target/d.nfmod",
        ];
        assert_eq!(scan.files(), expected);
        assert!(scan.covers("/w/src/new.nfmod"));
        assert!(!scan.covers("/w/out/new.nfmod"));
    }
}
