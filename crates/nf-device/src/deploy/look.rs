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

//! Look at a device before a deployment, and the comparison with it.

use std::convert::Infallible;
use std::path::Path;

use nf_core::model::Manifest;
use nfcp::client::{Comparison, UptimeSample};
use nfcp::error::Failure as Refusal;
use nfcp::file::{DevicePath, Directory, EntryName, Kind};
use nfcp::identity::Identity;
use nfcp::param::Summary;
use nfcp::state::{ChipId, LoadStatus};
use nfcp::{Clock, Error, Session, Transport};

use super::changed::Changed;
use super::{Event, tell};
use crate::build::Build;
use crate::compatibility::{self, Firmware};
use crate::failure::Failure;
use crate::observer::{Observer, Reason};
use crate::parameters::Parameters;
use crate::restart;
use crate::state::{self, Digests};

/// What a deployment takes for the state of the device.
#[derive(Debug, Clone, Copy, Default)]
pub enum Basis<'a> {
    /// Any device in any state.
    #[default]
    Any,
    /// The device of a look, in the state from then. For another one, the deployment
    /// fails with [`Failure::Changed`].
    Seen(&'a Look),
}

/// Device with its state at the time of a [`look`], compared with a build.
#[derive(Debug)]
pub struct Look {
    manifest: Manifest,
    observed: Observed,
    parameters: Listing,
}

/// File of the build, compared with the one on the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookedFile {
    /// Path of the file.
    pub path: DevicePath,
    /// Content under the path.
    pub state: FileState,
}

/// Content of the device under the path of a file of the build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    /// No file.
    New,
    /// Another content than the one of the build.
    Differs,
    /// The content of the build.
    Unchanged,
}

/// Parameters of a device at the time of a [`look`].
#[derive(Debug, Clone, Copy)]
pub enum LookedParameters<'a> {
    /// All of a configuration whose load is complete.
    Complete(&'a Parameters),
    /// Those that a stopped load created before its stop, possibly none. The configuration
    /// has more.
    BeforeStop(&'a Parameters),
    /// The device does not tell its parameters. The restart can drop values that nobody has
    /// seen.
    Refused(&'a Error),
}

/// Answer of a device to the requests for its parameters.
#[derive(Debug)]
enum Listing {
    Known(Parameters),
    Refused(Error),
}

/// State of a device before the first write of a deployment.
#[derive(Debug)]
pub(super) struct Observed {
    /// `None` for a device without an ID.
    pub chip: Option<ChipId>,
    /// Uptime before the other requests.
    pub start: UptimeSample,
    load: LoadStatus,
    identity: Identity,
    firmware: Firmware,
    /// In the order of [`Build::files`].
    pub files: Vec<LookedFile>,
    /// Other files in the directory of the build; `None` without the directory.
    pub others: Option<Vec<Other>>,
}

/// File in the directory of a build that is none of its files.
#[derive(Debug)]
pub(super) enum Other {
    /// Temporary file that an earlier deployment left of an unchanged file. Those of the
    /// other files are overwritten, and are not listed.
    Leftover(DevicePath),
    Unused(EntryName),
}

impl Look {
    /// Returns the chip ID; `None` for a device without one. Nothing tells several of those
    /// apart.
    pub fn chip(&self) -> Option<&ChipId> {
        self.observed.chip.as_ref()
    }

    /// Returns the firmware, which the build is compatible with.
    pub fn firmware(&self) -> &Firmware {
        &self.observed.firmware
    }

    /// Returns the end of the load of the configuration; not [`LoadStatus::Loading`].
    pub fn load(&self) -> &LoadStatus {
        &self.observed.load
    }

    /// Returns the files of the build, in the order of their renames.
    pub fn files(&self) -> impl Iterator<Item = &LookedFile> {
        self.observed.files.iter()
    }

    /// Returns the files in the directory of the build that the build does not have, without
    /// the temporary files of an earlier deployment. A name can be cut.
    pub fn unused_files(&self) -> impl Iterator<Item = &EntryName> {
        self.observed.unused_files()
    }

    /// Returns the parameters, whose values the restart drops.
    pub fn parameters(&self) -> LookedParameters<'_> {
        match (&self.parameters, &self.observed.load) {
            (Listing::Known(parameters), LoadStatus::Complete) => {
                LookedParameters::Complete(parameters)
            }
            (Listing::Known(parameters), _) => LookedParameters::BeforeStop(parameters),
            (Listing::Refused(error), _) => LookedParameters::Refused(error),
        }
    }

    /// Reports whether the device has the files of the build and runs them with their
    /// values. A deployment then ends without a restart.
    pub fn is_running(&self) -> bool {
        self.observed.is_running(&self.manifest)
    }

    /// Compares everything that is known before the first write, except for the chip ID,
    /// which [`observe`] compares.
    pub(super) fn check<T: Transport, C: Clock>(
        &self,
        session: &mut Session<'_, T, C>,
        found: &Observed,
    ) -> Result<(), Failure> {
        let seen = &self.observed;
        if seen.load != found.load {
            let (seen, found) = (seen.load.clone(), found.load.clone());
            return Err(Changed::Load { seen, found }.into());
        }
        if seen.firmware != found.firmware {
            return Err(Changed::Firmware.into());
        }
        let files = seen.files.iter().zip(&found.files);
        let files = files.filter(|(seen, found)| seen != found);
        let files: Vec<DevicePath> = files.map(|(_, found)| found.path.clone()).collect();
        if !files.is_empty() {
            return Err(Changed::Files(files).into());
        }
        // The order of a directory changes with its temporary files.
        let has_all = |one: &Observed, other: &Observed| {
            one.unused_files()
                .all(|name| other.unused_files().any(|own| own == name))
        };
        if !has_all(seen, found) || !has_all(found, seen) {
            return Err(Changed::UnusedFiles.into());
        }
        let configuration = |of: &Observed| Digests::of(&of.identity).map(|digests| digests.config);
        if configuration(seen) != configuration(found) {
            return Err(Changed::Configuration.into());
        }
        // A restart since the look is no difference by itself: with the same values, nothing
        // is lost that the user has not seen.
        if !self.has_values(summary(session)?.as_ref()) {
            return Err(Changed::Parameters.into());
        }
        Ok(())
    }

    /// Compares the parameters before the restart. `start` is a sample from before the
    /// first write.
    pub(super) fn check_before_restart<T: Transport, C: Clock>(
        &self,
        session: &mut Session<'_, T, C>,
        start: &UptimeSample,
    ) -> Result<(), Failure> {
        let current = summary(session)?;
        if self.has_values(current.as_ref()) {
            return Ok(());
        }
        // A restart of the device by itself has dropped the seen values already, and can have
        // loaded a mixture of files. The requested restart then loses only what was written
        // since, and ends the mixture.
        let is_unwritten = current.is_some_and(|current| current.changes == 0);
        if is_unwritten && start.is_before_restart(&session.sample_uptime()?) {
            return Ok(());
        }
        Err(Changed::Parameters.into())
    }

    /// Reports whether the device has the values of the look. `None` is a device that does
    /// not tell its parameters.
    fn has_values(&self, current: Option<&Summary>) -> bool {
        match (&self.parameters, current) {
            (Listing::Known(parameters), Some(current)) => parameters.is_same(current),
            (Listing::Refused(_), None) => true,
            _ => false,
        }
    }
}

impl Basis<'_> {
    /// Checks that the look is one for `build`.
    pub(super) fn check_build(self, build: &Build) -> Result<(), Failure> {
        match self {
            Self::Seen(look) if look.manifest != build.manifest => Err(Changed::Build.into()),
            Self::Any | Self::Seen(_) => Ok(()),
        }
    }

    fn check_chip(self, found: Option<&ChipId>) -> Result<(), Failure> {
        match self {
            Self::Seen(look) if look.chip() != found => {
                let (seen, found) = (look.chip().cloned(), found.cloned());
                Err(Changed::Chip { seen, found }.into())
            }
            Self::Any | Self::Seen(_) => Ok(()),
        }
    }
}

impl Observed {
    pub fn is_running(&self, manifest: &Manifest) -> bool {
        let is_unchanged = |file: &LookedFile| file.state == FileState::Unchanged;
        self.files.iter().all(is_unchanged) && state::runs(&self.identity, manifest)
    }

    fn unused_files(&self) -> impl Iterator<Item = &EntryName> {
        let others = self.others.iter().flatten();
        others.filter_map(|other| match other {
            Other::Unused(name) => Some(name),
            Other::Leftover(_) => None,
        })
    }
}

/// Reads the state of a device and compares it with a build. Writes nothing: temporary files
/// of an earlier deployment stay.
///
/// Waits up to 10 s for the end of a load in progress. Fails with
/// [`Incompatible`](Failure::Incompatible) for a build that does not fit the device, and with
/// [`Error::SessionRestarted`] when the device restarts meanwhile. `catalog` is the one of
/// [`Options`](super::Options).
///
/// A value that changes while the parameters are read can be the one from before. A deployment
/// based on this look finds the difference.
pub fn look<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    build: &Build,
    catalog: Option<&Path>,
) -> Result<Look, Failure> {
    let mut ignore = |_: Event| Ok::<(), Infallible>(());
    let observed = match observe(session, build, catalog, Basis::Any, &mut ignore) {
        Ok(observed) => observed,
        Err(Reason::Failed(failure)) => return Err(failure),
        Err(Reason::Stopped(never)) => match never {},
    };
    let parameters = match Parameters::read(session) {
        Ok(parameters) => Listing::Known(parameters),
        Err(error) if is_refusal(&error) => Listing::Refused(error),
        Err(error) => return Err(error.into()),
    };
    // The answers from before and after a restart are no state of the device.
    if observed.start.is_before_restart(&session.sample_uptime()?) {
        return Err(Error::SessionRestarted.into());
    }
    Ok(Look {
        manifest: build.manifest.clone(),
        observed,
        parameters,
    })
}

/// Reads what a deployment needs to know before its first write. The chip ID is compared
/// with `basis` first: the other checks can fail on another device for reasons that mislead.
pub(super) fn observe<T: Transport, C: Clock, O: Observer<Event>>(
    session: &mut Session<'_, T, C>,
    build: &Build,
    catalog: Option<&Path>,
    basis: Basis<'_>,
    observer: &mut O,
) -> Result<Observed, Reason<O::Stop>> {
    let start = session.sample_uptime()?;
    let load = restart::wait_loaded(session)?;
    if load == LoadStatus::Loading {
        return Err(Error::LoadTimeout.into());
    }
    tell(observer, Event::DeviceLoad(load.clone()))?;
    let chip = session.chip_id()?;
    basis.check_chip(chip.as_ref())?;
    let identity = session.identity()?;
    let firmware = compatibility::check(session, &identity, build, catalog)?;
    tell(observer, Event::Firmware(firmware.clone()))?;

    let (has_directory, files) = compare(session, build)?;
    let is_different = |file: &&LookedFile| file.state != FileState::Unchanged;
    let different = files.iter().filter(is_different).count();
    tell(observer, Event::Compared { different })?;
    let others = if has_directory {
        Some(others(session, build, &files)?)
    } else {
        None
    };
    Ok(Observed {
        chip,
        start,
        load,
        identity,
        firmware,
        files,
        others,
    })
}

/// Compares every file of the build with the device. Returns whether the
/// directory exists, and the files.
fn compare<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    build: &Build,
) -> Result<(bool, Vec<LookedFile>), Failure> {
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
    let mut files = Vec::new();
    for file in build.files() {
        let state = match session.compare_file(&file.path, &file.bytes) {
            Ok(Comparison::Same) => FileState::Unchanged,
            Ok(Comparison::Differs { .. }) => FileState::Differs,
            Err(error) if error.failure() == Some(Refusal::NotFound) => FileState::New,
            Err(error) => return Err(error.into()),
        };
        let path = file.path.clone();
        files.push(LookedFile { path, state });
    }
    Ok((has_directory, files))
}

/// Lists the files in the directory of the build that are none of its files.
fn others<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    build: &Build,
    files: &[LookedFile],
) -> Result<Vec<Other>, Error> {
    let is = |path: &DevicePath, name: &str| {
        let own = path.as_str().rsplit('/').next().unwrap_or_default();
        own.eq_ignore_ascii_case(name)
    };
    let mut others = Vec::new();
    for entry in session.list(&build.directory)? {
        let (EntryName::Whole(name) | EntryName::Cut(name)) = &entry.name;
        if entry.attributes.kind == Kind::Directory
            || build.files().any(|file| is(&file.path, name))
        {
            continue;
        }
        let mut pairs = build.files().zip(files);
        match pairs.find(|(file, _)| is(&file.temporary, name)) {
            Some((file, looked)) if looked.state == FileState::Unchanged => {
                others.push(Other::Leftover(file.temporary.clone()));
            }
            Some(_) => {}
            None => others.push(Other::Unused(entry.name)),
        }
    }
    Ok(others)
}

/// Requests the digest of the parameters and the number of writes; `None` when the device
/// does not tell them.
fn summary<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
) -> Result<Option<Summary>, Error> {
    match session.parameter_summary() {
        Ok(summary) => Ok(Some(summary)),
        Err(error) if is_refusal(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Reports whether the device answers that it does not tell its parameters. `Busy` is the
/// answer during a load, and says nothing about the time after it.
fn is_refusal(error: &Error) -> bool {
    match error {
        Error::Rejected { .. } => true,
        Error::Failure { failure, .. } => *failure != Refusal::Busy,
        _ => false,
    }
}
