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

//! Check of the output records: they are of the expected firmware,
//! configuration and params.

use std::error::Error;
use std::fmt;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use nf_core::digest::Digest;
use nf_core::model::BuildId;
use nf_record::{Header, ReadError, Reader};

/// What a device reports about what it runs, as `docs/identity.md` of
/// `nodeflight-fw` defines it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub build_id: BuildId,
    pub config_digest: Digest,
    /// Digest of the params at the start of the run.
    pub parameter_digest: Digest,
}

/// Value of an identity that differs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mismatch {
    pub value: IdentityValue,
    /// In hexadecimal digits.
    pub expected: String,
    /// `None` for a record without the value.
    pub found: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityValue {
    BuildId,
    ConfigDigest,
    ParameterDigest,
}

/// Reason why the records of a run are refused.
#[derive(Debug)]
pub enum RecordError {
    /// The run wrote no record, which leaves nothing to check.
    Missing,
    Read {
        path: PathBuf,
        error: ReadError,
    },
    Identity {
        path: PathBuf,
        /// At least one.
        mismatches: Vec<Mismatch>,
    },
}

impl Identity {
    /// Returns every value of a record that differs.
    pub fn mismatches(&self, header: &Header) -> Vec<Mismatch> {
        let digest = |digest: &Option<nf_record::Digest>| digest.map(|digest| digest.to_string());
        let values = [
            (
                IdentityValue::BuildId,
                self.build_id.to_string(),
                header.build_id.as_ref().map(ToString::to_string),
            ),
            (
                IdentityValue::ConfigDigest,
                self.config_digest.to_string(),
                digest(&header.config_digest),
            ),
            (
                IdentityValue::ParameterDigest,
                self.parameter_digest.to_string(),
                digest(&header.parameter_digest),
            ),
        ];
        let differs = values
            .into_iter()
            .filter(|(_, expected, found)| found.as_ref() != Some(expected));
        differs
            .map(|(value, expected, found)| Mismatch {
                value,
                expected,
                found,
            })
            .collect()
    }

    /// Checks every record of a run, up to the first one that is refused.
    pub fn check(&self, records: &[impl AsRef<Path>]) -> Result<(), RecordError> {
        if records.is_empty() {
            return Err(RecordError::Missing);
        }
        for path in records {
            let path = path.as_ref();
            let failed = |error| RecordError::Read {
                path: path.to_owned(),
                error,
            };
            let file = File::open(path).map_err(|error| failed(ReadError::Io(error)))?;
            let reader = Reader::new(BufReader::new(file)).map_err(failed)?;
            let mismatches = self.mismatches(reader.header());
            if !mismatches.is_empty() {
                return Err(RecordError::Identity {
                    path: path.to_owned(),
                    mismatches,
                });
            }
        }
        Ok(())
    }
}

impl fmt::Display for IdentityValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::BuildId => "build ID",
            Self::ConfigDigest => "config digest",
            Self::ParameterDigest => "parameter digest",
        })
    }
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let found = self.found.as_deref().unwrap_or("none");
        let Self {
            value, expected, ..
        } = self;
        write!(f, "Expected {value} {expected}, found {found}")
    }
}

impl fmt::Display for RecordError {
    /// Writes one line per value that differs.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("[record error]: Missing output records"),
            Self::Read { path, error } => write!(f, "{error} in {}", path.display()),
            Self::Identity { path, mismatches } => {
                let path = path.display();
                let lines = mismatches
                    .iter()
                    .map(|mismatch| format!("[identity error]: {mismatch} in {path}"));
                f.write_str(&lines.collect::<Vec<_>>().join("\n"))
            }
        }
    }
}

impl Error for RecordError {}
