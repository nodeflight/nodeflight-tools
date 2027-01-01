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
//! Replacement of a file on the disk.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

/// Limit of the files that ended programs can have left beside the one to replace.
const ATTEMPTS: u32 = 100;

/// Replaces the content of an existing file. Other programs see the old or the new
/// content, never a part, and a failure leaves the old one. A symbolic link stays one.
/// Another hard link to the file keeps the old content.
///
/// The rename does not need the right to write the file, so a read-only file is an
/// error of its own. `check` gets the path of the file when the new content is complete
/// on the disk, just before it takes its place. An error of it leaves the file as it is.
pub fn replace<E: From<io::Error>>(
    path: &Path,
    bytes: &[u8],
    check: impl FnOnce(&Path) -> Result<(), E>,
) -> Result<(), E> {
    let path = fs::canonicalize(path)?;
    let permissions = fs::metadata(&path)?.permissions();
    if permissions.readonly() {
        return Err(io::Error::from(ErrorKind::PermissionDenied).into());
    }
    let (temporary, mut file) = create_beside(&path)?;
    let write = || {
        // First the permissions: a private file stays private.
        file.set_permissions(permissions)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        check(&path)?;
        Ok(fs::rename(&temporary, &path)?)
    };
    let result = write();
    if result.is_err() {
        // The first error is the one to report.
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Creates a file with a free name in the directory of `path`. A program that was killed
/// can have left one, also one with the process ID of this one.
fn create_beside(path: &Path) -> io::Result<(PathBuf, File)> {
    let process = std::process::id();
    for attempt in 0..ATTEMPTS {
        let mut name = OsString::from(".");
        name.push(path.file_name().unwrap_or_default());
        name.push(format!(".{process}-{attempt}.tmp"));
        let temporary = path.with_file_name(name);
        let mut options = OpenOptions::new();
        match options.write(true).create_new(true).open(&temporary) {
            Ok(file) => return Ok((temporary, file)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::{create_beside, replace};
    use std::fs;
    use std::io::{self, ErrorKind};
    use std::path::{Path, PathBuf};

    /// Directory with the file `file`, removed at the end of the test.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let name = format!("nf-core-replace-{name}-{}", std::process::id());
            let root = std::env::temp_dir().join(name);
            fs::create_dir(&root).expect("directory is new");
            fs::write(root.join("file"), "old").expect("directory is writable");
            Self(root)
        }

        fn file(&self) -> PathBuf {
            self.0.join("file")
        }

        /// Returns the content of the file, and the number of files.
        fn state(&self) -> (String, usize) {
            let text = fs::read_to_string(self.file()).expect("file is readable");
            let entries = fs::read_dir(&self.0).expect("directory is readable");
            (text, entries.count())
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn accept(_: &Path) -> io::Result<()> {
        Ok(())
    }

    #[test]
    fn a_file_of_an_ended_program_is_no_obstacle() {
        let scratch = Scratch::new("left");
        let (left, _) = create_beside(&scratch.file()).expect("directory is writable");
        replace(&scratch.file(), b"new", accept).expect("file is writable");
        assert_eq!(scratch.state(), ("new".to_owned(), 2));
        assert!(left.exists());
    }

    #[test]
    fn a_failed_check_leaves_the_file() {
        let scratch = Scratch::new("check");
        let result = replace(&scratch.file(), b"new", |path| {
            // The new content is complete, and the old one in its place.
            assert_eq!(fs::read(path)?, b"old");
            assert_eq!(scratch.state().1, 2);
            Err(io::Error::from(ErrorKind::Other))
        });
        assert_eq!(result.map_err(|e| e.kind()), Err(ErrorKind::Other));
        assert_eq!(scratch.state(), ("old".to_owned(), 1));
    }

    #[test]
    fn a_read_only_file_stays() {
        let scratch = Scratch::new("read-only");
        let mut permissions = fs::metadata(scratch.file())
            .expect("file exists")
            .permissions();
        permissions.set_readonly(true);
        fs::set_permissions(scratch.file(), permissions).expect("file is ours");
        let result = replace(&scratch.file(), b"new", accept);
        assert_eq!(
            result.map_err(|e| e.kind()),
            Err(ErrorKind::PermissionDenied)
        );
        assert_eq!(scratch.state(), ("old".to_owned(), 1));
    }

    #[cfg(unix)]
    #[test]
    fn another_hard_link_keeps_the_old_content() {
        let scratch = Scratch::new("hard-link");
        let other = scratch.0.join("other");
        fs::hard_link(scratch.file(), &other).expect("directory is writable");
        replace(&scratch.file(), b"new", accept).expect("file is writable");
        assert_eq!(scratch.state(), ("new".to_owned(), 2));
        assert_eq!(fs::read(&other).expect("link is readable"), b"old");
    }
}
