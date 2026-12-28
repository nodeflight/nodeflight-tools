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

//! `nfutil lock`.

use std::io::{self, Write};

use nf_app::{LockChange, LockError, Locked, Origin, Relock};
use nf_core::digest::Digest;

use crate::check::print_text;
use crate::cli::LockArgs;
use crate::workspace;
use crate::{Failure, Status};

/// Digits of a digest in the output, as many as a revision has.
const DIGITS: usize = 12;

/// Writes the digests of files into the locks of a project, and prints them with the
/// diagnostics of the project afterwards.
pub fn run(arguments: &LockArgs) -> Result<Status, Failure> {
    let present = if arguments.all {
        Relock::All
    } else {
        Relock::Files(&arguments.paths)
    };
    if present == Relock::Files(&[]) && arguments.added.is_empty() {
        let headline = "Missing file to lock, expected <path>, `--all` or `--add <path>`";
        return Err(Failure::Usage(headline.to_owned()));
    }
    let mut workspace = match workspace::open(&arguments.project) {
        Ok(workspace) => workspace,
        Err(error) => return Ok(workspace::refuse(&error)?),
    };
    let locks = match workspace.lock(present, &arguments.added) {
        Ok(locks) => locks,
        Err(error) => {
            let hint = match error {
                LockError::Missing(_) => ", add with `--add`",
                LockError::Refused(_) => "",
            };
            return Ok(workspace::refuse(&format!("{error}{hint}"))?);
        }
    };
    if !arguments.dry_run {
        workspace.save(Origin::User).map_err(Failure::Project)?;
    }
    let lines: String = locks.iter().map(line).collect();
    io::stdout().write_all(lines.as_bytes())?;
    let diagnostics = workspace.diagnostics();
    print_text(&diagnostics)?;
    Ok(workspace::status(&diagnostics))
}

fn line(lock: &Locked) -> String {
    let new = short(lock.digest);
    let change = match lock.change {
        LockChange::Added => format!("added {new}"),
        LockChange::Replaced { old } => format!("{} -> {new}", short(old)),
        LockChange::Unchanged => format!("unchanged {new}"),
    };
    format!("{}: {change}\n", lock.path)
}

fn short(digest: Digest) -> String {
    digest.to_string().chars().take(DIGITS).collect()
}
