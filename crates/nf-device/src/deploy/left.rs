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

//! What a device has after a deployment that did not end well.

use std::time::Duration;

use nf_core::model::Manifest;
use nfcp::client::{Comparison, UptimeSample};
use nfcp::error::Failure as Refusal;
use nfcp::file::DevicePath;
use nfcp::identity::{Configuration, Digest, Identity, LoadEnd};
use nfcp::state::ChipId;
use nfcp::{Client, Clock, Error, Session, Transport};

use crate::build::{Build, BuildFile};
use crate::state;

/// Time for a device to return, and to load its configuration.
const TIMEOUT: Duration = Duration::from_secs(30);

/// Number of times that the device is asked before its state counts as
/// unknown. A fault can hit the questions as well.
const ATTEMPTS: u32 = 3;

/// What a deployment knows of a file without asking the device again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The device had the content already.
    Current,
    /// The path has its old content, or no file.
    Old { exists: bool },
    /// As `Old`, and the temporary file may exist.
    Staged { exists: bool },
    /// The rename was sent, and its end is not known.
    Renaming,
    /// The path has the new content.
    Renamed,
}

/// Progress of a deployment that has compared every file.
#[derive(Debug)]
pub(super) struct Progress {
    /// Chip that the files go to; `None` for a device without an ID.
    pub chip: Option<ChipId>,
    /// Uptime before the first change.
    pub start: UptimeSample,
    /// In the order of [`Build::files`].
    pub steps: Vec<Step>,
    /// The request for the restart comes next, or was sent.
    pub restart_begun: bool,
}

impl Progress {
    /// Reports whether the deployment may have changed a file or restarted the
    /// device.
    fn has_effects(&self) -> bool {
        let is_change = |step: &Step| !matches!(step, Step::Current | Step::Old { .. });
        self.restart_begun || self.steps.iter().any(is_change)
    }
}

/// What the device has after a deployment that did not end well.
#[derive(Debug)]
pub enum Left {
    /// The deployment wrote no file and requested no restart.
    Unchanged,
    /// The device answered after the failure.
    Known(Known),
    /// The device did not answer all questions after the failure.
    Unreachable(Unreachable),
}

/// Answers of a device after a failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    /// Files of the build, in the order of their renames.
    pub files: Vec<KnownFile>,
    /// The device restarted since the start of the deployment.
    pub restarted: bool,
    /// Configuration that the device runs.
    pub configuration: Running,
}

/// File of the build on a device that answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownFile {
    /// Path of the file.
    pub path: DevicePath,
    /// Content under the path.
    pub content: Content,
    /// Temporary file that is left, with the new content or a part of it.
    pub temporary: Option<DevicePath>,
}

/// Content of a path on the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Content {
    /// The one of the build, which the device had before the deployment.
    Kept,
    /// The one of the build, by this deployment.
    New,
    /// Another one than the build has.
    Old,
    /// No file.
    Missing,
}

/// Configuration that a device runs, compared with a build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Running {
    /// The load has not ended.
    Loading,
    /// The one of the build, with its values.
    Build,
    /// Another one, or the one of the build with other values or a stopped load.
    Other { config_digest: Digest, end: LoadEnd },
}

/// State before the failure of a device that is out of reach.
#[derive(Debug)]
pub struct Unreachable {
    /// Error of the last question.
    pub error: Error,
    /// Files of the build, in the order of their renames.
    pub files: Vec<LastFile>,
    /// The deployment had come to the request for the restart. Whether the request left the
    /// port, and whether the device restarted, is not known.
    pub restart_possibly_requested: bool,
}

/// File of the build on a device that is out of reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastFile {
    /// Path of the file.
    pub path: DevicePath,
    /// Path of the file until it is complete.
    pub temporary: DevicePath,
    /// Last known step of the deployment.
    pub step: Step,
}

impl Known {
    /// Reports whether the device has some netlists of the build from this
    /// deployment and not all: neither build has these files together. The
    /// device loads them at every restart.
    pub fn is_mixture(&self) -> bool {
        let files = || self.files.iter().filter(|file| is_netlist(&file.path));
        files().any(|file| file.content == Content::New)
            && files().any(|file| matches!(file.content, Content::Old | Content::Missing))
    }
}

impl Unreachable {
    /// Reports whether the device can have a mixture, as in
    /// [`Known::is_mixture`].
    pub fn is_mixture_possible(&self) -> bool {
        let files = || self.files.iter().filter(|file| is_netlist(&file.path));
        files().any(|file| file.step == Step::Renamed)
            && files().any(|file| !matches!(file.step, Step::Renamed | Step::Current))
    }
}

impl LastFile {
    /// Returns the temporary file that the device can have.
    pub fn possible_temporary(&self) -> Option<&DevicePath> {
        let is_possible = matches!(self.step, Step::Staged { .. } | Step::Renaming);
        is_possible.then_some(&self.temporary)
    }
}

/// Reports whether the device loads a file of a build, as opposed to the
/// manifest.
fn is_netlist(path: &DevicePath) -> bool {
    path.as_str().ends_with(".nfnet")
}

/// Finds out what the device has, and removes temporary files that are of no
/// use.
pub(super) fn examine<T: Transport, C: Clock>(
    client: &mut Client<T, C>,
    build: &Build,
    progress: Option<Progress>,
) -> Left {
    let Some(progress) = progress.filter(Progress::has_effects) else {
        return Left::Unchanged;
    };
    let mut answers = Err(Error::LinkLost);
    for _ in 0..ATTEMPTS {
        answers = client
            .reconnect(TIMEOUT)
            .and_then(|mut session| ask(&mut session, build, &progress));
        if matches!(answers, Ok(_) | Err(Error::OtherChip { .. })) {
            break;
        }
    }
    match answers {
        Ok(known) => Left::Known(known),
        Err(error) => {
            let files = build.files().zip(progress.steps);
            let files = files.map(|(file, step)| LastFile {
                path: file.path.clone(),
                temporary: file.temporary.clone(),
                step,
            });
            Left::Unreachable(Unreachable {
                error,
                files: files.collect(),
                restart_possibly_requested: progress.restart_begun,
            })
        }
    }
}

fn ask<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    build: &Build,
    progress: &Progress,
) -> Result<Known, Error> {
    session.check_chip(progress.chip.as_ref())?;
    match session.wait_loaded(TIMEOUT) {
        // The files can be read while the configuration loads.
        Ok(_) | Err(Error::LoadTimeout) => {}
        Err(error) => return Err(error),
    }
    let mut files = Vec::new();
    for (file, step) in build.files().zip(&progress.steps) {
        let content = content(session, file, *step)?;
        files.push(KnownFile {
            path: file.path.clone(),
            content,
            temporary: temporary(session, file, content)?,
        });
    }
    let now = session.sample_uptime()?;
    Ok(Known {
        files,
        restarted: progress.start.is_before_restart(&now),
        configuration: running(&session.identity()?, &build.manifest),
    })
}

fn content<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    file: &BuildFile,
    step: Step,
) -> Result<Content, Error> {
    match session.compare_file(&file.path, &file.bytes) {
        Ok(Comparison::Same) if step == Step::Current => Ok(Content::Kept),
        Ok(Comparison::Same) => Ok(Content::New),
        Ok(Comparison::Differs { .. }) => Ok(Content::Old),
        Err(error) if error.failure() == Some(Refusal::NotFound) => Ok(Content::Missing),
        Err(error) => Err(error),
    }
}

/// Removes the temporary file of a path with `content`. Returns the one that is
/// left.
fn temporary<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    file: &BuildFile,
    content: Content,
) -> Result<Option<DevicePath>, Error> {
    if !exists(session, &file.temporary)? {
        return Ok(None);
    }
    // The file is the only one with the new content when its target is missing,
    // and of no use otherwise.
    if content != Content::Missing {
        match session.remove(&file.temporary) {
            Err(error) if error.failure().is_none() => return Err(error),
            _ => {}
        }
        if !exists(session, &file.temporary)? {
            return Ok(None);
        }
    }
    Ok(Some(file.temporary.clone()))
}

fn exists<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    path: &DevicePath,
) -> Result<bool, Error> {
    match session.stat(path) {
        Ok(_) => Ok(true),
        Err(error) if error.failure() == Some(Refusal::NotFound) => Ok(false),
        Err(error) => Err(error),
    }
}

fn running(identity: &Identity, manifest: &Manifest) -> Running {
    match identity.configuration {
        Configuration::Loading => Running::Loading,
        Configuration::Loaded { .. } if state::runs(identity, manifest) => Running::Build,
        Configuration::Loaded {
            end, config_digest, ..
        } => Running::Other { config_digest, end },
    }
}
