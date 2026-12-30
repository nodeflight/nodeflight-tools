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

//! The window with the thread that does its jobs, on a simulated board.

/// Gives the fixtures of `nfdevice` their directory, which Cargo names only for programs in the
/// directory `tests`.
macro_rules! env {
    ("CARGO_TARGET_TMPDIR") => {
        &crate::device::update::tests::scratch_root()
    };
    ($($name:tt)*) => {
        ::std::env!($($name)*)
    };
}

// Other tests of the editor have their own copy of the fixtures of its projects.
#[allow(clippy::duplicate_mod)]
#[path = "../../../../../nfdevice/tests/common/mod.rs"]
mod common;
mod connection;
#[allow(clippy::duplicate_mod)]
#[path = "../../../../tests/support/board.rs"]
mod paced;
mod run;
mod state;
mod text;
mod view;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nf_device::connect::Connector;
use nf_device::state::State;
use nf_device::update::{Event, InternalFiles};
use nfcp::Client;
use nfcp::state::ChipId;

use common::board::{Board as Simulated, Build, F446, directories};

use super::job::{Board, Exception, Source};
use super::state::{Contents, End, Phase, Question, Way};
use super::{Act, Cancel, Connected, Job, Order, Report, Update, run as run_job};

/// Time after which the read of a source counts as missed.
const PATIENCE: Duration = Duration::from_secs(60);

/// Returns a directory for files of the tests, which is in the one of the build.
fn scratch_root() -> PathBuf {
    let program = std::env::current_exe().expect("program has a path");
    let directory = program
        .ancestors()
        .nth(2)
        .expect("program is in directory of build");
    directory.with_file_name("tmp")
}

/// Board with the build `a`, and a deployment with the build `b`.
struct Case {
    old: Build,
    new: Build,
    board: Simulated,
    deployment: PathBuf,
    backups: PathBuf,
}

impl Case {
    /// The boot loader of the board tells the chip ID.
    fn new(name: &str) -> Self {
        Self::with(name, |_, _| {})
    }

    /// The boot loader of the board tells no chip ID.
    fn without_loader_id(name: &str) -> Self {
        Self::with(name, |old, new| {
            old.retarget(F446);
            new.retarget(F446);
        })
    }

    fn with(name: &str, change: impl FnOnce(&mut Build, &mut Build)) -> Self {
        let [mut old, mut new] = [(b'a', 70_000), (b'b', 18_000)].map(|(digit, size)| {
            let mut build = Build::new(digit);
            build.shrink();
            build.program_size = size;
            build
        });
        change(&mut old, &mut new);
        let name = format!("gui_update_{name}");
        let [deployment, root] = directories(&name, ["deployment", "root"]);
        new.write(&deployment);
        let board = Simulated::new(&old);
        board.know(&new);
        Self {
            old,
            new,
            board,
            deployment,
            // The job creates it.
            backups: root.join("state/backups"),
        }
    }

    /// Returns the device as the connection tells it.
    fn connected(&self) -> Connected {
        connected(&self.board)
    }

    /// Returns the question for the connected board, with the deployment and `/int` replaced.
    fn question(&self) -> Update {
        self.asking(Some(&self.connected()))
    }

    /// Returns the question without a device.
    fn unconnected(&self) -> Update {
        self.asking(None)
    }

    fn asking(&self, connected: Option<&Connected>) -> Update {
        let mut update = window();
        update.poll(connected);
        update.enter(self.deployment.clone());
        settle(&mut update);
        let files = InternalFiles::Replace;
        update.question_mut().unwrap().set_internal(files);
        update
    }

    /// Presses the start button and does the job.
    #[track_caller]
    fn start(&self, update: &mut Update) -> Vec<String> {
        self.work(update, Act::Start, |_, _| {})
    }

    #[track_caller]
    fn look(&self, update: &mut Update) -> Vec<String> {
        self.work(update, Act::Look, |_, _| {})
    }

    /// Does the job of a button. `watch` sees every event before the window. Returns the names
    /// of the events.
    #[track_caller]
    fn work(
        &self,
        update: &mut Update,
        act: Act,
        mut watch: impl FnMut(&Event, &Cancel),
    ) -> Vec<String> {
        let order = update.act(act, &self.backups);
        let Some(Order::Run(job, cancel)) = order else {
            panic!("{act:?} begins no job: {order:?}");
        };
        let mut names = Vec::new();
        run_job(&self.board, &job, &cancel, &mut |report| {
            if let Report::Event(event) = &report {
                names.push(event_name(event));
                watch(event, &cancel);
            }
            update.take(report);
        });
        names
    }

    /// Goes a way from the end to the question.
    #[track_caller]
    fn go(&self, update: &mut Update, way: Way) {
        assert!(end(update).ways().contains(&way), "{way:?}");
        assert!(update.act(Act::Go(way), &self.backups).is_none());
        settle(update);
    }

    /// Returns the backups in the order of their names.
    fn files(&self) -> Vec<PathBuf> {
        let entries = fs::read_dir(&self.backups).into_iter().flatten();
        let mut files: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
        files.sort();
        files
    }

    fn is_old(&self) -> bool {
        self.board.flash() == self.old.flash()
    }

    fn is_new(&self) -> bool {
        self.board.flash() == self.new.flash()
    }
}

fn window() -> Update {
    Update::new(Arc::new(|| {}))
}

/// Reads the device of a board as the thread with the port does.
fn connected(board: &Simulated) -> Connected {
    let (state, chip) = read_device(board);
    let name = Some(common::board::BOARD.to_owned());
    Connected::new(&state, name, chip, "usb0".into())
}

fn read_device(board: &Simulated) -> (State, Option<ChipId>) {
    let transport = Connector::open(board, Path::new("usb0")).expect("port opens");
    let mut client = Client::new(transport, board.clock());
    let mut session = client.open().expect("device answers");
    let state = State::read(&mut session).expect("device has a state");
    let chip = session.chip_id().expect("device tells its chip");
    session.close().expect("device answers");
    (state, chip)
}

/// Waits for the read of the source.
#[track_caller]
fn settle(update: &mut Update) {
    let start = Instant::now();
    while let Phase::Question(question) = update.phase()
        && let Contents::Reading(_) = question.contents()
    {
        assert!(start.elapsed() < PATIENCE, "source is read");
        std::thread::sleep(Duration::from_millis(2));
        // The device of the connection stays.
        let connected = match question.board() {
            Some(Board::Connected(connected)) => Some(connected.clone()),
            _ => None,
        };
        update.poll(connected.as_ref());
    }
}

#[track_caller]
fn question(update: &Update) -> &Question {
    match update.phase() {
        Phase::Question(question) => question,
        Phase::Working(_) => panic!("window works"),
        Phase::End(end) => panic!("window is at an end: {:?}", end.outcome),
    }
}

#[track_caller]
fn end(update: &Update) -> &End {
    match update.phase() {
        Phase::End(end) => end,
        Phase::Question(_) => panic!("window asks"),
        Phase::Working(_) => panic!("window works"),
    }
}

fn offered(update: &Update) -> Vec<(Exception, bool)> {
    let offers = question(update).offers().iter();
    offers
        .map(|offer| (offer.exception(), offer.is_accepted()))
        .collect()
}

fn event_name(event: &Event) -> String {
    let text = format!("{event:?}");
    let end = text.find(|c: char| !c.is_alphanumeric());
    text[..end.unwrap_or(text.len())].to_owned()
}

/// Returns the job of the start button without a start.
fn job(update: &mut Update, backups: &Path) -> Result<Job, String> {
    let job = question(update).job(backups)?;
    Ok(Job::Update(Box::new(job)))
}

fn backup_source(file: &Path) -> Source {
    let file = file.to_owned();
    Source::Backup { file }
}
