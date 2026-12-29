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

//! Operations on the internal flash.

use std::ops::Range;
use std::time::Duration;

use nfcp::Clock;

use crate::error::{Error, Refusal, Status};
use crate::layout::Layout;
use crate::request::{In, Out};
use crate::transport::{Device, UsbError};

/// Name of the memory with the program, at the start of its description.
const INTERNAL_FLASH: &str = "@Internal Flash";

/// Limits of a transfer to the internal flash (section 5.1).
const TRANSFER_SIZES: std::ops::RangeInclusive<u16> = 8..=2048;

/// Limit of the blocks of a read. `wBlockNum` has 16 bits and starts at 2.
const MAX_BLOCKS: usize = 0xfffe;

/// Limit of one operation. The data sheets give less for the largest sector at
/// the slowest programming width.
const OPERATION_TIME: Duration = Duration::from_secs(60);

/// Attempts to bring the boot loader into its idle state.
const RESETS: usize = 8;

/// `bState` of DFU 1.1, section 6.1.2.
mod state {
    pub const IDLE: u8 = 2;
    pub const DNLOAD_SYNC: u8 = 3;
    pub const DNBUSY: u8 = 4;
    pub const DNLOAD_IDLE: u8 = 5;
    pub const MANIFEST_SYNC: u8 = 6;
    pub const MANIFEST: u8 = 7;
    pub const UPLOAD_IDLE: u8 = 9;
    pub const ERROR: u8 = 10;
}

/// Answer to `DFU_GETSTATUS`.
struct Answer {
    status: u8,
    /// Time to wait before the next request.
    poll: Duration,
    state: u8,
}

/// Boot loader of one chip.
#[derive(Debug)]
pub struct Client<D, C> {
    device: D,
    clock: C,
    layout: Layout,
}

impl<D: Device, C: Clock> Client<D, C> {
    /// Selects the internal flash of an open device. Changes nothing on the
    /// chip, and drops a command that an interrupted program left behind.
    pub fn new(mut device: D, clock: C) -> Result<Self, Error> {
        let memories = device.memories().iter();
        let flash = memories
            .filter(|memory| memory.description.starts_with(INTERNAL_FLASH))
            .map(|memory| (memory.alternate, memory.description.clone()))
            .next();
        let (alternate, description) = flash.ok_or(Error::MissingFlash)?;
        let Ok(layout) = Layout::from_description(&description) else {
            return Err(Error::Description(description));
        };
        let size = device.transfer_size();
        // Blocks at a multiple of the size stay within one sector, and their
        // numbers in a read of the whole flash fit the request.
        let fits = |sector: u32| sector.is_multiple_of(size.into());
        if !TRANSFER_SIZES.contains(&size)
            || !layout.sectors().all(|sector| fits(sector.size()))
            || layout.size() / usize::from(size) > MAX_BLOCKS
        {
            return Err(Error::TransferSize(size));
        }
        device.select(alternate)?;
        let mut client = Self {
            device,
            clock,
            layout,
        };
        client.make_idle()?;
        Ok(client)
    }

    /// Returns the sectors that the boot loader reports.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Reads a part of the flash, given by its place from the start.
    ///
    /// # Panics
    ///
    /// Panics if the part is not in the flash.
    pub fn read(&mut self, part: Range<usize>) -> Result<Vec<u8>, Error> {
        self.read_with(part, |_| {})
    }

    /// Reads a part of the flash as [`read`](Self::read) does. `progress` takes
    /// the length of each block after its transfer.
    ///
    /// # Panics
    ///
    /// Panics if the part is not in the flash.
    pub fn read_with(
        &mut self,
        part: Range<usize>,
        mut progress: impl FnMut(usize),
    ) -> Result<Vec<u8>, Error> {
        assert!(part.end <= self.layout.size(), "part is in the flash");
        let size = usize::from(self.device.transfer_size());
        let mut content = Vec::with_capacity(part.len());
        // A shorter block counts its address in steps of its own length, so the
        // rest gets an address pointer of its own.
        let whole = part.len() / size * size;
        for (start, length) in [
            (part.start, whole),
            (part.start + whole, part.len() - whole),
        ] {
            if length == 0 {
                continue;
            }
            self.make_idle()?;
            self.set_address(start)?;
            // UPLOAD is valid in dfuIDLE and dfuUPLOAD-IDLE (section 4).
            self.make_idle()?;
            let block = size.min(length);
            for index in 0..length / block {
                let request = In::read(index as u16, block as u16);
                let data = match self.device.receive(&request) {
                    Ok(data) => data,
                    Err(UsbError::Stall) => return Err(self.refusal()?),
                    Err(error) => return Err(error.into()),
                };
                if data.len() != block {
                    return Err(Error::Length);
                }
                content.extend(data);
                // Between blocks, the boot loader waits in dfuUPLOAD-IDLE. AN3156
                // gives no limit for this time.
                progress(block);
            }
            let answer = self.status()?;
            check(&answer, state::UPLOAD_IDLE)?;
        }
        Ok(content)
    }

    /// Reads a few bytes at an address outside of the [`layout`](Self::layout),
    /// such as the ID of the chip.
    ///
    /// The boot loader decides which addresses it reads. It goes on after a
    /// refusal.
    ///
    /// # Panics
    ///
    /// Panics without bytes, and for more than one block.
    pub fn read_at(
        &mut self,
        address: u32,
        length: u16,
    ) -> Result<Result<Vec<u8>, Refusal>, Error> {
        assert!(
            (1..=self.device.transfer_size()).contains(&length),
            "bytes fit one block"
        );
        let result = match self.read_block_at(address, length) {
            Ok(data) => Ok(data),
            Err(Error::Usb(UsbError::Stall)) => Err(Refusal::Stall),
            Err(Error::Status(status)) => Err(Refusal::Status(status)),
            Err(Error::ReadProtected) => Err(Refusal::Status(Status::VENDOR)),
            Err(error) => return Err(error),
        };
        // Fails for a boot loader that refuses every request, which is no answer
        // to the read.
        self.make_idle()?;
        Ok(result)
    }

    fn read_block_at(&mut self, address: u32, length: u16) -> Result<Vec<u8>, Error> {
        self.make_idle()?;
        self.execute(&Out::set_address(address))?;
        self.make_idle()?;
        let data = match self.device.receive(&In::read(0, length)) {
            Ok(data) => data,
            Err(UsbError::Stall) => return Err(self.refusal()?),
            Err(error) => return Err(error.into()),
        };
        if data.len() != usize::from(length) {
            return Err(Error::Length);
        }
        let answer = self.status()?;
        check(&answer, state::UPLOAD_IDLE)?;
        Ok(data)
    }

    /// Erases the sector with an index of the [`layout`](Self::layout).
    ///
    /// A write-protected sector reports no error (section 5.3): only a read
    /// shows whether it is erased.
    ///
    /// # Panics
    ///
    /// Panics if the layout has no such sector.
    pub fn erase(&mut self, sector: usize) -> Result<(), Error> {
        let sector = self.layout.sectors().nth(sector);
        let sector = sector.expect("sector is in the layout");
        self.make_idle()?;
        self.execute(&Out::erase_sector(sector.start()))
    }

    /// Writes data to erased flash, at a place from its start.
    ///
    /// Leaves out blocks of 0xff, the content of erased flash. A
    /// write-protected sector reports no error (section 5.1).
    ///
    /// # Panics
    ///
    /// Panics if the data is not in the flash.
    pub fn write(&mut self, offset: usize, data: &[u8]) -> Result<(), Error> {
        self.write_with(offset, data, |_| {})
    }

    /// Writes data as [`write`](Self::write) does. `progress` takes the length
    /// of each block after its end, without those that are left out. The sum is
    /// the [`write_size`](Self::write_size).
    ///
    /// # Panics
    ///
    /// Panics if the data is not in the flash.
    pub fn write_with(
        &mut self,
        offset: usize,
        data: &[u8],
        mut progress: impl FnMut(usize),
    ) -> Result<(), Error> {
        assert!(
            offset + data.len() <= self.layout.size(),
            "data is in the flash"
        );
        let size = self.device.transfer_size().into();
        self.make_idle()?;
        for (start, block) in blocks(size, offset, data) {
            self.set_address(start)?;
            self.execute(&Out::write(block))?;
            // The operation has ended, and the boot loader waits in
            // dfuDNLOAD-IDLE. AN3156 gives no limit for this time.
            progress(block.len());
        }
        Ok(())
    }

    /// Returns the number of bytes that a write of this data sends, without the
    /// blocks that are left out.
    pub fn write_size(&self, offset: usize, data: &[u8]) -> usize {
        let size = self.device.transfer_size().into();
        blocks(size, offset, data)
            .map(|(_, block)| block.len())
            .sum()
    }

    /// Leaves the boot loader and starts the program at the start of the flash.
    /// The device disconnects.
    pub fn leave(mut self) -> Result<(), Error> {
        self.make_idle()?;
        // The boot loader jumps to the last address, also one of a read.
        self.set_address(0)?;
        self.send(&Out::leave())?;
        // The status request starts the program, so its answer can be lost.
        match self.status() {
            Ok(answer) => check(&answer, state::MANIFEST),
            Err(Error::Usb(UsbError::Disconnected)) => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn set_address(&mut self, offset: usize) -> Result<(), Error> {
        self.execute(&Out::set_address(self.layout.address(offset)))
    }

    /// Sends a command and waits for its end. The first status request starts
    /// the command, the next one returns the result (sections 5.1 to 5.3).
    fn execute(&mut self, command: &Out) -> Result<(), Error> {
        self.send(command)?;
        let deadline = self.clock.now() + OPERATION_TIME;
        let mut answer = self.status()?;
        check(&answer, state::DNBUSY)?;
        while answer.state == state::DNBUSY {
            if self.clock.now() + answer.poll > deadline {
                return Err(Error::Unfinished);
            }
            self.clock.sleep(answer.poll);
            answer = self.status()?;
            if answer.status != 0 {
                break;
            }
        }
        check(&answer, state::DNLOAD_IDLE)
    }

    fn send(&mut self, request: &Out) -> Result<(), Error> {
        match self.device.send(request) {
            Ok(()) => Ok(()),
            Err(UsbError::Stall) => Err(self.refusal()?),
            Err(error) => Err(error.into()),
        }
    }

    /// Returns the reason of a refused request.
    fn refusal(&mut self) -> Result<Error, Error> {
        let answer = self.status()?;
        Ok(match failure(answer.status) {
            Some(error) => error,
            None => Error::Usb(UsbError::Stall),
        })
    }

    fn status(&mut self) -> Result<Answer, Error> {
        let data = self.device.receive(&In::STATUS)?;
        let &[status, a, b, c, state, _] = data.as_slice() else {
            return Err(Error::Length);
        };
        Ok(Answer {
            status,
            poll: Duration::from_millis(u32::from_le_bytes([a, b, c, 0]).into()),
            state,
        })
    }

    /// Brings the boot loader into the state dfuIDLE, from any state that a
    /// finished, failed or interrupted operation leaves.
    fn make_idle(&mut self) -> Result<(), Error> {
        let deadline = self.clock.now() + OPERATION_TIME;
        let mut resets = 0;
        loop {
            // Unlike the status request, this one starts no command that waits.
            let state = match self.device.receive(&In::STATE)?.as_slice() {
                &[state] => state,
                _ => return Err(Error::Length),
            };
            match state {
                state::IDLE => return Ok(()),
                _ if resets == RESETS => return Err(Error::State(state)),
                // In `MANIFEST_SYNC`, a request to leave waits for the status request
                // that starts the program.
                state::DNLOAD_SYNC
                | state::DNLOAD_IDLE
                | state::MANIFEST_SYNC
                | state::UPLOAD_IDLE => {
                    resets += 1;
                    match self.device.send(&Out::abort()) {
                        // The error state follows, and drops the command too.
                        Ok(()) | Err(UsbError::Stall) => {}
                        Err(error) => return Err(error.into()),
                    }
                }
                state::ERROR => {
                    resets += 1;
                    self.device.send(&Out::clear_status())?;
                }
                state::DNBUSY => {
                    let poll = self.status()?.poll;
                    if self.clock.now() + poll > deadline {
                        return Err(Error::Unfinished);
                    }
                    // Never zero, so that the deadline ends the loop.
                    self.clock.sleep(poll.max(Duration::from_millis(1)));
                }
                state => return Err(Error::State(state)),
            }
        }
    }
}

/// Splits data for a write into blocks with their places in the flash. Leaves
/// out blocks of 0xff.
fn blocks(size: usize, offset: usize, data: &[u8]) -> impl Iterator<Item = (usize, &[u8])> {
    let mut done = 0;
    let all = std::iter::from_fn(move || {
        let rest = &data[done..];
        let start = offset + done;
        // Ends at a multiple of the size, also after an uneven start.
        let length = (size - start % size).min(rest.len());
        done += length;
        (length > 0).then(|| (start, &rest[..length]))
    });
    all.filter(|(_, block)| block.iter().any(|&byte| byte != 0xff))
}

fn check(answer: &Answer, state: u8) -> Result<(), Error> {
    match failure(answer.status) {
        Some(error) => Err(error),
        None if answer.state == state => Ok(()),
        None => Err(Error::State(answer.state)),
    }
}

fn failure(status: u8) -> Option<Error> {
    match Status(status) {
        Status(0) => None,
        Status::VENDOR => Some(Error::ReadProtected),
        status => Some(Error::Status(status)),
    }
}
