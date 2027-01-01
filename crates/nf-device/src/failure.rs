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

//! Reasons why the work with a device ended early.

use std::io;
use std::path::PathBuf;

use nf_core::diagnostic::Diagnostic;
use nfcp::Error;
use nfcp::error::ReplaceError;
use nfcp::file::PathError;
use nfcp::identity::Digest;
use nfcp::state::LoadStatus;

use crate::build::BuildError;
use crate::compatibility::Incompatible;
use crate::connect::ConnectError;
use crate::deploy::Changed;
use crate::difference::{OtherConfiguration, Reference};
use crate::load::StoppedLoad;
use crate::show;
use crate::state::{Compared, ComparedDigest, ConfigurationComparison};
use crate::update::{DeploymentError, Refused};

/// Reason why the work with a device ended early.
#[derive(Debug)]
pub enum Failure {
    /// A request failed, or the device did not answer it.
    Device(Error),
    /// The replacement of a file on the device failed.
    Replace(ReplaceError),
    /// The port cannot be opened.
    Port(ConnectError),
    /// The boot loader or the USB port failed.
    BootLoader(nf_dfu::Error),
    /// A local file cannot be read.
    Read(PathBuf, io::Error),
    /// A directory of a catalog cannot be read.
    Directory(PathBuf),
    /// The new file exists already.
    ExistingFile(PathBuf),
    /// The directory of the new file is missing.
    MissingDirectory(PathBuf),
    /// A local file cannot be written.
    Write(PathBuf, io::Error),
    /// A project file, a netlist or a description has errors.
    Diagnostics(Vec<Diagnostic>),
    /// The files of a build do not belong together.
    Build(BuildError),
    /// The build does not fit the firmware or the files of the device.
    Incompatible(Incompatible),
    /// The device has no volume for the files of the build, such as `/ext`.
    MissingVolume(String),
    /// The device is another one, or in another state, than the user has seen before the
    /// deployment or the restart.
    Changed(Box<Changed>),
    /// The device did not complete the load of the build.
    StoppedLoad(Box<StoppedLoad>),
    /// The device started another load after the one of the build.
    LoadRestarted,
    /// The device completed the load, and runs something else than the build.
    OtherDigests(Box<ConfigurationComparison>),
    /// The device has no complete configuration to compare with.
    NotLoaded(LoadStatus),
    /// The device runs another configuration than the files at hand, so its
    /// values from the start are not known.
    UnknownConfiguration {
        /// Digest that the device reports.
        found: Digest,
        /// Files that were compared.
        reference: Reference,
    },
    /// The device runs another configuration than the project.
    OtherConfiguration(Box<OtherConfiguration>),
    /// The output of the firmware build cannot be used.
    Deployment(Box<DeploymentError>),
    /// The update does not fit the device, or did not reach its end.
    Update(Box<Refused>),
}

impl Failure {
    /// Returns the messages, one per line, each with its error code or as a
    /// detail of the one before.
    pub fn messages(&self) -> Vec<String> {
        match self {
            Self::Device(error) => vec![error.to_string()],
            Self::Replace(error) => vec![error.to_string()],
            Self::Port(error) => vec![error.to_string()],
            Self::BootLoader(error) => vec![error.to_string()],
            Self::Read(path, error) => {
                let path = path.display();
                vec![format!("[io error]: Cannot read {path}: {error}")]
            }
            Self::Directory(path) => {
                vec![format!("[io error]: Cannot read {}", path.display())]
            }
            Self::ExistingFile(path) => {
                vec![format!("[output error]: Existing file {}", path.display())]
            }
            Self::MissingDirectory(path) => {
                let path = path.display();
                vec![format!("[output error]: Missing directory of {path}")]
            }
            Self::Write(path, error) => {
                let path = path.display();
                vec![format!("[io error]: Cannot write {path}: {error}")]
            }
            Self::Diagnostics(diagnostics) => diagnostics.iter().map(ToString::to_string).collect(),
            Self::Build(error) => error.messages(),
            Self::Incompatible(reason) => reason.messages(),
            Self::MissingVolume(volume) => {
                vec![format!("[device error]: Missing volume {volume}")]
            }
            Self::Changed(changed) => changed.messages(),
            Self::StoppedLoad(load) => load.messages(),
            Self::LoadRestarted => vec!["[load error]: Load restarted".to_owned()],
            Self::OtherDigests(comparison) => other_digests(comparison),
            Self::NotLoaded(load) => {
                vec![format!("[load error]: Load of device {}", show::load(load))]
            }
            Self::UnknownConfiguration { found, reference } => {
                let reason = match reference {
                    Reference::Device => "files of device, comparison needs deployed build",
                    Reference::Deployed => "deployed build",
                };
                vec![format!(
                    "[compatibility error]: Device runs configuration {found}, other than {reason}"
                )]
            }
            Self::OtherConfiguration(other) => other.messages(),
            Self::Deployment(error) => error.messages(),
            Self::Update(reason) => reason.messages(),
        }
    }

    /// Returns the error of a request, for [`close`](crate::connect::close).
    pub fn device_error(&self) -> Option<&Error> {
        match self {
            Self::Device(error) => Some(error),
            _ => None,
        }
    }
}

fn other_digests(comparison: &ConfigurationComparison) -> Vec<String> {
    let ConfigurationComparison { config, parameters } = comparison;
    let message = |name, digest: &ComparedDigest| match digest {
        Compared::Equal => None,
        Compared::Differs { expected, found } => {
            let found = found.map_or_else(|| "none".to_owned(), |digest| digest.to_string());
            Some(format!(
                "[digest error]: Expected {name} digest {expected}, found {found}"
            ))
        }
    };
    let messages = [message("config", config), message("parameter", parameters)];
    messages.into_iter().flatten().collect()
}

/// Reports whether the device did not answer, as opposed to an answer that
/// is a failure.
pub fn is_silent(error: &Error) -> bool {
    matches!(
        error,
        Error::Transport(_)
            | Error::NoReply { .. }
            | Error::NotOpened
            | Error::LinkLost
            | Error::NoSessionInformation
            | Error::RestartTimeout
            | Error::LoadTimeout
    )
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Device(error)
    }
}

impl From<ReplaceError> for Failure {
    fn from(error: ReplaceError) -> Self {
        Self::Replace(error)
    }
}

impl From<PathError> for Failure {
    fn from(error: PathError) -> Self {
        Self::Device(error.into())
    }
}

impl From<ConnectError> for Failure {
    fn from(error: ConnectError) -> Self {
        Self::Port(error)
    }
}

impl From<nf_dfu::Error> for Failure {
    fn from(error: nf_dfu::Error) -> Self {
        Self::BootLoader(error)
    }
}

impl From<nf_dfu::UsbError> for Failure {
    fn from(error: nf_dfu::UsbError) -> Self {
        Self::BootLoader(error.into())
    }
}

impl From<BuildError> for Failure {
    fn from(error: BuildError) -> Self {
        Self::Build(error)
    }
}

impl From<DeploymentError> for Failure {
    fn from(error: DeploymentError) -> Self {
        Self::Deployment(Box::new(error))
    }
}

impl From<Refused> for Failure {
    fn from(reason: Refused) -> Self {
        Self::Update(Box::new(reason))
    }
}

impl From<Incompatible> for Failure {
    fn from(reason: Incompatible) -> Self {
        Self::Incompatible(reason)
    }
}
