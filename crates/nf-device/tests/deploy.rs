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

//! Deployments as data: events, outcome and what a failure leaves.

#[path = "../../nfdevice/tests/common/mod.rs"]
mod common;

use std::convert::Infallible;
use std::path::Path;
use std::time::Duration;

use common::{Device, FINAL, Project};
use nf_device::build::OriginItem;
use nf_device::compatibility::Firmware;
use nf_device::deploy::{
    Basis, Change, Changed, Content, Deployed, Event, Failed, FileState, KnownFile, Left, Look,
    LookedParameters, Options, Running, Step, StoredFile, deploy, look,
};
use nf_device::load::Stop;
use nf_device::observer::{Observer, Reason};
use nf_device::port::Tracked;
use nf_device::serial::Serial;
use nf_device::{Build, Failure, Port};
use nfcp::file::EntryName;
use nfcp::frame;
use nfcp::identity::LoadEnd;
use nfcp::mgmt::LogMessage;
use nfcp::operation::Operation;
use nfcp::param::{ParameterName, Set, Value};
use nfcp::simulator::{Fault, SimulatedClock, Trigger};
use nfcp::state::{ChipId, LoadStatus};
use nfcp::{Client, Clock, Error, SystemClock, Transport};

type Simulated<'a> = Client<Tracked<'a, Device>, SimulatedClock>;

fn client(device: &Device) -> Simulated<'_> {
    let port = Port::new(Path::new("sim"), device);
    port.client().expect("port opens")
}

fn build(project: &Project) -> Build {
    Build::read(Path::new(&project.out())).expect("build is valid")
}

/// Deploys and returns the events with the outcome.
fn events(
    client: &mut Simulated<'_>,
    build: &Build,
) -> (Vec<Event>, Result<Deployed, Box<Failed<Infallible>>>) {
    let mut events = Vec::new();
    let mut observer = |event| {
        events.push(event);
        Ok(())
    };
    let result = deploy(client, build, Options::default(), &mut observer);
    (events, result)
}

/// Deploys with an observer that stops at the first event that `is_last`
/// accepts.
fn stop_at(
    client: &mut Simulated<'_>,
    build: &Build,
    is_last: impl Fn(&Event) -> bool,
) -> Box<Failed<Event>> {
    let mut observer = |event| if is_last(&event) { Err(event) } else { Ok(()) };
    let result = deploy(client, build, Options::default(), &mut observer);
    result.expect_err("observer stops the deployment")
}

fn contents(files: &[KnownFile]) -> Vec<(&str, Content)> {
    let files = files.iter();
    files
        .map(|file| (file.path.as_str(), file.content))
        .collect()
}

#[test]
fn events_come_in_the_order_of_the_work() {
    let project = Project::new("device_events");
    let device = Device::new(&project.root.join("catalog"));
    let (mut client, build) = (client(&device), build(&project));
    let (first, result) = events(&mut client, &build);
    assert_eq!(result.unwrap(), Deployed::Restarted);

    let missing = LoadStatus::StoppedAtFile {
        path: "/ext/nf/main.nfnet".to_owned(),
        reason: "Cannot open file".to_owned(),
    };
    let mut expected = vec![
        Event::DeviceLoad(missing),
        Event::Firmware(Firmware::Same),
        Event::Compared { different: 4 },
    ];
    expected.extend(build.files().map(|file| Event::Uploading {
        path: file.path.clone(),
        bytes: file.bytes.len(),
    }));
    let stored = build.files().map(|file| StoredFile {
        path: file.path.clone(),
        change: Change::Written,
    });
    expected.extend([
        Event::Renaming { files: 4 },
        Event::Stored(stored.collect()),
        Event::Restarting,
        Event::Verified,
    ]);
    assert_eq!(first, expected);

    let (second, result) = events(&mut client, &build);
    assert_eq!(result.unwrap(), Deployed::AlreadyRunning);
    let expected = [
        Event::DeviceLoad(LoadStatus::Complete),
        Event::Firmware(Firmware::Same),
        Event::Compared { different: 0 },
        Event::AlreadyRunning,
    ];
    assert_eq!(second, expected);
}

#[test]
fn a_stopped_load_names_the_item_and_leaves_the_client_usable() {
    let project = Project::new("device_stopped");
    let device = Device::new(&project.root.join("catalog"));
    device.stop_at("/ext/nf/bench.nfnet", 12, "Cannot start timer");
    let (mut client, build) = (client(&device), build(&project));
    let (events, result) = events(&mut client, &build);
    let [.., Event::Restarting, Event::RestartLog(told)] = &events[..] else {
        panic!("{:?}", events.last());
    };

    let failed = *result.unwrap_err();
    let Reason::Failed(Failure::StoppedLoad(load)) = failed.reason else {
        panic!("{:?}", failed.reason);
    };
    let Stop::AtLine {
        path,
        line,
        reason,
        origin: Some(origin),
    } = &load.stop
    else {
        panic!("{:?}", load.stop);
    };
    assert_eq!(
        (path.as_str(), line.get(), reason.as_str()),
        ("/ext/nf/bench.nfnet", 12, "Cannot start timer")
    );
    assert_eq!(origin.file(), Some("system.nfgraph"));
    assert_eq!(origin.item(), Some(OriginItem::Block("fast_src")));
    assert_eq!(origin.instance(), None);
    let log = LogMessage::Task {
        task: "loader".to_owned(),
        text: "/ext/nf/bench.nfnet:12: Cannot start timer".to_owned(),
    };
    assert_eq!(load.logs, [log]);
    let told: Vec<LogMessage> = told.iter().map(|logged| logged.message.clone()).collect();
    assert_eq!(told, load.logs);

    let Left::Known(known) = failed.left else {
        panic!("{:?}", failed.left);
    };
    assert_eq!(
        contents(&known.files),
        FINAL.map(|path| (path, Content::New))
    );
    assert!(known.restarted && !known.is_mixture());
    assert!(matches!(
        known.configuration,
        Running::Other {
            end: LoadEnd::StoppedAtLine,
            ..
        }
    ));

    device.stop_no_more();
    let (_, result) = self::events(&mut client, &build);
    assert_eq!(result.unwrap(), Deployed::Restarted);
}

#[test]
fn the_log_of_the_restart_comes_before_the_verification() {
    let project = Project::new("device_restart_log");
    let device = Device::new(&project.root.join("catalog"));
    let build = build(&project);
    let clock = device.simulator().clock();
    device.simulator().log_every(Duration::from_millis(20));
    let mut restarting = None;
    let mut events = Vec::new();
    let mut observer = |event| {
        if event == Event::Restarting {
            restarting = Some(clock.now());
        }
        events.push(event);
        Ok::<(), Infallible>(())
    };
    let options = Options::default();
    let deployed = deploy(&mut client(&device), &build, options, &mut observer);
    assert_eq!(deployed.unwrap(), Deployed::Restarted);

    let [
        ..,
        Event::Restarting,
        Event::RestartLog(logs),
        Event::Verified,
    ] = &events[..]
    else {
        panic!("{events:?}");
    };
    assert!(logs.len() > 1);
    assert!(logs.is_sorted_by_key(|logged| logged.at));
    // The lines from before the restart are not among them.
    assert!(restarting.unwrap() < logs[0].at);
    assert!(logs.iter().all(|logged| logged.at <= clock.now()));
}

#[test]
fn a_lost_link_within_the_renames_leaves_the_last_steps() {
    let project = Project::new("device_unplugged");
    let catalog = project.root.join("catalog");
    let build = build(&project);
    // A deployment without a fault tells the number of requests before the third
    // rename.
    let device = Device::new(&catalog);
    let start = device.simulator().requests().len();
    events(&mut client(&device), &build).1.unwrap();
    let operations = device.operations(start);
    let mut renames = (0..).zip(&operations).filter(|(_, op)| **op == (2, 6));
    let (third, _) = renames.nth(2).unwrap();

    let device = Device::new(&catalog);
    let mut client = client(&device);
    // The abort sequence of the session is a write as well. The rename is the last
    // write, and its reply does not arrive.
    device.unplug(Some(third + 2));
    let failed = *events(&mut client, &build).1.unwrap_err();
    assert!(
        matches!(
            &failed.reason,
            Reason::Failed(Failure::Replace(error)) if matches!(error.cause, Error::Transport(_))
        ),
        "{:?}",
        failed.reason
    );
    let Left::Unreachable(last) = failed.left else {
        panic!("{:?}", failed.left);
    };
    assert!(matches!(last.error, Error::Transport(_)));
    let steps: Vec<Step> = last.files.iter().map(|file| file.step).collect();
    let staged = Step::Staged { exists: false };
    assert_eq!(
        steps,
        [Step::Renamed, Step::Renamed, Step::Renaming, staged]
    );
    let temporaries = last.files.iter().filter_map(|f| f.possible_temporary());
    let temporaries: Vec<&str> = temporaries.map(|path| path.as_str()).collect();
    assert_eq!(temporaries, ["/ext/nf/bench.tmp", "/ext/nf/main.tmp"]);
    assert!(last.is_mixture_possible() && !last.restart_possibly_requested);
    assert_eq!(
        device.simulator().file("/ext/nf/bench.nfnet"),
        Some(build.files().nth(2).unwrap().bytes.clone())
    );

    device.unplug(None);
    let session = client.reconnect(Duration::from_secs(10)).unwrap();
    session.close().unwrap();
    assert_eq!(events(&mut client, &build).1.unwrap(), Deployed::Restarted);
    assert!(device.holds(&project.built()));
}

#[test]
fn a_stop_before_the_renames_changes_no_file() {
    let project = Project::new("device_stop_early");
    let device = Device::new(&project.root.join("catalog"));
    let (mut client, build) = (client(&device), build(&project));
    let failed = stop_at(&mut client, &build, |event| {
        matches!(event, Event::Compared { .. })
    });
    assert!(matches!(failed.left, Left::Unchanged), "{:?}", failed.left);

    let failed = stop_at(&mut client, &build, |event| {
        matches!(event, Event::Renaming { .. })
    });
    assert!(matches!(
        failed.reason,
        Reason::Stopped(Event::Renaming { files: 4 })
    ));
    let Left::Known(known) = failed.left else {
        panic!("{:?}", failed.left);
    };
    assert_eq!(
        contents(&known.files),
        FINAL.map(|path| (path, Content::Missing))
    );
    // Without the target, the temporary file is the only one with the content.
    assert!(known.files.iter().all(|file| file.temporary.is_some()));
    assert!(!known.restarted);
}

#[test]
fn a_stop_within_the_renames_waits_for_the_last_one() {
    let project = Project::new("device_stop_renames");
    let catalog = project.root.join("catalog");
    let device = Device::with_port(&catalog, nfcp::simulator::Port::UsbCdc, false);
    let rename = Trigger::on(2, 6).after(1);
    device.simulator().inject(Fault::LoseReply, rename);
    let restarts = device.simulator().restarts();
    let failed = stop_at(&mut client(&device), &build(&project), |event| {
        matches!(event, Event::RenameUnconfirmed(_))
    });
    let Left::Known(known) = failed.left else {
        panic!("{:?}", failed.left);
    };
    assert_eq!(
        contents(&known.files),
        FINAL.map(|path| (path, Content::New))
    );
    assert_eq!(device.simulator().restarts(), restarts);
}

/// Counts the requests of the device at the time of the failure.
struct Counter<'a> {
    device: &'a Device,
    requests: Vec<usize>,
}

impl Observer<Event> for Counter<'_> {
    type Stop = Infallible;

    fn event(&mut self, _: Event) -> Result<(), Infallible> {
        Ok(())
    }

    fn failed(&mut self, _: &Failure) {
        self.requests.push(self.device.simulator().requests().len());
    }
}

#[test]
fn the_observer_has_the_failure_before_the_questions() {
    let project = Project::new("device_failed_first");
    let device = Device::new(&project.root.join("catalog"));
    device.simulator().set_prohibit_write(true);
    let mut counter = Counter {
        device: &device,
        requests: Vec::new(),
    };
    let build = build(&project);
    let result = deploy(
        &mut client(&device),
        &build,
        Options::default(),
        &mut counter,
    );
    let failed = result.unwrap_err();
    assert!(matches!(
        failed.reason,
        Reason::Failed(Failure::Device(Error::Reset(_)))
    ));
    assert_eq!(counter.requests.len(), 1);
    assert!(counter.requests[0] < device.simulator().requests().len());
}

#[test]
fn a_thread_can_own_the_client_and_send_the_results() {
    fn is_send<T: Send + 'static>() {}
    is_send::<Client<Serial, SystemClock>>();
    is_send::<Event>();
    is_send::<Failed<Infallible>>();
    is_send::<Look>();
}

/// Returns class and operation of the requests since `start`, with the number of equal
/// ones in a row.
fn requests(device: &Device, start: usize) -> String {
    let operations = device.operations(start);
    let runs = operations.chunk_by(|one, next| one == next);
    let runs = runs.map(|run| format!("{}.{}x{}", run[0].0, run[0].1, run.len()));
    runs.collect::<Vec<String>>().join(" ")
}

#[test]
fn a_deployment_for_any_device_sends_no_further_requests() {
    let project = Project::new("device_requests");
    let old = build(&project);
    let device = Device::running(&project);
    project.edit("variables.nfvars", "lp_gain 10.0", "lp_gain 20.0");
    let new = build(project.build());
    let mut client = client(&device);
    device.simulator().put("/ext/nf/bench.tmp", b"part");
    device.simulator().put("/ext/nf/other.txt", b"other");
    let mut sent = Vec::new();
    for build in [&old, &new] {
        let start = device.simulator().requests().len();
        events(&mut client, build).1.unwrap();
        sent.push(requests(&device, start));
    }
    let running = "0.0x1 4.2x1 4.1x1 4.4x1 4.0x1 2.2x1 2.3x4 2.5x1 2.2x1 2.3x1 2.5x1 2.1x3 \
                   2.0x1 2.9x4 2.1x7 2.7x1 0.0x1";
    let changed = "0.0x1 4.2x1 4.1x1 4.4x1 4.0x1 2.2x1 2.3x4 2.5x1 2.2x1 2.3x1 2.5x1 2.1x3 \
                   2.0x1 2.9x4 2.1x6 2.2x1 2.4x11 2.5x1 2.9x1 2.0x1 2.2x1 2.4x2 2.5x1 2.9x1 \
                   2.0x1 2.6x2 4.2x1 5.0x1 4.4x1 4.2x1 0.4x1 0.0x1 4.2x1 4.1x5 0.0x1 4.1x2 \
                   4.0x1 0.0x1";
    assert_eq!(sent, [running, changed]);
}

/// Bench on a device, with a second build that has another value of `lp_gain`.
struct Case {
    device: Device,
    old: Build,
    new: Build,
}

impl Case {
    fn new(name: &str) -> Self {
        Self::with_port(name, nfcp::simulator::Port::UsbCdc)
    }

    /// Creates a case whose port stays open over a restart by itself.
    fn on_uart(name: &str) -> Self {
        Self::with_port(name, nfcp::simulator::Port::Uart)
    }

    fn with_port(name: &str, port: nfcp::simulator::Port) -> Self {
        let project = Project::new(name);
        let old = build(&project);
        let device = Device::with_port(&project.root.join("catalog"), port, true);
        device.hold(&project.built());
        project.edit("variables.nfvars", "lp_gain 10.0", "lp_gain 20.0");
        let new = build(project.build());
        Self { device, old, new }
    }

    /// Looks at the device in a session of its own.
    fn look(&self) -> Look {
        look_at(&mut client(&self.device), &self.new).expect("look succeeds")
    }

    /// Deploys the new build to the device of a look. `react` gets each event.
    fn deploy(
        &self,
        look: &Look,
        mut react: impl FnMut(&Event),
    ) -> Result<Deployed, Box<Failed<Infallible>>> {
        let options = Options {
            basis: Basis::Seen(look),
            ..Options::default()
        };
        let mut observer = |event| {
            react(&event);
            Ok(())
        };
        deploy(&mut client(&self.device), &self.new, options, &mut observer)
    }

    /// Deploys to a device that has changed since the look. Returns the difference, after
    /// which the device is as before.
    #[track_caller]
    fn refusal(&self, look: &Look) -> Changed {
        let simulator = self.device.simulator();
        let (start, restarts) = (simulator.requests().len(), simulator.restarts());
        let failed = *self.deploy(look, |_| {}).unwrap_err();
        assert!(matches!(failed.left, Left::Unchanged), "{:?}", failed.left);
        assert_only_reads(&self.device, start);
        assert_eq!(simulator.restarts(), restarts);
        changed(failed.reason)
    }

    fn put(&self, name: &str, content: &[u8]) {
        let path = format!("/ext/nf/{name}");
        self.device.simulator().put(&path, content);
    }

    /// Writes a parameter from outside of the session of the deployment.
    fn set(&self, name: &str, value: f32) {
        let name = ParameterName::new(name).unwrap();
        let value = Value::Float(value);
        let packet = Set { name: &name, value }.encode(0);
        let mut transport = self.device.simulator().transport();
        transport.write(&frame::encode(&packet)).unwrap();
    }

    fn restart(&self) {
        self.device.restart();
        self.device.simulator().advance(Duration::from_secs(1));
    }
}

fn look_at(client: &mut Simulated<'_>, build: &Build) -> Result<Look, Failure> {
    let mut session = client.open().expect("session opens");
    let look = look(&mut session, build, None);
    if look.is_ok() {
        session.close().expect("session is usable after the look");
    }
    look
}

fn changed(reason: Reason<Infallible>) -> Changed {
    match reason {
        Reason::Failed(Failure::Changed(changed)) => *changed,
        reason => panic!("{reason:?}"),
    }
}

/// Checks that no request since `start` changes the device: only `SESSION_ID`, the reads of
/// `FILE`, `STATE` and the reads of `PARAM`.
#[track_caller]
fn assert_only_reads(device: &Device, start: usize) {
    for request in &device.simulator().requests()[start..] {
        let (class, op) = (request.packet[0] >> 2, request.packet[1]);
        let is_read = match (class, op) {
            (0, 0) | (2, 0 | 1 | 3 | 5 | 9) | (4, _) | (5, 0..=2) => true,
            // The mode follows the header; 0 is a read.
            (2, 2) => request.packet[3] == 0,
            _ => false,
        };
        assert!(is_read, "request {class}.{op}");
    }
}

fn states(look: &Look) -> Vec<(&str, FileState)> {
    let files = look.files();
    files.map(|file| (file.path.as_str(), file.state)).collect()
}

#[test]
fn a_look_compares_the_files_and_writes_nothing() {
    let case = Case::new("look_files");
    case.put("bench.tmp", b"part");
    case.put("other.txt", b"other");
    case.set("gen_amp", 2.0);
    let card = case.device.card();
    let (simulator, id) = (case.device.simulator(), ChipId::new(&[1, 2, 3]).unwrap());
    simulator.configure(|setup| setup.chip_id = id.as_bytes().to_vec());
    let (start, restarts) = (simulator.requests().len(), simulator.restarts());

    let look = case.look();
    assert_only_reads(&case.device, start);
    assert_eq!(case.device.card(), card);
    assert_eq!(simulator.restarts(), restarts);

    let [manifest, vars, bench, main] = FINAL;
    let expected = [
        (manifest, FileState::Differs),
        (vars, FileState::Differs),
        (bench, FileState::Unchanged),
        (main, FileState::Unchanged),
    ];
    assert_eq!(states(&look), expected);
    let unused: Vec<&EntryName> = look.unused_files().collect();
    assert_eq!(unused, [&EntryName::Whole("other.txt".to_owned())]);
    assert_eq!(look.chip(), Some(&id));
    assert_eq!(look.load(), &LoadStatus::Complete);
    assert_eq!(look.firmware(), &Firmware::Same);
    assert!(!look.is_running());
    let LookedParameters::Complete(parameters) = look.parameters() else {
        panic!("{:?}", look.parameters());
    };
    let amplitude = parameters.get("gen_amp").unwrap().setting.value();
    assert_eq!(amplitude, Value::Float(2.0));
}

#[test]
fn a_look_tells_whether_the_device_runs_the_build() {
    let case = Case::new("look_running");
    let mut client = client(&case.device);
    assert!(look_at(&mut client, &case.old).unwrap().is_running());
    // Another value is not the build, although the files are.
    case.set("gen_amp", 2.0);
    let look = look_at(&mut client, &case.old).unwrap();
    assert!(!look.is_running());
    assert!(
        states(&look)
            .iter()
            .all(|(_, s)| *s == FileState::Unchanged)
    );
}

#[test]
fn a_look_tells_another_firmware() {
    let case = Case::new("look_firmware");
    case.device.set_build_id([0x11; 20]);
    let look = case.look();
    let Firmware::Other { build_id, .. } = look.firmware() else {
        panic!("{:?}", look.firmware());
    };
    assert_eq!(build_id.to_string(), "11".repeat(20));
}

#[test]
fn a_look_at_a_stopped_load_tells_the_parameters_before_the_stop() {
    let project = Project::new("look_stopped");
    let device = Device::new(&project.root.join("catalog"));
    let build = build(&project);
    let look = look_at(&mut client(&device), &build).unwrap();
    assert_eq!(states(&look), FINAL.map(|path| (path, FileState::New)));
    assert_eq!(look.unused_files().count(), 0);
    assert!(matches!(look.load(), LoadStatus::StoppedAtFile { .. }));
    let LookedParameters::BeforeStop(parameters) = look.parameters() else {
        panic!("{:?}", look.parameters());
    };
    assert!(parameters.get("gen_amp").is_none());

    let files = project.built().into_iter();
    let files: Vec<_> = files.filter(|(path, _)| path != FINAL[2]).collect();
    device.hold(&files);
    let look = look_at(&mut client(&device), &build).unwrap();
    assert_eq!(states(&look)[2], (FINAL[2], FileState::New));
    let LookedParameters::BeforeStop(parameters) = look.parameters() else {
        panic!("{:?}", look.parameters());
    };
    assert!(parameters.get("gen_amp").is_some());
}

#[test]
fn a_device_that_refuses_the_parameters_is_no_device_without_them() {
    let case = Case::new("look_refused");
    let refuse = || {
        let trigger = Trigger::on(5, 0).times(2);
        case.device.simulator().inject(Fault::RejectClass, trigger);
    };
    let refusal = Trigger::on(5, 0);
    case.device.simulator().inject(Fault::RejectClass, refusal);
    let look = case.look();
    let LookedParameters::Refused(error) = look.parameters() else {
        panic!("{:?}", look.parameters());
    };
    assert!(matches!(error, Error::Rejected { .. }));

    // The device tells them now, which the user has not seen.
    assert_eq!(case.refusal(&look), Changed::Parameters);
    // One refusal each for the first comparison, the number of writes and the last comparison.
    refuse();
    case.device
        .simulator()
        .inject(Fault::RejectClass, Trigger::on(5, 0).after(2));
    assert_eq!(case.deploy(&look, |_| {}).unwrap(), Deployed::Restarted);

    let look = case.look();
    refuse();
    assert_eq!(case.refusal(&look), Changed::Parameters);
}

#[test]
fn a_look_fails_when_the_device_restarts_meanwhile() {
    let case = Case::on_uart("look_restart");
    let look = case.look();
    let LookedParameters::Complete(parameters) = look.parameters() else {
        panic!("{:?}", look.parameters());
    };
    // The device answers the repeated request after its load. No later read finds the
    // restart.
    let last = u32::try_from(parameters.iter().count()).unwrap() - 1;
    let last = Trigger::on(5, 1).after(last);
    case.device.simulator().inject(Fault::RestartAfter, last);
    let result = look_at(&mut client(&case.device), &case.new);
    assert!(
        matches!(result, Err(Failure::Device(Error::SessionRestarted))),
        "{result:?}"
    );
}

#[test]
fn a_deployment_to_the_device_of_the_look_restarts_it() {
    let case = Case::new("seen_same");
    case.put("bench.tmp", b"part");
    case.put("other.txt", b"other");
    case.set("gen_amp", 2.0);
    let look = case.look();
    assert_eq!(case.deploy(&look, |_| {}).unwrap(), Deployed::Restarted);
    assert_eq!(case.device.simulator().file("/ext/nf/bench.tmp"), None);

    let look = case.look();
    assert!(look.is_running());
    let deployed = case.deploy(&look, |_| {}).unwrap();
    assert_eq!(deployed, Deployed::AlreadyRunning);
}

#[test]
fn another_chip_gets_nothing() {
    let case = Case::new("seen_chip");
    let set_id = |id: &[u8]| {
        let id = id.to_vec();
        case.device
            .simulator()
            .configure(|setup| setup.chip_id = id);
    };
    set_id(&[1]);
    let look = case.look();
    let id = |byte: u8| ChipId::new(&[byte]);
    for found in [&[2][..], &[]] {
        set_id(found);
        let expected = Changed::Chip {
            seen: id(1),
            found: ChipId::new(found),
        };
        assert_eq!(case.refusal(&look), expected);
    }
    let failure = Failure::from(Changed::Chip {
        seen: id(1),
        found: None,
    });
    assert_eq!(
        failure.messages(),
        ["[device error]: Expected chip ID 01, found none"]
    );
}

#[test]
fn another_value_before_the_first_write_ends_the_deployment() {
    let case = Case::new("seen_value");
    case.put("bench.tmp", b"part");
    let look = case.look();
    case.set("gen_amp", 2.0);
    assert_eq!(case.refusal(&look), Changed::Parameters);
    // The removal of a temporary file is a write.
    let left = case.device.simulator().file("/ext/nf/bench.tmp");
    assert_eq!(left.as_deref(), Some(&b"part"[..]));
}

#[test]
fn another_value_after_the_uploads_leaves_the_files_without_a_restart() {
    let is_last: [fn(&Event) -> bool; 2] = [
        |event| matches!(event, Event::Renaming { .. }),
        |event| *event == Event::Restarting,
    ];
    for (index, is_last) in is_last.into_iter().enumerate() {
        let case = Case::new(&format!("seen_late_value_{index}"));
        let look = case.look();
        let restarts = case.device.simulator().restarts();
        let result = case.deploy(&look, |event| {
            if is_last(event) {
                case.set("gen_amp", 2.0);
            }
        });
        let failed = *result.unwrap_err();
        assert_eq!(changed(failed.reason), Changed::Parameters);
        let Left::Known(known) = failed.left else {
            panic!("{:?}", failed.left);
        };
        let [manifest, vars, bench, main] = FINAL;
        let expected = [
            (manifest, Content::New),
            (vars, Content::New),
            (bench, Content::Kept),
            (main, Content::Kept),
        ];
        assert_eq!(contents(&known.files), expected);
        assert!(!known.restarted);
        assert!(matches!(known.configuration, Running::Other { .. }));
        assert_eq!(case.device.simulator().restarts(), restarts);
    }
}

#[test]
fn other_files_since_the_look_end_the_deployment() {
    let case = Case::new("seen_files");
    let look = case.look();
    let bench = case.device.simulator().file(FINAL[2]).unwrap();
    case.put("bench.nfnet", b"other");
    let path = case.new.files().nth(2).unwrap().path.clone();
    assert_eq!(case.refusal(&look), Changed::Files(vec![path]));

    case.put("bench.nfnet", &bench);
    case.put("other.txt", b"other");
    assert_eq!(case.refusal(&look), Changed::UnusedFiles);
}

#[test]
fn another_build_firmware_or_load_ends_the_deployment() {
    let case = Case::new("seen_state");
    let of_old = look_at(&mut client(&case.device), &case.old).unwrap();
    assert_eq!(case.refusal(&of_old), Changed::Build);

    let look = case.look();
    case.device
        .stop_at("/ext/nf/bench.nfnet", 12, "Cannot start timer");
    case.restart();
    let found = LoadStatus::StoppedAtLine {
        path: "/ext/nf/bench.nfnet".to_owned(),
        line: 12.try_into().unwrap(),
        reason: "Cannot start timer".to_owned(),
    };
    let seen = LoadStatus::Complete;
    assert_eq!(case.refusal(&look), Changed::Load { seen, found });

    case.device.stop_no_more();
    case.restart();
    case.device.set_build_id([0x11; 20]);
    assert_eq!(case.refusal(&look), Changed::Firmware);
}

#[test]
fn a_device_that_runs_the_build_since_the_look_is_another_state() {
    let case = Case::new("seen_configuration");
    // The files of the new build are stored, and the old one runs with the same values.
    case.set("lp_gain", 20.0);
    for file in case.new.files() {
        case.device.simulator().put(file.path.as_str(), &file.bytes);
    }
    let look = case.look();
    assert!(!look.is_running());
    case.restart();
    assert_eq!(case.refusal(&look), Changed::Configuration);
}

#[test]
fn another_configuration_with_the_same_values_ends_the_deployment() {
    let case = Case::new("seen_other_configuration");
    case.set("lp_gain", 15.0);
    let look = case.look();
    // The file differs from the one of the build before and after.
    let old = case.device.simulator().file(FINAL[1]).unwrap();
    let text = String::from_utf8(old).unwrap();
    let other = text.replace("10", "15");
    assert_ne!(other, text);
    case.device.simulator().put(FINAL[1], other.as_bytes());
    case.restart();
    assert_eq!(case.refusal(&look), Changed::Configuration);
}

#[test]
fn a_restart_before_the_first_write_counts_by_its_values() {
    let case = Case::new("seen_restart");
    let look = case.look();
    case.restart();
    assert_eq!(case.deploy(&look, |_| {}).unwrap(), Deployed::Restarted);

    let case = Case::new("seen_restart_values");
    case.set("gen_amp", 2.0);
    let look = case.look();
    case.restart();
    assert_eq!(case.refusal(&look), Changed::Parameters);
}

#[test]
fn a_restart_within_the_renames_ends_with_the_build() {
    let case = Case::on_uart("seen_restart_renames");
    case.set("gen_amp", 2.0);
    let look = case.look();
    let rename = Trigger::on(2, 6);
    case.device.simulator().inject(Fault::RestartAfter, rename);
    let mut is_told = false;
    let result = case.deploy(&look, |event| {
        is_told |= *event == Event::RestartedMeanwhile;
    });
    assert_eq!(result.unwrap(), Deployed::Restarted);
    assert!(is_told);
}

#[test]
fn a_value_written_after_a_restart_within_the_renames_is_not_dropped() {
    let case = Case::on_uart("seen_restart_value");
    let look = case.look();
    let rename = Trigger::on(2, 6);
    case.device.simulator().inject(Fault::RestartAfter, rename);
    let result = case.deploy(&look, |event| {
        if *event == Event::RestartedMeanwhile {
            case.set("gen_amp", 2.0);
        }
    });
    let failed = *result.unwrap_err();
    assert_eq!(changed(failed.reason), Changed::Parameters);
    let Left::Known(known) = failed.left else {
        panic!("{:?}", failed.left);
    };
    assert!(known.restarted && !known.is_mixture());
}
