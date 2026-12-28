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
use nfcp::Error;
use nfcp::error::ReplaceError;
use nfcp::file::PathError;

use crate::connect::ConnectError;

/// Reason why a command did not do its work.
#[derive(Debug)]
pub enum Failure {
    /// Headline of an error of the command line.
    Usage(String),
    Port(ConnectError),
    Device(Error),
    BootLoader(nf_dfu::Error),
    Replace(ReplaceError),
    /// The command does not apply to the device or to its input. Whole
    /// messages, one per line.
    Refused(Vec<String>),
    /// A project file or a netlist has errors.
    Diagnostics(Vec<Diagnostic>),
    /// Headline of an error of a local file to write.
    Target(String),
    /// An input file cannot be read, which counts as an error of the input.
    Read(PathBuf, io::Error),
    /// The directory of an option cannot be read.
    Directory(PathBuf),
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

    pub fn exit_code(&self) -> u8 {
        let is_finding = match self {
            Self::Reported(code) => return *code,
            Self::Refused(_) | Self::Diagnostics(_) | Self::Read(..) => true,
            Self::Device(error) | Self::Replace(ReplaceError { cause: error, .. }) => {
                !is_silent(error) && !matches!(error, Error::Path(_))
            }
            Self::BootLoader(error) => !matches!(error, nf_dfu::Error::Usb(_)),
            _ => false,
        };
        if is_finding { 1 } else { 2 }
    }

    /// Returns the messages, one per line.
    pub fn messages(&self) -> Vec<String> {
        let read = |action: &str, path: &PathBuf, error: &io::Error| {
            format!("[io error]: Cannot {action} {}: {error}", path.display())
        };
        vec![match self {
            Self::Refused(messages) => return messages.clone(),
            Self::Reported(_) => return Vec::new(),
            Self::Diagnostics(diagnostics) => {
                return diagnostics.iter().map(ToString::to_string).collect();
            }
            Self::Usage(headline) => format!("[usage error]: {headline}"),
            Self::Port(error) => error.to_string(),
            Self::Device(error) => error.to_string(),
            Self::BootLoader(error) => error.to_string(),
            Self::Replace(error) => error.to_string(),
            Self::Target(headline) => format!("[output error]: {headline}"),
            Self::Read(path, error) => read("read", path, error),
            Self::Directory(path) => format!("[io error]: Cannot read {}", path.display()),
            Self::Write(path, error) => read("write", path, error),
            Self::Output(error) => format!("[io error]: Cannot write output: {error}"),
        }]
    }
}

/// Reports whether the device did not answer, as opposed to an answer that
/// is a failure.
pub fn is_silent(error: &Error) -> bool {
    matches!(
        error,
        Error::Transport(_)
            | Error::NoReply { .. }
            | Error::LinkLost
            | Error::NoSessionInformation
            | Error::RestartTimeout
            | Error::LoadTimeout
    )
}

impl From<ConnectError> for Failure {
    fn from(error: ConnectError) -> Self {
        Self::Port(error)
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Device(error)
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
