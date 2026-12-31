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

//! Recorded signals of a simulation that the plot shows in place of the samples of the device.

use eframe::egui::{ComboBox, Label, RichText, Ui};
use nf_core::Shown;
use nf_record::Name;
use nf_trace::Trace;

use super::record::{AddError, Asked, Attempt, Fault, channels, entries, plain, show_list};
use crate::bars;
use crate::plot::{Act, MAX_SIGNALS, PlotPanel, Signal, Signals};
use crate::simulation::{Curves, Recorded, is_type};

/// Last completed run of a scenario.
pub struct Simulated {
    /// Path of the scenario, relative to the directory of the project.
    scenario: String,
    /// At least one.
    schedules: Vec<Schedule>,
    /// Index of the schedule on the screen.
    shown: usize,
}

/// Record of one schedule with the signals that the user sees of it.
struct Schedule {
    name: String,
    /// Its samples are those of a file.
    panel: PlotPanel,
    /// Signals of the scenario in the record.
    recorded: Vec<Recorded>,
}

impl Simulated {
    /// Shows the curves of a run; `None` when it has recorded nothing. A schedule that `last`
    /// has for the same scenario keeps its signals and times. Any other one shows the signals
    /// `plotted` of the project first.
    pub fn new(curves: Curves, last: Option<Self>, plotted: &Signals) -> Option<Self> {
        let Curves {
            scenario,
            schedules,
        } = curves;
        let last = last.filter(|last| last.scenario == scenario);
        let (mut left, shown) = match last {
            Some(mut last) => {
                let shown = last.schedules.get(last.shown).map(|own| own.name.clone());
                (std::mem::take(&mut last.schedules), shown)
            }
            None => (Vec::new(), None),
        };
        let schedules: Vec<_> = schedules
            .into_iter()
            .map(|own| {
                let last = left.iter().position(|last| last.name == own.name);
                let trace = Trace::File(own.file);
                let mut schedule = Schedule {
                    name: own.name,
                    panel: PlotPanel::new(trace),
                    recorded: own.signals,
                };
                match last {
                    Some(last) => schedule.follow(left.swap_remove(last)),
                    None => schedule.choose(plotted),
                }
                schedule
            })
            .collect();
        let shown = shown.and_then(|name| schedules.iter().position(|own| own.name == name));
        let is_plotted = |own: &Schedule| own.sources(plotted).next().is_some();
        let shown = shown.or_else(|| schedules.iter().position(is_plotted));
        let has_own = |own: &Schedule| !own.recorded.is_empty();
        let shown = shown.or_else(|| schedules.iter().position(has_own));
        (!schedules.is_empty()).then(|| Self {
            scenario,
            schedules,
            shown: shown.unwrap_or(0),
        })
    }

    /// Adds the signal of a source of the project, and shows its schedule.
    pub fn add(&mut self, source: &Name) -> Result<(), AddError> {
        for (index, schedule) in self.schedules.iter_mut().enumerate() {
            let recorded = schedule.recorded.iter().find(|own| own.is_of(source));
            if let Some(recorded) = recorded {
                let signal = recorded.signal.clone();
                schedule.panel.add(signal).map_err(AddError::Full)?;
                self.shown = index;
                return Ok(());
            }
        }
        Err(AddError::NotRecorded(source.clone()))
    }

    /// Shows the panel with the controls of the simulation. `is_current` tells that the project
    /// and the scenario are those of the run.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        attempt: &mut Attempt,
        is_current: bool,
    ) -> (Vec<Act>, Asked) {
        let names: Vec<_> = self.schedules.iter().map(|own| own.name.clone()).collect();
        let schedule = &mut self.schedules[self.shown];
        let (entries, fault) = (entries(&schedule.panel), Fault::of(&schedule.panel));
        let (mut asked, mut chosen, mut shown) = (Asked::default(), None, self.shown);
        let controls = |ui: &mut Ui| {
            let hint = "Return to the samples of the device";
            let close = ui.button("Close simulation").on_hover_text(hint);
            asked.closes = close.clicked();
            asked.show_open(ui);
            show_schedules(ui, &names, &mut shown);
            (chosen, asked.list) = show_list(ui, &entries);
        };
        let notes = |ui: &mut Ui| {
            attempt.show(ui);
            if let Some(fault) = fault {
                fault.show(ui);
            }
            show_source(ui, &self.scenario, is_current);
        };
        let acts = if schedule.panel.signals().is_empty() {
            ui.horizontal_wrapped(controls);
            ui.horizontal(notes);
            ui.weak("No signals to plot. The list Signals has those of the record");
            Vec::new()
        } else {
            schedule.panel.show_with(ui, controls, notes)
        };
        if let Some(name) = chosen {
            schedule.toggle(&name);
        }
        self.shown = shown;
        (acts, asked)
    }
}

#[cfg(test)]
impl Simulated {
    pub fn range(&self) -> std::ops::RangeInclusive<std::time::Duration> {
        self.schedules[self.shown].panel.range()
    }

    pub fn zoom(&mut self, range: std::ops::RangeInclusive<std::time::Duration>) {
        self.schedules[self.shown].panel.zoom(range);
    }
}

impl Schedule {
    /// Returns the signals of the scenario that a plot of the project has.
    fn sources(&self, plotted: &Signals) -> impl Iterator<Item = &Recorded> {
        let recorded = self.recorded.iter();
        recorded.filter(|own| plotted.iter().any(|signal| own.is_of(&signal.name)))
    }

    /// Returns the channel with a name as a signal, with the unit in the scenario. A graph can
    /// record channels of its own, which have none.
    fn signal(&self, name: &Name) -> Option<Signal> {
        let mut channels = channels(&self.panel).iter();
        let channel = channels.find(|channel| channel.name == *name)?;
        let mut recorded = self.recorded.iter().map(|own| &own.signal);
        let recorded = recorded.find(|own| own.name == *name);
        let recorded = recorded.filter(|own| is_type(&own.values, channel.value_type));
        Some(recorded.cloned().unwrap_or_else(|| plain(channel)))
    }

    /// Shows the signals of the project, then those of the scenario, then the other channels,
    /// as many as fit.
    fn choose(&mut self, plotted: &Signals) {
        let first = self.sources(plotted).map(|own| own.signal.name.clone());
        let own = self.recorded.iter().map(|own| own.signal.name.clone());
        let all = channels(&self.panel).iter().map(|own| own.name.clone());
        let names: Vec<_> = first.chain(own).chain(all).collect();
        for name in names {
            if self.panel.signals().iter().count() == MAX_SIGNALS {
                break;
            }
            self.show(&name);
        }
    }

    /// Shows the signals and the times of the run before.
    fn follow(&mut self, last: Self) {
        let names: Vec<_> = last
            .panel
            .signals()
            .iter()
            .map(|own| own.name.clone())
            .collect();
        for name in names {
            self.show(&name);
        }
        self.panel.view_as(&last.panel);
    }

    /// Adds a channel. One that the plot has stays as it is.
    fn show(&mut self, name: &Name) {
        if let Some(signal) = self.signal(name) {
            // The callers add no more than fit.
            let _ = self.panel.add(signal);
        }
    }

    fn toggle(&mut self, name: &Name) {
        if self.panel.signals().iter().any(|own| own.name == *name) {
            self.panel.remove(name);
        } else {
            self.show(name);
        }
    }
}

/// Shows the list of the schedules.
fn show_schedules(ui: &mut Ui, names: &[String], shown: &mut usize) {
    let present = names.get(*shown).map_or("", String::as_str);
    let list = ComboBox::from_id_salt("schedule").selected_text(present);
    let list = list.show_ui(ui, |ui| {
        for (index, name) in names.iter().enumerate() {
            ui.selectable_value(shown, index, name);
        }
    });
    bars::name(&list.response, "Schedule of records");
    let hint = "Schedule whose signals the plot shows. A run has one record per schedule";
    list.response.on_hover_text(hint);
}

/// Tells that the samples are of no device.
fn show_source(ui: &mut Ui, scenario: &str, is_current: bool) {
    let text = format!("Simulation {}", Shown(scenario));
    let label = ui.add(Label::new(RichText::new(text).strong()).truncate());
    label.on_hover_text("The device sends no samples for the plot while a simulation is shown");
    ui.separator();
    if !is_current {
        let text = RichText::new("Outdated").color(ui.visuals().warn_fg_color);
        let hint = "The project or the scenario has changed since the run, or another run goes on";
        ui.label(text).on_hover_text(hint);
        ui.separator();
    }
}
