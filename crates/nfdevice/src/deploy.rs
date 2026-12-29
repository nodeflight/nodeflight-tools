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

//! `nfdevice deploy`.

use std::path::Path;

use nf_device::build::Build;
use nf_device::compatibility::{self, Firmware};
use nf_device::connect::{Connector, Port};
use nf_device::restart::{self, Restarted};
use nfcp::client::{Comparison, StagedFile};
use nfcp::error::{Failure as Refusal, ReplaceError, ReplaceOutcome};
use nfcp::file::{DevicePath, Directory, EntryName, Kind};
use nfcp::identity::Configuration;
use nfcp::state::LoadStatus;
use nfcp::{Clock, Error, Session, Transport};

use crate::cli::DeployArgs;
use crate::connect;
use crate::console::Console;
use crate::failure::Failure;
use crate::state::{self, Progress, Step};
use crate::{Status, show};

/// Writes a build to the device and restarts it. After a failure, prints what
/// the device has.
pub fn run<C: Connector>(
    arguments: &DeployArgs,
    port: &Port<'_, C>,
    console: &mut Console<'_>,
) -> Result<Status, Failure> {
    let build = Build::read(&arguments.build)?;
    let mut client = port.client()?;
    let mut progress = Progress::default();
    let result = client
        .open()
        .map_err(Failure::from)
        .and_then(|mut session| {
            let catalog = arguments.catalog.as_deref();
            let result = deploy(&mut session, &build, catalog, &mut progress, console);
            connect::close(session, &result);
            result
        });
    if let Err(failure) = &result {
        // The report follows the failure that it belongs to.
        console.failure(failure);
        state::report(&mut client, &build, &progress, console);
        if let Ok(session) = client.open() {
            let _ = session.close();
        }
        return Err(Failure::Reported(failure.exit_code()));
    }
    result
}

fn deploy<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    build: &Build,
    catalog: Option<&Path>,
    progress: &mut Progress,
    console: &mut Console<'_>,
) -> Result<Status, Failure> {
    progress.start = Some(session.sample_uptime()?);
    let load = restart::wait_loaded(session)?;
    if load == LoadStatus::Loading {
        return Err(Error::LoadTimeout.into());
    }
    if load != LoadStatus::Complete {
        console.message(format!(
            "[deploy info]: Load of device {}",
            show::load(&load)
        ));
    }
    let identity = session.identity()?;
    match compatibility::check(session, &identity, build, catalog)? {
        Firmware::Same => console.line("firmware: as build")?,
        Firmware::Other { build_id, modules } => console.line(format!(
            "firmware: {build_id}, other than build, {modules} modules compatible"
        ))?,
    }

    let has_directory = compare(session, build, progress)?;
    if has_directory {
        unused(session, build, progress, console)?;
    }
    let is_current = progress.steps.iter().all(|step| *step == Step::Current);
    if is_current && state::runs(&identity, build) {
        console.line("files: unchanged")?;
        console.line("deployed: already running, not restarted")?;
        return Ok(Status::Success);
    }
    if !is_current {
        if !has_directory {
            make_directory(session, build)?;
        }
        let staged = stage(session, build, progress)?;
        commit(session, staged, progress, console)?;
        // Without this, the restart below hides one within the renames, after
        // which the device ran a mixture of files.
        let now = session.sample_uptime()?;
        if progress
            .start
            .is_some_and(|start| start.is_before_restart(&now))
        {
            console.message("[deploy warning]: Device restarted during deployment");
        }
    }
    for (file, step) in build.files().zip(&progress.steps) {
        let result = if *step == Step::Current {
            "unchanged"
        } else {
            "written"
        };
        console.line(format!("{}: {result}", file.path))?;
    }

    if let Ok(summary) = session.parameter_summary()
        && summary.changes > 0
    {
        let changes = summary.changes;
        console.message(format!(
            "[deploy info]: Restart drops {changes} writes of parameters"
        ));
    }
    progress.restart_sent = true;
    let restarted = restart::restart(session)?;
    verify(session, build, &restarted)?;
    console.line("load: complete")?;
    let manifest = &build.manifest;
    console.line(format!("config: {}", manifest.config_digest))?;
    console.line(format!("parameters: {}", manifest.param_digest))?;
    console.line(format!("deployed: {}", manifest.project))?;
    Ok(Status::Success)
}

/// Compares every file of the build with the device. Returns whether the
/// directory exists.
fn compare<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    build: &Build,
    progress: &mut Progress,
) -> Result<bool, Failure> {
    let volume = build.volume();
    let volumes = session.list(Directory::Root)?;
    let is_volume = |name: &EntryName| matches!(name, EntryName::Whole(n) if *n == volume[1..]);
    if !volumes.iter().any(|entry| is_volume(&entry.name)) {
        let message = format!("[device error]: Missing volume {volume}");
        return Err(Failure::refused(message));
    }
    let has_directory = match session.stat(&build.directory) {
        Ok(_) => true,
        Err(error) if error.failure() == Some(Refusal::NotFound) => false,
        Err(error) => return Err(error.into()),
    };
    let mut steps = Vec::new();
    for file in build.files() {
        steps.push(match session.compare_file(&file.path, &file.bytes) {
            Ok(Comparison::Same) => Step::Current,
            Ok(Comparison::Differs { .. }) => Step::Old { exists: true },
            Err(error) if error.failure() == Some(Refusal::NotFound) => Step::Old { exists: false },
            Err(error) => return Err(error.into()),
        });
    }
    progress.steps = steps;
    Ok(has_directory)
}

/// Reports the files of the directory that the build does not have, and removes
/// the temporary files that an earlier deployment left of unchanged files. Those
/// of the other files are overwritten.
fn unused<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    build: &Build,
    progress: &Progress,
    console: &mut Console<'_>,
) -> Result<(), Failure> {
    let is = |path: &DevicePath, name: &str| {
        let own = path.as_str().rsplit('/').next().unwrap_or_default();
        own.eq_ignore_ascii_case(name)
    };
    for entry in session.list(&build.directory)? {
        let (EntryName::Whole(name) | EntryName::Cut(name)) = &entry.name;
        if entry.attributes.kind == Kind::Directory
            || build.files().any(|file| is(&file.path, name))
        {
            continue;
        }
        let directory = &build.directory;
        let mut files = build.files().zip(&progress.steps);
        match files.find(|(file, _)| is(&file.temporary, name)) {
            Some((file, Step::Current)) => {
                session.remove(&file.temporary)?;
                let path = &file.temporary;
                console.message(format!("[deploy info]: Removed temporary file {path}"));
            }
            Some(_) => {}
            None => console.message(format!("[deploy info]: Unused file {directory}/{name}")),
        }
    }
    Ok(())
}

/// Creates the directory of the build and those above it.
fn make_directory<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    build: &Build,
) -> Result<(), Failure> {
    let path = build.directory.as_str();
    let volume = build.volume().len();
    let inner = path.match_indices('/').map(|(at, _)| at);
    for end in inner.filter(|at| *at > volume).chain([path.len()]) {
        match session.make_directory(&DevicePath::new(&path[..end])?) {
            Err(error) if error.failure() != Some(Refusal::Exists) => return Err(error.into()),
            _ => {}
        }
    }
    Ok(())
}

/// Uploads every file that differs under its temporary name. Returns them with
/// their places in [`Progress::steps`].
fn stage<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    build: &Build,
    progress: &mut Progress,
) -> Result<Vec<(usize, StagedFile)>, Failure> {
    let mut staged = Vec::new();
    for (index, file) in build.files().enumerate() {
        let Step::Old { exists } = progress.steps[index] else {
            continue;
        };
        progress.steps[index] = Step::Staged { exists };
        let temporary = file.temporary.clone();
        staged.push((
            index,
            session.stage_file(&file.path, temporary, &file.bytes)?,
        ));
    }
    Ok(staged)
}

/// Gives the staged files their names, with nothing but the renames between
/// the first and the last.
fn commit<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    staged: Vec<(usize, StagedFile)>,
    progress: &mut Progress,
    console: &mut Console<'_>,
) -> Result<(), Failure> {
    for (index, file) in staged {
        progress.steps[index] = Step::Renaming;
        let target = file.target().clone();
        match session.commit_file(file) {
            Ok(()) => {}
            // The file is in place. A stop here would leave the mixture that
            // the next renames end.
            Err(ReplaceError {
                outcome: ReplaceOutcome::Replaced,
                ..
            }) => {
                console.message(format!(
                    "[deploy warning]: Unconfirmed rename to {target}, content as build"
                ));
                // The device refuses renames while it loads.
                restart::wait_loaded(session)?;
            }
            Err(error) => return Err(error.into()),
        }
        progress.steps[index] = Step::Renamed;
    }
    Ok(())
}

/// Compares what the restarted device runs with the manifest.
fn verify<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    build: &Build,
    restarted: &Restarted,
) -> Result<(), Failure> {
    let mut messages = Vec::new();
    if restarted.load != LoadStatus::Complete {
        messages.push(format!(
            "[load error]: Load {}",
            show::load(&restarted.load)
        ));
        if let LoadStatus::StoppedAtLine { path, line, .. } = &restarted.load
            && let Some(origin) = build.origin(path, line.get())
        {
            messages.push(format!("origin: {origin}"));
        }
        let logs = restarted.logs.iter();
        messages.extend(logs.map(|message| format!("log: {}", show::log(message))));
        return Err(Failure::Refused(messages));
    }
    let identity = session.identity()?;
    if state::runs(&identity, build) {
        return Ok(());
    }
    let manifest = &build.manifest;
    if let Configuration::Loaded {
        config_digest,
        param_digest,
        ..
    } = identity.configuration
    {
        let expected = manifest.config_digest;
        if config_digest.0 != *expected.as_bytes() {
            messages.push(format!(
                "[digest error]: Expected config digest {expected}, found {config_digest}"
            ));
        }
        let expected = manifest.param_digest;
        let found = param_digest.map_or("none".to_owned(), |digest| digest.to_string());
        if found != expected.to_string() {
            messages.push(format!(
                "[digest error]: Expected parameter digest {expected}, found {found}"
            ));
        }
    } else {
        messages.push("[load error]: Load restarted".to_owned());
    }
    Err(Failure::Refused(messages))
}
