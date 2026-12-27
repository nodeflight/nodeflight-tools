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

//! Directories that a command writes as a whole.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use nf_core::Shown;
use nf_core::catalog::INDEX_FILE;
use nf_core::format::{FileKind, Format};

use crate::Failure;

/// Contents of files by their path below a directory, with `/`.
pub type Files = BTreeMap<String, Vec<u8>>;

/// Directory of a catalog before an import.
pub enum CatalogTarget {
    /// Missing, or without files.
    Free,
    /// The files of a catalog.
    Catalog(Files),
}

/// Checks that `directory` is missing or empty.
pub fn check_free(directory: &Path) -> Result<(), Failure> {
    if is_free(directory)? {
        return Ok(());
    }
    let headline = format!(
        "Expected empty directory, found files in {}",
        show(directory)
    );
    Err(Failure::Target(headline))
}

fn is_free(directory: &Path) -> Result<bool, Failure> {
    // A broken link is no missing directory.
    if fs::symlink_metadata(directory).is_err() {
        return Ok(true);
    }
    let unreadable = |_: io::Error| Failure::Input(directory.to_owned());
    let mut entries = fs::read_dir(directory).map_err(unreadable)?;
    Ok(entries.next().is_none())
}

/// Reads the directory that takes a catalog. One that holds anything else is
/// an error.
pub fn read_catalog_target(directory: &Path) -> Result<CatalogTarget, Failure> {
    if is_free(directory)? {
        return Ok(CatalogTarget::Free);
    }
    let mut files = Files::new();
    let mut others = Vec::new();
    search(directory, "", &mut files, &mut others)?;
    let is_catalog = files.contains_key(INDEX_FILE);
    if !is_catalog {
        let headline = format!(
            "Expected catalog or empty directory, found files in {}",
            show(directory)
        );
        return Err(Failure::Target(headline));
    }
    others.sort_unstable();
    match others.first() {
        Some(other) => {
            let headline = format!("Unexpected {} in catalog {}", Shown(other), show(directory));
            Err(Failure::Target(headline))
        }
        None => Ok(CatalogTarget::Catalog(files)),
    }
}

/// Reads the files of a catalog below `directory`. Adds the paths of all
/// other entries to `others`.
fn search(
    root: &Path,
    prefix: &str,
    files: &mut Files,
    others: &mut Vec<String>,
) -> Result<(), Failure> {
    let directory = root.join(prefix);
    let unreadable = |_: io::Error| Failure::Input(directory.clone());
    for entry in fs::read_dir(&directory).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        let kind = entry.file_type().map_err(unreadable)?;
        let path = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if kind.is_dir() && matches!(path.as_str(), "int" | "modules" | "hw") {
            search(root, &format!("{path}/"), files, others)?;
        } else if kind.is_file() && is_catalog_file(&path) {
            let bytes = fs::read(entry.path()).map_err(|_| Failure::Input(entry.path()))?;
            files.insert(path, bytes);
        } else {
            others.push(path);
        }
    }
    Ok(())
}

/// Returns whether the table of the files of a catalog has `path`.
fn is_catalog_file(path: &str) -> bool {
    let format = match FileKind::of_path(path) {
        Some(FileKind::Kdl(format)) => Some(format),
        _ => None,
    };
    match path.split_once('/') {
        None => matches!(path, INDEX_FILE | "board.nfboard" | "units.nfunits"),
        Some(("int", name)) => FileKind::of_path(name) == Some(FileKind::Netlist),
        Some(("modules", _)) => {
            matches!(format, Some(Format::Modules | Format::Symbols))
        }
        Some(("hw", _)) => matches!(format, Some(Format::Peripherals | Format::Chip)),
        Some(_) => false,
    }
}

/// Writes `files` into `directory`, which is missing or empty. After a failure
/// nothing of them is left.
pub fn create(directory: &Path, files: &Files) -> Result<(), Failure> {
    let mut created = Vec::new();
    let result = fill(directory, files, &mut created);
    if result.is_err() {
        // The first error is the one to report.
        for entry in created.iter().rev() {
            let _ = remove(entry);
        }
    }
    result
}

/// Entry of the file system that this program has made.
enum Created {
    File(PathBuf),
    Directory(PathBuf),
}

fn remove(entry: &Created) -> io::Result<()> {
    match entry {
        Created::File(path) => fs::remove_file(path),
        // Fails when another program has added a file, which stays.
        Created::Directory(path) => fs::remove_dir(path),
    }
}

fn fill(directory: &Path, files: &Files, created: &mut Vec<Created>) -> Result<(), Failure> {
    make_directory(directory, created)?;
    for (path, bytes) in files {
        for (end, _) in path.match_indices('/') {
            make_directory(&directory.join(&path[..end]), created)?;
        }
        let path = directory.join(path);
        let failure = |error| Failure::Write(path.clone(), error);
        let mut options = OpenOptions::new();
        let file = options.write(true).create_new(true).open(&path);
        let mut file = file.map_err(failure)?;
        created.push(Created::File(path.clone()));
        file.write_all(bytes).map_err(failure)?;
        file.sync_all().map_err(failure)?;
    }
    Ok(())
}

fn make_directory(path: &Path, created: &mut Vec<Created>) -> Result<(), Failure> {
    if !path.is_dir() {
        fs::create_dir(path).map_err(|error| Failure::Write(path.to_owned(), error))?;
        created.push(Created::Directory(path.to_owned()));
    }
    Ok(())
}

/// Replaces the catalog in `directory`, whose files are `old`.
///
/// The new catalog is complete in a directory beside before the old one moves
/// away. An error leaves the old catalog. Between the two renames, a loss of
/// power leaves both beside `directory`, under names that start with a dot.
pub fn replace_catalog(directory: &Path, old: &Files, new: &Files) -> Result<(), Failure> {
    let failure = |error| Failure::Write(directory.to_owned(), error);
    // A symbolic link stays one.
    let directory = fs::canonicalize(directory).map_err(failure)?;
    let beside = |suffix: &str| {
        let mut name = OsString::from(".");
        name.push(directory.file_name().unwrap_or_default());
        name.push(format!(".{}.{suffix}", std::process::id()));
        directory.with_file_name(name)
    };
    let (temporary, former) = (beside("tmp"), beside("old"));
    create(&temporary, new)?;
    let swapped = fs::rename(&directory, &former).and_then(|()| {
        fs::rename(&temporary, &directory).inspect_err(|_| {
            // The first error is the one to report.
            let _ = fs::rename(&former, &directory);
        })
    });
    if let Err(error) = swapped {
        let _ = remove_files(&temporary, new);
        return Err(failure(error));
    }
    remove_files(&former, old).map_err(|error| Failure::Write(former, error))
}

/// Removes `files` and their directories. A file that is not one of them
/// stays, and is an error.
fn remove_files(directory: &Path, files: &Files) -> io::Result<()> {
    for path in files.keys() {
        fs::remove_file(directory.join(path))?;
    }
    for entry in fs::read_dir(directory)? {
        fs::remove_dir(entry?.path())?;
    }
    fs::remove_dir(directory)
}

fn show(path: &Path) -> String {
    Shown(&path.display().to_string()).to_string()
}

#[cfg(test)]
mod tests {
    use super::{CatalogTarget, Files, create, read_catalog_target, replace_catalog};
    use std::fs;
    use std::path::{Path, PathBuf};

    fn scratch(name: &str) -> PathBuf {
        let name = format!("nfutil-{name}-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        fs::create_dir_all(&root).expect("directory is writable");
        root
    }

    fn files(paths: &[&str]) -> Files {
        let files = paths.iter();
        files
            .map(|path| ((*path).to_owned(), path.as_bytes().to_vec()))
            .collect()
    }

    fn entries(directory: &Path) -> Vec<String> {
        let entries = fs::read_dir(directory).expect("directory is readable");
        let name = |entry: fs::DirEntry| entry.file_name().to_string_lossy().into_owned();
        let mut names: Vec<_> = entries.flatten().map(name).collect();
        names.sort();
        names
    }

    /// `b` is a file and a directory, so the last file cannot be written.
    const INVALID: [&str; 4] = ["a", "b", "aa/c", "b/d"];

    #[test]
    fn a_failed_write_leaves_nothing() {
        let root = scratch("failed-create");
        let missing = root.join("missing");
        assert!(create(&missing, &files(&INVALID)).is_err());
        assert_eq!(entries(&root), [""; 0]);
        let empty = root.join("empty");
        fs::create_dir(&empty).expect("directory is writable");
        assert!(create(&empty, &files(&INVALID)).is_err());
        assert_eq!(entries(&root), ["empty"]);
        assert_eq!(entries(&empty), [""; 0]);
        create(&empty, &files(&["a", "b/c/d"])).expect("files are written");
        assert_eq!(
            fs::read(empty.join("b/c/d")).expect("file exists"),
            b"b/c/d"
        );
        fs::remove_dir_all(&root).expect("directory is writable");
    }

    #[test]
    fn a_failed_replacement_leaves_the_old_catalog() {
        let root = scratch("failed-replace");
        let target = root.join("catalog");
        let old = files(&["catalog.nfcat", "modules/a.nfmod"]);
        create(&target, &old).expect("files are written");
        assert!(replace_catalog(&target, &old, &files(&INVALID)).is_err());
        assert_eq!(entries(&root), ["catalog"]);
        let read = || match read_catalog_target(&target) {
            Ok(CatalogTarget::Catalog(files)) => files,
            _ => panic!("directory has a catalog"),
        };
        assert_eq!(read(), old);

        let new = files(&["catalog.nfcat", "hw/a.nfchip"]);
        replace_catalog(&target, &old, &new).expect("catalog is replaced");
        assert_eq!(read(), new);
        assert_eq!(entries(&root), ["catalog"]);
        assert_eq!(entries(&target), ["catalog.nfcat", "hw"]);
        fs::remove_dir_all(&root).expect("directory is writable");
    }
}
