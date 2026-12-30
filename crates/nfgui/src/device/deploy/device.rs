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

use std::sync::mpsc::channel;

use nf_device::cancel::Request as InTime;

use super::super::job;
use super::super::worker::Request;
use super::super::{Device, JobKind, Link, NO_DEVICE};
use super::state::{Cause, Deployments, Outcome, Phase};
use super::{Assignment, Deployment, Errand, Purpose, Source, Subject};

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

    /// Looks again for the question that is open or that has ended, with the present project.
    pub fn look_again(&mut self, present: Option<&Source>) -> Result<(), &'static str> {
        let purpose = match self.deployments.phase() {
            Phase::Question(question) => question.subject().purpose(),
            Phase::Ended(end) => end.purpose().clone(),
            _ => return Err("No question to repeat"),
        };
        let purpose = purpose.with(present).ok_or("No build of project")?;
        self.look(purpose, Cause::User)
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
        if *question.run() != board.run || !purpose.is_of(present) {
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
        if self.updates.is_working() {
            return Err(JobKind::Update.barrier());
        }
        if self.deployments.is_working() {
            return Err(JobKind::Deployment.barrier());
        }
        let Link::Connected { board, .. } = &self.link else {
            return Err(NO_DEVICE);
        };
        let run = board.run.clone();
        let (of, asked) = (run.clone(), purpose.clone());
        let ticket = self.ask(|ticket| {
            Request::Errand(Errand::Look {
                ticket,
                run,
                purpose,
            })
        });
        let ticket = ticket.ok_or(NO_DEVICE)?;
        self.deployments.look(ticket, of, asked, cause);
        Ok(())
    }

    /// Looks again for a question of the last one, or ends it when that is not possible.
    pub(in super::super) fn return_to_question(&mut self, purpose: Purpose, cause: Cause) {
        if let Err(reason) = self.look(purpose.clone(), cause) {
            let reason = format!("[device error]: Cannot look at device: {reason}");
            self.deployments
                .end(purpose, Outcome::NoQuestion(vec![reason]));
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
