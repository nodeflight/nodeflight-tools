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

//! Stream of a monitor, for `monitor` and `record`.

use std::cell::RefCell;
use std::collections::HashSet;
use std::io::{self, Write};
use std::rc::Rc;
use std::time::Duration;

use nf_device::connect::{Connector, Port, SessionOf};
use nf_device::failure::is_silent;
use nf_device::restart::wait_loaded;
use nf_record::{BuildId, Channel, Channels, Digest, Header, Name, Period, Sample, Type, Value};
use nfcp::client::{Gap, Stream, StreamSample, StreamSetup};
use nfcp::error::StreamError;
use nfcp::identity::{Configuration, Identity};
use nfcp::monitor::{Monitor, MonitorState, Source};
use nfcp::param::{self, ValueType};
use nfcp::{Clock, Error};

use crate::cli::StreamOptions;
use crate::connect;
use crate::console::Console;
use crate::failure::Failure;

/// Time for a device to return after a restart or a removed port.
const RECONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// Time without a first sample after which the schedule seems not to run.
const FIRST_SAMPLE_TIMEOUT: Duration = Duration::from_secs(2);

/// Stream of the command line. Its sources are different names of a record.
pub struct Plan<'a> {
    schedule: &'a Name,
    sources: &'a [Source],
    options: &'a StreamOptions,
}

/// Command that takes the samples.
pub trait Output {
    /// Takes the header of a stream that has started, also after an
    /// interruption.
    fn start(&mut self, header: &Header, console: &mut Console<'_>) -> Result<(), Failure>;

    /// Takes the next samples of the stream.
    fn write(&mut self, samples: &[Sample], console: &mut Console<'_>) -> Result<(), Failure>;

    /// Takes the reason of an interruption, by a restart or the link. An error
    /// ends the command; otherwise another stream starts.
    fn interrupted(&mut self, error: Error, console: &mut Console<'_>) -> Result<(), Failure>;
}

/// Reason why a stream ended early.
enum End {
    /// The device restarted, or the link was lost.
    Interrupted(Error),
    Failed(Failure),
}

/// Numbers of missing samples by cause.
#[derive(Default)]
struct Missing {
    device: u64,
    link: u64,
}

impl<'a> Plan<'a> {
    /// Checks the names of the sources.
    pub fn new(
        schedule: &'a Name,
        sources: &'a [Source],
        options: &'a StreamOptions,
    ) -> Result<Self, Failure> {
        let mut names = HashSet::new();
        for source in sources {
            channel_name(source)?;
            if !names.insert(source) {
                return Err(Failure::Usage(format!("Duplicate source {source}")));
            }
        }
        Ok(Self {
            schedule,
            sources,
            options,
        })
    }

    fn setup(&self, monitors: &[Monitor]) -> Result<StreamSetup, Failure> {
        let name = self.options.monitor.as_deref();
        let monitor = choose(monitors, name, self.sources.len())?;
        Ok(StreamSetup {
            monitor: monitor.index,
            schedule: self.schedule.to_string(),
            decimation: self.options.decimation,
            sources: self.sources.to_vec(),
        })
    }

    fn header(&self, stream: &Stream, identity: &Identity) -> Result<Header, Failure> {
        let channels = stream.channels().iter().map(|channel| {
            Ok(Channel {
                name: channel_name(&channel.source)?,
                value_type: record_type(channel.value_type),
            })
        });
        let channels = channels.collect::<Result<_, Failure>>()?;
        let channels =
            Channels::new(channels).map_err(|error| Failure::Usage(error.to_string()))?;
        let (config, parameters) = match &identity.configuration {
            Configuration::Loading => (None, None),
            Configuration::Loaded {
                config_digest,
                param_digest,
                ..
            } => (Some(config_digest), param_digest.as_ref()),
        };
        Ok(Header {
            build_id: BuildId::new(identity.build_id.as_bytes()),
            config_digest: config.and_then(|digest| Digest::new(digest.0)),
            parameter_digest: parameters.and_then(|digest| Digest::new(digest.0)),
            period: stream
                .period()
                .and_then(|period| Period::from_seconds(period.as_secs_f32())),
            decimation: stream.decimation().into(),
            schedule: Some(self.schedule.clone()),
            channels,
        })
    }
}

fn channel_name(source: &Source) -> Result<Name, Failure> {
    Name::new(source.as_str()).ok_or_else(|| {
        let max = nf_record::MAX_NAME_BYTES;
        Failure::Usage(format!("Source {source} longer than {max} bytes"))
    })
}

fn record_type(value_type: ValueType) -> Type {
    match value_type {
        ValueType::Float => Type::Float,
        ValueType::Bool => Type::Bool,
        ValueType::Int => Type::Int,
    }
}

/// Returns the monitor with the name, or the free one with the largest buffer.
///
/// The session of this program is new, so a monitor in use belongs to another
/// link.
fn choose<'m>(
    monitors: &'m [Monitor],
    name: Option<&str>,
    channels: usize,
) -> Result<&'m Monitor, Failure> {
    let refused = |headline: String| Failure::refused(format!("[monitor error]: {headline}"));
    if monitors.is_empty() {
        return Err(refused("Missing monitor in configuration".to_owned()));
    }
    let has_channels = |monitor: &Monitor| usize::from(monitor.channels) >= channels;
    let is_free = |monitor: &Monitor| monitor.state == MonitorState::Free;
    let Some(name) = name else {
        // The first of equal ones is the last from the end.
        let free = monitors.iter().rev();
        let free = free.filter(|monitor| has_channels(monitor) && is_free(monitor));
        let largest = free.max_by_key(|monitor| monitor.buffer);
        return largest
            .ok_or_else(|| refused(format!("Missing free monitor with {channels} channels")));
    };
    let monitor = monitors.iter().find(|monitor| monitor.name == name);
    let monitor = monitor.ok_or_else(|| refused(format!("Unknown monitor {name}")))?;
    if !has_channels(monitor) {
        let most = monitor.channels;
        return Err(refused(format!(
            "Too many sources for monitor {name}, {channels} of {most}"
        )));
    }
    if !is_free(monitor) {
        return Err(refused(format!("Monitor {name} in use")));
    }
    Ok(monitor)
}

/// Streams to `output` until `--for` ends. An interruption ends the stream, and
/// `output` decides on another one.
pub fn run<C: Connector>(
    plan: &Plan<'_>,
    port: &Port<'_, C>,
    console: &mut Console<'_>,
    output: &mut impl Output,
) -> Result<(), Failure> {
    let mut missing = Missing::default();
    let result = receive(plan, port, console, output, &mut missing);
    missing.report(console);
    result
}

fn receive<C: Connector>(
    plan: &Plan<'_>,
    port: &Port<'_, C>,
    console: &mut Console<'_>,
    output: &mut impl Output,
    missing: &mut Missing,
) -> Result<(), Failure> {
    let clock = port.clock();
    let duration = plan.options.duration.unwrap_or(Duration::MAX);
    let end = clock.now().saturating_add(duration);
    let mut client = port.client()?;
    let mut session = client.open()?;
    // An error here comes again below, or leaves the chip unknown.
    let chip = session.chip_id().ok().flatten();
    let result = loop {
        let error = match stream::<C>(plan, &mut session, &clock, end, console, output, missing) {
            Ok(()) => break Ok(()),
            Err(End::Failed(failure)) => break Err(failure),
            Err(End::Interrupted(error)) => error,
        };
        let is_open = matches!(error, Error::SessionRestarted);
        if let Err(failure) = output.interrupted(error, console) {
            break Err(failure);
        }
        if clock.now() >= end {
            break Ok(());
        }
        if !is_open {
            session = client.reconnect(RECONNECT_TIMEOUT)?;
            if let Err(error) = session.check_chip(chip.as_ref()) {
                break Err(error.into());
            }
        }
        console.message("[session warning]: Session opened anew, samples missed");
    };
    connect::close(session, &result);
    result
}

/// Runs one stream until `end`.
fn stream<C: Connector>(
    plan: &Plan<'_>,
    session: &mut SessionOf<'_, '_, C>,
    clock: &C::Clock,
    end: Duration,
    console: &mut Console<'_>,
    output: &mut impl Output,
    missing: &mut Missing,
) -> Result<(), End> {
    // The device refuses the requests of a stream during a load.
    wait_loaded(session)?;
    let setup = plan.setup(&session.monitors()?)?;
    let identity = session.identity()?;
    let mut stream = session.start_stream(&setup)?;
    output.start(&plan.header(&stream, &identity)?, console)?;

    let mut converter = Converter::default();
    let mut take = |samples: Vec<StreamSample>, console: &mut Console<'_>| {
        missing.count(&samples);
        let samples: Vec<Sample> = samples.iter().map(|own| converter.convert(own)).collect();
        if samples.is_empty() {
            return Ok(());
        }
        output.write(&samples, console)
    };
    // `None` after the first sample or the message.
    let mut silent_until = Some(clock.now().saturating_add(FIRST_SAMPLE_TIMEOUT));
    loop {
        let deadline = silent_until.map_or(end, |silent| silent.min(end));
        let result = session.wait_samples(&mut stream, deadline.saturating_sub(clock.now()));
        // The stream needs no log, which would grow without a limit.
        session.take_logs();
        let samples = match result {
            Ok(samples) => samples,
            Err(error) => {
                take(session.take_samples(&mut stream), console)?;
                return Err(error.into());
            }
        };
        if !samples.is_empty() {
            silent_until = None;
        } else if silent_until.is_some_and(|silent| clock.now() >= silent) {
            silent_until = None;
            let schedule = plan.schedule;
            console.message(format!(
                "[stream warning]: No samples from schedule {schedule}"
            ));
        }
        take(samples, console)?;
        if clock.now() >= end {
            break;
        }
    }
    // A failed stop discards what the stream holds.
    take(session.take_samples(&mut stream), console)?;
    let rest = session.stop_stream(stream)?;
    take(rest, console)?;
    Ok(())
}

impl From<Error> for End {
    fn from(error: Error) -> Self {
        match error {
            Error::SessionRestarted | Error::Transport(_) | Error::LinkLost => {
                Self::Interrupted(error)
            }
            error => Self::Failed(error.into()),
        }
    }
}

impl From<StreamError> for End {
    fn from(error: StreamError) -> Self {
        let text = error.to_string();
        match Self::from(error.cause) {
            // A refusal names the schedule or the source. The error of a silent
            // device stays as it is, for the end of the session.
            Self::Failed(Failure::Library(nf_device::Failure::Device(cause)))
                if !is_silent(&cause) =>
            {
                Self::Failed(Failure::refused(text))
            }
            end => end,
        }
    }
}

impl From<Failure> for End {
    fn from(failure: Failure) -> Self {
        Self::Failed(failure)
    }
}

impl Missing {
    fn count(&mut self, samples: &[StreamSample]) {
        for gap in samples.iter().filter_map(|sample| sample.gap) {
            match gap {
                Gap::Device { missing } => self.device += u64::from(missing),
                Gap::Link { missing, .. } => self.link += u64::from(missing),
            }
        }
    }

    fn report(&self, console: &mut Console<'_>) {
        for (count, cause) in [
            (self.device, "buffer of device full"),
            (self.link, "frames lost on link"),
        ] {
            if count > 0 {
                console.message(format!(
                    "[stream warning]: Missing {count} samples, {cause}"
                ));
            }
        }
    }
}

/// Conversion of the samples of one stream to those of a record.
#[derive(Default)]
struct Converter {
    /// Time of the last sample since the first one, rounded.
    last_us: u64,
}

impl Converter {
    fn convert(&mut self, sample: &StreamSample) -> Sample {
        // The difference of rounded times keeps the error of the sum below 1 µs.
        let at_us = (sample.at.as_nanos() + 500) / 1000;
        let at_us = u64::try_from(at_us).unwrap_or(u64::MAX);
        let time_us = at_us - self.last_us;
        self.last_us = at_us;
        let value = |value: &param::Value| match *value {
            param::Value::Float(value) => Value::Float(value),
            param::Value::Bool(value) => Value::Bool(value),
            param::Value::Int(value) => Value::Int(value),
        };
        Sample {
            number: sample.number,
            time_us: u32::try_from(time_us).unwrap_or(u32::MAX),
            values: sample.values.iter().map(value).collect(),
        }
    }
}

/// Output of a writer of [`nf_record`], kept until the end of a batch. Clones
/// refer to the same bytes.
#[derive(Clone, Default)]
pub struct Batch(Rc<RefCell<Vec<u8>>>);

impl Batch {
    /// Returns the bytes since the last call.
    pub fn take(&self) -> Vec<u8> {
        self.0.take()
    }
}

impl Write for Batch {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
