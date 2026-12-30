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

//! Class `MONITOR` of the device, and the samples of its streams.

use std::collections::VecDeque;
use std::time::Duration;

use super::Setup;
use super::device::{Status, encode_value};
use crate::param::Parameter;
use crate::state::Timing;

/// Time after the last frame at which the device sends a frame that is not
/// full.
const PARTIAL_AFTER: Duration = Duration::from_millis(50);

/// Monitor of the configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorSetup {
    /// Instance name, empty for an unnamed instance.
    pub name: String,
    /// Most channels of a stream.
    pub channels: u8,
    /// Size of the buffer in bytes.
    pub buffer: u32,
}

/// Module output that a monitor can name.
#[derive(Debug, Clone)]
pub struct Signal {
    /// `<instance>.<output>`.
    pub source: String,
    pub output: SignalOutput,
}

/// Type of an output and its value at each sampled run.
#[derive(Debug, Clone, Copy)]
pub enum SignalOutput {
    Float(fn(Run) -> f32),
    Bool(fn(Run) -> bool),
    Int(fn(Run) -> i32),
    /// An `arming`, `heartbeat` or vector output. A monitor refuses it.
    NoValue,
}

/// Run of a schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    /// Number since the start of the simulation.
    pub number: u64,
    /// Time of the simulation.
    pub at: Duration,
}

#[derive(Debug)]
struct Monitor {
    setup: MonitorSetup,
    state: State,
}

#[derive(Debug)]
enum State {
    Free,
    Open(Opened),
    Streaming(Streaming),
}

#[derive(Debug)]
struct Opened {
    /// `None` for a schedule that does not run.
    period: Option<Duration>,
    decimation: u16,
    channels: Vec<Option<Probe>>,
}

/// Origin of the values of a channel.
#[derive(Debug, Clone, Copy)]
enum Probe {
    Output(SignalOutput),
    /// Parameter by index.
    Parameter(usize),
}

#[derive(Debug)]
struct Streaming {
    probes: Vec<Probe>,
    /// `None` for a schedule that does not run.
    sampling: Option<Sampling>,
    buffer: VecDeque<Stored>,
    /// Number of the next sample due.
    number: u32,
    /// Time of the last sample in the buffer or sent.
    last_stored: Option<Duration>,
    /// Time of the last frame, or of the start.
    last_sent: Duration,
}

#[derive(Debug)]
struct Sampling {
    period: Duration,
    decimation: u16,
    next_run: u64,
}

#[derive(Debug)]
struct Stored {
    number: u32,
    /// Encoded sample.
    bytes: Vec<u8>,
}

/// Monitors of the device.
#[derive(Debug)]
pub struct Monitors {
    monitors: Vec<Monitor>,
    /// The device sends no frames before this time.
    stalled_until: Duration,
}

impl Probe {
    /// Returns the value type and the `value` field; `None` for an output
    /// without a value.
    fn sample(self, run: Run, parameters: &[Parameter]) -> Option<Vec<u8>> {
        let (kind, value) = match self {
            Self::Output(SignalOutput::Float(value)) => (1, value(run).to_be_bytes()),
            Self::Output(SignalOutput::Bool(value)) => (2, [0, 0, 0, u8::from(value(run))]),
            Self::Output(SignalOutput::Int(value)) => (3, value(run).to_be_bytes()),
            Self::Output(SignalOutput::NoValue) => return None,
            Self::Parameter(index) => return Some(encode_value(parameters[index].setting)),
        };
        Some([&[kind][..], &value].concat())
    }
}

impl Sampling {
    fn next(&self) -> Run {
        let nanos = self.period.as_nanos() as u64 * self.next_run;
        Run {
            number: self.next_run,
            at: Duration::from_nanos(nanos),
        }
    }
}

impl Streaming {
    fn sample_size(&self) -> usize {
        4 + 4 * self.probes.len()
    }

    /// Returns the time of the next sample or frame.
    fn next_event(&self, stalled_until: Duration) -> Option<Duration> {
        let sample = self.sampling.as_ref().map(|sampling| sampling.next().at);
        let flush =
            (!self.buffer.is_empty()).then(|| stalled_until.max(self.last_sent + PARTIAL_AFTER));
        sample.into_iter().chain(flush).min()
    }

    /// Takes the sample that is due, if any. `memory` is the size of the buffer
    /// in bytes.
    fn sample(&mut self, now: Duration, memory: u32, parameters: &[Parameter]) {
        let size = self.sample_size();
        let Some(sampling) = &mut self.sampling else {
            return;
        };
        let run = sampling.next();
        if run.at > now {
            return;
        }
        sampling.next_run += u64::from(sampling.decimation);
        let number = self.number;
        self.number = number.wrapping_add(1);
        // One place more than the samples that the buffer holds, and 4 bytes
        // per sample beside the packet format (section 7.4).
        let places = memory as usize / (size + 4);
        if self.buffer.len() + 1 >= places {
            return;
        }
        let micros = |at: Duration| at.as_micros() as u32;
        let elapsed = match self.last_stored {
            Some(last) => micros(run.at).wrapping_sub(micros(last)),
            None => 0,
        };
        let mut bytes = elapsed.to_be_bytes().to_vec();
        for probe in &self.probes {
            let value = probe.sample(run, parameters);
            bytes.extend(&value.expect("channel has a value")[1..]);
        }
        self.last_stored = Some(run.at);
        self.buffer.push_back(Stored { number, bytes });
    }

    /// Removes the samples of the next frame from the buffer if the frame is
    /// due, and returns the packet.
    fn frame(&mut self, index: usize, now: Duration, max_packet: usize) -> Option<Vec<u8>> {
        let first = self.buffer.front()?.number;
        let run = self
            .buffer
            .iter()
            .zip(0..)
            .take_while(|(stored, place)| stored.number == first.wrapping_add(*place))
            .count();
        let capacity = (max_packet - 2 - 5) / self.sample_size();
        let is_closed = run >= capacity || run < self.buffer.len();
        if !is_closed && now < self.last_sent + PARTIAL_AFTER {
            return None;
        }
        self.last_sent = now;
        let mut packet = vec![0x0c, 0x05, index as u8];
        packet.extend(first.to_be_bytes());
        for stored in self.buffer.drain(..run.min(capacity)) {
            packet.extend(stored.bytes);
        }
        Some(packet)
    }
}

impl Monitors {
    /// Creates the monitors of a configuration, all free.
    pub fn new(setup: &Setup) -> Self {
        let monitors = setup.monitors.iter().cloned();
        Self {
            monitors: monitors
                .map(|setup| Monitor {
                    setup,
                    state: State::Free,
                })
                .collect(),
            stalled_until: Duration::ZERO,
        }
    }

    /// Stops and frees every monitor.
    pub fn free(&mut self) {
        for monitor in &mut self.monitors {
            monitor.state = State::Free;
        }
    }

    /// Holds the frames back until `end`.
    pub fn stall_until(&mut self, end: Duration) {
        self.stalled_until = end;
    }

    /// Returns the time of the next sample or frame.
    pub fn next_event(&self) -> Option<Duration> {
        let streams = self
            .monitors
            .iter()
            .filter_map(|monitor| match &monitor.state {
                State::Streaming(streaming) => streaming.next_event(self.stalled_until),
                State::Free | State::Open(_) => None,
            });
        streams.min()
    }

    /// Takes the samples that are due at `now`, the time of
    /// [`next_event`](Self::next_event), and returns the frames to send.
    pub fn run(
        &mut self,
        now: Duration,
        parameters: &[Parameter],
        max_packet: usize,
    ) -> Vec<Vec<u8>> {
        let mut frames = Vec::new();
        for (index, monitor) in self.monitors.iter_mut().enumerate() {
            let State::Streaming(streaming) = &mut monitor.state else {
                continue;
            };
            streaming.sample(now, monitor.setup.buffer, parameters);
            if now >= self.stalled_until {
                while let Some(frame) = streaming.frame(index, now, max_packet) {
                    frames.push(frame);
                }
            }
        }
        frames
    }

    /// Answers a request, with the checks in the order of the specification.
    /// The configuration is loaded.
    pub fn answer(
        &mut self,
        op: u8,
        request: &[u8],
        context: Context<'_>,
    ) -> Result<Vec<u8>, Status> {
        let fits = match op {
            0 | 4 => request.len() == 1,
            1 => request.len() >= 3,
            2 => request.len() >= 2,
            _ => request.len() == 2,
        };
        if !fits {
            return Err(Status::INVALID);
        }
        if op != 0 && !context.session {
            return Err(Status::NO_SESSION);
        }
        let count = self.monitors.len() as u8;
        let monitor = self.monitors.get_mut(usize::from(request[0]));
        let Monitor { setup, state } = monitor.ok_or(Status::NOT_FOUND)?;
        match op {
            0 => {
                let mut payload = vec![count, setup.channels];
                payload.extend(setup.buffer.to_be_bytes());
                payload.push(match state {
                    State::Free => 0,
                    State::Open(_) => 1,
                    State::Streaming(_) => 2,
                });
                payload.extend(setup.name.as_bytes());
                // Header and status.
                payload.truncate(usize::from(context.setup.max_packet) - 4);
                Ok(payload)
            }
            1 => {
                let schedules = &context.setup.schedules;
                let schedule = schedules
                    .iter()
                    .find(|schedule| schedule.name.as_bytes() == &request[3..])
                    .ok_or(Status::NOT_FOUND)?;
                let decimation = u16::from_be_bytes([request[1], request[2]]);
                if decimation == 0 {
                    return Err(Status::RANGE);
                }
                let period = match schedule.timing {
                    Timing::Running { period, .. } if !period.last.is_zero() => Some(period.last),
                    _ => None,
                };
                *state = State::Open(Opened {
                    period,
                    decimation,
                    channels: vec![None; setup.channels.into()],
                });
                let nominal = period.map(|last| context.setup.nominal_period.unwrap_or(last));
                let seconds = nominal.map_or(0.0, |period| period.as_secs_f32());
                Ok(seconds.to_be_bytes().to_vec())
            }
            2 => {
                let probe = context.probe(&request[2..])?;
                let opened = match state {
                    State::Free => return Err(Status::NOT_OPEN),
                    State::Streaming(_) => return Err(Status::BUSY),
                    State::Open(opened) => opened,
                };
                let channel = opened.channels.get_mut(usize::from(request[1]));
                let channel = channel.ok_or(Status::RANGE)?;
                let run = Run {
                    number: 0,
                    at: context.now,
                };
                let value = probe.sample(run, context.parameters).ok_or(Status::TYPE)?;
                *channel = Some(probe);
                Ok(vec![value[0]])
            }
            3 => {
                let count = usize::from(request[1]);
                let opened = match state {
                    State::Free => return Err(Status::NOT_OPEN),
                    State::Streaming(streaming) if streaming.probes.len() == count => {
                        return Ok(Vec::new());
                    }
                    State::Streaming(_) => return Err(Status::BUSY),
                    State::Open(opened) => opened,
                };
                let channels = opened.channels.get(..count).filter(|_| count > 0);
                let probes: Option<Vec<Probe>> =
                    channels.and_then(|channels| channels.iter().copied().collect());
                let probes = probes.ok_or(Status::RANGE)?;
                *state = State::Streaming(Streaming {
                    probes,
                    sampling: opened.period.map(|period| Sampling {
                        period,
                        decimation: opened.decimation,
                        next_run: (context.now.as_nanos() / period.as_nanos()) as u64 + 1,
                    }),
                    buffer: VecDeque::new(),
                    number: 0,
                    last_stored: None,
                    last_sent: context.now,
                });
                Ok(Vec::new())
            }
            _ => {
                *state = State::Free;
                Ok(Vec::new())
            }
        }
    }
}

/// Parts of the device that a request reads.
pub struct Context<'a> {
    pub setup: &'a Setup,
    pub parameters: &'a [Parameter],
    pub session: bool,
    pub now: Duration,
}

impl Context<'_> {
    fn probe(&self, source: &[u8]) -> Result<Probe, Status> {
        let probe = match source.strip_prefix(b"@") {
            Some(name) => {
                let mut parameters = self.parameters.iter();
                let index =
                    parameters.position(|parameter| parameter.name.as_str().as_bytes() == name);
                index.map(Probe::Parameter)
            }
            None => {
                let mut signals = self.setup.signals.iter();
                let signal = signals.find(|signal| signal.source.as_bytes() == source);
                signal.map(|signal| Probe::Output(signal.output))
            }
        };
        probe.ok_or(Status::NOT_FOUND)
    }
}
