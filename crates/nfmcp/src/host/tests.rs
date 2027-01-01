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
//! Edits whose files cannot be written.

#[path = "../../../nf-core/tests/common/mod.rs"]
mod common;

use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

use common::projects::{self, Files};
use nf_app::command::from_json;
use nf_app::{Access, BatchError, ChangeError, Origin, Storage, Workspace};
use nf_core::catalog::Listing;
use nf_core::netlist::{Files as Read, ReadError};
use nf_mcp::{EditError, Host, Unavailable};

use super::Headless;

const NAME: &str = "bench-lib.nfproj";

/// Files that clones share, as on a disk, with a number of writes until one
/// fails.
#[derive(Clone)]
struct Disk {
    files: Arc<Mutex<Files>>,
    writes: Arc<Mutex<usize>>,
}

impl Disk {
    fn new() -> Self {
        let mut files = projects::project("bench-lib");
        projects::edit(&mut files, NAME, "default=read", "default=edit");
        Self {
            files: Arc::new(Mutex::new(files)),
            writes: Arc::new(Mutex::new(usize::MAX)),
        }
    }

    fn files(&self) -> MutexGuard<'_, Files> {
        self.files.lock().expect("no test panics with the lock")
    }

    fn fail_after(&self, writes: usize) {
        *self.writes.lock().expect("no test panics with the lock") = writes;
    }

    fn count(&self) -> io::Result<()> {
        let mut writes = self.writes.lock().expect("no test panics with the lock");
        *writes = writes.checked_sub(1).ok_or(io::ErrorKind::StorageFull)?;
        Ok(())
    }
}

impl Read for Disk {
    fn name(&self, path: &str) -> String {
        path.to_owned()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        self.files().read(path)
    }
}

impl Listing for Disk {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        self.files().list(directory)
    }
}

impl Storage for Disk {
    fn resolve(&self, path: &str) -> io::Result<String> {
        self.files().resolve(path)
    }

    fn directories(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        self.files().directories(directory)
    }

    fn create(&mut self, path: &str, bytes: &[u8]) -> Result<(), ChangeError> {
        self.count()?;
        self.files().create(path, bytes)
    }

    fn replace(&mut self, path: &str, old: &[u8], new: &[u8]) -> Result<(), ChangeError> {
        self.count()?;
        self.files().replace(path, old, new)
    }

    fn remove(&mut self, path: &str, old: &[u8]) -> Result<(), ChangeError> {
        self.count()?;
        Storage::remove(&mut *self.files(), path, old)
    }
}

/// Renames a block, which changes the graph and the variables file.
fn rename(workspace: &mut Workspace<Disk>) -> Result<(), BatchError> {
    let batch = r#"[{"op": "rename_block", "in": "system.nfgraph", "name": "lp", "to": "low"}]"#;
    let batch = from_json(batch).expect("batch is valid");
    let applied = workspace.apply(Origin::Ai, "Rename", &batch)?;
    assert_eq!(applied.files.len(), 2);
    Ok(())
}

/// Checks that the project of the host is the one on the disk.
#[track_caller]
fn assert_present(host: &mut Headless<Disk>, disk: &Disk) {
    let files = disk.files().clone();
    let result = host.read(|workspace| {
        assert_eq!(workspace.unsaved().count(), 0);
        let view = workspace.view(Origin::User).expect("access is on");
        for file in view.files() {
            assert_eq!(view.read(&file.path), Ok(&files[&file.path][..]));
        }
    });
    assert_eq!(result, Ok(()));
}

#[test]
fn a_write_that_fails_drops_the_edit() {
    for writes in [0, 1] {
        let disk = Disk::new();
        let mut host = Headless::open(disk.clone(), NAME, Access::Edit).expect("project opens");
        let before = disk.files().clone();
        disk.fail_after(writes);
        let Err(EditError::NotSaved(error)) = host.edit(rename) else {
            panic!("write fails");
        };
        assert!(error.to_string().starts_with("[io error]: Cannot write "));
        assert_eq!(*disk.files() == before, writes == 0);
        assert_present(&mut host, &disk);
        // The steps are those of the disk.
        host.read(|workspace| {
            let view = workspace.view(Origin::Ai).expect("access is on");
            assert_eq!(view.undo_steps().count(), 0);
        })
        .expect("project is readable");
        // The host goes on from there.
        disk.fail_after(usize::MAX);
        *disk.files() = before;
        assert_eq!(host.edit(rename), Ok(()));
        assert_present(&mut host, &disk);
    }
}

#[test]
fn a_change_during_the_edit_is_not_overwritten() {
    let disk = Disk::new();
    let mut host = Headless::open(disk.clone(), NAME, Access::Edit).expect("project opens");
    let result = host.edit(|workspace| {
        rename(workspace)?;
        projects::edit(&mut disk.files(), "variables.nfvars", "10.0", "11.0");
        Ok::<_, BatchError>(())
    });
    let Err(EditError::NotSaved(error)) = result else {
        panic!("file changed");
    };
    let expected = "[save error]: Cannot save variables.nfvars, changed in storage";
    assert_eq!(error.to_string(), expected);
    let text = String::from_utf8_lossy(&disk.files()["system.nfgraph"]).into_owned();
    assert!(text.contains("block lp "), "{text}");
    assert_present(&mut host, &disk);
}

/// The save checks the access on its own.
#[test]
fn an_edit_without_access_is_not_saved() {
    let disk = Disk::new();
    let mut host = Headless::open(disk.clone(), NAME, Access::Read).expect("project opens");
    let before = disk.files().clone();
    let result = host.edit(|workspace| {
        let batch = r#"[{"op": "set_value", "name": "lp/gain", "value": 1}]"#;
        let batch = from_json(batch).expect("batch is valid");
        workspace.apply(Origin::User, "User", &batch).map(drop)
    });
    let Err(EditError::NotSaved(error)) = result else {
        panic!("level is read");
    };
    let expected = "[access error]: Cannot change variables.nfvars, level read";
    assert_eq!(error.to_string(), expected);
    assert_eq!(*disk.files(), before);
    assert_present(&mut host, &disk);
}

#[test]
fn an_edit_that_is_refused_leaves_nothing() {
    let disk = Disk::new();
    let mut host = Headless::open(disk.clone(), NAME, Access::Edit).expect("project opens");
    let before = disk.files().clone();
    let result = host.edit(|workspace| {
        rename(workspace).expect("block exists");
        Err::<(), _>("refused")
    });
    assert_eq!(result, Err(EditError::Refused("refused")));
    assert_eq!(*disk.files(), before);
    assert_present(&mut host, &disk);
}

#[test]
fn a_project_file_that_is_gone_is_unavailable() {
    let disk = Disk::new();
    let mut host = Headless::open(disk.clone(), NAME, Access::Edit).expect("project opens");
    let file = disk.files().remove(NAME).expect("project file exists");
    assert_eq!(host.read(|_| ()), Err(Unavailable::Unreadable));
    assert_eq!(
        host.edit(rename),
        Err(EditError::Unavailable(Unavailable::Unreadable))
    );
    disk.files().insert(NAME.to_owned(), file);
    assert_present(&mut host, &disk);
}
