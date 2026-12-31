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

//! The window with the thread that deploys and restarts, on a simulated device.

/// Gives the fixtures of `nfdevice` their directory, which Cargo names only for programs in the
/// directory `tests`.
macro_rules! env {
    ("CARGO_TARGET_TMPDIR") => {
        &crate::device::deploy::tests::scratch_root()
    };
    ($($name:tt)*) => {
        ::std::env!($($name)*)
    };
}

// Other tests of the editor have their own copy of the fixtures.
#[allow(clippy::duplicate_mod)]
#[path = "../../../../../nfdevice/tests/common/mod.rs"]
mod common;
mod late;
mod lost;
mod restart;
mod run;
mod session;
mod state;
mod text;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nf_device::cancel::Request as InTime;
use nf_device::connect::{ConnectError, Connector, PortInfo, PortKind};
use nf_device::deploy::{Changed, Deployed, Event, Left};
use nfcp::param::Value;
use nfcp::simulator::SimulatedClock;
use nfcp::{Clock, Transport};

use common::{Device as Simulated, EmptyBus, Held, Project};

use super::state::{Cause, Deployments, Dropped, End, Outcome, Phase, Question};
use super::{Confirmed, Source, Unfinished, Unstarted};
use crate::device::worker::{End as Closed, Run};
use crate::device::{Board, Cause as Reason, Contents, Device, Link};

/// Real time after which a condition counts as missed.
const PATIENCE: Duration = Duration::from_secs(60);
/// Real time of a wait of the simulation. Without any, the thread would send states faster than
/// the window takes them.
const PACE: Duration = Duration::from_micros(50);

/// Requests, by class and operation.
const RESET: (u8, u8) = (0, 4);
const READ: (u8, u8) = (2, 3);
const WRITE: (u8, u8) = (2, 4);
const RENAME: (u8, u8) = (2, 6);
const CHECKSUM: (u8, u8) = (2, 9);
const SET: (u8, u8) = (5, 3);

/// Files of the build that a deployment has to write.
const DIFFERENT: usize = 3;

/// Returns a directory for files of the tests, which is in the one of the build.
fn scratch_root() -> PathBuf {
    let program = std::env::current_exe().expect("program has a path");
    let directory = program
        .ancestors()
        .nth(2)
        .expect("program is in directory of build");
    directory.with_file_name("tmp")
}

/// Work of the test once the device has got a request, before the thread has the answer.
struct Hook {
    /// Any operation without one.
    operation: Option<(u8, u8)>,
    /// Further requests to wait for, this one included.
    count: usize,
    act: Box<dyn FnOnce() + Send>,
}

/// Computer with a simulated device. Clones refer to the same one.
#[derive(Clone)]
struct Site {
    device: Simulated,
    hook: Arc<Mutex<Option<Hook>>>,
}

/// Thread that a request holds.
struct Stopped {
    reached: Receiver<()>,
    release: Sender<()>,
}

impl Stopped {
    /// Waits until the device has got the request.
    #[track_caller]
    fn wait(&self) {
        self.reached
            .recv_timeout(PATIENCE)
            .expect("thread sends request");
    }

    fn release(self) {
        self.release.send(()).expect("thread waits");
    }
}

impl Site {
    fn at(&self, operation: Option<(u8, u8)>, count: usize, act: impl FnOnce() + Send + 'static) {
        let act = Box::new(act);
        let hook = Hook {
            operation,
            count,
            act,
        };
        *self.hook.lock().unwrap() = Some(hook);
    }

    /// Stops the thread at the request `count` of an operation from now on.
    fn stop_at(&self, operation: Option<(u8, u8)>, count: usize) -> Stopped {
        let (tell, reached) = channel();
        let (release, released) = channel();
        self.at(operation, count, move || {
            let _ = tell.send(());
            let _ = released.recv();
        });
        Stopped { reached, release }
    }

    /// Calls the hook when its request is among those since `start`.
    fn notice(&self, start: usize) {
        let mut hook = self.hook.lock().unwrap();
        let Some(own) = &mut *hook else {
            return;
        };
        for operation in self.device.operations(start) {
            if own.operation.is_none_or(|wanted| wanted == operation) {
                own.count -= 1;
            }
            if own.count == 0 {
                let own = hook.take();
                drop(hook);
                return own.into_iter().for_each(|own| (own.act)());
            }
        }
    }
}

struct SiteWire {
    inner: common::Wire,
    site: Site,
}

impl Transport for SiteWire {
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let count = self.inner.read(buffer, timeout)?;
        if count == 0 {
            thread::sleep(PACE);
        }
        Ok(count)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let is_hooked = self.site.hook.lock().unwrap().is_some();
        if !is_hooked {
            return self.inner.write(bytes);
        }
        let start = self.site.device.simulator().requests().len();
        self.inner.write(bytes)?;
        self.site.notice(start);
        Ok(())
    }

    fn reopen(&mut self) -> io::Result<()> {
        self.inner.reopen()
    }
}

struct SiteClock(SimulatedClock);

impl Clock for SiteClock {
    fn now(&self) -> Duration {
        self.0.now()
    }

    fn sleep(&self, duration: Duration) {
        thread::sleep(PACE);
        self.0.sleep(duration);
    }
}

impl Connector for Site {
    type Transport = SiteWire;
    type Clock = SiteClock;
    type Bus = EmptyBus;

    fn open(&self, port: &Path) -> Result<SiteWire, ConnectError> {
        Ok(SiteWire {
            inner: Connector::open(&self.device, port)?,
            site: self.clone(),
        })
    }

    fn ports(&self) -> Result<Vec<PortInfo>, ConnectError> {
        Connector::ports(&self.device)
    }

    fn clock(&self) -> SiteClock {
        SiteClock(Connector::clock(&self.device))
    }

    fn bus(&self) -> EmptyBus {
        EmptyBus
    }

    fn usb_serial(&self, port: &Path) -> Option<String> {
        Connector::usb_serial(&self.device, port)
    }

    fn ports_of(&self, serial: &str) -> Vec<PathBuf> {
        Connector::ports_of(&self.device, serial)
    }
}

/// Window with a device that runs the build `old`, and a project with the build `new`.
struct Window {
    site: Site,
    device: Device,
    source: Source,
    project: Project,
    old: Held,
    new: Held,
}

impl Window {
    /// Connects the device.
    fn new(name: &str) -> Self {
        let project = Project::new(&format!("gui_deploy_{name}"));
        let simulated = Simulated::running(&project);
        let simulator = simulated.simulator();
        simulator.configure(|setup| setup.chip_id = vec![0xa1, 0xb2]);
        let old = project.built();
        project.edit("variables.nfvars", "lp_gain 10.0", "lp_gain 20.0");
        project.edit("system.nfgraph", "frequency=1000", "frequency=500");
        let new = project.build().built();
        let pairs = old.iter().zip(&new);
        assert_eq!(pairs.filter(|(old, new)| old != new).count(), DIFFERENT);
        let site = Site {
            device: simulated,
            hook: Arc::default(),
        };
        let access = Arc::new(site.clone());
        let device = Device::new(access, "/backups".into(), Arc::new(|| {}));
        let mut window = Self {
            source: source(&project),
            site,
            device,
            project,
            old,
            new,
        };
        window.connect();
        window
    }

    fn connect(&mut self) {
        self.device.connect(PortInfo {
            path: "sim".into(),
            kind: PortKind::Other,
        });
        self.until_back();
    }

    /// Runs frames until a condition holds.
    #[track_caller]
    fn until(&mut self, what: &str, is_true: impl Fn(&Device) -> bool) {
        let start = Instant::now();
        loop {
            self.device.poll();
            if is_true(&self.device) {
                return;
            }
            assert!(start.elapsed() < PATIENCE, "missing: {what}");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[track_caller]
    fn until_back(&mut self) {
        self.until("device", |device| {
            matches!(device.link, Link::Connected { .. })
        });
    }

    /// Runs frames until the device has told several states more.
    #[track_caller]
    fn pass(&mut self) {
        self.until_back();
        let start = self.simulator().clock().now();
        let clock = self.simulator().clock();
        self.until("time", |_| clock.now() > start + Duration::from_secs(10));
        self.until_back();
    }

    fn simulator(&self) -> &nfcp::simulator::Simulator {
        self.site.device.simulator()
    }

    fn set(&self, value: f32) {
        self.simulator()
            .set_parameter("gen_amp", Value::Float(value));
    }

    fn unplug(&self) {
        self.site.device.unplug(Some(0));
    }

    fn plug(&self) {
        self.site.device.unplug(None);
    }

    fn requests(&self) -> usize {
        self.simulator().requests().len()
    }

    fn count(&self, start: usize, operation: (u8, u8)) -> usize {
        let operations = self.site.device.operations(start).into_iter();
        operations.filter(|own| *own == operation).count()
    }

    /// Checks that the device was not changed since a request, and has not restarted.
    #[track_caller]
    fn assert_untouched(&self, (start, restarts): (usize, u32)) {
        for operation in [WRITE, RENAME, RESET, SET] {
            assert_eq!(self.count(start, operation), 0, "{operation:?}");
        }
        assert_eq!(self.simulator().restarts(), restarts);
        assert!(self.has_old());
    }

    /// Returns the present place for [`assert_untouched`](Self::assert_untouched).
    fn mark(&self) -> (usize, u32) {
        (self.requests(), self.simulator().restarts())
    }

    fn has_old(&self) -> bool {
        self.site.device.holds(&self.old)
    }

    fn has_new(&self) -> bool {
        self.site.device.holds(&self.new)
    }

    /// Looks at the device for a deployment.
    #[track_caller]
    fn ask(&mut self) {
        self.device.open_deployment(self.source.clone()).unwrap();
        self.until_question();
    }

    /// Looks at the device for a restart.
    #[track_caller]
    fn ask_restart(&mut self) {
        self.device.open_restart(Some(&self.source)).unwrap();
        self.until_question();
    }

    #[track_caller]
    fn until_question(&mut self) {
        self.until("question", |device| {
            if let Phase::Ended(end) = device.deployments().phase() {
                panic!("{:?}", end.outcome());
            }
            matches!(device.deployments().phase(), Phase::Question(_))
        });
    }

    fn start(&mut self) -> Confirmed {
        self.device.start_deployment(Some(&self.source))
    }

    /// Starts what the question asks.
    #[track_caller]
    fn begin(&mut self) {
        assert_eq!(self.start(), Confirmed::Started);
        assert!(self.device.deployments().is_working());
    }

    #[track_caller]
    fn finish(&mut self) -> &Outcome {
        self.until("end", |device| {
            matches!(device.deployments().phase(), Phase::Ended(_))
        });
        self.outcome()
    }

    #[track_caller]
    fn outcome(&self) -> &Outcome {
        match self.device.deployments().phase() {
            Phase::Ended(end) => End::outcome(end),
            _ => panic!("no end"),
        }
    }

    #[track_caller]
    fn question(&self) -> &Question {
        match self.device.deployments().phase() {
            Phase::Question(question) => question,
            _ => panic!("no question"),
        }
    }

    /// Checks that a question names a difference.
    #[track_caller]
    fn assert_changed(&self, expected: &Changed) -> &Left {
        match self.question().cause() {
            Cause::Changed { changed, left } => {
                assert_eq!(changed, expected);
                left
            }
            cause => panic!("{cause:?}"),
        }
    }

    #[track_caller]
    fn assert_deployed(&mut self) {
        let outcome = self.finish();
        let is_done = matches!(outcome, Outcome::Deployed { deployed, .. }
            if *deployed == Deployed::Restarted);
        assert!(is_done, "{outcome:?}");
        assert!(self.has_new());
    }

    #[track_caller]
    fn assert_unstarted(&mut self, expected: Unstarted) {
        let outcome = self.finish();
        let is_expected = matches!(outcome, Outcome::Unfinished {
            unfinished: Unfinished::Unstarted(unstarted),
            events,
        } if *unstarted == expected && events.is_empty());
        assert!(is_expected, "{outcome:?}");
    }

    #[track_caller]
    fn connected(&self) -> (&Board, &Contents) {
        match &self.device.link {
            Link::Connected {
                board, contents, ..
            } => (board, contents),
            _ => panic!("no connected device"),
        }
    }

    fn run(&self) -> Run {
        self.connected().0.run.clone()
    }

    /// Returns the lines of the log at which something is missing.
    fn gaps(&self) -> Vec<String> {
        let lines = self.device.log.texts();
        lines.filter(|text| text.starts_with("-- ")).collect()
    }
}

/// Reads the output of a project.
fn source(project: &Project) -> Source {
    let build = nf_device::Build::read(Path::new(&project.out())).expect("build is valid");
    Source {
        build: Arc::new(build),
        catalog: project.root.join("catalog"),
    }
}

const CONNECTED: &str = "-- Connected --";
const DEPLOYMENT: &str = "-- Deployment --";
const RESTARTED: &str = "-- Device restarted, first log lines missed --";
const RECONNECTED: &str = "-- Connected again, log lines missed --";
