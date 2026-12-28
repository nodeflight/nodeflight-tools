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

//! Interactive mode of the native firmware: a process whose simulated time the
//! test controls over NFCP, with one monitor on a `bool`.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use nf_sim::Image;
use nfcp::frame::{self, Decoder, Dropped, Received};
use nfcp::packet::{Call, Class, Packet};
use tempfile::TempDir;

/// Longest real time of one wait for the process.
const LIMIT: Duration = Duration::from_secs(30);
/// Time between two attempts of an operation that the process is not ready for.
const POLL: Duration = Duration::from_millis(5);
/// Time between two `SESSION_ID` requests. The device ends a session after 5 s
/// without one.
const REFRESH: Duration = Duration::from_secs(1);

/// Names in the temporary directory.
const IMAGE: &str = "l1conf.img";
const SOCKET: &str = "nfcp";
const LOG: &str = "log";

const MONITOR: u8 = 3;
const SIM: u8 = 6;

/// Each process has one host, so the number needs no random choice.
const SESSION: [u8; 4] = [0, 0, 0, 1];
const SESSION_ID: u8 = 0;
const LOG_MESSAGE: u8 = 1;

const MONITOR_OPEN: u8 = 1;
const MONITOR_SET_CHANNEL: u8 = 2;
const MONITOR_START: u8 = 3;
const MONITOR_FRAME: u8 = 5;

const SIM_GET_STATE: u8 = 0;
const SIM_RUN_UNTIL: u8 = 1;
const SIM_REACHED: u8 = 3;
const SIM_SET_INPUT_BOOL: u8 = 4;

const STATUS_OK: u8 = 0;
const STATUS_BUSY: u8 = 6;

/// Lines that every netlist needs for the control over NFCP. They belong inside
/// a stage.
pub const CONTROL: &str = "\
per console host_stdio
mod - stdout console
per link host_socket
var lock bool false
mod - nfcp link @lock
mod mon monitor 1 65536
";

/// Value of the monitored output after one run of its schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    pub time_us: u64,
    pub value: bool,
}

/// Simulation that stands still between two calls. Dropping it ends the
/// process.
pub struct Simulation {
    // Fields drop in this order: the process ends before its directory goes.
    process: Process,
    directory: TempDir,
    stream: UnixStream,
    decoder: Decoder,
    sequence: u8,
    refreshed: Instant,
    samples: Vec<Sample>,
}

/// Packet of the device that a caller waits for.
enum Event {
    Response { call: Call, payload: Vec<u8> },
    Reached { time_us: u64 },
    Samples,
}

/// Started process, killed and reaped with the value.
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        // Both fail only for a process that has ended.
        let _: io::Result<()> = self.0.kill();
        let _: io::Result<ExitStatus> = self.0.wait();
    }
}

impl Simulation {
    /// Loads a netlist and streams the `bool` `output` on each run of
    /// `schedule`. The simulation stands at time 0.
    pub fn start(program: &Path, netlist: &str, schedule: &str, output: &str) -> Self {
        // The path of a socket has at most 107 bytes.
        let directory = tempfile::Builder::new().prefix("nf-").tempdir();
        let directory = directory.expect("scratch directory");
        let image = Image::new([("boot.nfnet", netlist.as_bytes())]).expect("netlist fits");
        fs::write(directory.path().join(IMAGE), image.as_bytes()).expect("image is written");
        // A file takes any amount of log without a reader.
        let log = File::create(directory.path().join(LOG)).expect("log is created");
        let errors = log.try_clone().expect("log has a second handle");
        let child = Command::new(program.canonicalize().expect("program has a path"))
            .current_dir(directory.path())
            .env_clear()
            .env("NODEFLIGHT_L1CONF", IMAGE)
            .env("NODEFLIGHT_NFCP", SOCKET)
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(errors)
            .spawn();
        let mut process = Process(child.expect("firmware starts"));
        let stream = connect(&mut process, directory.path());

        let mut simulation = Self {
            process,
            directory,
            stream,
            decoder: Decoder::new(),
            sequence: 0,
            refreshed: Instant::now(),
            samples: Vec::new(),
        };
        simulation.open_session();
        simulation.wait_for_load();
        let decimation = 1_u16.to_be_bytes();
        let open = [&[0], &decimation[..], schedule.as_bytes()].concat();
        simulation.request(MONITOR, MONITOR_OPEN, &open);
        let channel = [&[0, 0], output.as_bytes()].concat();
        simulation.request(MONITOR, MONITOR_SET_CHANNEL, &channel);
        simulation.request(MONITOR, MONITOR_START, &[0, 1]);
        simulation
    }

    /// Sets a `sim_in_b` for the runs from the current time on.
    pub fn set_input(&mut self, name: &str, value: bool) {
        let payload = [&u32::from(value).to_be_bytes(), name.as_bytes()].concat();
        self.request(SIM, SIM_SET_INPUT_BOOL, &payload);
    }

    /// Does every run that is due before `time_ms`.
    pub fn run_until_ms(&mut self, time_ms: u64) {
        let target = time_ms * 1000;
        self.request(SIM, SIM_RUN_UNTIL, &target.to_be_bytes());
        let deadline = Instant::now() + LIMIT;
        loop {
            match self.receive(deadline) {
                Event::Reached { time_us } => {
                    assert_eq!(time_us, target, "end of the run");
                    return;
                }
                Event::Samples => {}
                Event::Response { call, .. } => panic!("unexpected response to {call:?}"),
            }
        }
    }

    /// Returns the samples since time 0, once at least `count` have arrived. The
    /// last ones of a run can follow its end by 50 ms.
    pub fn samples(mut self, count: usize) -> Vec<Sample> {
        let deadline = Instant::now() + LIMIT;
        while self.samples.len() < count {
            match self.receive(deadline) {
                Event::Samples => {}
                Event::Reached { time_us } => panic!("unexpected end of a run at {time_us} us"),
                Event::Response { call, .. } => panic!("unexpected response to {call:?}"),
            }
        }
        self.samples
    }

    fn open_session(&mut self) {
        self.stream
            .write_all(&frame::ABORT)
            .expect("socket is writable");
        let information = self.call(Class::MGMT, SESSION_ID, &SESSION);
        assert_eq!(information.first(), Some(&1), "protocol version");
    }

    /// Waits until the configuration is loaded: `SIM` is busy before.
    fn wait_for_load(&mut self) {
        let deadline = Instant::now() + LIMIT;
        loop {
            let state = self.call(class(SIM), SIM_GET_STATE, &[]);
            match state.first() {
                Some(&STATUS_OK) => return,
                Some(&STATUS_BUSY) if Instant::now() < deadline => thread::sleep(POLL),
                _ => panic!("load failed, {state:?}: {}", self.log()),
            }
        }
    }

    /// Sends a request whose response starts with a status, which has to be
    /// `OK`.
    fn request(&mut self, number: u8, op: u8, payload: &[u8]) {
        let response = self.call(class(number), op, payload);
        assert_eq!(
            response.first(),
            Some(&STATUS_OK),
            "status of request {number}/{op}: {}",
            self.log()
        );
    }

    /// Sends a request and returns the payload of its response. The socket loses
    /// no bytes, so no request is sent twice.
    fn call(&mut self, class: Class, op: u8, payload: &[u8]) -> Vec<u8> {
        let sent = self.send(class, op, payload);
        let deadline = Instant::now() + LIMIT;
        loop {
            match self.receive(deadline) {
                Event::Response { call, payload } => {
                    assert_eq!(call, sent, "response to another request");
                    return payload;
                }
                Event::Samples => {}
                Event::Reached { time_us } => panic!("unexpected end of a run at {time_us} us"),
            }
        }
    }

    fn send(&mut self, class: Class, op: u8, payload: &[u8]) -> Call {
        self.sequence = self.sequence.wrapping_add(1);
        let call = Call {
            class,
            op,
            seq: self.sequence,
        };
        let packet = Packet::Request { call, payload }.encode();
        let written = self.stream.write_all(&frame::encode(&packet));
        written.expect("socket is writable");
        call
    }

    /// Waits for the next event, and keeps the session open.
    fn receive(&mut self, deadline: Instant) -> Event {
        loop {
            assert!(
                Instant::now() < deadline,
                "no packet in time: {}",
                self.log()
            );
            if self.refreshed.elapsed() >= REFRESH {
                self.refreshed = Instant::now();
                self.send(Class::MGMT, SESSION_ID, &SESSION);
            }
            // One byte at a time leaves the bytes after a packet in the socket.
            let mut byte = [0];
            match self.stream.read(&mut byte) {
                Ok(0) => panic!("socket closed by the firmware: {}", self.log()),
                Ok(_) => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                    ) =>
                {
                    continue;
                }
                Err(error) => panic!("{error}: {}", self.log()),
            }
            match self.decoder.push(byte[0]) {
                None | Some(Received::Dropped(Dropped::Unsynchronized)) => {}
                Some(Received::Dropped(reason)) => panic!("{reason:?} frame: {}", self.log()),
                Some(Received::Packet(packet)) => {
                    if let Some(event) = self.take(&packet) {
                        return event;
                    }
                }
            }
        }
    }

    /// Returns the event of a packet; `None` for a log message and the response
    /// to a refresh of the session.
    fn take(&mut self, packet: &[u8]) -> Option<Event> {
        match Packet::decode(packet).expect("packet has a header") {
            Packet::Response { call, payload } => {
                let is_refresh = call.class == Class::MGMT && call.op == SESSION_ID;
                (!(is_refresh && payload.is_empty())).then(|| Event::Response {
                    call,
                    payload: payload.to_vec(),
                })
            }
            Packet::Information { class, op, payload } => match (class.number(), op) {
                (0, LOG_MESSAGE) => None,
                (MONITOR, MONITOR_FRAME) => {
                    self.add_samples(payload);
                    Some(Event::Samples)
                }
                (SIM, SIM_REACHED) => {
                    let time = payload.try_into().expect("time has 8 bytes");
                    Some(Event::Reached {
                        time_us: u64::from_be_bytes(time),
                    })
                }
                other => panic!("unexpected information packet {other:?}: {payload:?}"),
            },
            Packet::Request { call, .. } => panic!("unexpected request {call:?}"),
        }
    }

    /// Adds the samples of a frame: monitor, number of the first sample, then
    /// the time since the previous sample and the value of each.
    fn add_samples(&mut self, payload: &[u8]) {
        let (&[monitor], rest) = payload.split_first_chunk().expect("frame has a monitor");
        assert_eq!(monitor, 0);
        let (number, rest) = rest.split_first_chunk().expect("frame has a number");
        let number = u32::from_be_bytes(*number);
        assert_eq!(
            usize::try_from(number),
            Ok(self.samples.len()),
            "lost samples"
        );
        let (samples, rest) = rest.as_chunks::<8>();
        assert!(rest.is_empty(), "frame has a part of a sample");
        for &[t0, t1, t2, t3, value @ ..] in samples {
            let previous = self.samples.last().map_or(0, |sample| sample.time_us);
            let step = u32::from_be_bytes([t0, t1, t2, t3]);
            self.samples.push(Sample {
                time_us: previous + u64::from(step),
                value: match u32::from_be_bytes(value) {
                    0 => false,
                    1 => true,
                    other => panic!("{other} is no bool"),
                },
            });
        }
    }

    fn log(&self) -> String {
        read_log(self.directory.path())
    }
}

fn class(number: u8) -> Class {
    Class::new(number).expect("class is valid")
}

fn read_log(directory: &Path) -> String {
    let log = fs::read(directory.join(LOG)).expect("log is readable");
    String::from_utf8_lossy(&log).into_owned()
}

/// Connects to the socket once the process listens.
fn connect(process: &mut Process, directory: &Path) -> UnixStream {
    let deadline = Instant::now() + LIMIT;
    loop {
        match UnixStream::connect(directory.join(SOCKET)) {
            Ok(stream) => {
                // Short enough for the refresh of the session in between.
                let timeout = stream.set_read_timeout(Some(REFRESH / 10));
                timeout.expect("socket takes a timeout");
                let timeout = stream.set_write_timeout(Some(LIMIT));
                timeout.expect("socket takes a timeout");
                return stream;
            }
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::NotFound | ErrorKind::ConnectionRefused
                ) =>
            {
                let status = process.0.try_wait().expect("process has a state");
                assert!(
                    status.is_none() && Instant::now() < deadline,
                    "no socket, {status:?}: {}",
                    read_log(directory)
                );
                thread::sleep(POLL);
            }
            Err(error) => panic!("no connection: {error}"),
        }
    }
}
