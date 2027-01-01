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

//! Requests of the classes `CAP`, `STATE` and `PARAM`, and lists of them.

use std::time::Duration;

use super::Session;
use crate::cap::{
    self, Argument, GetModule, GetModuleArgument, GetModuleOutput, GetPeripheral,
    GetPeripheralOption, GetResource, Module, Output, Peripheral, Resource, ResourceOption,
};
use crate::clock::Clock;
use crate::error::{Error, Failure};
use crate::identity::Identity;
use crate::operation::Operation;
use crate::param::{self, Parameter, ParameterName, Summary, Value};
use crate::state::{
    ChipId, GetChipId, GetHealth, GetIdentity, GetLoad, GetSchedule, Health, Load, LoadStatus,
    Schedule,
};
use crate::transport::Transport;

/// Time between two requests of the load status.
const LOAD_POLL: Duration = Duration::from_millis(100);

/// Turns a missing object below the reported count into a failure.
fn present<O: Operation<Reply = Option<R>>, R>(_: &O, object: Option<R>) -> Result<R, Error> {
    object.ok_or(Error::Failure {
        operation: O::NAME,
        failure: Failure::NotFound,
    })
}

impl<T: Transport, C: Clock> Session<'_, T, C> {
    /// Requests the firmware and configuration that the device runs.
    pub fn identity(&mut self) -> Result<Identity, Error> {
        self.call(&GetIdentity)
    }

    /// Requests the load of the configuration.
    pub fn load(&mut self) -> Result<Load, Error> {
        self.call(&GetLoad)
    }

    /// Requests the load status of the configuration.
    pub fn load_status(&mut self) -> Result<LoadStatus, Error> {
        Ok(self.load()?.status)
    }

    /// Waits until the load of the configuration has ended, and returns how.
    pub fn wait_loaded(&mut self, timeout: Duration) -> Result<LoadStatus, Error> {
        let deadline = self.client.clock.now().saturating_add(timeout);
        loop {
            match self.load_status()? {
                LoadStatus::Loading if self.client.clock.now() >= deadline => {
                    return Err(Error::LoadTimeout);
                }
                LoadStatus::Loading => self.pause(LOAD_POLL)?,
                ended => return Ok(ended),
            }
        }
    }

    /// Requests uptime and heap use.
    pub fn health(&mut self) -> Result<Health, Error> {
        self.call(&GetHealth)
    }

    /// Requests the timing of every schedule. While the configuration loads,
    /// schedules may be missing or repeated.
    pub fn schedules(&mut self) -> Result<Vec<Schedule>, Error> {
        let mut schedules = Vec::new();
        for index in 0..=u16::MAX {
            match self.call(&GetSchedule { index }) {
                Ok(reply) => schedules.push(reply.schedule),
                Err(error) if error.failure() == Some(Failure::NotFound) => break,
                Err(error) => return Err(error),
            }
        }
        Ok(schedules)
    }

    /// Requests the unique ID of the chip; `None` on the native target.
    pub fn chip_id(&mut self) -> Result<Option<ChipId>, Error> {
        self.call(&GetChipId)
    }

    /// Requests the numbers of objects, the CPU clock and the target.
    pub fn capabilities(&mut self) -> Result<cap::Info, Error> {
        self.call(&cap::GetInfo)
    }

    /// Requests every resource.
    pub fn resources(&mut self) -> Result<Vec<Resource>, Error> {
        let count = self.capabilities()?.resources;
        (0..count)
            .map(|object| self.object(&GetResource { object }))
            .collect()
    }

    /// Requests every peripheral with its resource options.
    pub fn peripherals(&mut self) -> Result<Vec<Peripheral>, Error> {
        let count = self.capabilities()?.peripherals;
        (0..count).map(|object| self.peripheral(object)).collect()
    }

    fn peripheral(&mut self, object: u16) -> Result<Peripheral, Error> {
        let head = self.object(&GetPeripheral { object })?;
        let options: Result<Vec<ResourceOption>, _> = (0..head.options)
            .map(|index| self.object(&GetPeripheralOption { object, index }))
            .collect();
        Ok(Peripheral {
            kind: head.kind,
            slots: head.slots,
            name: head.name,
            options: options?,
        })
    }

    /// Requests every module type with its arguments and outputs.
    pub fn modules(&mut self) -> Result<Vec<Module>, Error> {
        let count = self.capabilities()?.modules;
        (0..count).map(|object| self.module(object)).collect()
    }

    fn module(&mut self, object: u16) -> Result<Module, Error> {
        let head = self.object(&GetModule { object })?;
        let arguments: Result<Vec<Argument>, _> = (0..head.arguments)
            .map(|index| self.object(&GetModuleArgument { object, index }))
            .collect();
        let outputs: Result<Vec<Output>, _> = (0..head.outputs)
            .map(|index| self.object(&GetModuleOutput { object, index }))
            .collect();
        Ok(Module {
            name: head.name,
            arguments: arguments?,
            outputs: outputs?,
        })
    }

    fn object<O: Operation<Reply = Option<R>>, R>(&mut self, request: &O) -> Result<R, Error> {
        let object = self.call(request)?;
        present(request, object)
    }

    /// Requests the number of parameters, the number of writes and the digest.
    pub fn parameter_summary(&mut self) -> Result<Summary, Error> {
        self.call(&param::GetDigest)
    }

    /// Requests every parameter with value and range.
    pub fn parameters(&mut self) -> Result<Vec<Parameter>, Error> {
        let count = self.parameter_summary()?.count;
        (0..count)
            .map(|index| self.call(&param::List { index }))
            .collect()
    }

    /// Requests the value of a parameter.
    pub fn parameter(&mut self, name: &ParameterName) -> Result<Value, Error> {
        self.call(&param::Get { name })
    }

    /// Writes the value of a parameter and returns the value after the write.
    pub fn set_parameter(&mut self, name: &ParameterName, value: Value) -> Result<Value, Error> {
        self.call(&param::Set { name, value })
    }
}
