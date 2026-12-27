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

//! Directory that a program fills with its output.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use nf_kdl::Shown;

use crate::compile::OutputFile;

/// Directory that was missing or empty when it was checked.
#[derive(Debug)]
pub struct OutputDirectory {
    path: PathBuf,
    exists: bool,
}

impl OutputDirectory {
    /// Checks that `path` is missing or an empty directory, so that no file of
    /// an earlier build mixes with the output. The error is the text to print.
    pub fn check(path: &Path) -> Result<Self, String> {
        let shown = path.display().to_string();
        let exists = match fs::read_dir(path) {
            Ok(mut entries) => {
                if entries.next().is_some() {
                    let shown = Shown(&shown);
                    return Err(format!(
                        "[output error]: Expected empty directory, found files in {shown}"
                    ));
                }
                true
            }
            // `symlink_metadata`: a broken link is no missing directory.
            Err(_) if fs::symlink_metadata(path).is_err() => false,
            Err(error) => {
                let shown = Shown(&shown);
                return Err(format!(
                    "[io error]: Cannot read directory {shown}: {error}"
                ));
            }
        };
        Ok(Self {
            path: path.to_owned(),
            exists,
        })
    }

    /// Creates the directory if it is missing, for subdirectories in it. The
    /// error is the text to print.
    pub fn create(self) -> Result<Self, String> {
        if !self.exists {
            fs::create_dir(&self.path).map_err(|error| cannot_write(&self.path, &error))?;
        }
        Ok(Self {
            path: self.path,
            exists: true,
        })
    }

    /// Returns a new directory `name` in a directory that exists.
    pub fn subdirectory(&self, name: &str) -> Self {
        Self {
            path: self.path.join(name),
            exists: false,
        }
    }

    /// Writes the files in their order. After a failure, removes what it
    /// has written. The error is the text to print.
    pub fn write(&self, files: &[OutputFile]) -> Result<(), String> {
        if !self.exists {
            fs::create_dir(&self.path).map_err(|error| cannot_write(&self.path, &error))?;
        }
        let mut created = Vec::new();
        for file in files {
            let path = self.path.join(&file.name);
            if let Err(error) = write_new(&path, &file.bytes, &mut created) {
                self.remove(&created);
                return Err(cannot_write(&path, &error));
            }
        }
        Ok(())
    }

    /// Removes the files `created`, and the directory if this program made it.
    /// The first error is the one to report, so failures are ignored.
    fn remove(&self, created: &[PathBuf]) {
        for path in created {
            let _ = fs::remove_file(path);
        }
        if !self.exists {
            let _ = fs::remove_dir(&self.path);
        }
    }
}

fn cannot_write(path: &Path, error: &io::Error) -> String {
    let path = path.display().to_string();
    format!("[io error]: Cannot write {}: {error}", Shown(&path))
}

/// Writes a file that does not exist, and adds it to `created` as soon as it
/// does.
fn write_new(path: &Path, bytes: &[u8], created: &mut Vec<PathBuf>) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    created.push(path.to_owned());
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::{OutputDirectory, OutputFile};
    use std::fs;

    #[test]
    fn a_failed_write_leaves_nothing() {
        let name = format!("nf-core-failed-write-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        fs::create_dir_all(&root).expect("directory is writable");
        let file = |name: &str| OutputFile {
            name: name.to_owned(),
            bytes: b"a".to_vec(),
        };
        // The second file of the name cannot be created.
        let files = [file("a"), file("b"), file("a")];

        let missing = root.join("missing");
        let directory = OutputDirectory::check(&missing).expect("directory is missing");
        assert!(directory.write(&files).is_err());
        assert!(!missing.exists());

        let empty = root.join("empty");
        fs::create_dir(&empty).expect("directory is writable");
        let directory = OutputDirectory::check(&empty).expect("directory is empty");
        // A file that another program adds stays.
        fs::write(empty.join("c"), "c").expect("file is written");
        assert!(directory.write(&files).is_err());
        let left = fs::read_dir(&empty).expect("directory exists");
        assert_eq!(left.count(), 1);

        directory.write(&files[..2]).expect("files are written");
        assert_eq!(fs::read(empty.join("b")).expect("file exists"), b"a");
        assert!(OutputDirectory::check(&empty).is_err());
        assert!(OutputDirectory::check(&empty.join("b")).is_err());

        let directory = OutputDirectory::check(&missing).expect("directory is missing");
        let directory = directory.create().expect("directory is created");
        let inner = directory.subdirectory("inner");
        assert!(inner.write(&files).is_err());
        assert!(missing.exists() && !missing.join("inner").exists());
        inner.write(&files[..2]).expect("files are written");
        directory.write(&files[..1]).expect("file is written");
        assert_eq!(
            fs::read(missing.join("inner/b")).expect("file exists"),
            b"a"
        );
        // A directory of another program is not taken over.
        fs::create_dir(missing.join("other")).expect("directory is writable");
        assert!(directory.subdirectory("other").write(&files[..1]).is_err());
        assert!(missing.join("other").exists());
        fs::remove_dir_all(&root).expect("directory is writable");
    }
}
