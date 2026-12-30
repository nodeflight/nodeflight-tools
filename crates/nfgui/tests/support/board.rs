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

//! Simulated board with a boot loader behind the thread with the port. A test can hold the
//! thread at a step of an update.

// Every user of the module takes a part of it.
#![allow(dead_code)]

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use nf_device::connect::{ConnectError, Connector, PortInfo};
use nf_dfu::simulator::Command;
use nfcp::simulator::{SimulatedClock, SimulatedTransport};
use nfcp::{Clock, Transport};

use super::common::board::Board;

/// Real time of a wait of the simulation. Without any, the thread would send states faster than
/// a window takes them.
const PACE: Duration = Duration::from_micros(50);

/// Step at which the thread waits for the test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The boot loader was requested, and is not found yet.
    Request,
    /// A part of the flash is erased.
    Write,
}

/// Computer with a simulated board. Clones refer to the same one.
#[derive(Clone)]
pub struct Paced {
    pub board: Board,
    held: Arc<Mutex<Option<Step>>>,
}

impl Paced {
    pub fn new(board: Board) -> Self {
        Self {
            board,
            held: Arc::default(),
        }
    }

    /// Holds the thread at a step from now on.
    pub fn hold(&self, step: Step) {
        *self.held.lock().unwrap() = Some(step);
    }

    pub fn release(&self) {
        *self.held.lock().unwrap() = None;
    }

    fn has_reached(&self, step: Step) -> bool {
        match step {
            Step::Request => self.board.boot_loader_requests() > 0,
            Step::Write => {
                let commands = self.board.dfu().commands();
                commands.iter().any(|own| matches!(own, Command::Erase(_)))
            }
        }
    }

    fn wait(&self) {
        thread::sleep(PACE);
        loop {
            let held = *self.held.lock().unwrap();
            if !held.is_some_and(|step| self.has_reached(step)) {
                return;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
}

pub struct PacedWire {
    inner: SimulatedTransport,
    paced: Paced,
}

impl Transport for PacedWire {
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let count = self.inner.read(buffer, timeout)?;
        if count == 0 {
            self.paced.wait();
        }
        Ok(count)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.inner.write(bytes)
    }

    fn reopen(&mut self) -> io::Result<()> {
        self.inner.reopen()
    }
}

pub struct PacedClock {
    inner: SimulatedClock,
    paced: Paced,
}

impl Clock for PacedClock {
    fn now(&self) -> Duration {
        self.inner.now()
    }

    fn sleep(&self, duration: Duration) {
        self.paced.wait();
        self.inner.sleep(duration);
    }
}

impl Connector for Paced {
    type Transport = PacedWire;
    type Clock = PacedClock;
    type Bus = Board;

    fn open(&self, port: &Path) -> Result<PacedWire, ConnectError> {
        Ok(PacedWire {
            inner: Connector::open(&self.board, port)?,
            paced: self.clone(),
        })
    }

    fn ports(&self) -> Result<Vec<PortInfo>, ConnectError> {
        self.board.ports()
    }

    fn clock(&self) -> PacedClock {
        PacedClock {
            inner: self.board.clock(),
            paced: self.clone(),
        }
    }

    fn bus(&self) -> Board {
        self.board.bus()
    }

    fn usb_serial(&self, port: &Path) -> Option<String> {
        self.board.usb_serial(port)
    }

    fn ports_of(&self, serial: &str) -> Vec<PathBuf> {
        self.board.ports_of(serial)
    }

    fn resolve(&self, path: &Path) -> PathBuf {
        self.board.resolve(path)
    }
}
