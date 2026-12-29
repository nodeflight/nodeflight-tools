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

use nf_core::catalog::INDEX_FILE;
use nf_core::format::{FileKind, Format};

use crate::storage::Storage;

/// Directories that hold output or packages, never sources.
const SKIPPED: [&str; 4] = ["build", "node_modules", "out", "target"];

/// Limit of a search, for a project in a directory such as a home directory.
const MAX_DIRECTORIES: usize = 20_000;

/// Repository of others, or the one of the project: a directory, or a file in a submodule.
const REPOSITORY: &str = ".git";

const IGNORE_FILE: &str = ".gitignore";

/// Returns the paths of the scenarios in the directory of the project file and those below
/// it, sorted. Leaves out what the language server leaves out:
///
/// - hidden directories, those of [`SKIPPED`], and symbolic links to directories
/// - directories that a `.gitignore` above them names, without patterns, up to the
///   repository of the project
/// - other repositories
/// - exported catalogs
/// - what is beyond [`MAX_DIRECTORIES`]
///
/// A directory that cannot be read is skipped.
pub(super) fn scenarios(storage: &impl Storage) -> Vec<String> {
    let Ok(root) = storage.resolve("") else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut count = 0;
    let mut pending = vec![(String::new(), ignored_above(storage, &root))];
    while let Some((directory, mut ignored)) = pending.pop() {
        if count == MAX_DIRECTORIES {
            break;
        }
        let (Ok(files), Ok(mut directories)) =
            (storage.list(&directory), storage.directories(&directory))
        else {
            continue;
        };
        let has = |name: &str| files.iter().chain(&directories).any(|other| other == name);
        if has(INDEX_FILE) || (!directory.is_empty() && has(REPOSITORY)) {
            continue;
        }
        count += 1;
        if has(IGNORE_FILE) {
            ignored.extend(Ignored::read(storage, &root, &directory));
        }
        let scenarios = files
            .iter()
            .filter(|name| FileKind::of_path(name) == Some(FileKind::Kdl(Format::Scenario)));
        found.extend(scenarios.map(|name| join(&directory, name)));
        directories.sort_unstable();
        for name in directories {
            let path = join(&directory, &name);
            let place = join(&root, &path);
            let is_left_out = name.starts_with('.')
                || SKIPPED.contains(&name.as_str())
                || ignored.iter().any(|rule| rule.matches(&place, &name));
            if !is_left_out {
                pending.push((path, ignored.clone()));
            }
        }
    }
    found.sort_unstable();
    found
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

    use super::{join, scenarios};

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
            "target/no.nfscen",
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
        let expected = ["a.nfscen", "tests/assets/c.nfscen", "tests/deep/b.nfscen"];
        let with_above = [
            expected[0],
            "tests/above/no.nfscen",
            expected[1],
            expected[2],
        ];
        assert_eq!(scenarios(&files), with_above);
        files.insert("../.git/HEAD".to_owned(), Vec::new());
        assert_eq!(scenarios(&files), expected);
        // The directory of the project is a repository of its own.
        files.insert(".git/HEAD".to_owned(), Vec::new());
        assert_eq!(scenarios(&files), with_above);
    }
}
