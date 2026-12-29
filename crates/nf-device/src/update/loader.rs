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

//! Way into the boot loader: the device that was found, and the ID of its chip.

use std::time::Duration;

use nf_dfu::{Bus, Client as BootLoader, Error as LoaderError, Port as UsbPort, Refusal, UsbError};
use nfcp::Clock;
use nfcp::state::ChipId;

use super::event::Event;
use super::left::{Left, Program};
use super::refused::{OtherBoard, Refused};
use super::tell;
use crate::connect::Connector;
use crate::failure::Failure;
use crate::observer::{Observer, Reason};

/// Time for a device that is there to become usable: the rules of the system
/// for its access apply shortly after it appears.
const OPEN_TIME: Duration = Duration::from_secs(3);

/// Time for the boot loader to come back and to become usable after a USB reset.
const RESET_TIME: Duration = Duration::from_secs(10);

pub const POLL_TIME: Duration = Duration::from_millis(100);

/// Length of the unique device ID.
const ID_LENGTH: u16 = 12;

/// Client of the devices of a connector.
pub type LoaderOf<C> = BootLoader<<<C as Connector>::Bus as Bus>::Device, <C as Connector>::Clock>;

/// Device of a connector that was found in the boot loader.
pub type FoundOf<C> = <<C as Connector>::Bus as Bus>::Found;

/// Answer of a boot loader to the question for the ID of its chip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoaderChip {
    /// The same ID as over NFCP.
    Id(ChipId),
    /// The boot loader refused the read, which works on other boards with the
    /// target.
    Unreadable(Refusal),
    /// The address of the ID is not confirmed for the target. Nothing was read.
    Unknown,
}

impl LoaderChip {
    /// Asks the boot loader of a chip with this target.
    pub fn read<C: Connector>(client: &mut LoaderOf<C>, target: &str) -> Result<Self, LoaderError> {
        let Some(address) = id_address(target) else {
            return Ok(Self::Unknown);
        };
        Ok(match client.read_at(address, ID_LENGTH)? {
            Ok(bytes) => Self::Id(ChipId::new(&bytes).expect("ID has bytes")),
            Err(cause) => Self::Unreadable(cause),
        })
    }

    /// Returns the ID, `None` for a target whose address is not confirmed. A
    /// refused read ends the update: nothing else identifies the board as well.
    pub fn id(self) -> Result<Option<ChipId>, Refused> {
        match self {
            Self::Id(id) => Ok(Some(id)),
            Self::Unreadable(cause) => Err(Refused::ChipUnreadable { cause }),
            Self::Unknown => Ok(None),
        }
    }
}

/// Returns the address of the unique device ID for the chips of a target.
///
/// An address goes in here only after the boot loader of a board with the target
/// returned the ID that the firmware reports over NFCP. The address is outside of
/// the memories that the boot loader names, so a ROM can refuse it or answer
/// with other bytes, which would lock out a good board.
fn id_address(target: &str) -> Option<u32> {
    match target {
        // RM0431 rev 5, section 35.1. Read on a NUCLEO-F722ZE.
        "stm32f722xe" => Some(0x1ff0_7a10),
        // RM0385 rev 9, section 41.1. Read on a NUCLEO-F746ZG. The manual covers the
        // F745 too, of which no board was read.
        "stm32f746xg" => Some(0x1ff0_f420),
        _ => None,
    }
}

/// Compares the chip in the boot loader with the one that is meant.
pub fn check_id(found: &ChipId, expected: &ChipId) -> Result<(), Refused> {
    if found == expected {
        return Ok(());
    }
    Err(Refused::OtherBoard(OtherBoard::Chip {
        found: found.clone(),
        expected: expected.clone(),
    }))
}

/// Compares the USB port of the boot loader with the one of the board that is
/// meant. A port that the system does not tell is never the same one.
pub fn check_usb_port(found: Option<&UsbPort>, expected: Option<&UsbPort>) -> Result<(), Refused> {
    let (Some(found), Some(expected)) = (found, expected) else {
        return Err(Refused::UnknownUsbPort);
    };
    if found == expected {
        return Ok(());
    }
    Err(Refused::OtherBoard(OtherBoard::UsbPort {
        found: found.clone(),
        expected: expected.clone(),
    }))
}

/// Returns the only device; `None` without one. Nothing tells several apart.
pub fn single<T>(mut devices: Vec<T>) -> Result<Option<T>, Refused> {
    if devices.len() > 1 {
        return Err(Refused::SeveralBootLoaders);
    }
    Ok(devices.pop())
}

/// Opens the boot loader that was found and brings it into its idle state.
///
/// Resets the device once when these first requests stall or time out: after
/// an interrupted write, a boot loader can answer nothing until a USB reset.
/// `requested_from` is the target of the firmware that the boot loader was
/// requested from.
pub fn open<C: Connector, O: Observer<Event>>(
    connector: &C,
    found: &FoundOf<C>,
    requested_from: Option<&str>,
    left: &mut Left,
    observer: &mut O,
) -> Result<LoaderOf<C>, Reason<O::Stop>> {
    let bus = connector.bus();
    let start = |found: &FoundOf<C>| BootLoader::new(bus.open(found)?, connector.clock());
    let error = match retry(connector, OPEN_TIME, is_early, || start(found)) {
        Err(error @ LoaderError::Usb(UsbError::Stall | UsbError::Timeout)) => error,
        result => return Ok(result?),
    };
    let target = requested_from.map(str::to_owned);
    *left = Left::Unanswered {
        // An interrupted update leaves no firmware that runs.
        program: match requested_from {
            Some(_) => Program::Present,
            None => Program::Unread,
        },
        target: target.clone(),
    };
    let Some(port) = bus.port(found).filter(|_| bus.can_reset()) else {
        return Err(error.into());
    };
    tell(observer, Event::BootLoaderReset)?;
    bus.reset(found)?;
    // The interface is missing until the system has configured the device.
    let is_early = |error: &UsbError| is_early(error) || *error == UsbError::MissingInterface;
    let client = retry(connector, RESET_TIME, is_early, || {
        let devices = bus.devices()?;
        let mut devices = devices.iter();
        match devices.find(|device| bus.port(device).as_ref() == Some(&port)) {
            Some(found) => start(found),
            None => Err(UsbError::Disconnected.into()),
        }
    });
    let client = client.map_err(|error| match error {
        LoaderError::Usb(UsbError::Disconnected) => Refused::LostInReset.into(),
        error => Failure::from(error),
    })?;
    *left = Left::BootLoader {
        program: Program::Unread,
        target,
    };
    Ok(client)
}

/// Repeats `start` for a time while the device is not usable yet.
fn retry<C: Connector>(
    connector: &C,
    time: Duration,
    is_early: impl Fn(&UsbError) -> bool,
    start: impl Fn() -> Result<LoaderOf<C>, LoaderError>,
) -> Result<LoaderOf<C>, LoaderError> {
    let clock = connector.clock();
    let deadline = clock.now() + time;
    loop {
        match start() {
            Err(LoaderError::Usb(error)) if is_early(&error) && clock.now() < deadline => {
                clock.sleep(POLL_TIME);
            }
            result => return result,
        }
    }
}

/// Reports whether an error is one of a device that is not usable yet.
fn is_early(error: &UsbError) -> bool {
    matches!(
        error,
        UsbError::Access | UsbError::Busy | UsbError::Disconnected
    )
}

#[cfg(test)]
mod tests {
    use super::id_address;

    #[test]
    fn only_read_boards_have_an_address() {
        assert_eq!(id_address("stm32f722xe"), Some(0x1ff0_7a10));
        assert_eq!(id_address("stm32f746xg"), Some(0x1ff0_f420));
        for target in ["stm32f745xg", "stm32f765xi", "stm32f446xe", "none", ""] {
            assert_eq!(id_address(target), None, "{target}");
        }
    }
}
