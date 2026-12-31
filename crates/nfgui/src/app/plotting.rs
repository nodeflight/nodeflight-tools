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

//! Plot of signals that the user chooses at the wires.

use nf_core::model::WireReference;

use super::{App, Choice, Purpose};
use crate::device;
use crate::dock::PanelKind;
use crate::document::{Document, ShownGraph};
use crate::plot;
use crate::plotter::Act;
use crate::simulation::Ended;
use crate::tabs::TabId;

/// Name of the file that the dialog for a record suggests.
const RECORD: &str = "plot.nfrec";

impl App {
    /// Adds the signal of a wire to the plot and shows it.
    pub(super) fn plot(&mut self, tab: TabId, graph: &str, start: &WireReference) {
        let tab = self.tabs.showing(tab, graph);
        let scene = tab.zip(self.document.as_mut()).and_then(|(tab, document)| {
            let place = tab.place();
            let ShownGraph { picture, .. } = document.graph_at(graph, &place)?;
            Some(device::Scene { picture, place })
        });
        let signal = match device::plotted(self.document.as_ref(), scene, start) {
            Ok(signal) => signal,
            Err(reason) => {
                let error = format!("[plot error]: Cannot plot {start}\n{reason}");
                return self.toasts.error(error);
            }
        };
        if let Err(error) = self.plotter.add(signal) {
            self.toasts.error(error);
        }
        self.keep_plot();
        self.dock.open(PanelKind::Plot);
    }

    /// Shows the signals of a run that has ended. One without results leaves none of an earlier
    /// run, which the panel Simulation has no longer.
    pub(super) fn follow_simulation(&mut self, ended: Option<Ended>) {
        match ended {
            None => {}
            Some(Ended::Completed(curves)) => {
                self.plotter.show_simulation(curves);
                self.dock.open(PanelKind::Plot);
            }
            Some(Ended::Failed) => self.plotter.end_simulation(),
        }
    }

    /// Lets the plot follow the project, and takes the samples of the device. A covered panel
    /// goes on, and a closed one ends the stream.
    pub(super) fn follow_plot(&mut self) {
        let document = self.document.as_ref();
        if let Some(project) = document.and_then(Document::shown) {
            self.plotter.follow(project);
        }
        // Before the device, whose samples end with the open record.
        self.plotter.follow_record(document);
        let is_open = self.dock.is_open(PanelKind::Plot);
        let wanted = self.plotter.wanted().filter(|_| is_open);
        let arrivals = self.device.follow_plot(document, wanted);
        self.plotter.take(arrivals);
    }

    /// Carries out what the user has asked for in the panel Plot, and tells about the records
    /// that are written.
    pub(super) fn finish_plot(&mut self, now: f64) {
        for act in self.plotter.take_acts() {
            match act {
                Act::Plot(plot::Act::Removed(_)) => self.keep_plot(),
                // One dialog of the system at a time.
                Act::Plot(plot::Act::Save(excerpt)) if self.choice.is_none() => {
                    self.choice = Some(Choice {
                        purpose: Purpose::Record(excerpt),
                        answer: self.host.choose_copy(RECORD),
                    });
                }
                Act::OpenRecord if self.choice.is_none() => {
                    self.choice = Some(Choice {
                        purpose: Purpose::OpenRecord,
                        answer: self.host.choose_record(),
                    });
                }
                Act::Plot(plot::Act::Save(_)) | Act::OpenRecord => {}
            }
        }
        for saved in self.saves.poll() {
            match saved {
                Ok(text) => self.toasts.result(text, now),
                Err(error) => self.toasts.error(error),
            }
        }
    }

    fn keep_plot(&mut self) {
        let Some(document) = &self.document else {
            return;
        };
        let plotted = self.plotter.plotted();
        if let Err(error) = self.kept.write_plotted(document.key(), plotted) {
            self.toasts.error(error);
        }
    }
}
