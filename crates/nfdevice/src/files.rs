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

//! `nfdevice ls`, `get`, `put` and `rm`.

use std::path::PathBuf;

use nf_device::connect::{Connector, Port};
use nf_device::remove::{Accepted, RemoveError, remove};
use nfcp::file::{self, EntryName, Kind};

use crate::Status;
use crate::cli::{Directory, GetArgs, LsArgs, PutArgs, RmArgs};
use crate::connect;
use crate::console::Console;
use crate::failure::{self, Failure};
use crate::{local, show};

/// Prints the entries of a directory with type, access and size.
pub fn ls<C: Connector>(
    arguments: &LsArgs,
    port: &Port<'_, C>,
    console: &mut Console<'_>,
) -> Result<Status, Failure> {
    let directory = match &arguments.directory {
        Directory::Root => file::Directory::Root,
        Directory::Path(path) => file::Directory::Path(path),
    };
    let mut entries = connect::session(port, |session| Ok(session.list(directory)?))?;
    entries.sort_by(|a, b| name(&a.name).cmp(name(&b.name)));
    let rows: Vec<Vec<String>> = entries
        .iter()
        .map(|entry| {
            let (kind, size) = match entry.attributes.kind {
                Kind::File { size } => ("file", size.to_string()),
                Kind::Directory => ("dir", "-".to_owned()),
            };
            let access = if entry.attributes.read_only {
                "ro"
            } else {
                "rw"
            };
            let name = match &entry.name {
                EntryName::Whole(name) => name.clone(),
                EntryName::Cut(start) => format!("{start}..."),
            };
            vec![kind.to_owned(), access.to_owned(), size, name]
        })
        .collect();
    for line in show::table(&rows) {
        console.line(line)?;
    }
    Ok(Status::Success)
}

fn name(name: &EntryName) -> &str {
    match name {
        EntryName::Whole(name) | EntryName::Cut(name) => name,
    }
}

/// Copies a file from the device.
pub fn get<C: Connector>(
    arguments: &GetArgs,
    port: &Port<'_, C>,
    console: &mut Console<'_>,
) -> Result<Status, Failure> {
    let source = &arguments.path;
    let name = source.as_str().rsplit('/').next().unwrap_or_default();
    let target = match &arguments.local {
        Some(path) if path.is_dir() => path.join(name),
        Some(path) => path.clone(),
        None => PathBuf::from(name),
    };
    let is_stdout = arguments
        .local
        .as_deref()
        .is_some_and(local::is_standard_stream);
    // A dangling link is a file as well: nothing is written through it.
    let exists = !is_stdout && target.symlink_metadata().is_ok();
    if exists && !arguments.force {
        let headline = format!(
            "Existing file {}, not replaced without --force",
            target.display()
        );
        return Err(Failure::Target(headline));
    }
    let bytes = connect::session(port, |session| Ok(session.read_file(source)?))?;
    if is_stdout {
        console.bytes(&bytes)?;
        return Ok(Status::Success);
    }
    let result = if exists {
        local::replace(&target, &bytes)
    } else {
        local::create(&target, &bytes)
    };
    result.map_err(|error| Failure::Write(target.clone(), error))?;
    console.line(format!(
        "{source} -> {}, {} bytes",
        target.display(),
        bytes.len()
    ))?;
    Ok(Status::Success)
}

/// Copies a file to the device.
pub fn put<C: Connector>(
    arguments: &PutArgs,
    port: &Port<'_, C>,
    console: &mut Console<'_>,
) -> Result<Status, Failure> {
    let bytes = local::read(&arguments.local)?;
    let target = &arguments.path;
    connect::session(port, |session| Ok(session.replace_file(target, &bytes)?))?;
    let source = arguments.local.display();
    console.line(format!("{source} -> {target}, {} bytes", bytes.len()))?;
    Ok(Status::Success)
}

/// Removes a file of the device.
pub fn rm<C: Connector>(
    arguments: &RmArgs,
    port: &Port<'_, C>,
    console: &mut Console<'_>,
) -> Result<Status, Failure> {
    let accepted = if arguments.used {
        Accepted::Any
    } else {
        Accepted::Unused
    };
    let removed = connect::session(port, |session| {
        remove(session, &arguments.path, accepted).map_err(not_removed)
    })?;
    console.line(format!("{} removed, {} bytes", removed.path, removed.size))?;
    Ok(Status::Success)
}

fn not_removed(error: RemoveError) -> Failure {
    let headline = match error {
        RemoveError::Missing(path) => format!("Missing file {path} on device"),
        RemoveError::Directory(path) => format!("Expected file, found directory {path}"),
        RemoveError::Used(path) => {
            format!("Configuration of device uses {path}, not removed without --used")
        }
        RemoveError::UnknownUse { path, reason } => {
            let mut messages = failure::messages(&reason);
            messages.push(format!(
                "[remove error]: Unknown use of {path}, not removed without --used"
            ));
            return Failure::Refused(messages);
        }
        RemoveError::Device(error) => return error.into(),
    };
    Failure::refused(format!("[remove error]: {headline}"))
}
