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

//! Injected faults.

use std::time::Duration;

/// Fault of the link or the device. `LoseFrame` and `CorruptFrame` apply to
/// monitor frames, the others to requests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// The request does not arrive.
    LoseRequest,
    /// The request arrives with a wrong bit.
    CorruptRequest,
    /// The request arrives twice.
    DuplicateRequest,
    /// The last byte of the request differs, with a matching frame CRC.
    AlterRequest,
    /// The device executes the request, and the reply does not arrive.
    LoseReply,
    /// The reply arrives with a wrong bit.
    CorruptReply,
    /// The reply arrives twice.
    DuplicateReply,
    /// The last byte of the reply differs, with a matching frame CRC.
    AlterReply,
    /// The reply arrives later than usual by the duration.
    DelayReply(Duration),
    /// The device answers the status code and does not execute the request.
    Fail(u8),
    /// The device rejects the class of the request.
    RejectClass,
    /// The device rejects the operation of the request.
    RejectOperation,
    /// The device restarts instead of executing the request.
    RestartBefore,
    /// The device restarts between the removal of the target and the rename of
    /// a `FILE RENAME`.
    RestartWithinRename,
    /// The device restarts after executing the request, without a reply.
    RestartAfter,
    /// The stored file differs in a bit after the request, a `FILE CLOSE`.
    DamageFile,
    /// The monitor frame does not arrive.
    LoseFrame,
    /// The monitor frame arrives with a wrong bit.
    CorruptFrame,
}

impl Fault {
    fn applies_to_frames(&self) -> bool {
        matches!(self, Self::LoseFrame | Self::CorruptFrame)
    }
}

/// Requests that a [`Fault`] applies to: a number of arrivals, repeated
/// requests included. A fault of monitor frames counts frames instead, and
/// takes [`any`](Self::any) or the operation of `MONITOR FRAME`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trigger {
    operation: Option<(u8, u8)>,
    skip: u32,
    times: u32,
}

impl Trigger {
    /// The next request.
    pub fn any() -> Self {
        Self {
            operation: None,
            skip: 0,
            times: 1,
        }
    }

    /// The next request of an operation, by the numbers of the specification.
    pub fn on(class: u8, op: u8) -> Self {
        Self {
            operation: Some((class, op)),
            ..Self::any()
        }
    }

    /// Lets the first `skip` requests pass.
    pub fn after(self, skip: u32) -> Self {
        Self { skip, ..self }
    }

    /// Applies the fault to `times` requests in a row.
    pub fn times(self, times: u32) -> Self {
        Self { times, ..self }
    }
}

/// Faults that wait for their requests.
#[derive(Debug, Default)]
pub struct Faults(Vec<(Fault, Trigger)>);

impl Faults {
    pub fn add(&mut self, fault: Fault, trigger: Trigger) {
        self.0.push((fault, trigger));
    }

    /// Returns the faults of a request that arrives now.
    pub fn take(&mut self, class: u8, op: u8) -> Vec<Fault> {
        self.select(class, op, false)
    }

    /// Returns the faults of a monitor frame that the device sends now.
    pub fn take_frame(&mut self) -> Vec<Fault> {
        self.select(3, 5, true)
    }

    fn select(&mut self, class: u8, op: u8, frames: bool) -> Vec<Fault> {
        let mut active = Vec::new();
        for (fault, trigger) in &mut self.0 {
            if fault.applies_to_frames() != frames {
                continue;
            }
            if trigger.operation.is_some_and(|on| on != (class, op)) {
                continue;
            }
            if trigger.skip > 0 {
                trigger.skip -= 1;
            } else if trigger.times > 0 {
                trigger.times -= 1;
                active.push(fault.clone());
            }
        }
        self.0.retain(|(_, trigger)| trigger.times > 0);
        active
    }
}
