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

//! Configuration that a device runs, as a value that outlives the session.

use std::borrow::Borrow;

use nf_core::netlist::{Load, Loaded};
use nfcp::identity::{Configuration, Digest, Identity, LoadEnd};
use nfcp::state::LoadStatus;
use nfcp::{Clock, Error, Session, Transport};

use crate::build::Build;
use crate::configuration::{self, External, KnownFiles, KnownLoad};
use crate::difference::{self, Difference, Reference};
use crate::failure::Failure;
use crate::parameters::Parameters;
use crate::partial::{PartialFile, Progress};
use crate::restart;
use crate::since_start::{self, Changes};
use crate::update::{Internal, PartialInternal};

/// Configuration that a device runs, with the values from its start. Its digest is the one
/// that the device reported.
///
/// The value stays valid until the device restarts with another configuration, which
/// [`is_run_by`](Self::is_run_by) tells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningConfiguration {
    /// Every file of `/int`. A project can include one that the device does not run.
    internal: Internal,
    loaded: Loaded,
}

impl RunningConfiguration {
    /// Reads the configuration. The device reports only its digest, so the files outside of
    /// `/int` come from `deployed`, the build that the device started with, or without one
    /// from the device, where they may have changed since the start.
    ///
    /// Fails with [`Failure::UnknownConfiguration`] when the files are not what the device
    /// runs, and with [`Failure::NotLoaded`] after a load that stopped.
    pub fn read<T: Transport, C: Clock>(
        session: &mut Session<'_, T, C>,
        deployed: Option<&Build>,
    ) -> Result<Self, Failure> {
        if restart::wait_loaded(session)? == LoadStatus::Loading {
            return Err(Error::LoadTimeout.into());
        }
        let mut partial = PartialConfiguration::new(deployed)?;
        loop {
            match partial.advance(session)? {
                Progress::Partial(next) => partial = next,
                Progress::Complete(all) => return Ok(all),
            }
        }
    }

    /// Reports whether a device with this identity runs the configuration.
    pub fn is_run_by(&self, identity: &Identity) -> bool {
        complete(identity).is_some_and(|digest| has_digest(&self.loaded, digest))
    }

    /// Compares the values `parameters` of the device with those of a project, whose build is
    /// `project`. Needs no session.
    ///
    /// Fails with [`Failure::OtherConfiguration`] when more than the values of the parameters
    /// differs, and with [`Failure::Incompatible`] when the project was built for other files
    /// of `/int`.
    pub fn compare(&self, project: &Build, parameters: &Parameters) -> Result<Difference, Failure> {
        difference::between(project, &self.internal, &self.loaded, parameters)
    }

    /// Compares the values `parameters` of the device with those from its start, and tells
    /// for each changed one whether `project` can keep it. Needs no session, and no project
    /// with the same configuration. `parameters` are those of the device while it runs this
    /// configuration.
    pub fn changes_since_start(&self, project: &Build, parameters: &Parameters) -> Changes {
        since_start::between(&self.loaded, project, parameters)
    }
}

/// Configuration that is read as [`RunningConfiguration::read`] does, one request at a time.
/// It does not wait for the end of a load.
#[derive(Debug)]
pub struct PartialConfiguration<B> {
    deployed: Option<B>,
    stage: Stage,
}

#[derive(Debug)]
enum Stage {
    Internal(PartialInternal),
    Digest(Internal),
    /// The volumes are not known yet.
    Volumes {
        internal: Internal,
        digest: Digest,
    },
    Files {
        internal: Internal,
        digest: Digest,
        known: KnownFiles,
        next: Option<PartialFile>,
    },
}

impl<B: Borrow<Build>> PartialConfiguration<B> {
    /// Prepares the read, and sends nothing.
    pub fn new(deployed: Option<B>) -> Result<Self, Failure> {
        Ok(Self {
            deployed,
            stage: Stage::Internal(PartialInternal::new()?),
        })
    }

    /// Returns whether a file is open on the device. Another one can be opened between two
    /// steps only while there is none.
    pub fn has_open_file(&self) -> bool {
        match &self.stage {
            Stage::Internal(partial) => partial.has_open_file(),
            Stage::Files { next, .. } => next.as_ref().is_some_and(PartialFile::is_open),
            Stage::Digest(_) | Stage::Volumes { .. } => false,
        }
    }

    /// Does the next step: a request, or those for the list of the volumes.
    pub fn advance<T: Transport, C: Clock>(
        mut self,
        session: &mut Session<'_, T, C>,
    ) -> Result<Progress<Self, RunningConfiguration>, Failure> {
        self.stage = match self.stage {
            Stage::Internal(partial) => match partial.advance(session)? {
                Progress::Partial(partial) => Stage::Internal(partial),
                Progress::Complete(internal) => Stage::Digest(internal),
            },
            Stage::Digest(internal) => {
                let Some(digest) = complete(&session.identity()?) else {
                    return Err(Failure::NotLoaded(session.load_status()?));
                };
                if let Some(build) = &self.deployed {
                    let load = configuration::load_build(&internal, build.borrow());
                    let loaded = checked(load, digest, Reference::Deployed)?;
                    let all = RunningConfiguration { internal, loaded };
                    return Ok(Progress::Complete(all));
                }
                Stage::Volumes { internal, digest }
            }
            Stage::Volumes { internal, digest } => Stage::Files {
                internal,
                digest,
                known: KnownFiles::of(session)?,
                next: None,
            },
            Stage::Files {
                internal,
                digest,
                mut known,
                next: Some(file),
            } => {
                let path = file.path().clone();
                let next = match file.advance(session) {
                    Ok(Progress::Partial(file)) => Some(file),
                    Ok(Progress::Complete(bytes)) => {
                        known.insert(&path, Ok(bytes))?;
                        None
                    }
                    Err(error) => {
                        known.insert(&path, Err(error))?;
                        None
                    }
                };
                Stage::Files {
                    internal,
                    digest,
                    known,
                    next,
                }
            }
            Stage::Files {
                internal,
                digest,
                known,
                next: None,
            } => match configuration::load_known(&internal, &known)? {
                KnownLoad::Needs(path) => Stage::Files {
                    internal,
                    digest,
                    known,
                    next: Some(PartialFile::new(path)),
                },
                KnownLoad::Done(load) => {
                    let loaded = checked(Ok(load), digest, Reference::Device)?;
                    let all = RunningConfiguration { internal, loaded };
                    return Ok(Progress::Complete(all));
                }
            },
        };
        Ok(Progress::Partial(self))
    }
}

/// Returns the digest of a configuration that is loaded completely.
fn complete(identity: &Identity) -> Option<Digest> {
    match identity.configuration {
        Configuration::Loaded {
            end: LoadEnd::Complete,
            config_digest,
            ..
        } => Some(config_digest),
        _ => None,
    }
}

/// Waits for the load and returns the digest of the configuration.
pub(crate) fn digest<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
) -> Result<Digest, Failure> {
    let load = restart::wait_loaded(session)?;
    if load == LoadStatus::Loading {
        return Err(Error::LoadTimeout.into());
    }
    complete(&session.identity()?).ok_or(Failure::NotLoaded(load))
}

pub(crate) fn has_digest(loaded: &Loaded, digest: Digest) -> bool {
    Digest(*loaded.config_digest().as_bytes()) == digest
}

/// Loads the configuration with `digest` from a build or from the files of the device.
pub(crate) fn load<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    internal: &Internal,
    digest: Digest,
    deployed: Option<&Build>,
) -> Result<Loaded, Failure> {
    let (load, reference) = match deployed {
        Some(build) => (
            configuration::load_build(internal, build),
            Reference::Deployed,
        ),
        None => (
            configuration::load_from(session, External::Device),
            Reference::Device,
        ),
    };
    checked(load, digest, reference)
}

/// Returns the configuration of a load when it has the digest of the device.
fn checked(
    load: Result<Load, Failure>,
    digest: Digest,
    reference: Reference,
) -> Result<Loaded, Failure> {
    match load {
        Ok(Load::Complete(loaded)) if has_digest(&loaded, digest) => Ok(loaded),
        Ok(_) | Err(Failure::Incompatible(_)) => Err(Failure::UnknownConfiguration {
            found: digest,
            reference,
        }),
        Err(failure) => Err(failure),
    }
}
