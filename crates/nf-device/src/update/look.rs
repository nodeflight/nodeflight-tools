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

//! Look at the board in the boot loader before an update.

use nf_core::digest::Digest;
use nf_dfu::{Bus, Layout, Port as UsbPort};

use super::event::Event;
use super::flash;
use super::internal::Internal;
use super::left::Left;
use super::loader::{self, LoaderChip};
use super::meter::Meter;
use super::refused::{OtherBoard, Refused};
use super::tell;
use crate::connect::Connector;
use crate::observer::{Observer, Reason, Step};

/// Board that was in the boot loader at the time of a [`look`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Looked {
    port: Option<UsbPort>,
    target: String,
    board: String,
    build_id: Option<String>,
    has_program: bool,
    chip: LoaderChip,
    flash: Digest,
}

impl Looked {
    /// Returns the USB port; `None` when the system does not tell it.
    pub fn usb_port(&self) -> Option<&UsbPort> {
        self.port.as_ref()
    }

    /// Returns the target from the disk in the flash.
    pub fn target(&self) -> &str {
        &self.target
    }

    /// Returns the name of the board from the disk in the flash.
    pub fn board(&self) -> &str {
        &self.board
    }

    /// Returns the build ID of the program; `None` for another firmware.
    pub fn build_id(&self) -> Option<&str> {
        self.build_id.as_deref()
    }

    /// Reports whether the program is whole, by its start.
    pub fn has_program(&self) -> bool {
        self.has_program
    }

    /// Returns what the boot loader told about the chip ID.
    pub fn chip(&self) -> &LoaderChip {
        &self.chip
    }

    /// Checks that the flash is the one of the look.
    pub(super) fn check_flash(&self, found: &[u8]) -> Result<(), Refused> {
        if Digest::of(found) == self.flash {
            return Ok(());
        }
        Err(Refused::OtherBoard(OtherBoard::ChangedFlash))
    }
}

/// Reads the flash of the only board in the boot loader. Changes nothing on the
/// board, and leaves the boot loader running.
///
/// Sends `BootLoaderFound`, `BootLoaderReset` and `Reading` as an update does, with
/// the progress of the read.
pub fn look<C: Connector, O: Observer<Event>>(
    connector: &C,
    observer: &mut O,
) -> Result<Looked, Reason<O::Stop>> {
    let result = read(connector, observer);
    if let Err(Reason::Failed(failure)) = &result {
        observer.failed(failure);
    }
    result
}

fn read<C: Connector, O: Observer<Event>>(
    connector: &C,
    observer: &mut O,
) -> Result<Looked, Reason<O::Stop>> {
    let bus = connector.bus();
    let found = loader::single(bus.devices()?)?.ok_or(Refused::MissingBootLoader)?;
    let port = bus.port(&found);
    tell(observer, Event::BootLoaderFound)?;
    let mut client = loader::open(connector, &found, None, &mut Left::Absent, observer)?;
    let layout = client.layout().clone();
    let bytes = layout.size();
    tell(observer, Event::Reading { bytes })?;
    let mut report = |progress| observer.progress(progress);
    let mut reading = Meter::new(Step::Read, bytes, &mut report);
    let current = client.read_with(0..bytes, |length| reading.advance(length))?;
    let board = find_disk(&current, &layout).and_then(|disk| disk.board());
    let board = board.ok_or(Refused::MissingTarget)?;
    Ok(Looked {
        port,
        chip: LoaderChip::read::<C>(&mut client, &board.target)?,
        target: board.target,
        board: board.name,
        build_id: flash::build_id(&current),
        has_program: flash::has_start(&current),
        flash: Digest::of(&current),
    })
}

/// Returns the first disk that can be read in a flash.
pub fn find_disk(flash: &[u8], layout: &Layout) -> Option<Internal> {
    layout.sectors().find_map(|sector| {
        let region = &flash[sector.offsets(layout).start..];
        Internal::from_flash(region).ok().flatten()
    })
}
