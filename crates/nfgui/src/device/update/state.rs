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

//! State of the window, from the question to the end.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use nf_device::Failure;
use nf_device::cancel::{Cancel, Request};
use nf_device::observer::{Progress, Reason};
use nf_device::update::{Event, InternalFiles, Left, LoaderChip, Refused, Updated};
use nfcp::state::LoadStatus;

use super::job::{
    self, Board, Cancelled, Chip, Connected, Ended, Exception, Interrupted, Job, Report, Source,
    Summary, Unfinished, UpdateJob,
};
use crate::guard::Guard;
use crate::host::Wake;

/// Window for the update of a board.
pub struct Update {
    phase: Phase,
    /// Time after a change of what the start button does.
    fresh: Guard,
    wake: Wake,
}

pub enum Phase {
    Question(Question),
    Working(Working),
    End(End),
}

/// What the user chooses for an update.
pub struct Question {
    subject: Subject,
    source: Source,
    contents: Contents,
    writes_backup: bool,
}

/// Board of a question, with the refusals of the content on it that the user can accept.
enum Subject {
    Missing,
    /// Device of a connection that is lost. The offers wait for it. They are not shown, and no
    /// job gets them.
    Away(Connected, Vec<Offer>),
    Present(Board, Vec<Offer>),
}

/// What is known of the content of the source.
pub enum Contents {
    /// The source has no absolute path.
    Unread,
    Reading(Receiver<Result<Summary, Vec<String>>>),
    Read(Summary),
    /// Messages of the check.
    Unusable(Vec<String>),
}

/// Refusal of a check that the user can accept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    reason: Refused,
    exception: Exception,
    /// Content that was refused.
    summary: Summary,
    is_accepted: bool,
}

/// Job that runs, or that the thread has not begun yet.
pub struct Working {
    pub task: Task,
    question: Question,
    events: Vec<Event>,
    /// Progress since the last event.
    progress: Option<Progress>,
    cancel: Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    Look,
    Update,
}

/// Job that has ended, except for a look that has found a board.
pub struct End {
    question: Question,
    events: Vec<Event>,
    pub outcome: Outcome,
}

#[derive(Debug)]
pub enum Outcome {
    Look(Reason<Cancelled>),
    Updated(Updated),
    Unfinished(Unfinished),
    /// The thread has ended without a report.
    Lost(Task),
}

/// Way on after an end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Back to the question.
    TryAgain,
    /// To the question, with the backup of the update as its source.
    RestoreBackup,
    /// Looks at the board in the boot loader.
    Look,
}

/// Path that a dialog of the system asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Deployment,
    Backup,
    /// Directory for the backups, which the owner of the window keeps.
    Backups,
}

/// What the user does with a button of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Start,
    Look,
    Cancel,
    /// Leaves the board in the boot loader for the one of the connection.
    LeaveBoard,
    Choose(Choice),
    Go(Way),
    Close,
}

impl Act {
    /// Returns whether the button begins a job.
    pub fn begins_job(self) -> bool {
        match self {
            Self::Start | Self::Look | Self::Go(Way::Look) => true,
            Self::Cancel
            | Self::LeaveBoard
            | Self::Choose(_)
            | Self::Go(Way::TryAgain | Way::RestoreBackup)
            | Self::Close => false,
        }
    }
}

/// What the owner of the window does for an [`Act`].
#[derive(Debug)]
pub enum Order {
    /// Gives the job to the thread with the port.
    Run(Job, Cancel),
    /// Asks for a path. The dialog starts in the directory.
    Choose(Choice, Option<PathBuf>),
    /// Hides the window.
    Close,
}

impl Update {
    /// Opens the question without a board. `wake` asks for a frame.
    pub fn new(wake: Wake) -> Self {
        Self {
            phase: Phase::Question(Question::new()),
            fresh: Guard::Unseen,
            wake,
        }
    }

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    /// Returns the question for a change of its answers; `None` in another phase.
    pub fn question_mut(&mut self) -> Option<&mut Question> {
        match &mut self.phase {
            Phase::Question(question) => Some(question),
            Phase::Working(_) | Phase::End(_) => None,
        }
    }

    /// Returns whether a job runs, which needs the port.
    pub fn is_working(&self) -> bool {
        matches!(self.phase, Phase::Working(_))
    }

    /// Asks a job to stop. Returns `false` when one goes on to its end.
    pub fn stop(&self) -> bool {
        match &self.phase {
            Phase::Working(working) => working.cancel.cancel() == Request::InTime,
            Phase::Question(_) | Phase::End(_) => true,
        }
    }

    /// Returns whether an end of the program can leave a board without a firmware that
    /// starts.
    pub fn is_writing(&self) -> bool {
        matches!(&self.phase, Phase::Working(working) if working.is_writing())
    }

    /// Returns whether the memory has the only description of a board that needs a repair.
    pub fn has_repair(&self) -> bool {
        match &self.phase {
            Phase::Question(question) => question.is_repair(),
            Phase::Working(working) => working.question.is_repair(),
            Phase::End(end) => end.needs_repair(),
        }
    }

    /// Follows the connection and the read of the source. Comes once per frame, before the
    /// window is shown. `connected` is the device that answers now.
    pub fn poll(&mut self, connected: Option<&Connected>) {
        let Phase::Question(question) = &mut self.phase else {
            return;
        };
        let has_changed = question.follow(connected) | question.poll();
        if has_changed {
            self.fresh = Guard::Unseen;
        }
    }

    /// Begins a frame that the user sees. Returns whether a click on the start button is
    /// meant for what the button does now.
    pub fn begin(&mut self, now: f64) -> bool {
        self.fresh.begin(now);
        !self.fresh.is_on()
    }

    /// Ends a frame. `is_held` tells of a button of the pointer that is down. Returns the time
    /// until the start button takes a click.
    pub fn end(&mut self, now: f64, is_held: bool) -> Option<f64> {
        self.fresh.end(is_held);
        self.fresh.rest(now)
    }

    /// Takes the entry for the directory of a build or for a backup file.
    pub fn enter(&mut self, path: PathBuf) {
        let wake = self.wake.clone();
        if let Some(question) = self.question_mut() {
            question.enter(path, wake);
            self.fresh = Guard::Unseen;
        }
    }

    /// Changes the kind of the source. The path of the other kind is gone.
    pub fn set_source(&mut self, source: Source) {
        let wake = self.wake.clone();
        if let Some(question) = self.question_mut() {
            question.set_source(source, wake);
            self.fresh = Guard::Unseen;
        }
    }

    /// Takes the answer of the dialog for a source; `None` after a cancel.
    pub fn chosen(&mut self, choice: Choice, path: Option<PathBuf>) {
        let source = self.question_mut().map(|question| question.source());
        // The user can have changed the kind while the dialog was open.
        let is_wanted = matches!(
            (choice, source),
            (Choice::Deployment, Some(Source::Deployment { .. }))
                | (Choice::Backup, Some(Source::Backup { .. }))
        );
        if let Some(path) = path.filter(|_| is_wanted) {
            self.enter(path);
        }
    }

    /// Carries out what the user does. `backups` is the directory for the backups.
    pub fn act(&mut self, act: Act, backups: &Path) -> Option<Order> {
        match act {
            Act::Start => self.start(backups),
            Act::Look | Act::Go(Way::Look) => self.look(),
            Act::Cancel => {
                self.stop();
                None
            }
            Act::LeaveBoard => {
                if let Some(question) = self.question_mut() {
                    question.set_board(None);
                    self.fresh = Guard::Unseen;
                }
                None
            }
            Act::Choose(choice) => {
                let path = match (choice, self.question_mut()) {
                    (Choice::Backups, _) => backups.to_owned(),
                    (Choice::Deployment | Choice::Backup, question) => {
                        question?.source.path().to_owned()
                    }
                };
                let mut existing = path.ancestors().filter(|path| path.is_absolute());
                let start = existing.find(|path| path.is_dir()).map(Path::to_owned);
                Some(Order::Choose(choice, start))
            }
            Act::Go(Way::TryAgain) => {
                self.leave_end(None);
                None
            }
            Act::Go(Way::RestoreBackup) => {
                if let Phase::End(end) = &self.phase
                    && let Some(backup) = end.backup().map(Path::to_owned)
                {
                    self.leave_end(Some(backup));
                }
                None
            }
            Act::Close => {
                self.close();
                Some(Order::Close)
            }
        }
    }

    /// Takes note that the window closes. A job that has not begun to write stops at its next
    /// event, and every other one goes on. A board that needs a repair stays.
    pub fn close(&mut self) {
        match &self.phase {
            Phase::Working(_) => {
                self.stop();
            }
            Phase::Question(question) if question.is_repair() => {}
            Phase::End(end) if end.needs_repair() => {}
            Phase::Question(_) | Phase::End(_) => self.go(Phase::Question(Question::new())),
        }
    }

    /// Begins a new question in place of an update that has ended well. Any other end stays, as
    /// the user can have to act on it.
    pub fn renew(&mut self) {
        if let Phase::End(End {
            outcome: Outcome::Updated(Updated::Running(LoadStatus::Complete)),
            ..
        }) = &self.phase
        {
            self.go(Phase::Question(Question::new()));
        }
    }

    /// Takes a report of the thread. One without a job has no meaning.
    pub fn take(&mut self, report: Report) {
        let Phase::Working(working) = &mut self.phase else {
            return;
        };
        match report {
            Report::Event(event) => {
                working.events.push(event);
                working.progress = None;
            }
            Report::Progress(progress) => working.progress = Some(progress),
            Report::Ended(ended) => self.finish(Some(ended)),
        }
    }

    /// Takes note that the thread has ended. Without the report of its end, the state of the
    /// board is not known.
    pub fn lose(&mut self) {
        self.finish(None);
    }

    fn finish(&mut self, ended: Option<Ended>) {
        let Some(Working {
            task,
            mut question,
            events,
            ..
        }) = self.take_working()
        else {
            return;
        };
        let outcome = match ended {
            None => Outcome::Lost(task),
            Some(Ended::Look(Ok(looked))) => {
                question.set_board(Some(Board::Looked(*looked)));
                question.read(self.wake.clone());
                return self.go(Phase::Question(question));
            }
            Some(Ended::Look(Err(reason))) => Outcome::Look(reason),
            Some(Ended::Update(Ok(updated))) => Outcome::Updated(updated),
            Some(Ended::Update(Err(mut unfinished))) => {
                if let Unfinished::Failed(failed) = &mut unfinished
                    && let Some(repair) = failed.repair.take()
                {
                    let name = events.iter().rev().find_map(|event| match event {
                        Event::Device { board, .. } => board.clone(),
                        _ => None,
                    });
                    let before = question.board();
                    let interrupted = Board::Interrupted(Interrupted {
                        name: name.or_else(|| before?.name().map(str::to_owned)),
                        port: before.and_then(Board::port).map(Path::to_owned),
                        repair: Arc::new(repair),
                    });
                    question.interrupt(interrupted);
                }
                Outcome::Unfinished(unfinished)
            }
        };
        self.go(Phase::End(End {
            question,
            events,
            outcome,
        }));
    }

    fn go(&mut self, phase: Phase) {
        self.phase = phase;
        self.fresh = Guard::Unseen;
    }

    fn take_working(&mut self) -> Option<Working> {
        match std::mem::replace(&mut self.phase, Phase::Question(Question::new())) {
            Phase::Working(working) => Some(working),
            phase => {
                self.phase = phase;
                None
            }
        }
    }

    /// Takes the question out of a phase without a job.
    fn take_question(&mut self) -> Option<Question> {
        match std::mem::replace(&mut self.phase, Phase::Question(Question::new())) {
            Phase::Question(question) | Phase::End(End { question, .. }) => Some(question),
            phase @ Phase::Working(_) => {
                self.phase = phase;
                None
            }
        }
    }

    fn work(&mut self, question: Question, task: Task) -> Cancel {
        let cancel = Cancel::new();
        self.go(Phase::Working(Working {
            task,
            question,
            events: Vec::new(),
            progress: None,
            cancel: cancel.clone(),
        }));
        cancel
    }

    fn start(&mut self, backups: &Path) -> Option<Order> {
        let job = self.question_mut()?.job(backups).ok()?;
        let question = self.take_question()?;
        let cancel = self.work(question, Task::Update);
        Some(Order::Run(Job::Update(Box::new(job)), cancel))
    }

    fn look(&mut self) -> Option<Order> {
        let question = self.take_question()?;
        let cancel = self.work(question, Task::Look);
        Some(Order::Run(Job::Look, cancel))
    }

    /// Goes from the end back to the question, with a backup in place of the source if there
    /// is one.
    fn leave_end(&mut self, backup: Option<PathBuf>) {
        let offer = match &self.phase {
            Phase::End(end) => end.offer(),
            Phase::Question(_) | Phase::Working(_) => return,
        };
        let Some(mut question) = self.take_question() else {
            return;
        };
        // A repair goes on with the exceptions of its update: the same board gets the same
        // content.
        if let Some(offer) = offer {
            question.offer(offer);
        }
        let wake = self.wake.clone();
        match backup {
            Some(file) => question.set_source(Source::Backup { file }, wake),
            // The content can have changed since.
            None => question.read(wake),
        }
        self.go(Phase::Question(question));
    }
}

impl Question {
    fn new() -> Self {
        Self {
            subject: Subject::Missing,
            source: Source::Deployment {
                directory: PathBuf::new(),
                internal: InternalFiles::Keep,
            },
            contents: Contents::Unread,
            writes_backup: true,
        }
    }

    pub fn board(&self) -> Option<&Board> {
        match &self.subject {
            Subject::Present(board, _) => Some(board),
            Subject::Missing | Subject::Away(..) => None,
        }
    }

    pub fn source(&self) -> &Source {
        &self.source
    }

    pub fn contents(&self) -> &Contents {
        &self.contents
    }

    /// Returns the refusals of the content on the board that is there.
    pub fn offers(&self) -> &[Offer] {
        match &self.subject {
            Subject::Present(_, offers) => offers,
            Subject::Missing | Subject::Away(..) => &[],
        }
    }

    /// Keeps the offers that `is_valid`, also those of a device that is away.
    fn retain_offers(&mut self, is_valid: impl FnMut(&Offer) -> bool) {
        match &mut self.subject {
            Subject::Missing => {}
            Subject::Away(_, offers) | Subject::Present(_, offers) => offers.retain(is_valid),
        }
    }

    /// Puts an offer in place of the one for the same exception.
    fn offer(&mut self, offer: Offer) {
        self.retain_offers(|own| own.exception != offer.exception);
        if let Subject::Present(_, offers) = &mut self.subject {
            offers.push(offer);
        }
    }

    pub fn writes_backup(&self) -> bool {
        self.writes_backup
    }

    pub fn set_backup(&mut self, is_on: bool) {
        self.writes_backup = is_on;
    }

    /// Chooses the files of `/int` for a deployment. A backup has its own.
    pub fn set_internal(&mut self, files: InternalFiles) {
        if let Source::Deployment { internal, .. } = &mut self.source {
            *internal = files;
        }
    }

    /// Accepts the refusal of an offer, or takes that back.
    pub fn accept(&mut self, exception: Exception, is_accepted: bool) {
        if let Subject::Present(_, offers) = &mut self.subject
            && let Some(offer) = offers.iter_mut().find(|own| own.exception == exception)
        {
            offer.is_accepted = is_accepted;
        }
    }

    pub fn is_repair(&self) -> bool {
        matches!(self.board(), Some(Board::Interrupted(_)))
    }

    fn accepted(&self) -> Vec<Exception> {
        let accepted = self.offers().iter().filter(|offer| offer.is_accepted);
        accepted.map(|offer| offer.exception).collect()
    }

    /// Puts a board in place of the present one.
    fn set_board(&mut self, board: Option<Board>) {
        self.subject = board.map_or(Subject::Missing, |board| {
            Subject::Present(board, Vec::new())
        });
    }

    /// Puts the board in its state after a failed update. It is the same one with the same
    /// content, so the offers stay.
    fn interrupt(&mut self, board: Board) {
        let offers = match std::mem::replace(&mut self.subject, Subject::Missing) {
            Subject::Present(_, offers) => offers,
            Subject::Missing | Subject::Away(..) => Vec::new(),
        };
        self.subject = Subject::Present(board, offers);
    }

    /// Takes the device of the connection, unless the question is for a board in the boot
    /// loader. Returns whether it is another one.
    fn follow(&mut self, connected: Option<&Connected>) -> bool {
        let is_same = match &self.subject {
            Subject::Missing | Subject::Away(..) => connected.is_none(),
            Subject::Present(Board::Connected(own), _) => Some(own) == connected,
            Subject::Present(Board::Looked(_) | Board::Interrupted(_), _) => true,
        };
        if is_same {
            return false;
        }
        let known = match std::mem::replace(&mut self.subject, Subject::Missing) {
            Subject::Away(own, offers) | Subject::Present(Board::Connected(own), offers) => {
                Some((own, offers))
            }
            Subject::Missing | Subject::Present(..) => None,
        };
        self.subject = match (connected, known) {
            (None, Some((own, offers))) => Subject::Away(own, offers),
            (None, None) => Subject::Missing,
            (Some(connected), known) => {
                let offers = known.map_or_else(Vec::new, |(own, mut offers)| {
                    offers.retain(|offer| offer.holds_for(&own, connected));
                    offers
                });
                Subject::Present(Board::Connected(connected.clone()), offers)
            }
        };
        true
    }

    fn enter(&mut self, path: PathBuf, wake: Wake) {
        let source = match &self.source {
            Source::Deployment { internal, .. } => Source::Deployment {
                directory: path,
                internal: *internal,
            },
            Source::Backup { .. } => Source::Backup { file: path },
        };
        self.set_source(source, wake);
    }

    fn set_source(&mut self, source: Source, wake: Wake) {
        self.source = source;
        self.retain_offers(|_| false);
        self.read(wake);
    }

    /// Reads the source in a thread of its own, for the question. The port has no part in it.
    fn read(&mut self, wake: Wake) {
        if !self.source.path().is_absolute() {
            self.contents = Contents::Unread;
            return;
        }
        let source = self.source.clone();
        let (sender, summary) = channel();
        thread::spawn(move || {
            let read = job::read(&source, &[]);
            let summary = read.map(|(_, summary)| summary);
            // The question can have another source by now.
            let _ = sender.send(summary.map_err(|unusable| unusable.messages()));
            wake();
        });
        self.contents = Contents::Reading(summary);
    }

    /// Takes the content that was read. Returns whether it is new.
    fn poll(&mut self) -> bool {
        let Contents::Reading(summary) = &self.contents else {
            return false;
        };
        self.contents = match summary.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Contents::Unusable(vec![
                "[update error]: Read of source ended early".to_owned(),
            ]),
            Ok(Err(messages)) => Contents::Unusable(messages),
            Ok(Ok(summary)) => {
                self.retain_offers(|offer| offer.summary == summary);
                Contents::Read(summary)
            }
        };
        true
    }

    /// Returns the job for the answers, or why there is none.
    pub fn job(&self, backups: &Path) -> Result<UpdateJob, String> {
        let error = |headline: &str| Err(headline.to_owned());
        let Some(board) = self.board() else {
            return error("No connected device, and no board in boot loader");
        };
        if let Board::Looked(looked) = board
            && let LoaderChip::Unreadable(_) = looked.chip()
        {
            return error("Boot loader does not tell chip ID, so board cannot be compared");
        }
        let summary = match &self.contents {
            Contents::Read(summary) => summary.clone(),
            Contents::Reading(_) => return error("Source is being read"),
            Contents::Unusable(_) => return error("Source cannot be used"),
            Contents::Unread if self.source.path().as_os_str().is_empty() => {
                return error(match self.source {
                    Source::Deployment { .. } => "No output directory of firmware build",
                    Source::Backup { .. } => "No backup file",
                });
            }
            Contents::Unread => return error("Path of source is not absolute"),
        };
        if self.writes_backup && !backups.is_absolute() {
            return error("Directory for backup has no absolute path");
        }
        Ok(UpdateJob {
            board: board.clone(),
            source: self.source.clone(),
            summary,
            accepted: self.accepted(),
            backups: self.writes_backup.then(|| backups.to_owned()),
        })
    }
}

impl Offer {
    /// Returns whether the refusal of a content on the device `before` is one of the device
    /// `now` as well. Nothing recognises a device without a chip ID.
    fn holds_for(&self, before: &Connected, now: &Connected) -> bool {
        let is_same_chip = matches!(before.chip(), Chip::Id(_)) && before.chip() == now.chip();
        is_same_chip
            && match self.exception {
                Exception::BoardName => before.name() == now.name(),
                Exception::Port => before.port() == now.port(),
                Exception::ChipOfBackup => true,
            }
    }

    pub fn reason(&self) -> &Refused {
        &self.reason
    }

    pub fn exception(&self) -> Exception {
        self.exception
    }

    pub fn is_accepted(&self) -> bool {
        self.is_accepted
    }
}

impl Working {
    pub fn board(&self) -> Option<&Board> {
        self.question.board()
    }

    pub fn events(&self) -> &[Event] {
        &self.events
    }

    pub fn progress(&self) -> Option<&Progress> {
        self.progress.as_ref()
    }

    /// Returns whether the change of the flash has begun. The cable has to stay in from then
    /// on.
    pub fn is_writing(&self) -> bool {
        let mut events = self.events.iter();
        events.any(|event| matches!(event, Event::Writing { .. }))
    }

    /// Returns whether a request to stop can still be in time. Without a write, the board has
    /// the content already and starts it.
    pub fn can_stop(&self) -> bool {
        let mut events = self.events.iter();
        !events.any(|event| matches!(event, Event::Writing { .. } | Event::FlashUnchanged))
    }

    /// Returns whether the user has asked for a stop in time.
    pub fn is_stopping(&self) -> bool {
        self.cancel.is_due()
    }
}

impl End {
    pub fn board(&self) -> Option<&Board> {
        self.question.board()
    }

    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// Returns the last known state of the board; `None` when the job tells none.
    pub fn left(&self) -> Option<&Left> {
        match &self.outcome {
            Outcome::Unfinished(Unfinished::Failed(failed)) => Some(&failed.left),
            Outcome::Unfinished(Unfinished::Unstarted(_))
            | Outcome::Look(_)
            | Outcome::Updated(_)
            | Outcome::Lost(_) => None,
        }
    }

    /// Returns the refusal that has ended the job.
    pub fn refused(&self) -> Option<&Refused> {
        let reason = match &self.outcome {
            Outcome::Unfinished(Unfinished::Failed(failed)) => &failed.reason,
            Outcome::Look(reason) => reason,
            Outcome::Unfinished(Unfinished::Unstarted(_))
            | Outcome::Updated(_)
            | Outcome::Lost(_) => return None,
        };
        match reason {
            Reason::Failed(Failure::Update(refused)) => Some(refused),
            Reason::Failed(_) | Reason::Stopped(Cancelled) => None,
        }
    }

    /// Returns whether the refusal has an exception that the window cannot offer: nothing tells
    /// that the device after the gap of the connection is the one before it.
    pub fn lacks_offer(&self) -> bool {
        let has_exception = self.refused().and_then(Exception::of).is_some();
        has_exception && self.is_unknown_after_gap()
    }

    fn is_unknown_after_gap(&self) -> bool {
        matches!(self.board(), Some(Board::Connected(own)) if *own.chip() == Chip::WithoutId)
    }

    /// Returns the exception from the refusal that the question can offer.
    pub fn offer(&self) -> Option<Offer> {
        if self.question.is_repair() || self.is_unknown_after_gap() {
            return None;
        }
        let Contents::Read(summary) = &self.question.contents else {
            return None;
        };
        let reason = self.refused()?.clone();
        Some(Offer {
            exception: Exception::of(&reason)?,
            reason,
            summary: summary.clone(),
            is_accepted: false,
        })
    }

    /// Returns the backup that a repair can bring back.
    fn backup(&self) -> Option<&Path> {
        let recovery = match self.left()? {
            Left::Changing { recovery, .. } | Left::Mute(recovery) | Left::Started(recovery) => {
                recovery
            }
            Left::Absent
            | Left::Silent
            | Left::Running
            | Left::Refused { .. }
            | Left::Requested { .. }
            | Left::BootLoader { .. }
            | Left::Unanswered { .. }
            | Left::Restarted
            | Left::Complete => return None,
        };
        let backup = recovery.backup.as_deref()?;
        let is_source = matches!(&self.question.source, Source::Backup { file } if file == backup);
        (self.question.is_repair() && !is_source).then_some(backup)
    }

    /// Returns whether the board still needs its repair.
    fn needs_repair(&self) -> bool {
        self.question.is_repair() && !matches!(self.outcome, Outcome::Updated(_))
    }

    /// Returns the ways that can work.
    pub fn ways(&self) -> Vec<Way> {
        let is_repair = self.question.is_repair();
        let (tries_again, looks) = match (&self.outcome, self.left()) {
            (Outcome::Updated(_), _) => (false, false),
            (Outcome::Unfinished(Unfinished::Unstarted(_)), _) => (true, false),
            (Outcome::Look(_) | Outcome::Lost(_), _) => (true, true),
            // A board that was changed is one for a repair, unless nothing identifies it.
            (_, Some(Left::Changing { .. })) if !is_repair => (false, true),
            (_, Some(Left::Running | Left::Restarted)) => (true, false),
            (
                _,
                Some(
                    Left::Absent
                    | Left::Silent
                    | Left::Refused { .. }
                    | Left::Requested { .. }
                    | Left::BootLoader { .. }
                    | Left::Unanswered { .. }
                    | Left::Changing { .. }
                    | Left::Complete
                    | Left::Mute(_)
                    | Left::Started(_),
                ),
            ) => (true, !is_repair),
            (Outcome::Unfinished(Unfinished::Failed(_)), None) => (true, false),
        };
        let restores = self.backup().is_some();
        let ways = [
            (tries_again, Way::TryAgain),
            (restores, Way::RestoreBackup),
            (looks, Way::Look),
        ];
        let ways = ways.into_iter().filter(|(can_work, _)| *can_work);
        ways.map(|(_, way)| way).collect()
    }
}
