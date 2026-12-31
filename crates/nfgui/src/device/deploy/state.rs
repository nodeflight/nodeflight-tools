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

//! State of a deployment or a restart, from the look to the end.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use nf_device::Failure;
use nf_device::build::Build;
use nf_device::cancel::{Cancel, Moment, Request, WorkEvent};
use nf_device::deploy::{Changed, Deployed, Event, Left, LookedParameters};
use nf_device::observer::Reason;
use nf_device::parameters::Listing;
use nf_device::since_start::Changes;
use nfcp::state::LoadStatus;

use super::super::values::Values;
use super::super::worker::{Run, Ticket};
use super::assignment::RESTART_POSSIBLE;
use super::{Failed, Fault, Looked, Purpose, Report, Source, Subject, Unfinished};

const NOT_LOADED: &str = "[load error]: Load of device not complete";
const NO_BUILD: &str = "[deploy error]: Missing build of project";

/// Deployment or restart of a window. One at a time.
#[derive(Default)]
pub struct Deployments {
    phase: Phase,
}

#[derive(Default)]
pub enum Phase {
    #[default]
    Idle,
    Looking(Looking),
    Question(Question),
    /// The thread has the deployment.
    Working(Working),
    /// The deployment has failed. The thread asks the device what it has.
    Failing(Failing),
    Restarting(Restarting),
    /// The device was not as the user has seen it. A look follows when it is back.
    Returning(Returning),
    /// The user has closed a failure before the thread has ended its work.
    Leaving(Receiver<Report>),
    Ended(End),
}

/// Look that the thread has not answered.
pub struct Looking {
    ticket: Ticket,
    run: Run,
    purpose: Purpose,
    cause: Cause,
}

/// What the user confirms. It holds for one run of the device and for one build.
pub struct Question {
    run: Run,
    cause: Cause,
    subject: Subject,
    dropped: Dropped,
}

/// Work that the program does not leave behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Barrier {
    /// A deployment that can still be cancelled.
    Deploying,
    /// The new files get their names.
    Replacing,
    /// The device restarts, also as the end of a deployment.
    Restarting,
}

/// Reason for a look.
#[derive(Debug)]
pub enum Cause {
    /// The user has asked for it.
    User,
    /// The last question was one for an earlier run of the device or another build.
    Outdated,
    /// The device was not as in the last question.
    Changed {
        changed: Changed,
        /// What the device has since then.
        left: Left,
    },
}

/// Values of the running device that a restart drops.
#[derive(Debug)]
pub enum Dropped {
    /// The window has not all that a comparison needs.
    Reading {
        /// Writes since the start; `None` when the device does not tell.
        writes: Option<u32>,
    },
    Known {
        /// Build that the changes tell of whether it can keep them.
        project: Arc<Build>,
        changes: Changes,
    },
    Unknown {
        /// Lines.
        reasons: Vec<String>,
        /// As for `Reading`.
        writes: Option<u32>,
    },
}

pub struct Working {
    source: Source,
    /// Run in which the user has confirmed.
    run: Run,
    events: Vec<Event>,
    cancel: Cancel,
    reports: Receiver<Report>,
}

pub struct Failing {
    fault: Fault,
    work: Working,
}

/// Restart that the thread has not answered.
pub struct Restarting {
    ticket: Ticket,
    purpose: Purpose,
}

pub struct Returning {
    source: Source,
    /// Run before the deployment.
    run: Run,
    events: Vec<Event>,
    changed: Changed,
    left: Left,
}

pub struct End {
    purpose: Purpose,
    outcome: Outcome,
}

#[derive(Debug)]
pub enum Outcome {
    /// There is no question.
    NoQuestion {
        /// Why the device was looked at, with what an earlier deployment has left.
        cause: Cause,
        /// Lines.
        reasons: Vec<String>,
    },
    Deployed {
        deployed: Deployed,
        events: Vec<Event>,
    },
    Unfinished {
        unfinished: Unfinished,
        events: Vec<Event>,
    },
    /// The thread has ended without a report.
    Lost(Vec<Event>),
    /// The device has restarted, and its load has this end.
    Restarted(LoadStatus),
    /// Lines with the reason. The last one tells when the device can have restarted.
    NotRestarted(Vec<String>),
}

impl Deployments {
    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    pub fn is_idle(&self) -> bool {
        matches!(self.phase, Phase::Idle)
    }

    /// Returns whether a deployment or a restart runs, also after its window has closed.
    pub fn is_working(&self) -> bool {
        self.has_port() || matches!(self.phase, Phase::Restarting(_))
    }

    /// Returns whether the thread still asks the device after a failure whose window has closed.
    pub fn is_leaving(&self) -> bool {
        matches!(self.phase, Phase::Leaving(_))
    }

    /// Returns why the end of the program has to wait. A deployment that has failed writes
    /// nothing more, and does not hold the program.
    pub fn barrier(&self) -> Option<Barrier> {
        match &self.phase {
            Phase::Working(working) if working.is_replacing() => Some(Barrier::Replacing),
            Phase::Working(working) if working.can_cancel() || working.is_cancelling() => {
                Some(Barrier::Deploying)
            }
            Phase::Working(_) | Phase::Restarting(_) => Some(Barrier::Restarting),
            Phase::Idle
            | Phase::Looking(_)
            | Phase::Question(_)
            | Phase::Failing(_)
            | Phase::Returning(_)
            | Phase::Leaving(_)
            | Phase::Ended(_) => None,
        }
    }

    /// Returns whether a deployment has the port, or gets it.
    pub fn has_port(&self) -> bool {
        matches!(
            self.phase,
            Phase::Working(_) | Phase::Failing(_) | Phase::Leaving(_)
        )
    }

    /// Returns whether the files get their names. The connection does not end meanwhile.
    pub fn is_replacing(&self) -> bool {
        matches!(&self.phase, Phase::Working(working) if working.is_replacing())
    }

    /// Asks the deployment to stop. Returns whether the request is in time; `None` when there
    /// is nothing to cancel.
    pub fn cancel(&self) -> Option<Request> {
        match &self.phase {
            Phase::Working(working) => Some(working.cancel.cancel()),
            _ => None,
        }
    }

    /// Forgets what does not run. A deployment that runs is cancelled, unless it is too late,
    /// and stays, as a restart does.
    pub fn close(&mut self) {
        self.phase = match std::mem::take(&mut self.phase) {
            Phase::Working(working) => {
                working.cancel.cancel();
                Phase::Working(working)
            }
            Phase::Failing(failing) => Phase::Leaving(failing.work.reports),
            phase @ (Phase::Restarting(_) | Phase::Leaving(_)) => phase,
            Phase::Idle
            | Phase::Looking(_)
            | Phase::Question(_)
            | Phase::Returning(_)
            | Phase::Ended(_) => Phase::Idle,
        };
    }

    pub(super) fn look(&mut self, ticket: Ticket, run: Run, purpose: Purpose, cause: Cause) {
        self.phase = Phase::Looking(Looking {
            ticket,
            run,
            purpose,
            cause,
        });
    }

    pub(super) fn work(
        &mut self,
        source: Source,
        run: Run,
        cancel: Cancel,
        reports: Receiver<Report>,
    ) {
        self.phase = Phase::Working(Working {
            source,
            run,
            events: Vec::new(),
            cancel,
            reports,
        });
    }

    pub(super) fn restart(&mut self, ticket: Ticket, purpose: Purpose) {
        self.phase = Phase::Restarting(Restarting { ticket, purpose });
    }

    pub(super) fn end(&mut self, purpose: Purpose, outcome: Outcome) {
        self.phase = Phase::Ended(End { purpose, outcome });
    }

    /// Takes the answer to the look that the window waits for.
    pub fn take_look(&mut self, of: Ticket, result: Result<Looked, Vec<String>>) {
        self.phase = match std::mem::take(&mut self.phase) {
            Phase::Looking(looking) if looking.ticket == of => match result {
                Ok(Looked { subject, writes }) => Phase::Question(Question {
                    run: looking.run,
                    cause: looking.cause,
                    subject,
                    dropped: Dropped::Reading { writes },
                }),
                Err(reasons) => Phase::Ended(End {
                    purpose: looking.purpose,
                    outcome: Outcome::NoQuestion {
                        cause: looking.cause,
                        reasons,
                    },
                }),
            },
            phase => phase,
        };
    }

    /// Takes the answer to the restart that the window waits for. Returns what to look at
    /// again when the device was not as the user has seen it.
    pub fn take_restart(
        &mut self,
        of: Ticket,
        result: Result<LoadStatus, Fault>,
    ) -> Option<(Purpose, Cause)> {
        let purpose = match std::mem::take(&mut self.phase) {
            Phase::Restarting(restarting) if restarting.ticket == of => restarting.purpose,
            phase => {
                self.phase = phase;
                return None;
            }
        };
        let outcome = match result {
            Ok(load) => Outcome::Restarted(load),
            Err(Fault::Failed(reasons)) => Outcome::NotRestarted(reasons),
            Err(Fault::Changed(changed)) => {
                let left = Left::Unchanged;
                return Some((purpose, Cause::Changed { changed, left }));
            }
        };
        self.end(purpose, outcome);
        None
    }

    /// Takes the reports of the deployment.
    pub(super) fn poll(&mut self) {
        loop {
            let reports = match &self.phase {
                Phase::Working(working) | Phase::Failing(Failing { work: working, .. }) => {
                    &working.reports
                }
                Phase::Leaving(reports) => reports,
                _ => return,
            };
            let report = match reports.try_recv() {
                Ok(report) => Some(report),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => None,
            };
            self.phase = std::mem::take(&mut self.phase).after(report);
        }
    }

    /// Ends what waits for an answer of the device, since `what` has come before it.
    pub fn interrupt(&mut self, what: &str) {
        let (purpose, outcome) = match std::mem::take(&mut self.phase) {
            Phase::Looking(looking) => {
                let reason = format!("[device error]: {what} before end of look");
                let outcome = Outcome::NoQuestion {
                    cause: looking.cause,
                    reasons: vec![reason],
                };
                (looking.purpose, outcome)
            }
            Phase::Restarting(restarting) => {
                let reason = format!("[device error]: {what} before end of restart");
                let reasons = vec![reason, RESTART_POSSIBLE.to_owned()];
                (restarting.purpose, Outcome::NotRestarted(reasons))
            }
            phase => {
                self.phase = phase;
                return;
            }
        };
        self.end(purpose, outcome);
    }

    /// Ends what belongs to the connection. The runs of the next connection count from the
    /// start again, so a question must not outlive this one.
    pub fn end_connection(&mut self) {
        self.interrupt("Connection ended");
        self.phase = match std::mem::take(&mut self.phase) {
            Phase::Question(question) => {
                let reason = "[device error]: Connection ended since look";
                Phase::Ended(End {
                    purpose: question.subject.purpose(),
                    outcome: Outcome::NoQuestion {
                        cause: question.cause,
                        reasons: vec![reason.to_owned()],
                    },
                })
            }
            Phase::Returning(returning) => Phase::Ended(returning.end()),
            phase => phase,
        };
    }

    /// Returns what to look at again once the device has another run than before the
    /// deployment. Its session then follows the deployment.
    pub(super) fn take_returned(&mut self, present: &Run) -> Option<(Purpose, Cause)> {
        match std::mem::take(&mut self.phase) {
            Phase::Returning(own) if own.run != *present => {
                let Returning {
                    source,
                    changed,
                    left,
                    ..
                } = own;
                let cause = Cause::Changed { changed, left };
                Some((Purpose::Deployment(source), cause))
            }
            phase => {
                self.phase = phase;
                None
            }
        }
    }

    /// Finds out which values of the device in this run a restart drops, once its configuration
    /// is known.
    pub(super) fn compare(&mut self, run: &Run, values: &Values, load: &LoadStatus) {
        if let Phase::Question(question) = &mut self.phase
            && question.run == *run
        {
            question.compare(values, load);
        }
    }

    /// Lets the values that a restart drops follow the project, which can have got some of them.
    pub(super) fn follow(&mut self, run: &Run, values: &Values, present: &Arc<Build>) {
        if let Phase::Question(question) = &mut self.phase
            && question.run == *run
        {
            question.follow(values, present);
        }
    }
}

impl Phase {
    /// Returns the phase after a report; `None` is the end of the thread.
    fn after(self, report: Option<Report>) -> Self {
        match (self, report) {
            (Self::Working(mut working), Some(Report::Event(event))) => {
                working.events.push(event);
                Self::Working(working)
            }
            (Self::Working(work), Some(Report::Failed(fault))) => {
                Self::Failing(Failing { fault, work })
            }
            (
                Self::Working(work) | Self::Failing(Failing { work, .. }),
                Some(Report::Ended(result)),
            ) => work.finish(result),
            (Self::Working(work) | Self::Failing(Failing { work, .. }), None) => Self::Ended(End {
                purpose: Purpose::Deployment(work.source),
                outcome: Outcome::Lost(work.events),
            }),
            (Self::Leaving(_), Some(Report::Ended(_)) | None) => Self::Idle,
            (phase, _) => phase,
        }
    }
}

impl Looking {
    pub fn purpose(&self) -> &Purpose {
        &self.purpose
    }
}

impl Question {
    pub fn cause(&self) -> &Cause {
        &self.cause
    }

    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    pub fn dropped(&self) -> &Dropped {
        &self.dropped
    }

    pub(super) fn run(&self) -> &Run {
        &self.run
    }

    fn parameters(&self, load: &LoadStatus) -> LookedParameters<'_> {
        match &self.subject {
            Subject::Deployment { look, .. } => look.parameters(),
            Subject::Restart { seen, .. } => match (&seen.parameters, load) {
                (Listing::Known(all), LoadStatus::Complete) => LookedParameters::Complete(all),
                (Listing::Known(all), _) => LookedParameters::BeforeStop(all),
                (Listing::Refused(error), _) => LookedParameters::Refused(error),
            },
        }
    }

    fn compare(&mut self, values: &Values, load: &LoadStatus) {
        let (Dropped::Reading { writes } | Dropped::Unknown { writes, .. }) = self.dropped else {
            return;
        };
        let build = self.subject.purpose().build().cloned();
        let reasons = match (self.parameters(load), build) {
            (LookedParameters::Refused(error), _) => vec![error.to_string()],
            (LookedParameters::BeforeStop(_), _) => vec![NOT_LOADED.to_owned()],
            (LookedParameters::Complete(_), None) => vec![NO_BUILD.to_owned()],
            (LookedParameters::Complete(all), Some(project)) => match values.running() {
                Ok(running) => {
                    let changes = running.changes_since_start(&project, all);
                    self.dropped = Dropped::Known { project, changes };
                    return;
                }
                Err(None) => {
                    self.dropped = Dropped::Reading { writes };
                    return;
                }
                Err(Some(reasons)) => reasons.to_vec(),
            },
        };
        self.dropped = Dropped::Unknown { reasons, writes };
    }

    fn follow(&mut self, values: &Values, present: &Arc<Build>) {
        let Dropped::Known { project, .. } = &self.dropped else {
            return;
        };
        if Arc::ptr_eq(project, present) {
            return;
        }
        // Changes are known for a complete load only.
        if let (LookedParameters::Complete(all), Ok(running)) =
            (self.parameters(&LoadStatus::Complete), values.running())
        {
            let changes = running.changes_since_start(present, all);
            let project = present.clone();
            self.dropped = Dropped::Known { project, changes };
        }
    }
}

impl Working {
    pub fn source(&self) -> &Source {
        &self.source
    }

    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// Returns whether a cancel can still be in time.
    pub fn can_cancel(&self) -> bool {
        let mut events = self.events.iter();
        !self.is_cancelling() && events.all(|event| event.moment() == Moment::Free)
    }

    /// Returns whether a request to stop was in time.
    pub fn is_cancelling(&self) -> bool {
        self.cancel.is_due()
    }

    /// Returns whether the files get their names.
    pub fn is_replacing(&self) -> bool {
        let last = self.events.last().map(WorkEvent::moment);
        matches!(last, Some(Moment::Critical | Moment::Within))
    }

    fn finish(self, result: Result<Deployed, Unfinished>) -> Phase {
        let Self {
            source,
            run,
            events,
            cancel,
            ..
        } = self;
        let unfinished = match result {
            Ok(deployed) => {
                let outcome = Outcome::Deployed { deployed, events };
                let purpose = Purpose::Deployment(source);
                return Phase::Ended(End { purpose, outcome });
            }
            // A connection that has ended brings no device back.
            Err(Unfinished::Failed(failed)) if !cancel.is_ended() => match *failed {
                Failed {
                    reason: Reason::Failed(Failure::Changed(changed)),
                    left,
                } => {
                    return Phase::Returning(Returning {
                        source,
                        run,
                        events,
                        changed: *changed,
                        left,
                    });
                }
                failed => Unfinished::Failed(Box::new(failed)),
            },
            Err(unfinished) => unfinished,
        };
        Phase::Ended(End {
            purpose: Purpose::Deployment(source),
            outcome: Outcome::Unfinished { unfinished, events },
        })
    }
}

impl Failing {
    pub fn fault(&self) -> &Fault {
        &self.fault
    }

    pub fn source(&self) -> &Source {
        &self.work.source
    }

    pub fn events(&self) -> &[Event] {
        &self.work.events
    }
}

impl Returning {
    pub fn changed(&self) -> &Changed {
        &self.changed
    }

    pub fn left(&self) -> &Left {
        &self.left
    }

    fn end(self) -> End {
        let failed = Failed {
            reason: Failure::from(self.changed).into(),
            left: self.left,
        };
        End {
            purpose: Purpose::Deployment(self.source),
            outcome: Outcome::Unfinished {
                unfinished: Unfinished::Failed(Box::new(failed)),
                events: self.events,
            },
        }
    }
}

impl End {
    pub fn purpose(&self) -> &Purpose {
        &self.purpose
    }

    pub fn outcome(&self) -> &Outcome {
        &self.outcome
    }
}
