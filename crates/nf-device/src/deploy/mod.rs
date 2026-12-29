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

//! Deployment of a build: files, restart and check of what the device then runs.

mod left;

use std::path::Path;

use nfcp::client::{Comparison, StagedFile};
use nfcp::error::{Failure as Refusal, ReplaceError, ReplaceOutcome};
use nfcp::file::{DevicePath, Directory, EntryName, Kind};
use nfcp::state::LoadStatus;
use nfcp::{Client, Clock, Error, Session, Transport};

pub use left::{Content, Known, KnownFile, LastFile, Left, Running, Step, Unreachable};

use crate::build::Build;
use crate::compatibility::{self, Firmware};
use crate::connect;
use crate::failure::Failure;
use crate::load::{Stop, StoppedLoad};
use crate::observer::{Observer, Reason};
use crate::restart::{self, Restarted};
use crate::state::{self, ConfigurationComparison, Digests};
use left::Progress;

/// Choices of the user for a deployment.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options<'a> {
    /// Catalog of the build, to compare modules whose description differs on a
    /// device with another firmware.
    pub catalog: Option<&'a Path>,
}

/// Progress of a deployment, in the order of the variants. `UnusedFile`,
/// `TemporaryRemoved`, `Uploading` and `RenameUnconfirmed` come once per file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// End of the load of the configuration that the device had.
    DeviceLoad(LoadStatus),
    /// The build fits the firmware.
    Firmware(Firmware),
    /// Every file is compared; `different` of them have to be written.
    Compared { different: usize },
    /// The directory of the build has a file that the build does not have. The
    /// name can be cut.
    UnusedFile {
        directory: DevicePath,
        name: EntryName,
    },
    /// The temporary file of an earlier deployment is removed.
    TemporaryRemoved(DevicePath),
    /// The device runs the build already. The deployment ends without a restart.
    AlreadyRunning,
    /// The upload of a file starts, under its temporary name.
    Uploading { path: DevicePath, bytes: usize },
    /// Every upload is complete, and the renames start. An observer that stops
    /// the deployment later leaves the new files on the device.
    Renaming { files: usize },
    /// The device did not confirm a rename. The file has the content of the build.
    RenameUnconfirmed(DevicePath),
    /// The device restarted by itself during the renames or the uploads. It may
    /// have loaded old and new files together.
    RestartedMeanwhile,
    /// Every file of the build is on the device.
    Stored(Vec<StoredFile>),
    /// The restart drops writes of parameters.
    WritesDropped { writes: u32 },
    /// The restart is requested next.
    Restarting,
    /// The device runs the build after the restart.
    Verified,
}

/// File of a build that is on the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFile {
    /// Path of the file.
    pub path: DevicePath,
    /// Whether the deployment wrote it.
    pub change: Change,
}

/// What a deployment did with a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The device had the content already.
    Unchanged,
    /// The file is new or replaced.
    Written,
}

/// End of a deployment after which the device runs the build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deployed {
    /// The device ran the build before, and was not restarted.
    AlreadyRunning,
    /// The device restarted with the build.
    Restarted,
}

/// End of a deployment after which the device may not run the build. The
/// deployment can be repeated.
#[derive(Debug)]
pub struct Failed<S> {
    /// Why the deployment ended.
    pub reason: Reason<S>,
    /// What the device has now.
    pub left: Left,
}

/// Writes a build to the device, restarts it, and compares what it then runs
/// with the manifest.
///
/// Opens a session of its own and ends it. After a failure, asks the device what
/// it has, for which it opens the port again; `client` stays usable.
pub fn deploy<T: Transport, C: Clock, O: Observer<Event>>(
    client: &mut Client<T, C>,
    build: &Build,
    options: Options<'_>,
    observer: &mut O,
) -> Result<Deployed, Box<Failed<O::Stop>>> {
    let mut progress = None;
    let result = match client.open() {
        Ok(mut session) => {
            let result = run(&mut session, build, options, &mut progress, observer);
            connect::close(
                session,
                result.as_ref().err().and_then(Reason::device_error),
            );
            result
        }
        Err(error) => Err(error.into()),
    };
    result.map_err(|reason| {
        if let Reason::Failed(failure) = &reason {
            observer.failed(failure);
        }
        let left = left::examine(client, build, progress);
        if let Ok(session) = client.open() {
            let _ = session.close();
        }
        Box::new(Failed { reason, left })
    })
}

/// Passes an event on.
fn tell<O: Observer<Event>>(observer: &mut O, event: Event) -> Result<(), Reason<O::Stop>> {
    observer.event(event).map_err(Reason::Stopped)
}

fn run<T: Transport, C: Clock, O: Observer<Event>>(
    session: &mut Session<'_, T, C>,
    build: &Build,
    options: Options<'_>,
    progress: &mut Option<Progress>,
    observer: &mut O,
) -> Result<Deployed, Reason<O::Stop>> {
    let start = session.sample_uptime()?;
    let load = restart::wait_loaded(session)?;
    if load == LoadStatus::Loading {
        return Err(Error::LoadTimeout.into());
    }
    tell(observer, Event::DeviceLoad(load))?;
    let chip = session.chip_id()?;
    let identity = session.identity()?;
    let firmware = compatibility::check(session, &identity, build, options.catalog)?;
    tell(observer, Event::Firmware(firmware))?;

    let (has_directory, steps) = compare(session, build)?;
    let progress = progress.insert(Progress {
        chip,
        start,
        steps,
        restart_sent: false,
    });
    let steps = progress.steps.iter();
    let different = steps.filter(|step| **step != Step::Current).count();
    tell(observer, Event::Compared { different })?;
    if has_directory {
        unused(session, build, progress, observer)?;
    }
    if different == 0 && state::runs(&identity, &build.manifest) {
        tell(observer, Event::AlreadyRunning)?;
        return Ok(Deployed::AlreadyRunning);
    }
    if different > 0 {
        if !has_directory {
            make_directory(session, build)?;
        }
        let staged = stage(session, build, progress, observer)?;
        commit(session, staged, progress, observer)?;
        // Without this, the restart below hides one within the renames, after
        // which the device ran a mixture of files.
        let now = session.sample_uptime()?;
        if progress.start.is_before_restart(&now) {
            tell(observer, Event::RestartedMeanwhile)?;
        }
    }
    let files = build.files().zip(&progress.steps);
    let files = files.map(|(file, step)| StoredFile {
        path: file.path.clone(),
        change: match step {
            Step::Current => Change::Unchanged,
            _ => Change::Written,
        },
    });
    tell(observer, Event::Stored(files.collect()))?;

    if let Ok(summary) = session.parameter_summary()
        && summary.changes > 0
    {
        let writes = summary.changes;
        tell(observer, Event::WritesDropped { writes })?;
    }
    tell(observer, Event::Restarting)?;
    progress.restart_sent = true;
    let restarted = restart::restart(session)?;
    verify(session, build, restarted)?;
    tell(observer, Event::Verified)?;
    Ok(Deployed::Restarted)
}

/// Compares every file of the build with the device. Returns whether the
/// directory exists, and the steps of the files.
fn compare<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    build: &Build,
) -> Result<(bool, Vec<Step>), Failure> {
    let volume = build.volume();
    let volumes = session.list(Directory::Root)?;
    let is_volume = |name: &EntryName| matches!(name, EntryName::Whole(n) if *n == volume[1..]);
    if !volumes.iter().any(|entry| is_volume(&entry.name)) {
        return Err(Failure::MissingVolume(volume.to_owned()));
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
    Ok((has_directory, steps))
}

/// Reports the files of the directory that the build does not have, and removes
/// the temporary files that an earlier deployment left of unchanged files. Those
/// of the other files are overwritten.
fn unused<T: Transport, C: Clock, O: Observer<Event>>(
    session: &mut Session<'_, T, C>,
    build: &Build,
    progress: &Progress,
    observer: &mut O,
) -> Result<(), Reason<O::Stop>> {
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
        let mut files = build.files().zip(&progress.steps);
        match files.find(|(file, _)| is(&file.temporary, name)) {
            Some((file, Step::Current)) => {
                session.remove(&file.temporary)?;
                tell(observer, Event::TemporaryRemoved(file.temporary.clone()))?;
            }
            Some(_) => {}
            None => {
                let event = Event::UnusedFile {
                    directory: build.directory.clone(),
                    name: entry.name,
                };
                tell(observer, event)?;
            }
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
fn stage<T: Transport, C: Clock, O: Observer<Event>>(
    session: &mut Session<'_, T, C>,
    build: &Build,
    progress: &mut Progress,
    observer: &mut O,
) -> Result<Vec<(usize, StagedFile)>, Reason<O::Stop>> {
    let mut staged = Vec::new();
    for (index, file) in build.files().enumerate() {
        let Step::Old { exists } = progress.steps[index] else {
            continue;
        };
        let event = Event::Uploading {
            path: file.path.clone(),
            bytes: file.bytes.len(),
        };
        tell(observer, event)?;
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
fn commit<T: Transport, C: Clock, O: Observer<Event>>(
    session: &mut Session<'_, T, C>,
    staged: Vec<(usize, StagedFile)>,
    progress: &mut Progress,
    observer: &mut O,
) -> Result<(), Reason<O::Stop>> {
    let files = staged.len();
    tell(observer, Event::Renaming { files })?;
    let mut answer = Ok(());
    for (index, file) in staged {
        progress.steps[index] = Step::Renaming;
        let target = file.target().clone();
        match session.commit_file(file) {
            Ok(()) => {}
            // The file is in place. A stop here, also one of the observer, would
            // leave the mixture that the next renames end.
            Err(ReplaceError {
                outcome: ReplaceOutcome::Replaced,
                ..
            }) => {
                answer = answer.and(tell(observer, Event::RenameUnconfirmed(target)));
                // The device refuses renames while it loads.
                restart::wait_loaded(session)?;
            }
            Err(error) => return Err(error.into()),
        }
        progress.steps[index] = Step::Renamed;
    }
    answer
}

/// Compares what the restarted device runs with the manifest.
fn verify<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    build: &Build,
    restarted: Restarted,
) -> Result<(), Failure> {
    let Restarted { load, logs } = restarted;
    if let Some(stop) = Stop::of(load, build) {
        return Err(Failure::StoppedLoad(Box::new(StoppedLoad { stop, logs })));
    }
    let identity = session.identity()?;
    if state::runs(&identity, &build.manifest) {
        return Ok(());
    }
    match Digests::of(&identity) {
        None => Err(Failure::LoadRestarted),
        found => {
            let comparison = ConfigurationComparison::new(&build.manifest, found);
            Err(Failure::OtherDigests(Box::new(comparison)))
        }
    }
}
