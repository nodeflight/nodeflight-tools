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

//! `nfdevice monitor` and `nfdevice record`.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{Device, EmptyBus, Output, scratch};
use nf_device::connect::PortInfo;
use nf_record::{Reader, Sample, Type, Value};
use nfcp::Transport;
use nfcp::identity::BuildId;
use nfcp::param::{Parameter, ParameterName, Setting};
use nfcp::simulator::{
    Fault, MonitorSetup, Port, Setup, Signal, SignalOutput, SimulatedClock, SimulatedTransport,
    Simulator, Trigger,
};
use nfcp::state::{LoadStatus, Schedule, Spans, Timing};
use nfdevice::{ConnectError, Connector};

const MILLI: Duration = Duration::from_millis(1);

/// Request that keeps the session open, every 0.5 s.
const SESSION_ID: (u8, u8) = (0, 0);

/// Device whose schedules run.
struct Bench(Simulator);

fn setup() -> Setup {
    let running = |period| Timing::Running {
        runs: 2,
        period: Spans {
            last: period,
            max: period,
        },
        execution: Spans {
            last: MILLI / 10,
            max: MILLI / 10,
        },
    };
    let schedule = |name: &str, timing| Schedule {
        name: name.to_owned(),
        timing,
    };
    let monitor = |name: &str, channels, buffer| MonitorSetup {
        name: name.to_owned(),
        channels,
        buffer,
    };
    let signal = |source: &str, output| Signal {
        source: source.to_owned(),
        output,
    };
    Setup {
        build_id: BuildId::new(&[1, 2, 3]).unwrap(),
        schedules: vec![
            schedule("fast", running(MILLI)),
            // 1/3 ms, which is no whole number of microseconds.
            schedule("third", running(Duration::from_nanos(333_333))),
            schedule("slow", running(100 * MILLI)),
            schedule("idle", Timing::NotRun),
        ],
        monitors: vec![
            monitor("small", 4, 240),
            monitor("", 2, 4096),
            monitor("large", 4, 4096),
        ],
        signals: vec![
            signal("gen.ms", SignalOutput::Int(|run| run.at.as_millis() as i32)),
            signal("a/b.even", SignalOutput::Bool(|run| run.number % 2 == 0)),
            signal("arm.permit", SignalOutput::NoValue),
        ],
        parameters: vec![Parameter {
            name: ParameterName::new("kp").unwrap(),
            setting: Setting::Float {
                value: 0.5,
                min: 0.0,
                max: 1.0,
            },
        }],
        ..Setup::default()
    }
}

impl Bench {
    fn new() -> Self {
        Self(Simulator::new(setup()))
    }

    fn run(&self, arguments: &[&str]) -> Output {
        Device::run_with(self, "sim", arguments)
    }

    fn inject(&self, fault: Fault, trigger: Trigger) {
        self.0.inject(fault, trigger);
    }

    /// Restarts the device with the refresh of the session about 1 s after its
    /// start.
    fn restart_later(&self) {
        let (class, op) = SESSION_ID;
        self.inject(Fault::RestartBefore, Trigger::on(class, op).after(2));
    }

    /// Returns the numbers of the monitor requests that arrived.
    fn monitor_requests(&self) -> Vec<u8> {
        let requests = self.0.requests().into_iter();
        let monitor = requests.filter(|request| request.packet[0] >> 2 == 3);
        monitor.map(|request| request.packet[1]).collect()
    }

    fn has_requests(&self) -> bool {
        !self.0.requests().is_empty()
    }
}

impl Connector for Bench {
    type Transport = SimulatedTransport;
    type Clock = SimulatedClock;
    type Bus = EmptyBus;

    fn bus(&self) -> EmptyBus {
        EmptyBus
    }

    fn ports(&self) -> Result<Vec<PortInfo>, ConnectError> {
        Ok(Vec::new())
    }

    fn usb_serial(&self, _: &Path) -> Option<String> {
        None
    }

    fn ports_of(&self, _: &str) -> Vec<PathBuf> {
        Vec::new()
    }

    fn open(&self, _: &Path) -> Result<SimulatedTransport, ConnectError> {
        Ok(self.0.transport())
    }

    fn clock(&self) -> SimulatedClock {
        self.0.clock()
    }
}

/// Returns the lines of a table after the names of the columns, as numbers.
#[track_caller]
fn rows(out: &str, titles: &str) -> Vec<Vec<i64>> {
    let mut lines = out.lines();
    assert_eq!(lines.next(), Some(titles));
    let row = |line: &str| line.split(',').map(|cell| cell.parse().unwrap()).collect();
    lines.map(row).collect()
}

/// Checks rows of the time in ms, one per ms and without a gap.
#[track_caller]
fn assert_consecutive(rows: &[Vec<i64>]) {
    for (number, row) in (0..).zip(rows) {
        assert_eq!(row[..], [number, 1000 * number, rows[0][2] + number]);
    }
}

fn read(path: &Path) -> (nf_record::Header, Vec<Sample>) {
    let bytes = fs::read(path).unwrap();
    let reader = Reader::new(&bytes[..]).unwrap();
    let header = reader.header().clone();
    let samples: Vec<Sample> = reader.map(Result::unwrap).collect();
    let size = bytes.len() - samples.len() * (8 + 4 * header.channels.len());
    // Nothing is cut.
    assert_eq!(size, header_size(&header));
    (header, samples)
}

fn header_size(header: &nf_record::Header) -> usize {
    let schedule = header.schedule.as_ref().unwrap().as_str().len();
    let channels = header.channels.iter();
    let channels: usize = channels.map(|own| 2 + own.name.as_str().len()).sum();
    107 + schedule + channels
}

fn assert_err(output: &Output, code: u8, err: &str) {
    assert_eq!((output.code, output.err.as_str()), (code, err));
}

#[test]
fn monitors_are_listed() {
    let bench = Bench::new();
    let output = bench.run(&["monitor"]).expect(0);
    let table = "\
name   channels  buffer  state
small  4         240     free
-      2         4096    free
large  4         4096    free
";
    assert_eq!((output.out.as_str(), output.err.as_str()), (table, ""));
    bench.0.configure(|setup| setup.monitors.clear());
    bench.0.restart();
    // Waits for the end of the load.
    bench.0.advance(400 * MILLI);
    let output = bench.run(&["monitor"]).expect(0);
    assert_eq!(output.out, "name  channels  buffer  state\n");
}

#[test]
fn samples_are_printed_as_csv() {
    let bench = Bench::new();
    bench.0.log_every(10 * MILLI);
    let output = bench.run(&["monitor", "fast", "gen.ms", "--for", "3"]);
    let output = output.expect(0);
    assert_eq!(output.err, "");
    let rows = rows(&output.out, "number,time_us,gen.ms");
    assert!(rows.len() > 2900, "{}", rows.len());
    assert_consecutive(&rows);
    // LIST until its end, OPEN, SET_CHANNEL, START and STOP.
    assert_eq!(bench.monitor_requests(), [0, 0, 0, 0, 1, 2, 3, 4]);

    let arguments = [
        "monitor",
        "slow",
        "a/b.even",
        "@kp",
        "--decimation",
        "3",
        "--for",
        "2",
    ];
    let output = bench.run(&arguments).expect(0);
    let mut lines = output.out.lines();
    assert_eq!(lines.next(), Some("number,time_us,a/b.even,@kp"));
    let lines: Vec<&str> = lines.collect();
    assert!((5..=7).contains(&lines.len()), "{lines:?}");
    let first = lines[0] == "0,0,1,0.5";
    for (number, line) in lines.iter().enumerate() {
        let even = u8::from((number % 2 == 0) == first);
        assert_eq!(*line, format!("{number},{},{even},0.5", 300_000 * number));
    }
}

#[test]
fn times_add_up_without_an_error() {
    let bench = Bench::new();
    let output = bench.run(&["monitor", "third", "gen.ms", "--for", "3"]);
    let rows = rows(&output.expect(0).out, "number,time_us,gen.ms");
    let last = rows.last().unwrap();
    let expected = last[0] * 333_333 / 1000;
    assert!((last[1] - expected).abs() <= 1, "{last:?}, {expected}");
}

#[test]
fn a_record_has_header_and_samples() {
    let bench = Bench::new();
    let path = scratch("monitor_record").join("a.nfrec");
    let file = path.to_str().unwrap();
    bench.inject(Fault::LoseFrame, Trigger::any().after(2));
    let sources = ["gen.ms", "a/b.even", "@kp"];
    let arguments = [
        &["record", file, "fast"],
        &sources[..],
        &["--for", "1", "--decimation", "2"],
    ];
    let output = bench.run(&arguments.concat()).expect(0);
    let (header, samples) = read(&path);
    let line = format!("{} samples -> {file}\n", samples.len());
    assert_eq!(output.out, line);
    // A frame of 128 bytes holds 7 samples of 3 channels.
    let warning = "[stream warning]: Missing 7 samples, frames lost on link\n";
    assert_eq!(output.err, warning);

    assert_eq!(header.build_id.unwrap().as_bytes(), [1, 2, 3]);
    assert_eq!(header.config_digest.unwrap().as_bytes(), &[0xcd; 32]);
    assert!(header.parameter_digest.is_some());
    assert_eq!(header.period.unwrap().seconds(), 0.001);
    assert_eq!(header.decimation.get(), 2);
    assert_eq!(header.schedule.unwrap().as_str(), "fast");
    let channels = header.channels.iter();
    let channels: Vec<_> = channels
        .map(|channel| (channel.name.as_str(), channel.value_type))
        .collect();
    let types = [Type::Int, Type::Bool, Type::Float];
    let expected: Vec<_> = sources.into_iter().zip(types).collect();
    assert_eq!(channels, expected);

    assert!(samples.len() > 400, "{}", samples.len());
    let ms = |sample: &Sample| match sample.values[..] {
        [Value::Int(ms), Value::Bool(even), Value::Float(0.5)] => {
            assert_eq!(even, ms % 2 == 0);
            ms
        }
        _ => panic!("{sample:?}"),
    };
    let first = ms(&samples[0]);
    let mut time_us = 0;
    for (index, sample) in (0..).zip(&samples) {
        let number = if index < 14 { index } else { index + 7 };
        assert_eq!(sample.number, number);
        time_us += sample.time_us;
        assert_eq!(time_us, 2000 * number);
        assert_eq!(ms(sample), first + 2 * number as i32);
    }
    assert_eq!(samples[14].time_us, 8 * 2000);
}

#[test]
fn a_full_buffer_is_told() {
    let bench = Bench::new();
    bench.0.stall_frames(500 * MILLI);
    let arguments = ["monitor", "fast", "gen.ms", "--for", "1"];
    let output = bench.run(&[&arguments[..], &["--monitor", "small"]].concat());
    let output = output.expect(0);
    let rows = rows(&output.out, "number,time_us,gen.ms");
    let gap = rows.windows(2).find(|pair| pair[1][0] > pair[0][0] + 1);
    let gap = gap.unwrap();
    let missing = gap[1][0] - gap[0][0] - 1;
    let warning = format!("[stream warning]: Missing {missing} samples, buffer of device full\n");
    assert_eq!(output.err, warning);
    // The device measures the time over the gap.
    assert_eq!(gap[1][1] - gap[0][1], 1000 * (missing + 1));
    assert_eq!(gap[1][2] - gap[0][2], missing + 1);
}

#[test]
fn the_monitor_is_chosen() {
    // The first of the largest ones with enough channels.
    for (options, index) in [
        (&["gen.ms"][..], 1),
        (&["gen.ms", "@kp", "a/b.even"], 2),
        (&["gen.ms", "--monitor", "small"], 0),
    ] {
        let bench = Bench::new();
        let arguments = [&["monitor", "fast"], options, &["--for", "0.1"]];
        bench.run(&arguments.concat()).expect(0);
        let requests = bench.0.requests();
        let open = requests
            .iter()
            .find(|request| request.packet.starts_with(&[0x0e, 1]));
        assert_eq!(open.unwrap().packet[3], index, "{options:?}");
    }
}

#[test]
fn errors_leave_no_file() {
    let directory = scratch("monitor_errors");
    let new = directory.join("new.nfrec");
    let old = directory.join("old.nfrec");
    let not_found = "[device error]: MONITOR";
    for (stream, error) in [
        (
            &["none", "gen.ms"][..],
            format!("{not_found} OPEN: Not found, schedule none"),
        ),
        (
            &["fast", "gen.ms", "gen.none"],
            format!("{not_found} SET_CHANNEL: Not found, source gen.none"),
        ),
        (
            &["fast", "gen.ms", "--monitor", "none"],
            "[monitor error]: Unknown monitor none".to_owned(),
        ),
        (
            &["fast", "gen.ms", "@kp", "a/b.even", "a.b", "a.c"],
            "[monitor error]: Missing free monitor with 5 channels".to_owned(),
        ),
        (
            &[
                "fast",
                "gen.ms",
                "@kp",
                "a/b.even",
                "a.b",
                "a.c",
                "--monitor",
                "small",
            ],
            "[monitor error]: Too many sources for monitor small, 5 of 4".to_owned(),
        ),
    ] {
        let error = format!("{error}\n");
        let bench = Bench::new();
        let output = bench.run(&[&["monitor"], stream].concat());
        assert_err(&output, 1, &error);
        assert_eq!(output.out, "");
        fs::write(&old, "mine").unwrap();
        for (file, options) in [(&new, &[][..]), (&old, &["--force"])] {
            let head = ["record", file.to_str().unwrap()];
            let output = bench.run(&[&head, stream, options].concat());
            assert_err(&output, 1, &error);
            assert_eq!(output.out, "");
        }
        assert!(!new.exists());
        assert_eq!(fs::read(&old).unwrap(), b"mine");
    }

    let bench = Bench::new();
    bench.0.configure(|setup| setup.monitors.clear());
    bench.0.restart();
    bench.0.advance(Duration::from_secs(1));
    let output = bench.run(&["record", new.to_str().unwrap(), "fast", "gen.ms"]);
    assert_err(
        &output,
        1,
        "[monitor error]: Missing monitor in configuration\n",
    );
    assert!(!new.exists());
}

/// Port to a device whose link number 2 streams on every monitor: the reply to
/// `MONITOR LIST` has the state streaming.
struct Shared(Bench);

struct SharedTransport(SimulatedTransport);

impl Transport for SharedTransport {
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> std::io::Result<usize> {
        let mut bytes = vec![0; buffer.len() / 2];
        let count = self.0.read(&mut bytes, timeout)?;
        let mut frame = bytes[..count].to_vec();
        if frame.starts_with(&[0x0f, 0]) && frame.len() > 12 {
            let mut decoder = nfcp::frame::Decoder::new();
            decoder.push(0x7e);
            let mut packets = frame.iter().filter_map(|&byte| decoder.push(byte));
            let Some(nfcp::frame::Received::Packet(mut packet)) = packets.next() else {
                panic!("{frame:02x?}");
            };
            packet[10] = 2;
            frame = nfcp::frame::encode(&packet);
        }
        buffer[..frame.len()].copy_from_slice(&frame);
        Ok(frame.len())
    }

    fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.0.write(bytes)
    }

    fn reopen(&mut self) -> std::io::Result<()> {
        self.0.reopen()
    }
}

impl Connector for Shared {
    type Transport = SharedTransport;
    type Clock = SimulatedClock;
    type Bus = EmptyBus;

    fn bus(&self) -> EmptyBus {
        EmptyBus
    }

    fn ports(&self) -> Result<Vec<PortInfo>, ConnectError> {
        self.0.ports()
    }

    fn usb_serial(&self, port: &Path) -> Option<String> {
        self.0.usb_serial(port)
    }

    fn ports_of(&self, serial: &str) -> Vec<PathBuf> {
        self.0.ports_of(serial)
    }

    fn open(&self, port: &Path) -> Result<SharedTransport, ConnectError> {
        self.0.open(port).map(SharedTransport)
    }

    fn clock(&self) -> SimulatedClock {
        self.0.clock()
    }
}

#[test]
fn monitors_in_use_are_refused() {
    let shared = Shared(Bench::new());
    let output = Device::run_with(&shared, "sim", &["monitor"]).expect(0);
    assert_eq!(output.out.matches("streaming").count(), 3, "{}", output.out);
    let run = |options: &[&str]| {
        let arguments = [&["monitor", "fast", "gen.ms"], options].concat();
        Device::run_with(&shared, "sim", &arguments)
    };
    let missing = "[monitor error]: Missing free monitor with 1 channels\n";
    assert_err(&run(&[]), 1, missing);
    let in_use = "[monitor error]: Monitor small in use\n";
    assert_err(&run(&["--monitor", "small"]), 1, in_use);
}

#[test]
fn existing_files_need_force() {
    let bench = Bench::new();
    let path = scratch("monitor_force").join("a.nfrec");
    let file = path.to_str().unwrap();
    let arguments = ["record", file, "fast", "gen.ms", "--for", "0.2"];
    let long = vec![b'x'; 100_000];
    fs::write(&path, &long).unwrap();
    let error = format!("[output error]: Existing file {file}, not replaced without --force\n");
    assert_err(&bench.run(&arguments), 2, &error);
    assert!(!bench.has_requests());
    assert_eq!(fs::read(&path).unwrap(), long);
    bench
        .run(&[&arguments[..], &["--force"]].concat())
        .expect(0);
    assert!(read(&path).1.len() > 100);
    fs::remove_file(&path).unwrap();
    bench
        .run(&[&arguments[..], &["--force"]].concat())
        .expect(0);
    assert!(read(&path).1.len() > 100);

    let gone = path.with_file_name("gone").join("a.nfrec");
    let gone = gone.to_str().unwrap();
    let output = bench.run(&["record", gone, "fast", "gen.ms"]).expect(2);
    let error = format!("[io error]: Cannot write {gone}: ");
    assert!(output.err.starts_with(&error), "{}", output.err);
}

#[test]
fn monitor_goes_on_after_a_restart() {
    let anew = "[session warning]: Session opened anew, samples missed\n";
    for port in [Port::Uart, Port::UsbCdc] {
        let bench = Bench(Simulator::new(Setup { port, ..setup() }));
        bench.restart_later();
        let arguments = ["monitor", "fast", "gen.ms", "--for", "8"];
        let output = bench.run(&arguments).expect(0);
        assert_eq!(bench.0.restarts(), 1);
        assert!(output.err.ends_with(anew), "{}", output.err);
        let has_cause = output.err.starts_with("[transport error]: ");
        assert_eq!(has_cause, port == Port::UsbCdc, "{}", output.err);
        let rows = rows(&output.out, "number,time_us,gen.ms");
        let second = rows.iter().rposition(|row| row[0] == 0).unwrap();
        assert!(second > 800, "{second}");
        assert!(rows.len() - second > 3000, "{}", rows.len() - second);
        assert_consecutive(&rows[..second]);
        assert_consecutive(&rows[second..]);
    }
}

#[test]
fn monitor_ends_when_the_stream_cannot_start_again() {
    let anew = "[session warning]: Session opened anew, samples missed\n";
    let bench = Bench::new();
    bench.0.configure(|setup| {
        setup.monitors.clear();
        setup.load = LoadStatus::StoppedAtLink {
            reason: "Unknown link".to_owned(),
        };
    });
    bench.restart_later();
    let output = bench.run(&["monitor", "fast", "gen.ms"]);
    let error = format!("{anew}[monitor error]: Missing monitor in configuration\n");
    assert_err(&output, 1, &error);
    assert!(rows(&output.out, "number,time_us,gen.ms").len() > 800);
}

#[test]
fn a_record_ends_at_a_restart() {
    let directory = scratch("monitor_restart");
    let lost = "[stream warning]: Missing 15 samples, frames lost on link\n";
    for (port, code, error) in [
        (
            Port::Uart,
            1,
            "[session error]: Session state lost, device restarted or timed out\n",
        ),
        (Port::UsbCdc, 2, "[transport error]: "),
    ] {
        let bench = Bench(Simulator::new(Setup { port, ..setup() }));
        bench.restart_later();
        bench.inject(Fault::LoseFrame, Trigger::any().after(1));
        let path = directory.join(format!("{code}.nfrec"));
        let file = path.to_str().unwrap();
        let output = bench.run(&["record", file, "fast", "gen.ms"]).expect(code);
        let expected = format!("{lost}{error}");
        assert!(output.err.starts_with(&expected), "{}", output.err);
        let samples = read(&path).1;
        assert!(samples.len() > 800, "{}", samples.len());
        assert_eq!(output.out, format!("{} samples -> {file}\n", samples.len()));
    }
}

#[test]
fn a_lost_link_is_opened_again() {
    let bench = Bench::new();
    let (class, op) = SESSION_ID;
    let lost = Trigger::on(class, op).after(2).times(3);
    bench.inject(Fault::LoseRequest, lost);
    let arguments = ["monitor", "fast", "gen.ms", "--for", "8"];
    let output = bench.run(&arguments).expect(0);
    let expected = "[link error]: No reply from device\n\
                    [session warning]: Session opened anew, samples missed\n";
    assert_eq!(output.err, expected);
    let rows = rows(&output.out, "number,time_us,gen.ms");
    let second = rows.iter().rposition(|row| row[0] == 0).unwrap();
    // The frames during the wait for the reply are there.
    assert!(second > 3500, "{second}");
    assert_consecutive(&rows[..second]);
    assert_consecutive(&rows[second..]);
}

#[test]
fn a_schedule_without_runs_is_told_once() {
    let bench = Bench::new();
    let warning = "[stream warning]: No samples from schedule idle\n";
    let output = bench.run(&["monitor", "idle", "gen.ms", "--for", "7"]);
    let output = output.expect(0);
    assert_eq!(output.out, "number,time_us,gen.ms\n");
    assert_eq!(output.err, warning);
    let output = bench.run(&["monitor", "idle", "gen.ms", "--for", "1"]);
    assert_eq!(output.expect(0).err, "");

    let path = scratch("monitor_idle").join("a.nfrec");
    let file = path.to_str().unwrap();
    let output = bench.run(&["record", file, "idle", "gen.ms", "--for", "3"]);
    let output = output.expect(0);
    assert_eq!(output.out, format!("0 samples -> {file}\n"));
    assert_eq!(output.err, warning);
    let (header, samples) = read(&path);
    assert_eq!((header.period, samples.len()), (None, 0));
}

#[test]
fn usage_errors_send_nothing() {
    let bench = Bench::new();
    let long = format!("a.{}", "b".repeat(63));
    let file = scratch("monitor_usage").join("a.nfrec");
    let name = file.to_str().unwrap();
    let too_long = format!("[usage error]: Source {long} longer than 64 bytes\n");
    for (arguments, error) in [
        (
            &["monitor", "fast"][..],
            "[usage error]: Missing argument `",
        ),
        (
            &["monitor", "--for", "1"],
            "[usage error]: Missing argument `",
        ),
        (
            &["monitor", "--decimation", "2"],
            "[usage error]: Missing argument `",
        ),
        (
            &["monitor", "--monitor", "small"],
            "[usage error]: Missing argument `",
        ),
        (&["record", name], "[usage error]: Missing argument `"),
        (
            &["record", name, "fast"],
            "[usage error]: Missing argument `",
        ),
        (
            &["monitor", "fast", "gen"],
            "[usage error]: Invalid value `gen` of `[SOURCE]...`, invalid source, \
             expected <instance>.<output> or @<parameter>\n",
        ),
        (
            &["monitor", "fast", "a.b", "--decimation", "0"],
            "[usage error]: Invalid value `0` of `--decimation <N>`, \
             expected number from 1 to 65535\n",
        ),
        (
            &["monitor", "fast", "a.b", "a.c", "a.b"],
            "[usage error]: Duplicate source a.b\n",
        ),
        (
            &["record", name, "fast", "@kp", "@kp"],
            "[usage error]: Duplicate source @kp\n",
        ),
        (&["monitor", "fast", &long], &too_long),
        (&["record", name, "fast", &long], &too_long),
    ] {
        let output = bench.run(arguments).expect(2);
        assert!(
            output.err.starts_with(error),
            "{arguments:?}: {}",
            output.err
        );
        assert_eq!(output.out, "");
    }
    assert!(!bench.has_requests());
    assert!(!file.exists());
}
