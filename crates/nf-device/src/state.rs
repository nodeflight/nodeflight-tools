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

//! What a device runs, and the comparison with a manifest.

use nf_core::digest::Digest;
use nf_core::model::{BuildId, Manifest};
use nfcp::identity::{self, Configuration, Identity, LoadEnd};
use nfcp::state::{Health, Load, LoadStatus, Schedule};
use nfcp::{Clock, Error, Session, Transport};

/// What a device reports of itself at one time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// Target of the firmware, such as `nodeflight-stm32f746xg`.
    pub target: String,
    /// Load of the configuration.
    pub load: LoadStatus,
    /// Stages of the configuration that started.
    pub stages: u16,
    /// Firmware and configuration.
    pub identity: Identity,
    /// Uptime, heap and cause of the last reset.
    pub health: Health,
    /// Schedules of the configuration.
    pub schedules: Vec<Schedule>,
}

impl State {
    /// Reads the state.
    pub fn read<T: Transport, C: Clock>(session: &mut Session<'_, T, C>) -> Result<Self, Error> {
        let target = session.capabilities()?.target;
        let Load { status, stages } = session.load()?;
        Ok(Self {
            target,
            load: status,
            stages,
            identity: session.identity()?,
            health: session.health()?,
            schedules: session.schedules()?,
        })
    }
}

/// Digests of a loaded configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Digests {
    /// Digest of the executed lines.
    pub config: identity::Digest,
    /// Digest of the parameters; `None` when the device reports none.
    pub parameters: Option<identity::Digest>,
}

impl Digests {
    /// Returns the digests that a device reports; `None` during a load.
    pub fn of(identity: &Identity) -> Option<Self> {
        match identity.configuration {
            Configuration::Loading => None,
            Configuration::Loaded {
                config_digest,
                param_digest,
                ..
            } => Some(Self {
                config: config_digest,
                parameters: param_digest,
            }),
        }
    }
}

/// Comparison of a value of the manifest with the one of the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Compared<E, F> {
    /// Both are the same.
    Equal,
    /// The manifest has `expected`, the device `found`.
    Differs { expected: E, found: F },
}

impl<E, F> Compared<E, F> {
    /// Reports whether both are the same.
    pub fn is_equal(&self) -> bool {
        matches!(self, Self::Equal)
    }
}

/// Comparison of a digest; the device has none during a load.
pub type ComparedDigest = Compared<Digest, Option<identity::Digest>>;

/// Comparison of a device with a manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    /// Build ID of the firmware.
    pub firmware: Compared<BuildId, identity::BuildId>,
    /// Digests of the configuration.
    pub configuration: ConfigurationComparison,
}

/// Comparison of the digests of a configuration with a manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigurationComparison {
    /// Digest of the executed lines.
    pub config: ComparedDigest,
    /// Digest of the parameters.
    pub parameters: ComparedDigest,
}

impl Comparison {
    /// Compares what a device reports with a manifest.
    pub fn new(manifest: &Manifest, identity: &Identity) -> Self {
        let expected = &manifest.firmware.build_id;
        let found = &identity.build_id;
        let firmware = if expected.as_str() == found.to_string() {
            Compared::Equal
        } else {
            Compared::Differs {
                expected: expected.clone(),
                found: found.clone(),
            }
        };
        Self {
            firmware,
            configuration: ConfigurationComparison::new(manifest, Digests::of(identity)),
        }
    }

    /// Reports whether nothing differs.
    pub fn is_equal(&self) -> bool {
        self.firmware.is_equal() && self.configuration.is_equal()
    }
}

impl ConfigurationComparison {
    pub(crate) fn new(manifest: &Manifest, found: Option<Digests>) -> Self {
        let compare = |expected: Digest, found: Option<identity::Digest>| {
            if found.is_some_and(|found| found.0 == *expected.as_bytes()) {
                Compared::Equal
            } else {
                Compared::Differs { expected, found }
            }
        };
        let parameters = found.and_then(|found| found.parameters);
        Self {
            config: compare(manifest.config_digest, found.map(|found| found.config)),
            parameters: compare(manifest.param_digest, parameters),
        }
    }

    /// Reports whether both digests are those of the manifest.
    pub fn is_equal(&self) -> bool {
        self.config.is_equal() && self.parameters.is_equal()
    }
}

/// Reports whether a device runs the configuration of a manifest, with its
/// values and from a complete load.
pub fn runs(identity: &Identity, manifest: &Manifest) -> bool {
    let is_complete = matches!(
        identity.configuration,
        Configuration::Loaded {
            end: LoadEnd::Complete,
            ..
        }
    );
    is_complete && ConfigurationComparison::new(manifest, Digests::of(identity)).is_equal()
}
