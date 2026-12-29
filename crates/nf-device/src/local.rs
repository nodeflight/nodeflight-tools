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

//! Files of the host.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::Path;

/// Writes a new file. An existing one is an error and stays as it is.
pub fn create(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    if result.is_err() {
        // The first error is the one to report.
        let _ = fs::remove_file(path);
    }
    result
}

/// Replaces the content of an existing file. Other programs see the old or the
/// new content, never a part. A symbolic link stays one.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let path = fs::canonicalize(path)?;
    let permissions = fs::metadata(&path)?.permissions();
    let mut name = OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".{}.tmp", std::process::id()));
    let temporary = path.with_file_name(name);
    let mut options = OpenOptions::new();
    let mut file = options.write(true).create_new(true).open(&temporary)?;
    let write = || {
        // First the permissions: the content of a private file stays private.
        file.set_permissions(permissions)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, &path)
    };
    let result = write();
    if result.is_err() {
        // The first error is the one to report.
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Writes a new file, or replaces the content of an existing one. For a path that the user has
/// chosen in a dialog that asks before.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match create(path, bytes) {
        Err(error) if error.kind() == ErrorKind::AlreadyExists => replace(path, bytes),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_creates_or_replaces() {
        let name = format!("nf-device-local-{}", std::process::id());
        let directory = std::env::temp_dir().join(name);
        fs::create_dir(&directory).expect("directory is new");
        let path = directory.join("copy");
        write(&path, b"a long content").expect("file is new");
        assert_eq!(
            create(&path, b"").unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );
        write(&path, b"short").expect("file is replaced");
        assert_eq!(fs::read(&path).expect("file is there"), b"short");
        let error = write(&directory.join("missing/copy"), b"").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotFound);
        // Neither a temporary file nor a part is left.
        let files = fs::read_dir(&directory).expect("directory is readable");
        assert_eq!(files.count(), 1);
        fs::remove_dir_all(&directory).expect("directory is removable");
    }
}
