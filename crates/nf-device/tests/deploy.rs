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
    Change, Content, Deployed, Event, Failed, KnownFile, Left, Options, Running, Step, StoredFile,
    deploy,
};
use nf_device::load::Stop;
use nf_device::observer::{Observer, Reason};
use nf_device::port::Tracked;
use nf_device::serial::Serial;
use nf_device::{Build, Failure, Port};
use nfcp::identity::LoadEnd;
use nfcp::mgmt::LogMessage;
use nfcp::simulator::{Fault, SimulatedClock, Trigger};
use nfcp::state::LoadStatus;
use nfcp::{Client, Error, SystemClock};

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
    assert_eq!(events.last(), Some(&Event::Restarting));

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
    assert!(last.is_mixture_possible() && !last.restart_requested);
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
}
