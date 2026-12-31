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

//! Dialog for a deployment to the device and for its restart.

use eframe::egui::Context;

use super::{App, Dialog};
use crate::device::{Confirmed, DeployAct, DeploySource, DeployWanted, Present};
use crate::dialogs::{self, SavedUse};

impl App {
    /// Leads the user to the question before a deployment or a restart. Changes nothing on the
    /// device.
    pub(super) fn ask_device(&mut self, wanted: DeployWanted) {
        let document = self.document.as_ref();
        let barrier = match wanted {
            DeployWanted::Deployment => self.device.deployment_barrier(document),
            DeployWanted::Restart => self.device.restart_barrier(),
        };
        if let Some(reason) = barrier {
            return self.refuse_work(wanted, reason);
        }
        if wanted == DeployWanted::Deployment && !self.is_saved(SavedUse::Deployment) {
            return;
        }
        if let Present::Checking = Present::of(self.document.as_ref()) {
            self.dialog = Some(Dialog::Checking(wanted));
            return;
        }
        let result = match (wanted, self.source()) {
            (DeployWanted::Deployment, Some(source)) => self.device.open_deployment(source),
            (DeployWanted::Deployment, None) => Err("The project has errors"),
            (DeployWanted::Restart, source) => self.device.open_restart(source.as_ref()),
        };
        match result {
            Ok(()) => self.dialog = Some(Dialog::Deploy),
            Err(reason) => self.refuse_work(wanted, reason),
        }
    }

    fn refuse_work(&mut self, wanted: DeployWanted, reason: &str) {
        let error = match wanted {
            DeployWanted::Deployment => "[deploy error]: Cannot deploy",
            DeployWanted::Restart => "[device error]: Cannot restart device",
        };
        self.toasts.error(format!("{error}\n{reason}"));
    }

    /// Returns the present build of the project with its catalog; `None` without one.
    fn source(&self) -> Option<DeploySource> {
        let document = self.document.as_ref()?;
        let build = Present::of(Some(document)).build()?.clone();
        let project = document.shown()?.project().project();
        let catalog = &project.content().catalog.path.value;
        let directory = document.path().parent()?;
        let catalog = directory.join(catalog.as_str());
        Some(DeploySource { build, catalog })
    }

    /// Waits for the compiler, and then goes on to the question.
    pub(super) fn wait_for_build(&mut self, ctx: &Context, wanted: DeployWanted) {
        let present = Present::of(self.document.as_ref());
        if !matches!(present, Present::Checking) {
            return self.ask_device(wanted);
        }
        let (answer, place) = dialogs::checking(ctx);
        self.private.push(place);
        if answer.is_none() {
            self.dialog = Some(Dialog::Checking(wanted));
        }
    }

    /// Shows the dialog, and carries out what the user does.
    pub(super) fn ask_deployment(&mut self, ctx: &Context) {
        let document = self.document.as_ref();
        let (act, place) = self.device.show_deployment(ctx, document);
        self.private.push(place);
        match act {
            None => {}
            Some(DeployAct::Start) => self.confirm_deployment(),
            Some(DeployAct::Ask(wanted)) => self.ask_device(wanted),
            Some(DeployAct::Keep(rows)) => {
                let document = self.document.as_ref();
                // The button can be one of a frame before the project changed.
                if self.device.keep_barrier(document).is_none() {
                    self.keep(rows);
                }
            }
            Some(DeployAct::Cancel) => {
                self.device.cancel_deployment();
            }
            Some(DeployAct::Close) => self.device.close_deployment(),
        }
    }

    /// Starts what the user has confirmed.
    fn confirm_deployment(&mut self) {
        let Some(wanted) = self.device.wanted() else {
            return;
        };
        // The files on the disk belong to the build that the user has confirmed.
        if wanted == DeployWanted::Deployment && !self.is_saved(SavedUse::Deployment) {
            return;
        }
        let source = self.source();
        match self.device.start_deployment(source.as_ref()) {
            Confirmed::Started | Confirmed::LooksAgain => {}
            Confirmed::Refused(reason) => self.refuse_work(wanted, reason),
        }
    }

    /// Brings the dialog back after a question that had its place.
    pub(super) fn return_to_deployment(&mut self) {
        let deployments = self.device.deployments();
        if self.dialog.is_none() && !deployments.is_idle() && !deployments.is_leaving() {
            self.dialog = Some(Dialog::Deploy);
        }
    }
}
