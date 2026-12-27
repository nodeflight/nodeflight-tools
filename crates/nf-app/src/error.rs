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

//! Errors.

use std::fmt;

use nf_core::model::ProjectPath;

pub(crate) const EDIT: &str = "edit error";
pub(crate) const COPY: &str = "copy error";
pub(crate) const CONFLICT: &str = "conflict error";
pub(crate) const ACCESS: &str = "access error";
pub(crate) const HISTORY: &str = "history error";
pub(crate) const SAVE: &str = "save error";
pub(crate) const RECOVERY: &str = "recovery error";
pub(crate) const IO: &str = "io error";
pub(crate) const QUERY: &str = "query error";
pub(crate) const PROJECT: &str = "project error";

/// Reason why nothing happened. `Display` writes `[<code>]: <headline>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    code: &'static str,
    headline: String,
}

impl Error {
    pub(crate) fn new(code: &'static str, headline: String) -> Self {
        Self { code, headline }
    }

    /// Returns the code without brackets, such as `edit error`.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// Returns whether a query names something that the viewer's part of the
    /// project does not have.
    pub fn is_unknown_name(&self) -> bool {
        self.code == QUERY
    }

    pub fn headline(&self) -> &str {
        &self.headline
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}]: {}", self.code, self.headline)
    }
}

impl std::error::Error for Error {}

/// Reason why a batch does not apply. `Display` adds the index of the command to the
/// error: `[edit error]: Unknown block a in b.nfgraph, command 2`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchError {
    /// Index of the command at fault, counted from 0; `None` when the batch
    /// as a whole does not apply, and in a batch of one command.
    pub command: Option<usize>,
    pub error: Error,
}

impl BatchError {
    /// Builds the error of the command `index` in a batch of `count` commands.
    pub(crate) fn at(index: usize, count: usize, error: Error) -> Self {
        Self {
            command: (count > 1).then_some(index),
            error,
        }
    }
}

impl From<Error> for BatchError {
    fn from(error: Error) -> Self {
        Self {
            command: None,
            error,
        }
    }
}

impl fmt::Display for BatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.error.fmt(f)?;
        match self.command {
            Some(index) => write!(f, ", command {index}"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for BatchError {}

/// Files whose content the text of an error can disclose, beside those that
/// the command names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Evidence {
    Files(Vec<ProjectPath>),
    /// Every input of the project.
    Project,
}

/// Error of a command before the check of what its reader may see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub(crate) error: Error,
    pub(crate) evidence: Evidence,
}

impl Refusal {
    /// Builds an error that discloses nothing but the file that the command
    /// names.
    pub(crate) fn new(headline: String) -> Self {
        Self::from_files(headline, Vec::new())
    }

    /// Builds an error that discloses content of `files`.
    pub(crate) fn from_files(headline: String, files: Vec<ProjectPath>) -> Self {
        Self {
            error: Error::new(EDIT, headline),
            evidence: Evidence::Files(files),
        }
    }

    /// Builds an error that can disclose content of every input.
    pub(crate) fn from_project(headline: String) -> Self {
        Self {
            error: Error::new(EDIT, headline),
            evidence: Evidence::Project,
        }
    }
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        Self {
            error,
            evidence: Evidence::Files(Vec::new()),
        }
    }
}
