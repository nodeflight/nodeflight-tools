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

//! Search for the scenarios below the directory of a project.

use std::collections::VecDeque;

use nf_core::catalog::INDEX_FILE;
use nf_core::format::{FileKind, Format};

use crate::storage::Storage;

/// Directories that hold the output of a build or packages, never scenarios.
const SKIPPED: [&str; 2] = ["build", "node_modules"];

/// File in a directory that a program can fill again, such as the output of cargo.
const CACHE_TAG: &str = "CACHEDIR.TAG";

/// Directory with output, which can be scenarios that a program has written.
const OUTPUT: &str = "out";

/// Limit of a search, for a project in a directory such as a home directory.
const MAX_DIRECTORIES: usize = 20_000;

/// Limit for ignored directories, which can hold the output of any program. The editor searches
/// each time its window gets the focus.
const MAX_IGNORED: usize = 2000;

/// Repository of others, or the one of the project: a directory, or a file in a submodule.
const REPOSITORY: &str = ".git";

const IGNORE_FILE: &str = ".gitignore";

/// Directory that a search has not read yet, with the rules that count in it.
#[derive(Debug, Clone)]
struct Pending {
    path: String,
    ignored: Vec<Ignored>,
}

/// Search in the directory of the project file and those below it. Leaves out:
///
/// - hidden directories, those of [`SKIPPED`], and symbolic links to directories
/// - directories with the file [`CACHE_TAG`]
/// - other repositories
/// - exported catalogs
/// - what is beyond the limit
///
/// A directory that cannot be read is skipped.
struct Search<'a, S> {
    storage: &'a S,
    /// Absolute path of the directory of the project.
    root: String,
    /// Number of directories that it can still read.
    left: usize,
}

/// Paths of scenarios, sorted.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Found {
    /// Without what the language server leaves out as well: directories named [`OUTPUT`], and
    /// those that a `.gitignore` above them names, without patterns, up to the repository of
    /// the project.
    pub sources: Vec<String>,
    /// In the directories that a `.gitignore` names.
    pub ignored: Vec<String>,
}

/// Returns the scenarios that are sources.
pub(super) fn scenarios(storage: &impl Storage) -> Vec<String> {
    let search = Search::new(storage);
    search.map_or_else(Vec::new, |(mut search, first)| search.sources(first).0)
}

/// Returns the scenarios that are sources, and those in ignored directories. The latter have a
/// limit of their own, so they displace no source.
pub(super) fn with_ignored(storage: &impl Storage) -> Found {
    let Some((mut search, first)) = Search::new(storage) else {
        return Found::default();
    };
    let (sources, left) = search.sources(first);
    let ignored = search.ignored(left);
    Found { sources, ignored }
}

impl<'a, S: Storage> Search<'a, S> {
    /// Returns the search with its first directory; `None` when that has no path.
    fn new(storage: &'a S) -> Option<(Self, Pending)> {
        let root = storage.resolve("").ok()?;
        let first = Pending {
            path: String::new(),
            ignored: ignored_above(storage, &root),
        };
        let search = Self {
            storage,
            root,
            left: MAX_DIRECTORIES,
        };
        Some((search, first))
    }

    /// Returns the scenarios that are sources, and the ignored directories.
    fn sources(&mut self, first: Pending) -> (Vec<String>, Vec<String>) {
        let mut left = Vec::new();
        let mut found = Vec::new();
        let mut pending = vec![first];
        while let Some(Pending { path, mut ignored }) = pending.pop() {
            let Some(directories) = self.read(&path, &mut found) else {
                continue;
            };
            ignored.extend(Ignored::read(self.storage, &self.root, &path));
            for name in directories {
                let path = join(&path, &name);
                let place = join(&self.root, &path);
                if ignored.iter().any(|rule| rule.matches(&place, &name)) {
                    left.push(path);
                } else if name != OUTPUT {
                    let ignored = ignored.clone();
                    pending.push(Pending { path, ignored });
                }
            }
        }
        found.sort_unstable();
        (found, left)
    }

    /// Returns the scenarios in ignored directories and below them. A level comes after the one
    /// above it, so a deep tree hides no scenario of a flat directory beside it.
    fn ignored(&mut self, directories: Vec<String>) -> Vec<String> {
        self.left = MAX_IGNORED;
        let mut pending = VecDeque::from(directories);
        let mut found = Vec::new();
        while let Some(path) = pending.pop_front() {
            let directories = self.read(&path, &mut found).unwrap_or_default();
            pending.extend(directories.iter().map(|name| join(&path, name)));
        }
        found.sort_unstable();
        found
    }

    /// Adds the scenarios of a directory to `found`. Returns the names of the directories in it
    /// that count, sorted; `None` for a directory that the search leaves out.
    fn read(&mut self, directory: &str, found: &mut Vec<String>) -> Option<Vec<String>> {
        self.left = self.left.checked_sub(1)?;
        let files = self.storage.list(directory).ok()?;
        let mut directories = self.storage.directories(directory).ok()?;
        let has = |name: &str| files.iter().chain(&directories).any(|other| other == name);
        if has(INDEX_FILE) || has(CACHE_TAG) || (!directory.is_empty() && has(REPOSITORY)) {
            return None;
        }
        let scenarios = files
            .iter()
            .filter(|name| FileKind::of_path(name) == Some(FileKind::Kdl(Format::Scenario)));
        found.extend(scenarios.map(|name| join(directory, name)));
        directories.retain(|name| !name.starts_with('.') && !SKIPPED.contains(&name.as_str()));
        directories.sort_unstable();
        Some(directories)
    }
}

/// Returns the rules of the directories above the project in its repository; none without a
/// repository.
fn ignored_above(storage: &impl Storage, root: &str) -> Vec<Ignored> {
    let is_repository = |directory: &str| {
        let path = join(directory, REPOSITORY);
        storage.list(&path).is_ok() || storage.read(&path).is_ok()
    };
    let mut ignored = Vec::new();
    let mut directory = String::new();
    // Each component of the path has one directory above it.
    let mut above = root.split('/').filter(|part| !part.is_empty());
    while !is_repository(&directory) {
        if above.next().is_none() {
            return Vec::new();
        }
        directory = join(&directory, "..");
        ignored.extend(Ignored::read(storage, root, &directory));
    }
    ignored
}

/// Returns the path of `path` in `directory`, both relative to the same place, without
/// components that cancel out. The names alone count, as in the paths of a project.
pub(super) fn join(directory: &str, path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in directory.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// Line of a `.gitignore` without wildcards. It counts for the directories below the file.
#[derive(Debug, Clone)]
enum Ignored {
    /// Directory at one place, as [`join`] gives it for an absolute path.
    Path(String),
    /// Every directory of the name.
    Name(String),
}

impl Ignored {
    /// Reads the rules of a directory relative to `root`; none without a file.
    fn read(storage: &impl Storage, root: &str, directory: &str) -> Vec<Self> {
        let text = storage.read(&join(directory, IGNORE_FILE));
        let text = text.unwrap_or_default();
        let place = join(root, directory);
        let rule = |line: &str| {
            let line = line.trim();
            if line.is_empty() || line.starts_with(['#', '!']) || line.contains(['*', '?', '[']) {
                return None;
            }
            let line = line.trim_end_matches('/');
            Some(if line.contains('/') {
                Self::Path(join(&place, line))
            } else {
                Self::Name(line.to_owned())
            })
        };
        let text = String::from_utf8_lossy(&text);
        text.lines().filter_map(rule).collect()
    }

    /// Returns whether the rule names the directory `name` at the absolute path `place`.
    fn matches(&self, place: &str, name: &str) -> bool {
        match self {
            Self::Path(ignored) => ignored == place,
            Self::Name(ignored) => ignored == name,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{Found, MAX_IGNORED, join, scenarios, with_ignored};

    #[test]
    fn paths_have_one_form() {
        assert_eq!(join("", "a"), "a");
        assert_eq!(join("a/b", "../c"), "a/c");
        assert_eq!(join("a", "../../b"), "../b");
        assert_eq!(join("..", "../b"), "../../b");
        assert_eq!(join("a", ".."), "");
        assert_eq!(join("/p/q", "../r"), "p/r");
    }

    #[test]
    fn copies_and_output_are_not_found() {
        let paths = [
            "a.nfscen",
            "a.nfgraph",
            "tests/deep/b.nfscen",
            "tests/assets/c.nfscen",
            "assets/no.nfscen",
            "tests/gen/no.nfscen",
            "tests/above/no.nfscen",
            "tests/build/no.nfscen",
            "node_modules/no.nfscen",
            "out/no.nfscen",
            "target/CACHEDIR.TAG",
            "target/debug/no.nfscen",
            "tests/target/d.nfscen",
            ".cache/no.nfscen",
            "export/catalog.nfcat",
            "export/no.nfscen",
            "other/.git",
            "other/no.nfscen",
            "clone/.git/HEAD",
            "clone/no.nfscen",
            "../outside.nfscen",
        ];
        let mut files = BTreeMap::from(paths.map(|path| (path.to_owned(), Vec::new())));
        files.insert(
            ".gitignore".to_owned(),
            b"# output\n/assets\ngen/\n*.nfscen\n".to_vec(),
        );
        // Without a repository, the files above the project do not count.
        files.insert(
            "../.gitignore".to_owned(),
            b"/project/tests/above\n".to_vec(),
        );
        let expected = [
            "a.nfscen",
            "tests/assets/c.nfscen",
            "tests/deep/b.nfscen",
            "tests/target/d.nfscen",
        ];
        let with_above = [
            expected[0],
            "tests/above/no.nfscen",
            expected[1],
            expected[2],
            expected[3],
        ];
        assert_eq!(scenarios(&files), with_above);
        files.insert("../.git/HEAD".to_owned(), Vec::new());
        assert_eq!(scenarios(&files), expected);
        let ignored = [
            "assets/no.nfscen",
            "tests/above/no.nfscen",
            "tests/gen/no.nfscen",
        ];
        let found = Found {
            sources: expected.map(str::to_owned).to_vec(),
            ignored: ignored.map(str::to_owned).to_vec(),
        };
        assert_eq!(with_ignored(&files), found);
        // The directory of the project is a repository of its own.
        files.insert(".git/HEAD".to_owned(), Vec::new());
        assert_eq!(scenarios(&files), with_above);
    }
    #[test]
    fn a_large_ignored_directory_hides_no_other_one() {
        let deep = (0..MAX_IGNORED).map(|index| format!("gen/a/{index}/no.nfscen"));
        let others = ["a.nfscen", "sim/gen/b.nfscen", "z/c.nfscen"].map(str::to_owned);
        let files = deep.chain(others).map(|path| (path, Vec::new()));
        let mut files: BTreeMap<_, _> = files.collect();
        files.insert(".gitignore".to_owned(), b"gen/\n".to_vec());
        let found = with_ignored(&files);
        assert_eq!(found.sources, ["a.nfscen", "z/c.nfscen"]);
        assert!(found.ignored.contains(&"sim/gen/b.nfscen".to_owned()));
        // Three of the directories above the scenarios count as well.
        assert_eq!(found.ignored.len(), MAX_IGNORED - 3 + 1);
    }

    #[test]
    fn an_ignored_directory_keeps_the_other_exclusions() {
        let paths = [
            "a.nfscen",
            "sim/out/b.nfscen",
            "sim/out/deep/out/c.nfscen",
            "sim/out/build/no.nfscen",
            "sim/out/target/CACHEDIR.TAG",
            "sim/out/target/no.nfscen",
            "sim/out/.cache/no.nfscen",
            "sim/out/export/catalog.nfcat",
            "sim/out/export/no.nfscen",
            "sim/out/clone/.git/HEAD",
            "sim/out/clone/no.nfscen",
            "target/CACHEDIR.TAG",
            "target/no.nfscen",
            "tests/out/no.nfscen",
        ];
        let mut files = BTreeMap::from(paths.map(|path| (path.to_owned(), Vec::new())));
        let rules = b"sim/out/\ntarget/\n".to_vec();
        files.insert(".gitignore".to_owned(), rules);
        let found = with_ignored(&files);
        assert_eq!(found.sources, ["a.nfscen"]);
        assert_eq!(
            found.ignored,
            ["sim/out/b.nfscen", "sim/out/deep/out/c.nfscen"]
        );
        assert_eq!(scenarios(&files), ["a.nfscen"]);
    }
}
