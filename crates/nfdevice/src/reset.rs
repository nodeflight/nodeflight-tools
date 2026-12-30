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

//! `nfdevice reset`.

use nf_device::connect::{Connector, Port};
use nf_device::restart;
use nfcp::state::LoadStatus;

use crate::connect;
use crate::console::Console;
use crate::failure::Failure;
use crate::{Status, show};

pub fn run<C: Connector>(port: &Port<'_, C>, console: &mut Console<'_>) -> Result<Status, Failure> {
    connect::session(port, |session| {
        restart::wait_loaded(session)?;
        let restarted = restart::restart(session)?;
        console.line(format!("load: {}", show::load(&restarted.load)))?;
        if restarted.load == LoadStatus::Complete {
            return Ok(Status::Success);
        }
        for logged in &restarted.logs {
            console.line(format!("log: {}", show::log(&logged.message)))?;
        }
        Ok(Status::Findings)
    })
}
