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

//! Helpers of the tests.

// Each test program uses a part of the helpers.
#![allow(dead_code)]

pub mod examples;

use std::time::Duration;

use nfcp::Client;
use nfcp::file::DevicePath;
use nfcp::frame::{self, Decoder, Received};
use nfcp::param::{Parameter, ParameterName, Setting};
use nfcp::simulator::{Setup, SimulatedClock, SimulatedTransport, Simulator, Volume};
use nfcp::transport::Transport;

pub type TestClient = Client<SimulatedTransport, SimulatedClock>;

pub fn client(simulator: &Simulator) -> TestClient {
    Client::new(simulator.transport(), simulator.clock())
}

pub fn path(text: &str) -> DevicePath {
    DevicePath::new(text).unwrap()
}

pub fn name(text: &str) -> ParameterName {
    ParameterName::new(text).unwrap()
}

/// Returns `size` bytes without a short period.
pub fn content(size: usize) -> Vec<u8> {
    let mut random = fastrand::Rng::with_seed(size as u64);
    (0..size).map(|_| random.u8(..)).collect()
}

/// Returns the parameters of the example of section 7.6.
pub fn parameters() -> Vec<Parameter> {
    let parameter = |text, setting| Parameter {
        name: name(text),
        setting,
    };
    let (min, max) = (0.0, 10.0);
    vec![
        parameter(
            "kp",
            Setting::Float {
                value: 1.5,
                min,
                max,
            },
        ),
        parameter(
            "count",
            Setting::Int {
                value: 3,
                min: 0,
                max: 100,
            },
        ),
        parameter("armed", Setting::Bool { value: false }),
    ]
}

/// Returns a setup with parameters and a volume `ext` with a USB disk.
pub fn setup() -> Setup {
    let mut setup = Setup {
        parameters: parameters(),
        ..Setup::default()
    };
    setup.volumes[1] = Volume::writable("ext").with_usb_disk();
    setup
}

pub fn unhex(text: &str) -> Vec<u8> {
    text.split_whitespace()
        .map(|byte| u8::from_str_radix(byte, 16).unwrap())
        .collect()
}

/// Sends a packet past the client and returns the packets that come back.
pub fn exchange(
    simulator: &Simulator,
    transport: &mut SimulatedTransport,
    packet: &[u8],
) -> Vec<Vec<u8>> {
    // The first boundary ends the unsynchronized start of the decoder.
    simulator.send_raw(&[0x7e]);
    transport.write(&frame::encode(packet)).unwrap();
    let mut decoder = Decoder::new();
    let mut packets = Vec::new();
    let mut buffer = [0; 64];
    loop {
        let count = transport
            .read(&mut buffer, Duration::from_millis(100))
            .unwrap();
        if count == 0 {
            return packets;
        }
        for &byte in &buffer[..count] {
            if let Some(Received::Packet(packet)) = decoder.push(byte) {
                packets.push(packet);
            }
        }
    }
}
