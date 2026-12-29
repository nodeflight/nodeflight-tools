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

//! Comparison of the device at a port with the one that the caller means.

use nfcp::state::ChipId;

use super::event::Event;
use super::refused::{OtherChip, Refused};
use super::tell;
use crate::observer::{Observer, Reason};

/// Device that a caller means, by its chip ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpectedChip<'a> {
    /// Any device at the port.
    Any,
    /// The device with this chip ID.
    Id(&'a ChipId),
    /// A device without a chip ID. Nothing tells several of them apart. Needs
    /// `any_port`: the serial number of a USB port is made of the chip ID.
    WithoutId,
}

impl ExpectedChip<'_> {
    pub(super) fn check<O: Observer<Event>>(
        self,
        found: Option<&ChipId>,
        observer: &mut O,
    ) -> Result<(), Reason<O::Stop>> {
        let other = match (self, found) {
            (Self::Any, _) => return Ok(()),
            (Self::WithoutId, None) => return tell(observer, Event::ExpectedChipNotCompared),
            (Self::Id(expected), Some(found)) if found == expected => return Ok(()),
            (Self::Id(expected), Some(found)) => OtherChip::OtherId {
                found: found.clone(),
                expected: expected.clone(),
            },
            (Self::Id(expected), None) => OtherChip::MissingId {
                expected: expected.clone(),
            },
            (Self::WithoutId, Some(found)) => OtherChip::UnexpectedId {
                found: found.clone(),
            },
        };
        Err(Refused::OtherChip(other).into())
    }
}
