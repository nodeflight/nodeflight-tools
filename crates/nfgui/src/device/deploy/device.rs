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

//! Steps of a deployment or a restart on the device of the window.

use std::sync::Arc;
use std::sync::mpsc::channel;

use eframe::egui::{Context, Rect};
use nf_device::build::Build;
use nf_device::cancel::Request as InTime;
use nf_device::connect::PortInfo;
use nfcp::state::LoadStatus;

use super::super::job;
use super::super::worker::Request;
use super::super::{Board, BoardName, Device, JobKind, Link, NO_DEVICE};
use super::state::{Cause, Deployments, Dropped, Outcome, Phase};
use super::{Act, Assignment, Deployment, Errand, Present, Purpose, Source, Subject, Wanted, view};
use crate::document::Document;

/// What a click on the start button has done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirmed {
    Started,
    /// The question was not the present one. Nothing has started, and another question follows.
    LooksAgain,
    /// Nothing has changed, for this reason.
    Refused(&'static str),
}

impl Device {
    pub fn deployments(&self) -> &Deployments {
        &self.deployments
    }

    /// Returns what the question that is open asks.
    pub fn wanted(&self) -> Option<Wanted> {
        match self.deployments.phase() {
            Phase::Question(question) => Some(question.subject().purpose().wanted()),
            _ => None,
        }
    }

    /// Returns why the device takes no deployment and no restart now.
    pub fn restart_barrier(&self) -> Option<&'static str> {
        if let Some(job) = self.job() {
            return Some(job.barrier());
        }
        if self.deployments.is_working() {
            return Some("The device restarts");
        }
        match &self.link {
            Link::Connected { board, .. } => {
                let is_loading = board.state().load == LoadStatus::Loading;
                is_loading.then_some("The device loads its configuration")
            }
            _ => Some(self.link.barrier().unwrap_or(NO_DEVICE)),
        }
    }

    /// Returns why the project cannot be deployed now. One that is being checked can: the
    /// question waits for the end of the check.
    pub fn deployment_barrier(&self, document: Option<&Document>) -> Option<&'static str> {
        let present = Present::of(document);
        match present {
            Present::Closed => present.barrier(),
            Present::Errors => self.restart_barrier().or(present.barrier()),
            Present::Checking | Present::Built(_) => self.restart_barrier(),
        }
    }

    /// Returns why the question that is open cannot be confirmed.
    pub(super) fn confirm_barrier(&self, present: Present<'_>) -> Option<&'static str> {
        let Phase::Question(question) = self.deployments.phase() else {
            return Some("No question");
        };
        if let Some(reason) = self.restart_barrier() {
            return Some(reason);
        }
        let Link::Connected { board, .. } = &self.link else {
            return Some(NO_DEVICE);
        };
        let subject = question.subject();
        match (subject, present) {
            // A restart needs no project.
            (Subject::Restart { .. }, Present::Closed | Present::Errors) => {}
            _ => {
                if let Some(reason) = present.barrier() {
                    return Some(reason);
                }
            }
        }
        if *question.run() != board.run {
            return Some("Device restarted or was gone since this question");
        }
        if !subject.purpose().is_of(present.build()) {
            return Some("Project changed since this question");
        }
        if let Subject::Deployment { look, .. } = subject
            && look.is_running()
        {
            return Some("Device runs this project already");
        }
        if let Dropped::Reading { .. } = question.dropped() {
            return Some("Values of the device are being compared");
        }
        // The restart would come before the end of a change.
        (!self.pending.is_empty()).then_some("Earlier change of a value is not done")
    }

    /// Returns why the project cannot take values of the question that is open.
    pub fn keep_barrier(&self, document: Option<&Document>) -> Option<&'static str> {
        let present = Present::of(document);
        if let Some(reason) = present.barrier() {
            return Some(reason);
        }
        let has_files = document.and_then(Document::shown);
        if has_files.is_some_and(|own| own.project().variables().is_empty()) {
            return Some("Missing variables file");
        }
        let (Phase::Question(question), Link::Connected { board, .. }) =
            (self.deployments.phase(), &self.link)
        else {
            return Some(NO_DEVICE);
        };
        if *question.run() != board.run {
            return Some("Device restarted or was gone since this question");
        }
        // Another project can use the param for something else.
        let is_compared = matches!(question.dropped(), Dropped::Known { project, .. }
            if present.build().is_some_and(|build| Arc::ptr_eq(project, build)));
        if !is_compared {
            return Some("Project changed since this question");
        }
        (!self.pending.is_empty()).then_some("Earlier change of a value is not done")
    }

    /// Returns the reasons for the last values that the project has not taken.
    pub(super) fn refusals(&self) -> &[String] {
        &self.refusals
    }

    /// Returns the name of the board; the outer `None` while it is not known, and the inner one
    /// for a board without a name.
    pub(super) fn board_name(&self) -> Option<Option<&str>> {
        match &self.link {
            Link::Connected { contents, .. } => match &contents.name {
                BoardName::Read(name) => Some(name.as_deref()),
                BoardName::Unknown | BoardName::Asked => None,
            },
            _ => None,
        }
    }

    /// Returns the path of the port, and the board behind it.
    pub(super) fn place(&self) -> Option<(&PortInfo, &Board)> {
        match &self.link {
            Link::Connected { port, board, .. }
            | Link::Working { port, board, .. }
            | Link::Lost { port, board, .. } => Some((port, board)),
            Link::Disconnected(_) | Link::Opening { .. } => None,
        }
    }

    /// Lets the values of the question follow the project.
    pub fn follow_project(&mut self, present: Option<&Arc<Build>>) {
        if let Link::Connected {
            board, contents, ..
        } = &self.link
            && let Some(present) = present
        {
            self.deployments
                .follow(&board.run, &contents.values, present);
        }
    }

    /// Shows the dialog. Returns what the user does, and its place, which AI clients do not see.
    pub fn show_deployment(
        &self,
        ctx: &Context,
        document: Option<&Document>,
    ) -> (Option<Act>, Rect) {
        view::show(ctx, self, document)
    }

    /// Looks at the device for the question before a deployment. Returns the reason when that
    /// is not possible now.
    pub fn open_deployment(&mut self, source: Source) -> Result<(), &'static str> {
        self.look(Purpose::Deployment(source), Cause::User)
    }

    /// Looks at the device for the question before a restart. `present` is the project, whose
    /// values the question compares.
    pub fn open_restart(&mut self, present: Option<&Source>) -> Result<(), &'static str> {
        let project = present.map(|own| own.build.clone());
        self.look(Purpose::Restart(project), Cause::User)
    }

    /// Starts what the question asks. It has to belong to the present run of the device and to
    /// the build of `present`, which is the project without errors. Looks again otherwise.
    pub fn start_deployment(&mut self, present: Option<&Source>) -> Confirmed {
        let Phase::Question(question) = self.deployments.phase() else {
            return Confirmed::Refused("No question");
        };
        if self.updates.is_working() {
            return Confirmed::Refused(JobKind::Update.barrier());
        }
        let Link::Connected { worker, board, .. } = &self.link else {
            return Confirmed::Refused(NO_DEVICE);
        };
        let purpose = question.subject().purpose();
        if *question.run() != board.run || !purpose.is_of(present.map(|own| &own.build)) {
            let Some(purpose) = purpose.with(present) else {
                return Confirmed::Refused("No build of project");
            };
            return match self.look(purpose, Cause::Outdated) {
                Ok(()) => Confirmed::LooksAgain,
                Err(reason) => Confirmed::Refused(reason),
            };
        }
        let run = board.run.clone();
        match question.subject().clone() {
            Subject::Deployment { source, look } => {
                let cancel = worker.cancel();
                // The last deployment of the connection has ended.
                cancel.renew();
                let (sender, reports) = channel();
                let deployment = Deployment {
                    source: source.clone(),
                    look,
                    run: run.clone(),
                };
                let wake = self.wake.clone();
                let assignment = Assignment::new(deployment, cancel.clone(), sender, wake);
                self.deployments.work(source, run, cancel, reports);
                let assignment = job::Assignment::Deployment(Box::new(assignment));
                worker.ask(Request::Job(assignment));
            }
            Subject::Restart { seen, .. } => {
                let ticket =
                    self.ask(|ticket| Request::Errand(Errand::Restart { ticket, run, seen }));
                if let Some(ticket) = ticket {
                    self.deployments.restart(ticket, purpose);
                }
            }
        }
        Confirmed::Started
    }

    /// Asks a deployment that runs to stop, see [`Deployments::cancel`].
    pub fn cancel_deployment(&self) -> Option<InTime> {
        self.deployments.cancel()
    }

    /// Takes note that the user has closed the window, see [`Deployments::close`].
    pub fn close_deployment(&mut self) {
        self.deployments.close();
    }

    /// Asks the thread for a look, in place of the present question.
    pub(in super::super) fn look(
        &mut self,
        purpose: Purpose,
        cause: Cause,
    ) -> Result<(), &'static str> {
        if let Some(reason) = self.look_barrier() {
            return Err(reason);
        }
        self.begin_look(purpose, cause);
        Ok(())
    }

    fn look_barrier(&self) -> Option<&'static str> {
        if self.updates.is_working() {
            Some(JobKind::Update.barrier())
        } else if self.deployments.is_working() {
            Some(JobKind::Deployment.barrier())
        } else {
            let is_connected = matches!(self.link, Link::Connected { .. });
            (!is_connected).then_some(NO_DEVICE)
        }
    }

    fn begin_look(&mut self, purpose: Purpose, cause: Cause) {
        let Link::Connected { board, .. } = &self.link else {
            return;
        };
        let run = board.run.clone();
        // They are about an earlier question, or about the panel.
        self.refusals.clear();
        let (of, asked) = (run.clone(), purpose.clone());
        let ticket = self.ask(|ticket| {
            Request::Errand(Errand::Look {
                ticket,
                run,
                purpose,
            })
        });
        if let Some(ticket) = ticket {
            self.deployments.look(ticket, of, asked, cause);
        }
    }

    /// Looks again for a question of the last one, or ends it when that is not possible.
    pub(in super::super) fn return_to_question(&mut self, purpose: Purpose, cause: Cause) {
        if let Some(reason) = self.look_barrier() {
            let reasons = vec![format!("[device error]: Cannot look at device: {reason}")];
            self.deployments
                .end(purpose, Outcome::NoQuestion { cause, reasons });
        } else {
            self.begin_look(purpose, cause);
        }
    }

    /// Takes the reports of a deployment, and lets the question follow the device. Comes once
    /// per frame, after the messages of the thread.
    pub(in super::super) fn follow_deployment(&mut self) {
        self.deployments.poll();
        match &self.link {
            Link::Disconnected(_) => self.deployments.end_connection(),
            Link::Connected {
                board, contents, ..
            } => {
                if let Some((purpose, cause)) = self.deployments.take_returned(&board.run) {
                    self.return_to_question(purpose, cause);
                } else {
                    let load = &board.reading.state.load;
                    self.deployments.compare(&board.run, &contents.values, load);
                }
            }
            Link::Opening { .. } | Link::Working { .. } | Link::Lost { .. } => {}
        }
    }
}
