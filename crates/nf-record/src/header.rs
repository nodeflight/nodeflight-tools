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

//! Header of a record. Every value of these types has a form in a file.

use std::collections::BTreeSet;
use std::fmt;
use std::num::NonZeroU32;
use std::ops::Deref;

use crate::error::ChannelsError;
use crate::sample::Type;
use crate::{DIGEST_BYTES, MAX_BUILD_ID_BYTES, MAX_CHANNELS, MAX_NAME_BYTES};

/// What a record tells about all of its samples.
#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    /// Build ID of the firmware; `None` for a writer without one.
    pub build_id: Option<BuildId>,
    /// Digest of the loaded configuration; `None` without a configuration.
    pub config_digest: Option<Digest>,
    /// Digest of the params at the start of the record; `None` without params.
    pub parameter_digest: Option<Digest>,
    /// Nominal period of the schedule before decimation; `None` if unknown.
    pub period: Option<Period>,
    /// Runs of the schedule per sample.
    pub decimation: NonZeroU32,
    /// `None` for samples of no schedule.
    pub schedule: Option<Name>,
    pub channels: Channels,
}

impl Header {
    /// Returns a header of samples that come from no device.
    pub fn new(channels: Channels) -> Self {
        Self {
            build_id: None,
            config_digest: None,
            parameter_digest: None,
            period: None,
            decimation: NonZeroU32::MIN,
            schedule: None,
            channels,
        }
    }
}

/// Name of a schedule or a channel: 1 to 64 bytes without 0x00.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Name(String);

impl Name {
    /// Returns the name; `None` for a text that is no name.
    pub fn new(text: impl Into<String>) -> Option<Self> {
        let text = text.into();
        let is_valid = (1..=MAX_NAME_BYTES).contains(&text.len()) && !text.contains('\0');
        is_valid.then_some(Self(text))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Name and type of the values of a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    pub name: Name,
    pub value_type: Type,
}

/// Channels of a record: 1 to 255 with different names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channels(Vec<Channel>);

impl Channels {
    /// Checks number and names of the channels.
    pub fn new(channels: Vec<Channel>) -> Result<Self, ChannelsError> {
        if !(1..=MAX_CHANNELS).contains(&channels.len()) {
            return Err(ChannelsError::Count(channels.len()));
        }
        let mut names = BTreeSet::new();
        let mut channel = channels.iter();
        if let Some(second) = channel.find(|channel| !names.insert(&channel.name)) {
            return Err(ChannelsError::Duplicate(second.name.clone()));
        }
        Ok(Self(channels))
    }
}

impl Deref for Channels {
    type Target = [Channel];

    fn deref(&self) -> &[Channel] {
        &self.0
    }
}

/// Build ID of 1 to 20 bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildId(Vec<u8>);

impl BuildId {
    /// Returns the build ID; `None` for another number of bytes.
    pub fn new(bytes: &[u8]) -> Option<Self> {
        let is_valid = (1..=MAX_BUILD_ID_BYTES).contains(&bytes.len());
        is_valid.then(|| Self(bytes.to_vec()))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Display for BuildId {
    /// Writes hexadecimal digits.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(&self.0, f)
    }
}

/// SHA-256 digest, not of 0x00 only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Digest([u8; DIGEST_BYTES]);

impl Digest {
    /// Returns the digest; `None` for bytes of 0x00, which stand for a missing
    /// digest in a file.
    pub fn new(bytes: [u8; DIGEST_BYTES]) -> Option<Self> {
        (bytes != [0; DIGEST_BYTES]).then_some(Self(bytes))
    }

    pub fn as_bytes(&self) -> &[u8; DIGEST_BYTES] {
        &self.0
    }
}

impl fmt::Display for Digest {
    /// Writes hexadecimal digits.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(&self.0, f)
    }
}

fn write_hex(bytes: &[u8], f: &mut fmt::Formatter<'_>) -> fmt::Result {
    bytes.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
}

/// Finite time above 0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Period(f32);

impl Period {
    /// Returns the period; `None` unless the time is finite and above 0.
    pub fn from_seconds(seconds: f32) -> Option<Self> {
        (seconds.is_finite() && seconds > 0.0).then_some(Self(seconds))
    }

    pub fn seconds(self) -> f32 {
        self.0
    }
}
