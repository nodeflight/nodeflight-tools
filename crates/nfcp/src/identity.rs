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

//! Identity block: the firmware and the configuration that a device runs
//! (section 8.5 of the specification).

use std::fmt;

use crate::error::DecodeError;
use crate::fields::{Fields, hex};

const COMMIT_PRESENT: u8 = 1 << 0;
const COMMIT_MODIFIED: u8 = 1 << 1;
const PARAM_DIGEST_PRESENT: u8 = 1 << 2;

/// SHA-256 digest that the device reports. `Display` writes 64 lowercase
/// hexadecimal digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Digest(pub [u8; 32]);

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        hex(&self.0, f)
    }
}

/// Hash of the linked firmware image, 0 to 20 bytes. `Display` writes lowercase
/// hexadecimal digits.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct BuildId(Vec<u8>);

impl BuildId {
    pub(crate) const MAX: usize = 20;

    /// Creates a build ID; `None` above 20 bytes.
    pub fn new(bytes: &[u8]) -> Option<Self> {
        (bytes.len() <= Self::MAX).then(|| Self(bytes.to_vec()))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Display for BuildId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        hex(&self.0, f)
    }
}

/// Git commit of the firmware source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Commit {
    pub hash: [u8; 20],
    /// The work tree of the build differed from the commit.
    pub modified: bool,
}

/// Writes the hash, with `-dirty` after it for a modified work tree.
impl fmt::Display for Commit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        hex(&self.hash, f)?;
        f.write_str(if self.modified { "-dirty" } else { "" })
    }
}

/// Version of the firmware, which the `begin` line of a configuration stage has to match. The
/// protocol has another one. `Display` writes it as in that line, such as `0.1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FirmwareVersion {
    pub major: u8,
    pub minor: u8,
}

impl fmt::Display for FirmwareVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// End of the load of a configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LoadEnd {
    Complete,
    StoppedAtLine,
    StoppedAtLink,
    StoppedAtSchedule,
}

/// Configuration of a device. Digests exist from the end of the load on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Configuration {
    Loading,
    Loaded {
        end: LoadEnd,
        config_digest: Digest,
        param_digest: Option<Digest>,
    },
}

/// Firmware and configuration of a device.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Identity {
    pub version: FirmwareVersion,
    pub build_id: BuildId,
    /// Absent when the firmware was built without a repository.
    pub commit: Option<Commit>,
    pub configuration: Configuration,
}

impl Identity {
    /// Takes the identity block.
    pub(crate) fn decode(fields: &mut Fields<'_>) -> Result<Self, DecodeError> {
        let load_state = fields.u8()?;
        let flags = fields.u8()?;
        let build_id_len = fields.u8()?;
        let version = FirmwareVersion {
            major: fields.u8()?,
            minor: fields.u8()?,
        };
        let build_id = fields.array::<{ BuildId::MAX }>()?;
        let hash = fields.array()?;
        let config_digest = Digest(fields.array()?);
        let param_digest = Digest(fields.array()?);

        let loaded = |end| Configuration::Loaded {
            end,
            config_digest,
            param_digest: (flags & PARAM_DIGEST_PRESENT != 0).then_some(param_digest),
        };
        Ok(Self {
            version,
            build_id: build_id
                .get(..usize::from(build_id_len))
                .map(|bytes| BuildId(bytes.to_vec()))
                .ok_or(DecodeError::UnknownValue {
                    field: "build ID length",
                    value: build_id_len.into(),
                })?,
            commit: (flags & COMMIT_PRESENT != 0).then_some(Commit {
                hash,
                modified: flags & COMMIT_MODIFIED != 0,
            }),
            configuration: match load_state {
                0 => Configuration::Loading,
                1 => loaded(LoadEnd::Complete),
                2 => loaded(LoadEnd::StoppedAtLine),
                3 => loaded(LoadEnd::StoppedAtLink),
                4 => loaded(LoadEnd::StoppedAtSchedule),
                value => {
                    return Err(DecodeError::UnknownValue {
                        field: "load state",
                        value: value.into(),
                    });
                }
            },
        })
    }
}
