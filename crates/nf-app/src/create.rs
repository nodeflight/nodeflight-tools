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

//! Files of a new project, and the directory that takes them.

pub mod catalog;
mod new;
pub mod project;

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use nf_core::Shown;

use crate::error::IO;
pub use new::{NewProjectError, new_project};

const OUTPUT: &str = "output error";

/// Contents of files by their path below a directory, with `/`.
pub type Files = BTreeMap<String, Vec<u8>>;

/// Reason why files are not read or written. `Display` writes `[<code>]: <headline>`.
#[derive(Debug)]
pub enum CreateError {
    /// The file or directory cannot be read.
    Input(PathBuf),
    /// The directory to write into has files.
    Occupied(PathBuf),
    /// The file or directory cannot be written.
    Write(PathBuf, io::Error),
}

impl fmt::Display for CreateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::Input(path) | Self::Occupied(path) | Self::Write(path, _)) = self;
        let path = path.display().to_string();
        let path = Shown(&path);
        match self {
            Self::Input(_) => write!(f, "[{IO}]: Cannot read {path}"),
            Self::Occupied(_) => {
                write!(
                    f,
                    "[{OUTPUT}]: Expected empty directory, found files in {path}"
                )
            }
            Self::Write(_, error) => write!(f, "[{IO}]: Cannot write {path}: {error}"),
        }
    }
}

impl std::error::Error for CreateError {}

/// Checks that `directory` is missing or empty.
pub fn check_free(directory: &Path) -> Result<(), CreateError> {
    if is_free(directory)? {
        return Ok(());
    }
    Err(CreateError::Occupied(directory.to_owned()))
}

/// Returns whether `directory` is missing or empty.
pub fn is_free(directory: &Path) -> Result<bool, CreateError> {
    // A broken link is no missing directory.
    if fs::symlink_metadata(directory).is_err() {
        return Ok(true);
    }
    let unreadable = |_: io::Error| CreateError::Input(directory.to_owned());
    let mut entries = fs::read_dir(directory).map_err(unreadable)?;
    Ok(entries.next().is_none())
}

/// Writes `files` into `directory`, which is missing or empty. After a failure
/// nothing of them is left.
pub fn create(directory: &Path, files: &Files) -> Result<(), CreateError> {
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

fn fill(directory: &Path, files: &Files, created: &mut Vec<Created>) -> Result<(), CreateError> {
    make_directory(directory, created)?;
    for (path, bytes) in files {
        for (end, _) in path.match_indices('/') {
            make_directory(&directory.join(&path[..end]), created)?;
        }
        let path = directory.join(path);
        let failure = |error| CreateError::Write(path.clone(), error);
        let mut options = OpenOptions::new();
        let file = options.write(true).create_new(true).open(&path);
        let mut file = file.map_err(failure)?;
        created.push(Created::File(path.clone()));
        file.write_all(bytes).map_err(failure)?;
        file.sync_all().map_err(failure)?;
    }
    Ok(())
}

fn make_directory(path: &Path, created: &mut Vec<Created>) -> Result<(), CreateError> {
    if !path.is_dir() {
        fs::create_dir(path).map_err(|error| CreateError::Write(path.to_owned(), error))?;
        created.push(Created::Directory(path.to_owned()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Files, create};
    use std::fs;
    use std::path::{Path, PathBuf};

    fn scratch(name: &str) -> PathBuf {
        let name = format!("nf-app-{name}-{}", std::process::id());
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
}
