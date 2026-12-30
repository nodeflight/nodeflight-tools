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

//! Parameters of a device: reading, detection of a change, and writes.

use std::fmt;

use nf_core::digest::Digest as Sha256;
use nfcp::identity::Digest;
use nfcp::param::{List, Parameter, ParameterName, Setting, Summary, Value};
use nfcp::state::ChipId;
use nfcp::{Clock, Error, Session, Transport};

use crate::deploy::Changed;
use crate::failure::Failure;
use crate::partial::Progress;
use crate::{show, values};

/// Parameters of a device at one time, in the order of the load.
#[derive(Debug, Clone, PartialEq)]
pub struct Parameters(Vec<Parameter>);

impl Parameters {
    /// Reads name, value and range of every parameter, with one request each.
    pub fn read<T: Transport, C: Clock>(session: &mut Session<'_, T, C>) -> Result<Self, Error> {
        session.parameters().map(Self)
    }

    /// Returns the parameters in the order of the load.
    pub fn iter(&self) -> impl Iterator<Item = &Parameter> {
        self.0.iter()
    }

    /// Returns a parameter by its name.
    pub fn get(&self, name: &str) -> Option<&Parameter> {
        self.0
            .iter()
            .find(|parameter| parameter.name.as_str() == name)
    }

    /// Takes over a value that the device has reported since. A name that is not there, and
    /// a value of another type, change nothing.
    pub fn update(&mut self, name: &ParameterName, new: Value) {
        update(&mut self.0, name, new);
    }

    /// Computes the digest that a device with these names, types and values reports.
    pub fn digest(&self) -> Digest {
        let mut parameters: Vec<&Parameter> = self.0.iter().collect();
        parameters.sort_by_key(|parameter| parameter.name.as_str());
        let mut data = Vec::new();
        for Parameter { name, setting } in parameters {
            let (kind, bytes) = match setting.value() {
                Value::Float(value) => (1, value.to_be_bytes()),
                Value::Bool(value) => (2, u32::from(value).to_be_bytes()),
                Value::Int(value) => (3, value.to_be_bytes()),
            };
            data.extend_from_slice(name.as_str().as_bytes());
            data.extend_from_slice(&[0, kind]);
            data.extend_from_slice(&bytes);
        }
        Digest(*Sha256::of(data).as_bytes())
    }

    /// Reports whether the device still has these values, with one request. The ranges are
    /// not compared: they belong to the configuration.
    pub fn is_current<T: Transport, C: Clock>(
        &self,
        session: &mut Session<'_, T, C>,
    ) -> Result<bool, Error> {
        Ok(self.is_same(&session.parameter_summary()?))
    }

    /// Reports whether a device that answered `summary` has these values.
    pub(crate) fn is_same(&self, summary: &Summary) -> bool {
        summary.digest == self.digest()
    }
}

/// Answer of a device to the requests for its parameters.
#[derive(Debug)]
pub enum Listing {
    Known(Parameters),
    /// The device does not tell its parameters. The error is its answer.
    Refused(Error),
}

impl Listing {
    /// Reads the parameters as [`Parameters::read`] does. A refusal of the device is a value.
    /// The answer during a load is an error: it says nothing about the time after it.
    pub fn read<T: Transport, C: Clock>(session: &mut Session<'_, T, C>) -> Result<Self, Error> {
        match Parameters::read(session) {
            Ok(parameters) => Ok(Self::Known(parameters)),
            Err(error) if is_refusal(&error) => Ok(Self::Refused(error)),
            Err(error) => Err(error),
        }
    }

    /// Reports whether a device that answered `current` has these values. `None` is a device
    /// that does not tell its parameters.
    pub(crate) fn is_same(&self, current: Option<&Summary>) -> bool {
        match (self, current) {
            (Self::Known(parameters), Some(current)) => parameters.is_same(current),
            (Self::Refused(_), None) => true,
            _ => false,
        }
    }

    /// Checks that the device still gives this answer, with one request.
    pub(crate) fn check<T: Transport, C: Clock>(
        &self,
        session: &mut Session<'_, T, C>,
    ) -> Result<(), Failure> {
        if self.is_same(summary(session)?.as_ref()) {
            Ok(())
        } else {
            Err(Changed::Parameters.into())
        }
    }
}

/// Requests the digest of the parameters and the number of writes; `None` when the device
/// does not tell them.
pub(crate) fn summary<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
) -> Result<Option<Summary>, Error> {
    match session.parameter_summary() {
        Ok(summary) => Ok(Some(summary)),
        Err(error) if is_refusal(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Reports whether the device answers that it does not tell its parameters. `Busy` is the
/// answer during a load, and says nothing about the time after it.
fn is_refusal(error: &Error) -> bool {
    match error {
        Error::Rejected { .. } => true,
        Error::Failure { failure, .. } => *failure != nfcp::Failure::Busy,
        _ => false,
    }
}

/// Parameters that are read one by one, so that a caller can send other requests between
/// them. A value that changes meanwhile can be the one from before, which
/// [`Parameters::is_current`] tells afterwards.
#[derive(Debug)]
pub struct PartialParameters {
    count: u16,
    read: Vec<Parameter>,
}

impl PartialParameters {
    /// Requests the number of parameters.
    pub fn begin<T: Transport, C: Clock>(session: &mut Session<'_, T, C>) -> Result<Self, Error> {
        Ok(Self {
            count: session.parameter_summary()?.count,
            read: Vec::new(),
        })
    }

    /// Requests the next parameter. Returns all of them after the last one.
    pub fn advance<T: Transport, C: Clock>(
        mut self,
        session: &mut Session<'_, T, C>,
    ) -> Result<Progress<Self, Parameters>, Error> {
        let index = u16::try_from(self.read.len()).unwrap_or(u16::MAX);
        if index >= self.count {
            return Ok(Progress::Complete(Parameters(self.read)));
        }
        self.read.push(session.call(&List { index })?);
        Ok(Progress::Partial(self))
    }

    /// Takes over a value as [`Parameters::update`] does.
    pub fn update(&mut self, name: &ParameterName, new: Value) {
        update(&mut self.read, name, new);
    }
}

fn update(parameters: &mut [Parameter], name: &ParameterName, new: Value) {
    let own = parameters.iter_mut().find(|own| own.name == *name);
    match (own.map(|own| &mut own.setting), new) {
        (Some(Setting::Float { value, .. }), Value::Float(new)) => *value = new,
        (Some(Setting::Bool { value }), Value::Bool(new)) => *value = new,
        (Some(Setting::Int { value, .. }), Value::Int(new)) => *value = new,
        _ => {}
    }
}

/// Reason why a value is not written. `Display` writes the message with its error code.
#[derive(Debug)]
pub enum WriteError {
    /// The request failed, or the device did not answer it. The device can have the new
    /// value.
    Device(Error),
    /// The device refuses the value, such as one outside of the range.
    Refused {
        name: ParameterName,
        failure: nfcp::Failure,
    },
}

/// Reason why [`check`] fails, or [`set`] does not change a value. `Display` writes the
/// message with its error code.
#[derive(Debug)]
pub enum SetError {
    /// A request before the write failed. Nothing is written.
    Device(Error),
    Write(WriteError),
    /// Another chip answers. Nothing is written.
    OtherChip {
        expected: Option<ChipId>,
        found: Option<ChipId>,
    },
    /// The device has no such parameter.
    UnknownParameter(ParameterName),
    /// The present value is another one than the caller has seen. Nothing is written.
    OtherValue {
        name: ParameterName,
        seen: Value,
        found: Value,
    },
}

/// Writes a value and returns the one that the device then has.
pub fn write<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    name: &ParameterName,
    value: Value,
) -> Result<Value, WriteError> {
    session
        .set_parameter(name, value)
        .map_err(|error| match error {
            // The code alone does not name the parameter.
            Error::Failure { failure, .. } => WriteError::Refused {
                name: name.clone(),
                failure,
            },
            error => WriteError::Device(error),
        })
}

/// Checks that the device with the chip ID `chip` still has the value that the user has seen.
pub fn check<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    chip: Option<&ChipId>,
    name: &ParameterName,
    seen: Value,
) -> Result<(), SetError> {
    let found = session.chip_id()?;
    if found.as_ref() != chip {
        let expected = chip.cloned();
        return Err(SetError::OtherChip { expected, found });
    }
    let found = match session.parameter(name) {
        Err(error) if error.failure() == Some(nfcp::Failure::NotFound) => {
            return Err(SetError::UnknownParameter(name.clone()));
        }
        found => found?,
    };
    if !values::is_same(found, seen) {
        let name = name.clone();
        return Err(SetError::OtherValue { name, seen, found });
    }
    Ok(())
}

/// Writes a value in place of the one that the user has seen, `seen`, on the device with the
/// chip ID `chip`. Returns the value that the device then has.
///
/// The protocol has no write with a condition: a write of the device itself between the
/// comparison and this one is lost.
pub fn set<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    chip: Option<&ChipId>,
    name: &ParameterName,
    seen: Value,
    new: Value,
) -> Result<Value, SetError> {
    check(session, chip, name, seen)?;
    write(session, name, new).map_err(SetError::Write)
}

impl From<Error> for SetError {
    fn from(error: Error) -> Self {
        Self::Device(error)
    }
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Device(error) => error.fmt(f),
            Self::Refused { name, failure } => {
                write!(f, "[device error]: Cannot set {name}: {failure}")
            }
        }
    }
}

impl std::error::Error for WriteError {}

impl fmt::Display for SetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let id = |chip: &Option<ChipId>| match chip {
            Some(chip) => chip.to_string(),
            None => "none".to_owned(),
        };
        match self {
            Self::Device(error) => error.fmt(f),
            Self::Write(error) => error.fmt(f),
            Self::OtherChip { expected, found } => {
                let (expected, found) = (id(expected), id(found));
                write!(
                    f,
                    "[device error]: Expected chip ID {expected}, found {found}"
                )
            }
            Self::UnknownParameter(name) => {
                write!(f, "[parameter error]: Unknown parameter {name}")
            }
            Self::OtherValue { name, seen, found } => {
                let (seen, found) = (show::value(*seen), show::value(*found));
                write!(
                    f,
                    "[parameter error]: Expected present value {seen} of {name}, found {found}"
                )
            }
        }
    }
}

impl std::error::Error for SetError {}
