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

//! The window with the thread of the connection, on a simulated board.

use std::sync::mpsc::channel;

use nf_device::connect::{PortInfo, PortKind};
use nf_device::observer::Reason;
use nf_device::update::{Left, Refused, Updated};
use nf_dfu::simulator::Fault;
use nfcp::state::LoadStatus;

use super::paced::{Paced, Step};
use super::*;
use crate::device::update::job::{Cancelled, Ended, Unfinished, Unstarted};
use crate::device::update::state::Outcome;
use crate::device::update::{Aftermath, Assignment, Choice};
use crate::device::worker::End as Closed;
use crate::device::{Cause, Device, Link, UpdateStep};

/// Transfer in the middle of the write.
const MIDDLE: usize = 350;

/// Device of a window with the board of a case.
struct Editor {
    case: Case,
    paced: Paced,
    device: Device,
}

impl Editor {
    fn new(case: Case) -> Self {
        let paced = Paced::new(case.board.clone());
        let access = Arc::new(paced.clone());
        let device = Device::new(access, case.backups.clone(), Arc::new(|| {}));
        Self {
            case,
            paced,
            device,
        }
    }

    fn connected(case: Case) -> Self {
        let mut editor = Self::new(case);
        editor.connect();
        editor
    }

    fn connect(&mut self) {
        let port = Connector::ports(&self.case.board).unwrap().remove(0);
        self.device.connect(port);
        self.until("connection", |device| {
            matches!(device.link, Link::Connected { .. })
        });
    }

    /// Runs frames with an open window for updates until a condition holds.
    #[track_caller]
    fn until(&mut self, what: &str, is_true: impl Fn(&Device) -> bool) {
        let start = Instant::now();
        loop {
            self.device.prepare_update();
            self.device.poll();
            if is_true(&self.device) {
                return;
            }
            assert!(start.elapsed() < PATIENCE, "missing: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn update(&mut self) -> &mut Update {
        self.device.updates_mut().window()
    }

    /// Answers the question with a source, and waits until the job can start.
    #[track_caller]
    fn choose(&mut self, source: Source) {
        self.update().set_source(source);
        self.settle();
    }

    #[track_caller]
    fn settle(&mut self) {
        let backups = self.case.backups.clone();
        self.until("job", |device| match device.updates().phase() {
            Phase::Question(question) => question.job(&backups).is_ok(),
            _ => false,
        });
    }

    fn deployment(&self) -> Source {
        Source::Deployment {
            directory: self.case.deployment.clone(),
            internal: InternalFiles::Replace,
        }
    }

    #[track_caller]
    fn act(&mut self, act: Act) {
        let (step, events) = self.device.update(act);
        assert!(step.is_none() && events.is_empty(), "{act:?}");
    }

    #[track_caller]
    fn finish(&mut self) -> &End {
        self.until("end", |device| {
            matches!(device.updates().phase(), Phase::End(_))
        });
        end(self.update())
    }

    #[track_caller]
    fn start(&mut self) -> &End {
        self.act(Act::Start);
        self.finish()
    }

    #[track_caller]
    fn assert_updated(&mut self) {
        let outcome = &self.finish().outcome;
        let running = Updated::Running(LoadStatus::Complete);
        assert!(
            matches!(outcome, Outcome::Updated(updated) if *updated == running),
            "{outcome:?}"
        );
    }

    #[track_caller]
    fn until_back(&mut self) {
        self.until("device", |device| {
            matches!(device.link, Link::Connected { .. })
        });
    }

    fn build(&self) -> String {
        match &self.device.link {
            Link::Connected { board, .. } => board.state().identity.build_id.to_string(),
            _ => panic!("no connected device"),
        }
    }

    /// Returns the lines of the log at which something is missing.
    fn gaps(&self) -> Vec<String> {
        let lines = self.device.log.texts();
        lines.filter(|text| text.starts_with("-- ")).collect()
    }
}

#[test]
fn the_connection_goes_on_after_an_update_and_a_restore() {
    let mut editor = Editor::connected(Case::new("thread_whole"));
    assert!(!editor.device.updates().is_working());
    editor.choose(editor.deployment());
    editor.start();
    editor.assert_updated();
    assert!(editor.case.is_new());
    editor.until_back();
    assert_eq!(editor.build(), editor.case.new.id());
    let gaps = [
        "-- Connected --",
        "-- Firmware update --",
        "-- Connected again, log lines missed --",
    ];
    assert_eq!(editor.gaps()[..3], gaps);
    assert!(!editor.gaps().iter().any(|gap| gap.contains("Link lost")));
    let Link::Connected { board, .. } = &editor.device.link else {
        unreachable!()
    };
    assert_eq!(board.run.losses, 1);

    // The next question is about the same board with its new firmware.
    let (step, _) = editor.device.update(Act::Close);
    assert!(matches!(step, Some(UpdateStep::Close)));
    let file = editor.case.files().remove(0);
    editor.choose(Source::Backup { file });
    editor.start();
    editor.assert_updated();
    assert!(editor.case.is_old());
    assert_eq!(editor.case.files().len(), 2);
    editor.until_back();
    assert_eq!(editor.build(), editor.case.old.id());
}

/// The window that is not open costs no request.
#[test]
fn the_name_of_the_board_is_read_for_the_window_only() {
    let mut editor = Editor::new(Case::new("thread_name"));
    let has_read = |editor: &Editor| {
        let name = b"board.nfboard";
        let requests = editor.case.board.nfcp().requests();
        let mut packets = requests.iter().map(|own| own.packet.windows(name.len()));
        packets.any(|mut parts| parts.any(|part| part == name))
    };
    let port = Connector::ports(&editor.case.board).unwrap().remove(0);
    editor.device.connect(port);
    let start = Instant::now();
    let age = |device: &Device| match &device.link {
        Link::Connected { board, .. } => board.state().health.uptime,
        _ => Duration::ZERO,
    };
    while age(&editor.device) < Duration::from_secs(5) {
        assert!(start.elapsed() < PATIENCE);
        editor.device.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!has_read(&editor));
    assert!(editor.device.connected().is_none());
    editor.until("name", |device| device.connected().is_some());
    assert!(has_read(&editor));
    let connected = editor.device.connected().unwrap();
    assert_eq!(connected.name(), Some(common::board::BOARD));
}

/// The refusal and its exception outlive the gap of the connection.
#[test]
fn an_exception_is_offered_after_the_gap() {
    let case = Case::with("thread_exception", |old, _| {
        let name = format!("name \"{}\"", common::board::BOARD);
        old.edit_internal("board.nfboard", &name, "name \"Other board\"");
    });
    let mut editor = Editor::connected(case);
    editor.choose(editor.deployment());
    let refused = editor.start().refused().cloned();
    assert!(matches!(refused, Some(Refused::Board { .. })));
    assert!(editor.case.is_old());
    editor.until_back();
    editor.act(Act::Go(Way::TryAgain));
    editor.settle();
    assert_eq!(offered(editor.update()), [(Exception::BoardName, false)]);
    let question = editor.update().question_mut().unwrap();
    question.accept(Exception::BoardName, true);
    editor.start();
    editor.assert_updated();
    assert!(editor.case.is_new());
}

/// Nothing tells that the device after the gap is the one that was refused.
#[test]
fn a_device_without_an_id_has_no_exception() {
    let case = Case::new("thread_without_id");
    let nfcp = case.board.nfcp();
    nfcp.configure(|setup| setup.chip_id = Vec::new());
    let mut editor = Editor::connected(case);
    editor.choose(editor.deployment());
    let end = editor.start();
    assert!(matches!(end.refused(), Some(Refused::Port(_))));
    assert!(end.lacks_offer() && end.offer().is_none());
    editor.until_back();
    editor.act(Act::Go(Way::TryAgain));
    editor.settle();
    assert_eq!(offered(editor.update()), []);
    assert!(editor.case.is_old());
}

#[test]
fn another_chip_behind_the_port_gets_nothing() {
    let mut editor = Editor::connected(Case::new("thread_other_chip"));
    editor.choose(editor.deployment());
    let nfcp = editor.case.board.nfcp();
    nfcp.configure(|setup| setup.chip_id = vec![9; 12]);
    let refused = editor.start().refused().cloned();
    assert!(
        matches!(refused, Some(Refused::OtherChip(_))),
        "{refused:?}"
    );
    assert_eq!(editor.case.board.boot_loader_requests(), 0);
    editor.until("end of connection", |device| {
        let Link::Disconnected(Cause::Ended(end)) = &device.link else {
            return false;
        };
        matches!(end, Closed::OtherChip { .. })
    });
}

#[test]
fn a_disconnect_before_the_write_stops_the_update() {
    let mut editor = Editor::connected(Case::new("thread_disconnect"));
    editor.choose(editor.deployment());
    editor.paced.hold(Step::Request);
    editor.act(Act::Start);
    let board = editor.case.board.clone();
    editor.until("request", |device| {
        matches!(device.link, Link::Working { .. }) && board.boot_loader_requests() > 0
    });
    assert!(!editor.device.updates().is_writing());
    editor.device.disconnect();
    assert!(matches!(
        editor.device.link,
        Link::Disconnected(Cause::User)
    ));
    // AI clients do not see the rest of the job either.
    assert!(editor.device.is_private());
    editor.paced.release();
    let outcome = &editor.finish().outcome;
    let Outcome::Unfinished(Unfinished::Failed(failed)) = outcome else {
        panic!("{outcome:?}");
    };
    assert!(matches!(failed.reason, Reason::Stopped(Cancelled)));
    assert_eq!(failed.left, Left::Restarted);
    assert!(editor.case.is_old());
    // The firmware starts once its port is looked for, and needs a moment.
    Connector::ports(&editor.case.board).unwrap();
    editor.case.board.nfcp().advance(Duration::from_secs(1));
    editor.connect();
    assert_eq!(editor.build(), editor.case.old.id());
}

#[test]
fn nothing_ends_the_connection_during_the_write() {
    let mut editor = Editor::connected(Case::new("thread_write"));
    editor.choose(editor.deployment());
    editor.paced.hold(Step::Write);
    editor.act(Act::Start);
    editor.until("write", |device| device.updates().is_writing());
    let port = PortInfo {
        path: "usb1".into(),
        kind: PortKind::Other,
    };
    editor.device.disconnect();
    editor.device.connect(port);
    // The window hides, and the update goes on.
    let (step, _) = editor.device.update(Act::Close);
    assert!(matches!(step, Some(UpdateStep::Close)));
    editor.device.finish();
    assert!(matches!(editor.device.link, Link::Working { .. }));
    editor.paced.release();
    editor.assert_updated();
    editor.until_back();
    assert!(editor.case.is_new());
}

#[test]
fn a_lost_cable_ends_the_connection_and_leaves_a_repair() {
    let mut editor = Editor::connected(Case::new("thread_cable"));
    editor.choose(editor.deployment());
    editor.case.board.dfu().inject(MIDDLE, Fault::Unplug);
    let left = editor.start().left().cloned();
    assert!(matches!(left, Some(Left::Changing { .. })));
    editor.until("end of connection", |device| {
        matches!(
            device.link,
            Link::Disconnected(Cause::Ended(Closed::BootLoader))
        )
    });
    assert!(editor.device.updates().has_repair());
    editor.case.board.dfu().plug();
    editor.device.update(Act::Close);
    assert!(editor.device.updates().has_repair());

    // Without a connection, the job has a thread of its own.
    editor.act(Act::Go(Way::TryAgain));
    editor.settle();
    editor.start();
    editor.assert_updated();
    assert!(editor.case.is_new());
    assert!(!editor.device.updates().has_repair());
    editor.connect();
}

/// The new firmware can have another path.
#[test]
fn the_connection_follows_the_answer_to_another_port() {
    let mut editor = Editor::connected(Case::new("thread_port"));
    editor.choose(editor.deployment());
    let conditions = editor.case.board.conditions();
    conditions.next_port.replace(Some("usb7".to_owned()));
    editor.start();
    editor.assert_updated();
    editor.until_back();
    assert_eq!(editor.device.link.path(), Some(Path::new("usb7")));
}

#[test]
fn a_board_in_the_boot_loader_needs_no_connection() {
    let mut editor = Editor::new(Case::new("thread_look"));
    editor.case.board.press_button();
    editor.act(Act::Look);
    editor.until("board", |device| match device.updates().phase() {
        Phase::Question(question) => question.board().is_some(),
        _ => false,
    });
    editor.choose(editor.deployment());
    editor.start();
    assert!(matches!(
        editor.finish().outcome,
        Outcome::Updated(Updated::NotChecked(_))
    ));
    assert!(editor.case.is_new());
    assert!(matches!(
        editor.device.link,
        Link::Disconnected(Cause::User)
    ));
}

#[test]
fn a_job_that_no_thread_begins_has_an_end() {
    let case = Case::new("thread_dropped");
    let mut update = case.question();
    let Some(Order::Run(job, cancel)) = update.act(Act::Start, &case.backups) else {
        panic!("no job");
    };
    let (sender, reports) = channel();
    drop(Assignment::new(job, cancel, sender, Arc::new(|| {})));
    let report = reports.recv().unwrap();
    let Report::Ended(Ended::Update(Err(Unfinished::Unstarted(Unstarted::Link)))) = &report else {
        panic!("{report:?}");
    };
    update.take(report);
    assert_eq!(end(&update).ways(), [Way::TryAgain]);

    // A look has no such report: the window takes the end of the channel.
    let (sender, reports) = channel();
    let look = Assignment::new(Job::Look, Cancel::default(), sender, Arc::new(|| {}));
    assert_eq!(look.run(&case.board), Aftermath::Search);
    assert!(matches!(reports.recv(), Ok(Report::Ended(Ended::Look(_)))));
}

#[test]
fn the_directory_for_backups_is_the_one_of_the_dialog() {
    let mut editor = Editor::new(Case::new("thread_directory"));
    let (step, _) = editor.device.update(Act::Choose(Choice::Backups));
    assert!(matches!(
        step,
        Some(UpdateStep::Choose(Choice::Backups, Some(_)))
    ));
    let updates = editor.device.updates_mut();
    updates.chosen(Choice::Backups, None);
    assert_eq!(updates.backups(), editor.case.backups);
    updates.chosen(Choice::Backups, Some("/other".into()));
    assert_eq!(updates.backups(), Path::new("/other"));
}
