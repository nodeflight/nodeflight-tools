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

//! Sessions, load states and the classes besides `FILE` of the device.

use std::collections::BTreeMap;
use std::time::Duration;

use sha2::{Digest as _, Sha256};

use super::Setup;
use super::faults::Fault;
use super::files::{Context, Files};
use super::monitor::{self, Monitors};
use crate::cap::{ArgumentMode, ArgumentType, LinkType, PeripheralType};
use crate::identity::{BuildId, FirmwareVersion};
use crate::param::{Parameter, Setting, ValueType};
use crate::state::{LoadStatus, Spans, Timing};

const SESSION_TIMEOUT: Duration = Duration::from_secs(5);

/// Status code of a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status(pub u8);

impl Status {
    pub const INVALID: Self = Self(1);
    pub const NOT_FOUND: Self = Self(2);
    pub const EXISTS: Self = Self(3);
    pub const READ_ONLY: Self = Self(4);
    pub const DENIED: Self = Self(5);
    pub const BUSY: Self = Self(6);
    pub const NOT_OPEN: Self = Self(7);
    pub const RANGE: Self = Self(8);
    pub const TYPE: Self = Self(9);
    pub const CHECKSUM: Self = Self(10);
    pub const FULL: Self = Self(12);
    pub const NO_SESSION: Self = Self(13);
    pub const BLOCKED: Self = Self(14);
}

#[derive(Debug)]
enum Phase {
    /// NFCP does not run until the next restart.
    BootLoader {
        since: Duration,
    },
    Off {
        until: Duration,
    },
    Loading {
        started: Duration,
        until: Duration,
    },
    Loaded {
        started: Duration,
        end: LoadStatus,
    },
}

#[derive(Debug)]
struct Session {
    id: u32,
    expires: Duration,
}

#[derive(Debug)]
struct Exchange {
    request: Vec<u8>,
    reply: Vec<u8>,
}

/// Restart that a request asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restart {
    Firmware,
    BootLoader,
}

/// Reaction to a packet.
pub struct Answer {
    pub executed: bool,
    /// The abort sequence precedes the reply.
    pub abort: bool,
    pub reply: Option<Vec<u8>>,
}

impl Answer {
    fn none() -> Self {
        Self {
            executed: false,
            abort: false,
            reply: None,
        }
    }
}

#[derive(Debug)]
pub struct Device {
    pub setup: Setup,
    pub prohibit_write: bool,
    pub files: Files,
    pub restarts: u32,
    phase: Phase,
    session: Option<Session>,
    last: Option<Exchange>,
    pub parameters: Vec<Parameter>,
    pub monitors: Monitors,
    pub changes: u32,
    restart_requested: Option<Restart>,
}

impl Device {
    pub fn new(mut setup: Setup) -> Self {
        let files = Files::new(std::mem::take(&mut setup.volumes));
        Self {
            prohibit_write: false,
            files,
            restarts: 0,
            phase: Phase::Loaded {
                started: Duration::ZERO,
                end: setup.load.clone(),
            },
            session: None,
            last: None,
            parameters: setup.parameters.clone(),
            monitors: Monitors::new(&setup),
            changes: 0,
            restart_requested: None,
            setup,
        }
    }

    pub fn is_off(&self) -> bool {
        matches!(self.phase, Phase::Off { .. } | Phase::BootLoader { .. })
    }

    pub fn has_session(&self) -> bool {
        self.session.is_some()
    }

    fn is_loading(&self) -> bool {
        matches!(self.phase, Phase::Loading { .. })
    }

    pub fn restart(&mut self, now: Duration) {
        self.restarts += 1;
        self.session = None;
        self.last = None;
        self.monitors.free();
        self.restart_requested = None;
        self.files.restart();
        self.phase = Phase::Off {
            until: now + self.setup.boot_time,
        };
    }

    /// Leaves the firmware for the boot loader.
    pub fn start_boot_loader(&mut self, now: Duration) {
        self.session = None;
        self.last = None;
        self.monitors.free();
        self.files.restart();
        self.phase = Phase::BootLoader { since: now };
    }

    /// Returns the time at which the boot loader started; `None` while the
    /// firmware runs.
    pub fn boot_loader_since(&self) -> Option<Duration> {
        match self.phase {
            Phase::BootLoader { since } => Some(since),
            _ => None,
        }
    }

    /// Returns the restart of the device after the reply to the last request.
    pub fn take_restart_request(&mut self) -> Option<Restart> {
        self.restart_requested.take()
    }

    /// Returns the time of the next event of the device.
    pub fn next_timer(&self) -> Option<Duration> {
        let phase = match self.phase {
            Phase::Off { until } | Phase::Loading { until, .. } => Some(until),
            Phase::Loaded { .. } | Phase::BootLoader { .. } => None,
        };
        let session = self.session.as_ref().map(|session| session.expires);
        phase.into_iter().chain(session).min()
    }

    /// Handles the event of [`next_timer`](Self::next_timer). Returns whether
    /// the device sends the abort sequence.
    pub fn run_timer(&mut self) -> bool {
        let now = self.next_timer();
        if self.session.as_ref().map(|session| session.expires) == now {
            self.end_session();
            return true;
        }
        match self.phase {
            Phase::Off { until } => {
                self.parameters = self.setup.parameters.clone();
                self.monitors = Monitors::new(&self.setup);
                self.changes = 0;
                self.phase = Phase::Loading {
                    started: until,
                    until: until + self.setup.load_time,
                };
                true
            }
            Phase::Loading { started, .. } => {
                self.phase = Phase::Loaded {
                    started,
                    end: self.setup.load.clone(),
                };
                false
            }
            Phase::Loaded { .. } | Phase::BootLoader { .. } => false,
        }
    }

    fn end_session(&mut self) {
        self.session = None;
        self.last = None;
        self.monitors.free();
        self.files.close();
    }

    /// Takes the samples that are due and returns the frames to send.
    pub fn run_monitors(&mut self, now: Duration) -> Vec<Vec<u8>> {
        let max_packet = self.setup.max_packet.into();
        self.monitors.run(now, &self.parameters, max_packet)
    }

    /// Handles a packet.
    pub fn answer(&mut self, packet: &[u8], now: Duration, faults: &[Fault]) -> Answer {
        let &[first, op, ..] = packet else {
            return Answer::none();
        };
        let class = first >> 2;
        let ops = match class {
            0 => 6,
            1 => 4,
            2 => 11,
            3 => 5,
            4 => 5,
            5 => 4,
            _ => 0,
        };
        let reject = |kind, seq| Answer {
            reply: Some(vec![0x00, kind, first, op, seq]),
            ..Answer::none()
        };
        let request = match first & 3 {
            2 if packet.len() >= 3 => &packet[3..],
            0 if ops == 0 => return reject(2, 0),
            0 if class == 0 && (1..=3).contains(&op) => return Answer::none(),
            0 => return reject(3, 0),
            _ => return Answer::none(),
        };
        let seq = packet[2];
        if ops == 0 || faults.contains(&Fault::RejectClass) {
            return reject(2, seq);
        }
        let information_only = class == 0 && (1..=3).contains(&op);
        if op >= ops || information_only || faults.contains(&Fault::RejectOperation) {
            return reject(3, seq);
        }

        if self.setup.stored_reply
            && let Some(last) = &self.last
            && last.request == packet
        {
            return Answer {
                reply: Some(last.reply.clone()),
                ..Answer::none()
            };
        }
        let mut reply = vec![first | 1, op, seq];
        let failure = faults.iter().find_map(|fault| match fault {
            Fault::Fail(code) => Some(*code),
            _ => None,
        });
        let mut abort = false;
        if let Some(code) = failure {
            reply.push(code);
        } else if class == 0 && op == 0 {
            let &[a, b, c, d] = request else {
                return Answer::none();
            };
            let id = u32::from_be_bytes([a, b, c, d]);
            abort = self.session_id(id, now, &mut reply);
        } else if class == 0 && op == 4 {
            reply.push(self.reset());
        } else if class == 0 {
            reply.push(self.boot_loader());
        } else if class == 1 {
            let Some(payload) = self.capability(op, request) else {
                return Answer::none();
            };
            reply.extend(payload);
        } else {
            let result = match class {
                2 => self.files.answer(
                    op,
                    request,
                    Context {
                        session: self.session.is_some(),
                        loading: matches!(self.phase, Phase::Loading { .. }),
                        max_packet: self.setup.max_packet.into(),
                        faults,
                    },
                ),
                3 => self.monitor(op, request, now),
                4 => self.state(op, request, now),
                _ => self.parameter(op, request),
            };
            match result {
                Ok(payload) => {
                    reply.push(0);
                    reply.extend(payload);
                }
                Err(Status(code)) => reply.push(code),
            }
        }
        self.last = Some(Exchange {
            request: packet.to_vec(),
            reply: reply.clone(),
        });
        Answer {
            executed: failure.is_none(),
            abort,
            reply: Some(reply),
        }
    }

    /// Opens, refreshes or ends a session. Returns whether the device sends the
    /// abort sequence.
    fn session_id(&mut self, id: u32, now: Duration, reply: &mut Vec<u8>) -> bool {
        let expires = now + SESSION_TIMEOUT;
        if let Some(session) = &mut self.session
            && session.id == id
        {
            session.expires = expires;
            return false;
        }
        let ended = self.session.is_some();
        self.end_session();
        if id == 0 {
            return ended;
        }
        self.session = Some(Session { id, expires });
        reply.push(self.setup.protocol_version);
        reply.extend(self.setup.max_packet.to_be_bytes());
        reply.extend(self.identity());
        true
    }

    fn blocks_writes(&self) -> bool {
        // The link of the input resolves at the end of the load.
        self.prohibit_write || self.is_loading()
    }

    fn reset(&mut self) -> u8 {
        if self.session.is_none() {
            return 1;
        }
        if self.blocks_writes() {
            return 2;
        }
        self.end_session();
        self.restart_requested = Some(Restart::Firmware);
        0
    }

    /// Checks in the order of the specification: session, support, blocking.
    fn boot_loader(&mut self) -> u8 {
        if self.session.is_none() {
            return 1;
        }
        if !self.setup.has_boot_loader {
            return 3;
        }
        if self.blocks_writes() {
            return 2;
        }
        self.end_session();
        self.restart_requested = Some(Restart::BootLoader);
        0
    }

    fn identity(&self) -> Vec<u8> {
        let state = self.load_state();
        let commit = self.setup.commit;
        let mut flags = 0;
        if let Some(commit) = commit {
            flags |= if commit.modified { 3 } else { 1 };
        }
        let mut config_digest = [0; 32];
        let mut param_digest = [0; 32];
        if state != 0 {
            config_digest = self.setup.config_digest.0;
            if self.setup.reports_param_digest {
                flags |= 4;
                param_digest = self.param_digest();
            }
        }
        let build_id = self.setup.build_id.as_bytes();
        let FirmwareVersion { major, minor } = self.setup.version;
        let mut block = vec![state, flags, build_id.len() as u8, major, minor];
        block.extend(build_id);
        block.resize(5 + BuildId::MAX, 0);
        block.extend(commit.map_or([0; 20], |commit| commit.hash));
        block.extend(config_digest);
        block.extend(param_digest);
        block
    }

    fn load_state(&self) -> u8 {
        match &self.phase {
            Phase::BootLoader { .. } | Phase::Off { .. } | Phase::Loading { .. } => 0,
            Phase::Loaded { end, .. } => match end {
                LoadStatus::Loading => 0,
                LoadStatus::Complete => 1,
                LoadStatus::StoppedAtFile { .. } | LoadStatus::StoppedAtLine { .. } => 2,
                LoadStatus::StoppedAtLink { .. } => 3,
                LoadStatus::StoppedAtSchedule { .. } => 4,
            },
        }
    }

    fn capability(&self, op: u8, request: &[u8]) -> Option<Vec<u8>> {
        let setup = &self.setup;
        let be = |value: usize| (value as u16).to_be_bytes();
        if op == 0 {
            let mut payload = Vec::new();
            payload.extend(be(setup.resources.len()));
            payload.extend(be(setup.peripherals.len()));
            payload.extend(be(setup.modules.len()));
            payload.extend(setup.cpu_mhz.to_be_bytes());
            payload.extend(setup.target.as_bytes());
            return Some(payload);
        }
        let &[a, b, field, c, d] = request else {
            return None;
        };
        let object = usize::from(u16::from_be_bytes([a, b]));
        let index = usize::from(u16::from_be_bytes([c, d]));
        let found = match (op, field) {
            (1, 0) => setup.resources.get(object).map(|resource| {
                let numbers = [resource.kind.to_be_bytes(), resource.count.to_be_bytes()];
                (numbers.concat(), &resource.name)
            }),
            (2, 0) => setup.peripherals.get(object).map(|peripheral| {
                let mut head = vec![peripheral_type(peripheral.kind)];
                head.extend(peripheral.slots.to_be_bytes());
                head.extend(be(peripheral.options.len()));
                (head, &peripheral.name)
            }),
            (2, 1) => setup
                .peripherals
                .get(object)
                .and_then(|peripheral| peripheral.options.get(index))
                .map(|option| (option.slot.to_be_bytes().to_vec(), &option.resource)),
            (3, 0) => setup.modules.get(object).map(|module| {
                let numbers = [be(module.arguments.len()), be(module.outputs.len())];
                (numbers.concat(), &module.name)
            }),
            (3, 1) => setup
                .modules
                .get(object)
                .and_then(|module| module.arguments.get(index))
                .map(|argument| {
                    let (kind, subtype) = argument_type(argument.kind);
                    let head = vec![argument_mode(argument.mode), kind, subtype];
                    (head, &argument.name)
                }),
            (3, 2) => setup
                .modules
                .get(object)
                .and_then(|module| module.outputs.get(index))
                .map(|output| (vec![link_type(output.kind)], &output.name)),
            _ => None,
        };
        let mut payload = request.to_vec();
        if let Some((head, name)) = found {
            payload.extend(head);
            payload.extend(name.as_bytes());
        }
        Some(payload)
    }

    fn monitor(&mut self, op: u8, request: &[u8], now: Duration) -> Result<Vec<u8>, Status> {
        if self.is_loading() {
            return Err(Status::BUSY);
        }
        let context = monitor::Context {
            setup: &self.setup,
            parameters: &self.parameters,
            session: self.session.is_some(),
            now,
        };
        self.monitors.answer(op, request, context)
    }

    fn state(&self, op: u8, request: &[u8], now: Duration) -> Result<Vec<u8>, Status> {
        let expected = if op == 3 { 2 } else { 0 };
        if request.len() != expected {
            return Err(Status::INVALID);
        }
        match op {
            0 => Ok(self.identity()),
            1 => Ok(self.load()),
            2 => {
                let started = match self.phase {
                    Phase::Off { until } => until,
                    Phase::BootLoader { since } => since,
                    Phase::Loading { started, .. } | Phase::Loaded { started, .. } => started,
                };
                let uptime = now.saturating_sub(started).as_millis() as u32;
                let fields = [uptime, self.setup.heap_size, self.setup.heap_used];
                // Power-on, or a restart by software.
                let reset_cause = if self.restarts == 0 { 1 } else { 4 };
                let fields = fields.iter().flat_map(|field| field.to_be_bytes());
                let reset_cause = self.setup.reports_reset_cause.then_some(reset_cause);
                Ok(fields.chain(reset_cause).collect())
            }
            3 => self.schedule(u16::from_be_bytes([request[0], request[1]])),
            _ => Ok(self.setup.chip_id.clone()),
        }
    }

    fn load(&self) -> Vec<u8> {
        let mut payload = vec![self.load_state()];
        let (status, stages) = match &self.phase {
            Phase::Loaded { end, .. } => (end, self.setup.stages),
            Phase::BootLoader { .. } | Phase::Off { .. } | Phase::Loading { .. } => {
                (&LoadStatus::Loading, 0)
            }
        };
        payload.extend(stages.to_be_bytes());
        let (line, path, reason) = match status {
            LoadStatus::Loading | LoadStatus::Complete => {
                payload.extend([0; 4]);
                return payload;
            }
            LoadStatus::StoppedAtFile { path, reason } => (0, path.as_str(), reason),
            LoadStatus::StoppedAtLine { path, line, reason } => (line.get(), path.as_str(), reason),
            LoadStatus::StoppedAtLink { reason } | LoadStatus::StoppedAtSchedule { reason } => {
                (0, "", reason)
            }
        };
        payload.extend(line.to_be_bytes());
        // Header, status, state, stages, line and the separator.
        let room = usize::from(self.setup.max_packet) - 3 - 1 - 1 - 2 - 4 - 1 - reason.len();
        payload.extend(&path.as_bytes()[..path.len().min(room)]);
        payload.push(0);
        payload.extend(reason.as_bytes());
        payload
    }

    fn schedule(&self, index: u16) -> Result<Vec<u8>, Status> {
        let schedules = &self.setup.schedules;
        let schedule = schedules.get(usize::from(index)).ok_or(Status::NOT_FOUND)?;
        let none = Spans {
            last: Duration::ZERO,
            max: Duration::ZERO,
        };
        let (runs, period, execution) = match schedule.timing {
            Timing::NotRun => (0, none, none),
            Timing::RunOnce { execution } => (1, none, execution),
            Timing::Running {
                runs,
                period,
                execution,
            } => (runs, period, execution),
        };
        let mut payload = (schedules.len() as u16).to_be_bytes().to_vec();
        payload.extend(runs.to_be_bytes());
        for span in [period.last, period.max, execution.last, execution.max] {
            payload.extend((span.as_micros() as u32).to_be_bytes());
        }
        payload.extend(schedule.name.as_bytes());
        payload.truncate(usize::from(self.setup.max_packet) - 4);
        Ok(payload)
    }

    fn param_digest(&self) -> [u8; 32] {
        let sorted: BTreeMap<&[u8], &Parameter> = self
            .parameters
            .iter()
            .map(|parameter| (parameter.name.as_str().as_bytes(), parameter))
            .collect();
        let mut hash = Sha256::new();
        for (name, parameter) in sorted {
            hash.update(name);
            hash.update([0]);
            hash.update(encode_value(parameter.setting));
        }
        hash.finalize().into()
    }

    fn parameter(&mut self, op: u8, request: &[u8]) -> Result<Vec<u8>, Status> {
        if self.is_loading() {
            return Err(Status::BUSY);
        }
        match op {
            0 if request.is_empty() => {
                let mut payload = (self.parameters.len() as u16).to_be_bytes().to_vec();
                payload.extend(self.changes.to_be_bytes());
                payload.extend(self.param_digest());
                Ok(payload)
            }
            1 if request.len() == 2 => {
                let index = usize::from(u16::from_be_bytes([request[0], request[1]]));
                let parameter = self.parameters.get(index).ok_or(Status::NOT_FOUND)?;
                let mut payload = encode_value(parameter.setting);
                let (min, max) = match parameter.setting {
                    Setting::Float { min, max, .. } => (min.to_be_bytes(), max.to_be_bytes()),
                    Setting::Bool { .. } => ([0; 4], [0, 0, 0, 1]),
                    Setting::Int { min, max, .. } => (min.to_be_bytes(), max.to_be_bytes()),
                };
                payload.extend(min);
                payload.extend(max);
                payload.extend(parameter.name.as_str().as_bytes());
                Ok(payload)
            }
            2 => Ok(encode_value(self.find_parameter(request)?.setting)),
            3 if request.len() >= 5 => self.set_parameter(request),
            _ => Err(Status::INVALID),
        }
    }

    fn find_parameter(&mut self, name: &[u8]) -> Result<&mut Parameter, Status> {
        self.parameters
            .iter_mut()
            .find(|parameter| parameter.name.as_str().as_bytes() == name)
            .ok_or(Status::NOT_FOUND)
    }

    fn set_parameter(&mut self, request: &[u8]) -> Result<Vec<u8>, Status> {
        if self.blocks_writes() {
            return Err(Status::BLOCKED);
        }
        let new = [request[1], request[2], request[3], request[4]];
        let parameter = self.find_parameter(&request[5..])?;
        if request[0] != encode_value(parameter.setting)[0] {
            return Err(Status::TYPE);
        }
        match &mut parameter.setting {
            Setting::Float { value, min, max } => {
                let new = f32::from_be_bytes(new);
                if !(*min..=*max).contains(&new) {
                    return Err(Status::RANGE);
                }
                *value = new;
            }
            Setting::Bool { value } => {
                *value = match u32::from_be_bytes(new) {
                    0 => false,
                    1 => true,
                    _ => return Err(Status::INVALID),
                };
            }
            Setting::Int { value, min, max } => {
                let new = i32::from_be_bytes(new);
                if !(*min..=*max).contains(&new) {
                    return Err(Status::RANGE);
                }
                *value = new;
            }
        }
        let payload = encode_value(parameter.setting);
        self.changes += 1;
        Ok(payload)
    }
}

/// Returns the value type and the `value` field.
pub fn encode_value(setting: Setting) -> Vec<u8> {
    let (kind, value) = match setting {
        Setting::Float { value, .. } => (1, value.to_be_bytes()),
        Setting::Bool { value } => (2, [0, 0, 0, u8::from(value)]),
        Setting::Int { value, .. } => (3, value.to_be_bytes()),
    };
    [&[kind][..], &value].concat()
}

fn value_type(kind: ValueType) -> u8 {
    match kind {
        ValueType::Float => 1,
        ValueType::Bool => 2,
        ValueType::Int => 3,
    }
}

fn link_type(kind: LinkType) -> u8 {
    match kind {
        LinkType::Value(kind) => value_type(kind),
        LinkType::Arming => 4,
        LinkType::Heartbeat => 5,
        LinkType::Floats(size) => 0x80 | size.get(),
    }
}

fn peripheral_type(kind: PeripheralType) -> u8 {
    match kind {
        PeripheralType::None => 0,
        PeripheralType::Gpio => 1,
        PeripheralType::Serial => 2,
        PeripheralType::Pwm => 3,
        PeripheralType::Spi => 4,
        PeripheralType::Unknown(code) => code,
    }
}

fn argument_mode(mode: ArgumentMode) -> u8 {
    match mode {
        ArgumentMode::Required => 0,
        ArgumentMode::Optional => 1,
        ArgumentMode::List => 2,
        ArgumentMode::NonEmptyList => 3,
    }
}

fn argument_type(kind: ArgumentType) -> (u8, u8) {
    match kind {
        ArgumentType::Peripheral(kind) => (0, peripheral_type(kind)),
        ArgumentType::ScheduleInput => (1, 0),
        ArgumentType::ScheduleOutput => (1, 1),
        ArgumentType::Link(kind) => (2, link_type(kind)),
        ArgumentType::String => (3, 0),
        ArgumentType::Constant(kind) => (4, value_type(kind)),
        ArgumentType::Unknown { kind, subtype } => (kind, subtype),
    }
}
