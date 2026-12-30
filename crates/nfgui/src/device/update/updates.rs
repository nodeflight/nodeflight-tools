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

//! Window for updates with the job that it has given away.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui::Ui;

use super::state::{Phase, Update};
use super::{Act, Assignment, Choice, Connected, Order, Report, view};
use crate::host::Wake;

/// Largest number of reports that the window takes in a frame.
const REPORTS: usize = 256;

/// Updates of a window.
pub struct Updates {
    update: Update,
    /// Directory for the backups.
    backups: PathBuf,
    /// Reports of the job. A job that works has them.
    reports: Option<Receiver<Report>>,
    wake: Wake,
}

/// What the owner does for an [`Act`].
#[derive(Debug)]
pub enum Demand {
    /// Gives the job to the thread that has the port, or to a thread of its own.
    Run(Assignment),
    /// Asks for a path with a dialog of the system, which starts in the directory.
    Choose(Choice, Option<PathBuf>),
    /// Hides the window.
    Close,
}

impl Updates {
    pub fn new(backups: PathBuf, wake: Wake) -> Self {
        Self {
            update: Update::new(wake.clone()),
            backups,
            reports: None,
            wake,
        }
    }

    /// Returns whether there is nothing but a question that has not been answered.
    pub fn is_idle(&self) -> bool {
        matches!(self.update.phase(), Phase::Question(_)) && !self.has_repair()
    }

    /// Returns whether a job runs.
    pub fn is_working(&self) -> bool {
        self.update.is_working()
    }

    /// Returns whether an end of the program can leave a board without a firmware that starts.
    pub fn is_writing(&self) -> bool {
        self.update.is_writing()
    }

    /// Returns whether the memory has the only description of a board that needs a repair.
    pub fn has_repair(&self) -> bool {
        self.update.has_repair()
    }

    /// Shows a job that runs or has ended, and a board that needs a repair, outside of the
    /// window. Shows nothing otherwise.
    pub fn summary(&self, ui: &mut Ui) {
        view::summary(ui, &self.update);
    }

    #[cfg(test)]
    pub fn phase(&self) -> &Phase {
        self.update.phase()
    }

    #[cfg(test)]
    pub fn window(&mut self) -> &mut Update {
        &mut self.update
    }

    pub fn backups(&self) -> &Path {
        &self.backups
    }

    /// Prepares the content of a window that opens. The panel has shown the good end of an update,
    /// so the window needs no click for it.
    pub fn open(&mut self) {
        self.update.renew();
    }

    /// Shows the content of the window. Returns what the user does with a button.
    pub fn show(&mut self, ui: &mut Ui) -> Option<Act> {
        view::show(ui, &mut self.update, &mut self.backups)
    }

    /// Lets the question follow the device that answers now, and takes the reports of the job.
    pub fn poll(&mut self, connected: Option<&Connected>) {
        for count in 0.. {
            let Some(reports) = &self.reports else {
                break;
            };
            if count == REPORTS {
                // The rest has to wait for a frame of the window.
                (self.wake)();
                break;
            }
            match reports.try_recv() {
                Ok(report) => self.update.take(report),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.reports = None;
                    self.update.lose();
                }
            }
        }
        self.update.poll(connected);
    }

    pub fn act(&mut self, act: Act) -> Option<Demand> {
        Some(match self.update.act(act, &self.backups)? {
            Order::Run(job, cancel) => {
                let (sender, reports) = channel();
                self.reports = Some(reports);
                Demand::Run(Assignment::new(job, cancel, sender, self.wake.clone()))
            }
            Order::Choose(choice, start) => Demand::Choose(choice, start),
            Order::Close => Demand::Close,
        })
    }

    /// Takes the answer of the dialog for a path; `None` after a cancel.
    pub fn chosen(&mut self, choice: Choice, path: Option<PathBuf>) {
        match (choice, path) {
            (Choice::Backups, Some(path)) => self.backups = path,
            (Choice::Backups, None) => {}
            (Choice::Deployment | Choice::Backup, path) => self.update.chosen(choice, path),
        }
    }

    /// Asks the job to stop. Returns `false` when it is too late for that, and the job has the
    /// port to its end.
    pub fn stop(&self) -> bool {
        self.update.stop()
    }
}
