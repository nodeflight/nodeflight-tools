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

//! Simulated boot loader for tests, with the flash of a chip in memory.
//!
//! Follows the state machine and the flow charts of AN3156 strictly: a command
//! runs only after a status request, a status request before the end of the
//! poll time is an error, and data can only clear bits of the flash. Decodes
//! the requests by code of its own, also the commands that the client cannot
//! send, and records all of them.
//!
//! A [`Stuck`] boot loader answers no request before a USB reset, as those of
//! the STM32F722 and STM32F746 after an interrupted write.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use nfcp::Clock;

use crate::layout::{Layout, Sector};
use crate::request::{In, Out};
use crate::transport::{Bus, Device, Memory, Port, UsbError};

/// Properties of a simulated chip.
#[derive(Debug, Clone)]
pub struct Setup {
    pub flash: Vec<u8>,
    pub layout: Layout,
    /// String descriptor of the internal flash.
    pub description: String,
    pub transfer_size: u16,
    /// Indices of the sectors that ignore changes.
    pub write_protected: Vec<usize>,
    pub read_protected: bool,
    /// Bytes outside of the layout that the boot loader reads, by their address.
    /// It refuses all other addresses.
    pub outside: Vec<(u32, Vec<u8>)>,
    /// Status requests that report a running erase, one per poll time.
    pub busy_rounds: u32,
}

impl Setup {
    /// Creates an erased chip. The description has the form of the boot loader.
    pub fn new(layout: Layout) -> Self {
        let sizes: Vec<u32> = layout.sectors().map(|sector| sector.size()).collect();
        let runs: Vec<String> = sizes
            .chunk_by(|a, b| a == b)
            .map(|run| format!("{:02}*{:03}Kg", run.len(), run[0] / 1024))
            .collect();
        Self {
            flash: vec![0xff; layout.size()],
            description: format!(
                "@Internal Flash  /0x{:08X}/{}",
                layout.origin(),
                runs.join(",")
            ),
            layout,
            transfer_size: 2048,
            write_protected: Vec::new(),
            read_protected: false,
            outside: Vec::new(),
            busy_rounds: 2,
        }
    }
}

/// Command that the boot loader executed, or a data transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    SetAddress(u32),
    Erase(u32),
    MassErase,
    ReadUnprotect,
    Write { address: u32, length: usize },
    Read { address: u32, length: usize },
    Leave(u32),
    Unknown(Vec<u8>),
}

/// Fault at a control transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// The cable is pulled before the transfer. The chip keeps its power and
    /// finishes a running operation.
    Unplug,
    /// The chip loses its power before the transfer, in the middle of a running
    /// operation.
    PowerLoss,
    /// As `PowerLoss`, between two states of the cells: a running erase has set
    /// some bits of the whole sector, and a running write has cleared some bits
    /// of a word.
    PowerLossInCells,
    /// The next operation that ends reports this status and has no effect.
    Status(u8),
    /// The boot loader gets stuck before the transfer. A running operation ends.
    Stuck(Stuck),
    /// The program that uses the boot loader is killed before the transfer: the
    /// simulator panics.
    Kill,
}

/// Boot loader that answers no request, also none for a string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stuck {
    pub silence: Silence,
    pub reset: Reset,
}

/// End of a request to a stuck boot loader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Silence {
    Stall,
    Timeout,
}

/// Effect of a USB reset on a stuck boot loader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reset {
    /// The boot loader answers again.
    Frees,
    /// The boot loader stays stuck.
    Fails,
    /// The boot loader answers again, at the port with another number.
    Moves(u8),
    /// The device does not come back.
    Disconnects,
}

/// Number of the port where a chip is at first.
const FIRST_PORT: u8 = 1;

/// What the chip runs, and whether the computer reaches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// Runs the boot loader and is connected.
    Attached,
    /// Runs the boot loader without a connection.
    Unplugged,
    /// Left the boot loader for the program at the address.
    Left(u32),
    /// Lost its power.
    Off,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Operation {
    Command(Command),
    Write { address: u32, data: Vec<u8> },
}

/// Place where the end of the power cuts a running operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cut {
    None,
    /// The first half of the bytes is done.
    Half,
    /// The cells of the sector or of a word are between two states.
    InCells,
}

/// States of figure 1 and of the flow charts.
#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Idle,
    DownloadSync(Operation),
    Busy {
        operation: Operation,
        until: Duration,
        rounds: u32,
    },
    DownloadIdle,
    ManifestSync,
    UploadIdle,
    Error(u8),
    Stuck(Stuck),
}

struct Chip {
    setup: Setup,
    clock: Box<dyn Clock + Send>,
    presence: Presence,
    state: State,
    alternate: u8,
    pointer: u32,
    /// Counts the connections. An open device belongs to one.
    connection: u32,
    port: u8,
    resets: usize,
    transfers: usize,
    fault: Option<(usize, Fault)>,
    commands: Vec<Command>,
}

/// Simulated chip in the boot loader. Clones refer to the same chip.
#[derive(Clone)]
pub struct Simulator {
    chip: Arc<Mutex<Chip>>,
}

impl fmt::Debug for Simulator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let chip = self.lock();
        f.debug_struct("Simulator")
            .field("presence", &chip.presence)
            .field("state", &chip.state)
            .finish_non_exhaustive()
    }
}

impl Simulator {
    /// Starts the boot loader of a chip, connected to the computer.
    pub fn new(setup: Setup, clock: impl Clock + Send + 'static) -> Self {
        assert_eq!(
            setup.flash.len(),
            setup.layout.size(),
            "flash fills sectors"
        );
        Self {
            chip: Arc::new(Mutex::new(Chip {
                setup,
                clock: Box::new(clock),
                presence: Presence::Attached,
                state: State::Idle,
                alternate: 0,
                pointer: 0,
                connection: 0,
                port: FIRST_PORT,
                resets: 0,
                transfers: 0,
                fault: None,
                commands: Vec::new(),
            })),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Chip> {
        self.chip
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Starts the boot loader again, as a restart of the chip into it does.
    pub fn start(&self) {
        let mut chip = self.lock();
        chip.presence = Presence::Attached;
        chip.state = State::Idle;
        chip.connection += 1;
    }

    /// Connects the cable again. The boot loader keeps its state.
    pub fn plug(&self) {
        let mut chip = self.lock();
        assert_eq!(chip.presence, Presence::Unplugged, "cable is out");
        chip.presence = Presence::Attached;
    }

    /// Connects the chip to the port with another number.
    pub fn move_to(&self, port: u8) {
        let mut chip = self.lock();
        chip.port = port;
        chip.connection += 1;
    }

    pub fn presence(&self) -> Presence {
        self.lock().presence
    }

    pub fn flash(&self) -> Vec<u8> {
        self.lock().setup.flash.clone()
    }

    /// Changes the setup, the flash included.
    pub fn configure(&self, change: impl FnOnce(&mut Setup)) {
        change(&mut self.lock().setup);
    }

    /// Adds a fault at a transfer, counted from now on.
    pub fn inject(&self, transfer: usize, fault: Fault) {
        let mut chip = self.lock();
        chip.fault = Some((chip.transfers + transfer, fault));
    }

    /// Returns whether an injected fault still waits.
    pub fn has_fault(&self) -> bool {
        self.lock().fault.is_some()
    }

    /// Returns the number of control transfers.
    pub fn transfers(&self) -> usize {
        self.lock().transfers
    }

    /// Returns the number of USB resets.
    pub fn resets(&self) -> usize {
        self.lock().resets
    }

    /// Lets the boot loader get stuck now.
    pub fn stick(&self, stuck: Stuck) {
        self.lock().stick(stuck);
    }

    /// Returns the commands, the oldest first.
    pub fn commands(&self) -> Vec<Command> {
        self.lock().commands.clone()
    }

    /// Opens the chip, past the [`Bus`]. Each string is a transfer.
    pub fn device(&self) -> Result<SimulatedDevice, UsbError> {
        let (connection, transfer_size, description) = {
            let chip = self.lock();
            let Setup {
                transfer_size,
                description,
                ..
            } = &chip.setup;
            (chip.connection, *transfer_size, description.clone())
        };
        let mut device = SimulatedDevice {
            simulator: self.clone(),
            connection,
            memories: Vec::new(),
            transfer_size,
        };
        let strings = [
            &description,
            "@Option Bytes  /0x1FFF0000/01*032 e",
            // The zero characters are those of the STM32F722.
            "@OTP Memory /0x1FF0F000/01*01024 e\0\0\0\0\0\0\0\0\0\0",
        ];
        for (alternate, string) in (0..).zip(strings) {
            drop(device.transfer()?);
            device.memories.push(Memory::new(alternate, string));
        }
        Ok(device)
    }
}

/// Connection of a [`Simulator`] to its bus. A USB reset ends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Connection {
    port: u8,
    number: u32,
}

/// One chip on a bus; a present chip is found.
impl Bus for Simulator {
    type Found = Connection;
    type Device = SimulatedDevice;

    fn devices(&self) -> Result<Vec<Connection>, UsbError> {
        let chip = self.lock();
        let connection = Connection {
            port: chip.port,
            number: chip.connection,
        };
        let is_attached = chip.presence == Presence::Attached;
        Ok(is_attached.then_some(connection).into_iter().collect())
    }

    fn open(&self, found: &Connection) -> Result<SimulatedDevice, UsbError> {
        if !self.devices()?.contains(found) {
            return Err(UsbError::Disconnected);
        }
        self.device()
    }

    fn port(&self, found: &Connection) -> Option<Port> {
        Port::new("001", &[found.port])
    }

    fn can_reset(&self) -> bool {
        true
    }

    fn reset(&self, found: &Connection) -> Result<(), UsbError> {
        if !self.devices()?.contains(found) {
            return Err(UsbError::Disconnected);
        }
        self.lock().reset();
        Ok(())
    }
}

/// Open interface of a [`Simulator`].
#[derive(Debug)]
pub struct SimulatedDevice {
    simulator: Simulator,
    connection: u32,
    memories: Vec<Memory>,
    transfer_size: u16,
}

impl SimulatedDevice {
    /// Counts a transfer and lets a fault happen. Returns the chip while it is
    /// connected.
    fn transfer(&self) -> Result<MutexGuard<'_, Chip>, UsbError> {
        let mut chip = self.simulator.lock();
        if chip.presence != Presence::Attached || chip.connection != self.connection {
            return Err(UsbError::Disconnected);
        }
        let number = chip.transfers;
        chip.transfers += 1;
        if let Some((at, fault)) = chip.fault
            && at <= number
        {
            match fault {
                Fault::Unplug => {
                    chip.fault = None;
                    chip.finish();
                    chip.connection += 1;
                    chip.presence = Presence::Unplugged;
                    return Err(UsbError::Disconnected);
                }
                Fault::PowerLoss => {
                    chip.fault = None;
                    chip.lose_power(Cut::Half);
                    return Err(UsbError::Disconnected);
                }
                Fault::PowerLossInCells => {
                    chip.fault = None;
                    chip.lose_power(Cut::InCells);
                    return Err(UsbError::Disconnected);
                }
                Fault::Stuck(stuck) => {
                    chip.fault = None;
                    chip.stick(stuck);
                }
                Fault::Kill => {
                    chip.fault = None;
                    drop(chip);
                    panic!("program is killed before transfer {number}");
                }
                // Waits for the end of an operation.
                Fault::Status(_) => {}
            }
        }
        if let State::Stuck(stuck) = &chip.state {
            return Err(match stuck.silence {
                Silence::Stall => UsbError::Stall,
                Silence::Timeout => UsbError::Timeout,
            });
        }
        Ok(chip)
    }
}

impl Device for SimulatedDevice {
    fn memories(&self) -> &[Memory] {
        &self.memories
    }

    fn transfer_size(&self) -> u16 {
        self.transfer_size
    }

    fn select(&mut self, alternate: u8) -> Result<(), UsbError> {
        let mut chip = self.transfer()?;
        if !self
            .memories
            .iter()
            .any(|memory| memory.alternate == alternate)
        {
            return Err(UsbError::Stall);
        }
        chip.alternate = alternate;
        Ok(())
    }

    fn send(&mut self, request: &Out) -> Result<(), UsbError> {
        self.send_raw(request.request(), request.value(), request.data())
    }

    fn receive(&mut self, request: &In) -> Result<Vec<u8>, UsbError> {
        let mut chip = self.transfer()?;
        match request.request() {
            2 => chip.upload(request.value(), request.length().into()),
            3 => Ok(chip.status()),
            5 => Ok(vec![chip.state.number()]),
            _ => Err(chip.stall()),
        }
    }
}

impl SimulatedDevice {
    /// Returns the answer to `DFU_GETSTATUS`.
    pub fn status(&mut self) -> Result<Vec<u8>, UsbError> {
        Ok(self.transfer()?.status())
    }

    /// Sends any request, also one that the client cannot make.
    pub fn send_raw(&mut self, request: u8, value: u16, data: &[u8]) -> Result<(), UsbError> {
        let mut chip = self.transfer()?;
        match request {
            1 => chip.download(value, data),
            4 => {
                let State::Error(_) = chip.state else {
                    return Err(chip.stall());
                };
                chip.state = State::Idle;
                Ok(())
            }
            6 => {
                if let State::Error(_) | State::Busy { .. } | State::ManifestSync = chip.state {
                    return Err(chip.stall());
                }
                chip.state = State::Idle;
                Ok(())
            }
            _ => Err(chip.stall()),
        }
    }
}

impl State {
    /// Returns `bState` of DFU 1.1.
    fn number(&self) -> u8 {
        match self {
            Self::Idle => 2,
            Self::DownloadSync(_) => 3,
            Self::Busy { .. } => 4,
            Self::DownloadIdle => 5,
            Self::ManifestSync => 6,
            Self::UploadIdle => 9,
            Self::Error(_) => 10,
            Self::Stuck(_) => unreachable!("a stuck boot loader tells no state"),
        }
    }
}

const TARGET: u8 = 0x01;
const VENDOR: u8 = 0x0b;
const STALLED: u8 = 0x0f;

impl Chip {
    fn stall(&mut self) -> UsbError {
        self.fail(STALLED)
    }

    fn fail(&mut self, status: u8) -> UsbError {
        self.state = State::Error(status);
        UsbError::Stall
    }

    /// Returns the address of a data block (sections 4.1 and 5.1).
    fn block_address(&self, block: u16, size: usize) -> u32 {
        self.pointer + u32::from(block - 2) * size as u32
    }

    fn download(&mut self, block: u16, data: &[u8]) -> Result<(), UsbError> {
        if !matches!(self.state, State::Idle | State::DownloadIdle) {
            return Err(self.stall());
        }
        if data.len() > self.setup.transfer_size.into() {
            return Err(self.stall());
        }
        self.state = match (block, data) {
            (_, []) => State::ManifestSync,
            (0, data) => State::DownloadSync(Operation::Command(decode(data))),
            (1, _) => return Err(self.stall()),
            (block, data) => State::DownloadSync(Operation::Write {
                address: self.block_address(block, data.len()),
                data: data.to_vec(),
            }),
        };
        Ok(())
    }

    fn upload(&mut self, block: u16, length: usize) -> Result<Vec<u8>, UsbError> {
        if !matches!(self.state, State::Idle | State::UploadIdle) || block == 1 {
            return Err(self.stall());
        }
        if block == 0 {
            self.state = State::Idle;
            return Ok(vec![0x00, 0x21, 0x41, 0x92]);
        }
        if self.setup.read_protected {
            return Err(self.fail(VENDOR));
        }
        let address = self.block_address(block, length);
        self.commands.push(Command::Read { address, length });
        if let Some(bytes) = self.outside(address, length) {
            self.state = State::UploadIdle;
            return Ok(bytes);
        }
        let Some(start) = self.offset(address, length) else {
            return Err(self.fail(TARGET));
        };
        self.state = State::UploadIdle;
        Ok(self.setup.flash[start..start + length].to_vec())
    }

    fn outside(&self, address: u32, length: usize) -> Option<Vec<u8>> {
        let mut parts = self.setup.outside.iter();
        parts.find_map(|(start, bytes)| {
            let from = address.checked_sub(*start)? as usize;
            Some(bytes.get(from..from + length)?.to_vec())
        })
    }

    /// Returns the place of a part of the selected flash.
    fn offset(&self, address: u32, length: usize) -> Option<usize> {
        let start = address.checked_sub(self.setup.layout.origin())? as usize;
        let valid = self.alternate == 0 && start + length <= self.setup.flash.len();
        valid.then_some(start)
    }

    fn status(&mut self) -> Vec<u8> {
        let now = self.clock.now();
        let state = std::mem::replace(&mut self.state, State::Idle);
        let mut poll = 0;
        self.state = match state {
            State::DownloadSync(operation) => {
                poll = operation.poll_milliseconds();
                let rounds = match operation {
                    Operation::Command(Command::Erase(_)) => self.setup.busy_rounds,
                    _ => 1,
                };
                self.busy(operation, now, poll, rounds)
            }
            State::Busy { until, .. } if now < until => State::Error(STALLED),
            State::Busy {
                operation, rounds, ..
            } if rounds > 1 => {
                poll = operation.poll_milliseconds();
                self.busy(operation, now, poll, rounds - 1)
            }
            State::Busy { operation, .. } => match self.end(operation) {
                Ok(()) => State::DownloadIdle,
                Err(status) => State::Error(status),
            },
            State::ManifestSync => {
                self.commands.push(Command::Leave(self.pointer));
                self.presence = Presence::Left(self.pointer);
                self.connection += 1;
                return vec![0, 0, 0, 0, 7, 0];
            }
            state => state,
        };
        let status = match self.state {
            State::Error(status) => status,
            _ => 0,
        };
        let [a, b, c, _] = poll.to_le_bytes();
        vec![status, a, b, c, self.state.number(), 0]
    }

    fn busy(&self, operation: Operation, now: Duration, poll: u32, rounds: u32) -> State {
        State::Busy {
            operation,
            until: now + Duration::from_millis(poll.into()),
            rounds,
        }
    }

    fn end(&mut self, operation: Operation) -> Result<(), u8> {
        if let Some((_, Fault::Status(status))) = self
            .fault
            .take_if(|(at, fault)| matches!(fault, Fault::Status(_)) && *at < self.transfers)
        {
            return Err(status);
        }
        self.apply(operation, Cut::None)
    }

    /// Applies an operation, or the part of it before the cut.
    fn apply(&mut self, operation: Operation, cut: Cut) -> Result<(), u8> {
        // Bits without a pattern, other ones at every place and interruption.
        let seed = self.transfers;
        let noise = |place: usize| ((place + seed * 31).wrapping_mul(0x9e37_79b1) >> 13) as u8;
        let command = match operation {
            Operation::Command(command) => command,
            Operation::Write { address, data } => {
                let length = data.len();
                self.commands.push(Command::Write { address, length });
                if self.setup.read_protected {
                    return Err(VENDOR);
                }
                let start = self.offset(address, length).ok_or(TARGET)?;
                // Section 5.1: the last write moves the address of the program.
                self.pointer = address;
                let end = match cut {
                    Cut::None => start + length,
                    Cut::Half => start + length / 2,
                    Cut::InCells => {
                        // The word after the first half is the one that is cut.
                        let word = (start + length / 2) & !3;
                        for place in word..(word + 4).min(start + length) {
                            if !self.is_protected(place) {
                                self.setup.flash[place] &= data[place - start] | noise(place);
                            }
                        }
                        word
                    }
                };
                let layout = &self.setup.layout;
                for sector in layout.sectors() {
                    let part = sector.offsets(layout);
                    let (from, to) = (part.start.max(start), part.end.min(end));
                    if from < to && !self.setup.write_protected.contains(&sector.index()) {
                        let cells = self.setup.flash[from..to].iter_mut();
                        for (cell, byte) in cells.zip(&data[from - start..]) {
                            *cell &= byte;
                        }
                    }
                }
                return Ok(());
            }
        };
        self.commands.push(command.clone());
        match command {
            Command::SetAddress(address) => self.pointer = address,
            _ if self.setup.read_protected => return Err(VENDOR),
            Command::Erase(address) => {
                let start = self.offset(address, 1).ok_or(TARGET)?;
                let sector = self.sector(start);
                if !self.is_protected(start) {
                    let part = sector.offsets(&self.setup.layout);
                    match cut {
                        Cut::None => self.setup.flash[part].fill(0xff),
                        Cut::Half => {
                            let half = part.len() / 2;
                            self.setup.flash[part][..half].fill(0xff);
                        }
                        Cut::InCells => {
                            for place in part {
                                self.setup.flash[place] |= noise(place);
                            }
                        }
                    }
                }
            }
            Command::MassErase => self.setup.flash.fill(0xff),
            _ => return Err(STALLED),
        }
        Ok(())
    }

    fn sector(&self, offset: usize) -> Sector {
        let layout = &self.setup.layout;
        let mut sectors = layout.sectors();
        let sector = sectors.find(|sector| sector.offsets(layout).contains(&offset));
        sector.expect("offset is in the flash")
    }

    fn is_protected(&self, offset: usize) -> bool {
        let sector = self.sector(offset).index();
        self.setup.write_protected.contains(&sector)
    }

    /// Ends a running operation without a status request.
    fn finish(&mut self) {
        let state = std::mem::replace(&mut self.state, State::Idle);
        self.state = match state {
            State::Busy { operation, .. } => match self.apply(operation, Cut::None) {
                Ok(()) => State::DownloadIdle,
                Err(status) => State::Error(status),
            },
            state => state,
        };
    }

    fn stick(&mut self, stuck: Stuck) {
        self.finish();
        self.state = State::Stuck(stuck);
    }

    /// Carries out a USB reset, which ends the connection.
    fn reset(&mut self) {
        self.finish();
        self.resets += 1;
        self.connection += 1;
        if let State::Stuck(stuck) = &self.state {
            match stuck.reset {
                Reset::Frees => {}
                Reset::Fails => return,
                Reset::Moves(port) => self.port = port,
                Reset::Disconnects => self.presence = Presence::Unplugged,
            }
        }
        self.state = State::Idle;
    }

    fn lose_power(&mut self, cut: Cut) {
        if let State::Busy { operation, .. } = std::mem::replace(&mut self.state, State::Idle) {
            // Nothing receives the result.
            let _ = self.apply(operation, cut);
        }
        self.connection += 1;
        self.presence = Presence::Off;
    }
}

impl Operation {
    fn poll_milliseconds(&self) -> u32 {
        match self {
            Self::Command(Command::Erase(_) | Command::MassErase) => 500,
            Self::Command(_) => 1,
            Self::Write { .. } => 5,
        }
    }
}

/// Decodes the data of block 0 (sections 5.2 to 5.4).
fn decode(data: &[u8]) -> Command {
    match *data {
        [0x21, a, b, c, d] => Command::SetAddress(u32::from_le_bytes([a, b, c, d])),
        [0x41, a, b, c, d] => Command::Erase(u32::from_le_bytes([a, b, c, d])),
        [0x41] => Command::MassErase,
        [0x92] => Command::ReadUnprotect,
        _ => Command::Unknown(data.to_vec()),
    }
}
