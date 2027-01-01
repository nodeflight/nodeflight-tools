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

use nf_app::GraphOwner;
use nf_core::model::{SignalReference, WireReference};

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
    /// Returns the signal of a wire by its source in the project.
    fn source_of(
        &mut self,
        tab: TabId,
        graph: &str,
        start: &WireReference,
    ) -> Result<plot::Signal, &'static str> {
        let tab = self.tabs.showing(tab, graph);
        let scene = tab.zip(self.document.as_mut()).and_then(|(tab, document)| {
            let place = tab.place();
            let ShownGraph { picture, .. } = document.graph_at(graph, &place)?;
            Some(device::Scene { picture, place })
        });
        device::plotted(self.document.as_ref(), scene, start)
    }

    /// Adds the signal of a wire to the plot and shows it.
    pub(super) fn plot(&mut self, tab: TabId, graph: &str, start: &WireReference) {
        let signal = match self.source_of(tab, graph, start) {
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

    /// Adds the signal of a wire to those that the draft of a scenario records, and shows it.
    pub(super) fn record(&mut self, tab: TabId, graph: &str, start: &WireReference) {
        let signal = self.signal_of_draft(tab, graph, start);
        let recorded = signal.and_then(|signal| self.simulation.record(&signal));
        match recorded {
            Ok(()) => self.dock.open(PanelKind::Simulation),
            Err(reason) => {
                let error = format!("[simulation error]: Cannot record {start}\n{reason}");
                self.toasts.error(error);
            }
        }
    }

    /// Returns how the draft names the signal of a wire. A draft of the top graph also has the
    /// signals in its instances.
    fn signal_of_draft(
        &mut self,
        tab: TabId,
        graph: &str,
        start: &WireReference,
    ) -> Result<SignalReference, &'static str> {
        const MISSING: &str = "No signal of the draft";
        let tested = self
            .simulation
            .draft_graph()
            .ok_or("No draft in panel Simulation")?;
        let project = self.document.as_ref().and_then(Document::shown);
        let (file, content) = project
            .and_then(|project| project.graph(graph))
            .ok_or(MISSING)?;
        let is_same = match file.owner {
            GraphOwner::Top => tested.is_none(),
            owner => tested.is_some() && owner.reference() == tested,
        };
        let name = if is_same {
            content.direct(start).to_string()
        } else if tested.is_none() {
            self.source_of(tab, graph, start)?.name.to_string()
        } else {
            return Err("The draft is of another graph");
        };
        SignalReference::new(&name).ok_or(MISSING)
    }

    /// Gives the plot the signals of a run that has ended. The panel stays closed or covered. A
    /// run without results leaves none of an earlier one, which the panel Simulation has no
    /// longer.
    pub(super) fn follow_simulation(&mut self, ended: Option<Ended>) {
        match ended {
            None => {}
            Some(Ended::Completed(curves)) => self.plotter.take_run(curves),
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
