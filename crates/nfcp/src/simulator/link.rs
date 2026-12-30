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

//! Simulated time, the bytes on the wire, and the faults of the link.

use std::collections::VecDeque;
use std::time::Duration;

use super::device::{Answer, Device, Restart};
use super::faults::{Fault, Faults};
use super::{Port, Request, Setup, wire};

const ABORT: [u8; 2] = [0x7d, 0x7e];

#[derive(Debug)]
struct PeriodicLog {
    interval: Duration,
    next: Duration,
    count: u32,
}

#[derive(Debug)]
pub struct Link {
    now: Duration,
    /// Number of the current port. A USB port gets another one per restart.
    port: u32,
    /// Bytes to the host with their time of arrival, in that order.
    to_host: VecDeque<(Duration, VecDeque<u8>)>,
    /// Received bytes since the last frame boundary.
    received: Vec<u8>,
    periodic_log: Option<PeriodicLog>,
    logs_sent: usize,
    pub faults: Faults,
    pub requests: Vec<Request>,
    pub device: Device,
}

impl Link {
    pub fn new(setup: Setup) -> Self {
        Self {
            now: Duration::ZERO,
            port: 0,
            to_host: VecDeque::new(),
            received: Vec::new(),
            periodic_log: None,
            logs_sent: 0,
            faults: Faults::default(),
            requests: Vec::new(),
            device: Device::new(setup),
        }
    }

    pub fn now(&self) -> Duration {
        self.now
    }

    /// Returns the number of the port, or `None` while it does not exist.
    pub fn port(&self) -> Option<u32> {
        let removed = self.device.setup.port == Port::UsbCdc && self.device.is_off();
        (!removed).then_some(self.port)
    }

    pub fn restarts(&self) -> u32 {
        self.device.restarts
    }

    pub fn logs_sent(&self) -> usize {
        self.logs_sent
    }

    /// Returns the time of the next event of the device.
    fn next_event(&self) -> Option<Duration> {
        let events = [
            self.device.next_timer(),
            self.device.monitors.next_event(),
            self.periodic_log.as_ref().map(|log| log.next),
        ];
        events.into_iter().flatten().min()
    }

    /// Passes time, with the events of the device in their order.
    pub fn advance_to(&mut self, end: Duration) {
        while let Some(next) = self.next_event().filter(|&at| at <= end) {
            self.now = self.now.max(next);
            if self.device.next_timer() == Some(next) {
                if self.device.run_timer() {
                    self.send(Duration::ZERO, &ABORT);
                }
            } else if self.device.monitors.next_event() == Some(next) {
                for packet in self.device.run_monitors(self.now) {
                    self.send_frame(&packet);
                }
            } else if let Some(log) = &mut self.periodic_log {
                let text = format!("tick {}", log.count);
                log.count += 1;
                log.next += log.interval;
                self.log("timer", &text);
            }
        }
        self.now = self.now.max(end);
    }

    /// Reads bytes that arrive within `timeout`, and passes the time to them.
    pub fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> usize {
        let end = self.now.saturating_add(timeout);
        let port = self.port();
        loop {
            let arrival = self.to_host.front().map(|(at, _)| *at);
            if arrival.is_some_and(|at| at <= self.now) {
                break;
            }
            // Timers before the arrival can send earlier bytes.
            let next = arrival.into_iter().chain(self.next_event()).min();
            match next.filter(|&at| at <= end) {
                Some(at) => self.advance_to(at),
                None => {
                    self.advance_to(end);
                    return 0;
                }
            }
            if self.port() != port {
                return 0;
            }
        }
        let Some((_, bytes)) = self.to_host.front_mut() else {
            return 0;
        };
        let count = bytes.len().min(buffer.len());
        for (target, byte) in buffer.iter_mut().zip(bytes.drain(..count)) {
            *target = byte;
        }
        if bytes.is_empty() {
            self.to_host.pop_front();
        }
        count
    }

    /// Receives bytes of the host.
    pub fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if self.device.is_off() {
                self.received.clear();
            } else if byte == 0x7e {
                let frame = std::mem::take(&mut self.received);
                if let Some(packet) = wire::unframe(&frame)
                    && packet.len() <= self.device.setup.max_packet.into()
                {
                    self.receive(&frame, packet);
                }
            } else {
                self.received.push(byte);
            }
        }
    }

    fn receive(&mut self, frame: &[u8], mut packet: Vec<u8>) {
        let &[first, op, ..] = &packet[..] else {
            return;
        };
        let faults = self.faults.take(first >> 2, op);
        if faults.contains(&Fault::LoseRequest) {
            return;
        }
        if faults.contains(&Fault::CorruptRequest) {
            let mut frame = frame.to_vec();
            frame[0] ^= 1;
            assert_eq!(wire::unframe(&frame), None, "CRC misses single wrong bit");
            return;
        }
        if faults.contains(&Fault::AlterRequest)
            && let Some(last) = packet.last_mut()
        {
            *last ^= 1;
        }
        let arrivals = if faults.contains(&Fault::DuplicateRequest) {
            2
        } else {
            1
        };
        for _ in 0..arrivals {
            if faults.contains(&Fault::RestartBefore) {
                return self.restart();
            }
            let Answer {
                executed,
                abort,
                reply,
            } = self.device.answer(&packet, self.now, &faults);
            self.requests.push(Request {
                at: self.now,
                packet: packet.clone(),
                executed,
            });
            if faults
                .iter()
                .any(|fault| matches!(fault, Fault::RestartAfter | Fault::RestartWithinRename))
            {
                return self.restart();
            }
            if abort {
                self.send(self.device.setup.latency, &ABORT);
            }
            if let Some(reply) = reply {
                self.reply(reply, &faults);
            }
            match self.device.take_restart_request() {
                None => {}
                Some(Restart::Firmware) => {
                    self.send(self.device.setup.latency, &ABORT);
                    return self.restart();
                }
                Some(Restart::BootLoader) => {
                    self.send(self.device.setup.latency, &ABORT);
                    return self.start_boot_loader();
                }
            }
        }
    }

    fn reply(&mut self, mut reply: Vec<u8>, faults: &[Fault]) {
        if faults.contains(&Fault::LoseReply) {
            return;
        }
        if faults.contains(&Fault::AlterReply)
            && let Some(last) = reply.last_mut()
        {
            *last ^= 1;
        }
        let mut frame = wire::frame(&reply);
        if faults.contains(&Fault::CorruptReply) {
            frame[0] ^= 1;
        }
        let delay: Duration = faults
            .iter()
            .map(|fault| match fault {
                Fault::DelayReply(delay) => *delay,
                _ => Duration::ZERO,
            })
            .sum();
        let copies = if faults.contains(&Fault::DuplicateReply) {
            2
        } else {
            1
        };
        for _ in 0..copies {
            self.send(self.device.setup.latency + delay, &frame);
        }
    }

    /// Sends a monitor frame.
    fn send_frame(&mut self, packet: &[u8]) {
        let faults = self.faults.take_frame();
        if faults.contains(&Fault::LoseFrame) {
            return;
        }
        let mut frame = wire::frame(packet);
        if faults.contains(&Fault::CorruptFrame) {
            frame[0] ^= 1;
        }
        self.send(self.device.setup.latency, &frame);
    }

    /// Puts bytes on the wire, after the bytes that arrive at the same time.
    fn send(&mut self, latency: Duration, bytes: &[u8]) {
        let arrival = self.now + latency;
        let place = self.to_host.partition_point(|(at, _)| *at <= arrival);
        self.to_host
            .insert(place, (arrival, bytes.iter().copied().collect()));
    }

    pub fn send_raw(&mut self, bytes: &[u8]) {
        self.send(Duration::ZERO, bytes);
    }

    pub fn log(&mut self, task: &str, text: &str) {
        if !self.device.has_session() {
            return;
        }
        let mut packet = vec![0x00, 0x01, 0x00];
        packet.extend(format!("{task}\t{text}").into_bytes());
        packet.truncate(self.device.setup.max_packet.into());
        self.logs_sent += 1;
        // Behind replies that are on their way, as on a serial line.
        self.send(self.device.setup.latency, &wire::frame(&packet));
    }

    pub fn log_every(&mut self, interval: Duration) {
        assert!(!interval.is_zero(), "Interval of log messages is zero");
        self.periodic_log = Some(PeriodicLog {
            interval,
            next: self.now + interval,
            count: 0,
        });
    }

    pub fn restart(&mut self) {
        self.device.restart(self.now);
        self.disconnect();
    }

    /// Leaves the firmware for the boot loader, until the next restart.
    pub fn start_boot_loader(&mut self) {
        self.device.start_boot_loader(self.now);
        self.disconnect();
    }

    fn disconnect(&mut self) {
        self.received.clear();
        if self.device.setup.port == Port::UsbCdc {
            self.port += 1;
            // Bytes that the host did not read before the port disappeared.
            self.to_host.clear();
        }
    }
}
