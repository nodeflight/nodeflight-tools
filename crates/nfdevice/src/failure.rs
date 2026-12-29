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

//! Reasons why a command did not do its work.

use std::io;
use std::path::PathBuf;

use nf_core::diagnostic::Diagnostic;
use nf_device::ConnectError;
use nf_device::compatibility::Incompatible;
use nf_device::difference::Reference;
use nf_device::failure::is_silent;
use nf_device::update::Refused;
use nfcp::Error;
use nfcp::error::ReplaceError;
use nfcp::file::PathError;

/// Reason why a command did not do its work.
#[derive(Debug)]
pub enum Failure {
    /// Headline of an error of the command line.
    Usage(String),
    Port(ConnectError),
    /// The work with the device or with the files of a build failed.
    Library(nf_device::Failure),
    /// The command does not apply to the device or to its input. Whole
    /// messages, one per line.
    Refused(Vec<String>),
    /// Headline of an error of a local file to write.
    Target(String),
    Write(PathBuf, io::Error),
    Output(io::Error),
    /// The messages are printed; holds the exit code.
    Reported(u8),
}

impl Failure {
    /// Builds a refusal with one message.
    pub fn refused(message: impl Into<String>) -> Self {
        Self::Refused(vec![message.into()])
    }

    /// Builds the failure of a project file or a netlist with errors.
    pub fn diagnostics(diagnostics: Vec<Diagnostic>) -> Self {
        nf_device::Failure::Diagnostics(diagnostics).into()
    }

    pub fn exit_code(&self) -> u8 {
        let is_finding = match self {
            Self::Reported(code) => return *code,
            Self::Refused(_) => true,
            Self::Library(failure) => is_finding(failure),
            _ => false,
        };
        if is_finding { 1 } else { 2 }
    }

    /// Returns the messages, one per line.
    pub fn messages(&self) -> Vec<String> {
        vec![match self {
            Self::Refused(messages) => return messages.clone(),
            Self::Reported(_) => return Vec::new(),
            Self::Library(failure) => return messages(failure),
            Self::Usage(headline) => format!("[usage error]: {headline}"),
            Self::Port(error) => error.to_string(),
            Self::Target(headline) => format!("[output error]: {headline}"),
            Self::Write(path, error) => {
                format!("[io error]: Cannot write {}: {error}", path.display())
            }
            Self::Output(error) => format!("[io error]: Cannot write output: {error}"),
        }]
    }
}

/// Reports whether a failure is one that the device or an input reports, as
/// opposed to a missing answer or an option that cannot be used.
fn is_finding(failure: &nf_device::Failure) -> bool {
    use nf_device::Failure;
    match failure {
        Failure::Device(error) | Failure::Replace(ReplaceError { cause: error, .. }) => {
            !is_silent(error) && !matches!(error, Error::Path(_))
        }
        Failure::BootLoader(error) => !matches!(error, nf_dfu::Error::Usb(_)),
        Failure::Port(_)
        | Failure::Directory(_)
        | Failure::ExistingFile(_)
        | Failure::MissingDirectory(_)
        | Failure::Write(..) => false,
        _ => true,
    }
}

/// Returns the messages of a failure, with the options that help where the
/// library names none.
pub fn messages(failure: &nf_device::Failure) -> Vec<String> {
    use nf_device::Failure;
    match failure {
        Failure::Incompatible(Incompatible::UnknownModules(cause)) => vec![format!(
            "[compatibility error]: {cause}, \
             needs nfdevice update --int or build of running firmware"
        )],
        Failure::Incompatible(Incompatible::ChangedModules(names)) => {
            let message = |name| {
                format!(
                    "[compatibility error]: Changed description of module {name} on device, \
                     comparison needs --catalog"
                )
            };
            names.iter().map(message).collect()
        }
        Failure::UnknownConfiguration { found, reference } => {
            let reason = match reference {
                Reference::Device => "files of device, comparison needs --build",
                Reference::Deployed => "build of --build",
            };
            vec![format!(
                "[compatibility error]: Device runs configuration {found}, other than {reason}"
            )]
        }
        Failure::Update(reason) => update_messages(failure, reason),
        failure => failure.messages(),
    }
}

/// Returns the messages of a refused update, with the option that helps.
fn update_messages(failure: &nf_device::Failure, reason: &Refused) -> Vec<String> {
    let option = match reason {
        Refused::Board { .. } | Refused::MissingBoard | Refused::MissingBoardInDeployment => {
            ", --other-board accepts it"
        }
        Refused::Chip { .. } => ", --other-chip accepts it",
        Refused::Port(_) => ", --other-port accepts it",
        Refused::KeptInternal(_) => ", --int replaces it",
        Refused::MissingDisk { target } => {
            &format!(", first installation or interrupted --int needs --int --target {target}")
        }
        Refused::MissingTarget => ", needs --target",
        Refused::OtherTarget { found, given } => {
            return vec![format!(
                "[compatibility error]: Target {found} in /int of device, \
                 other than --target {given}"
            )];
        }
        _ => "",
    };
    let mut messages = failure.messages();
    // The last message has the headline, after its details.
    if let Some(message) = messages.last_mut() {
        message.push_str(option);
    }
    messages
}

impl From<nf_device::Failure> for Failure {
    fn from(failure: nf_device::Failure) -> Self {
        Self::Library(failure)
    }
}

impl From<ConnectError> for Failure {
    fn from(error: ConnectError) -> Self {
        Self::Port(error)
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Library(error.into())
    }
}

impl From<ReplaceError> for Failure {
    fn from(error: ReplaceError) -> Self {
        Self::Library(error.into())
    }
}

impl From<PathError> for Failure {
    fn from(error: PathError) -> Self {
        Self::Library(error.into())
    }
}
