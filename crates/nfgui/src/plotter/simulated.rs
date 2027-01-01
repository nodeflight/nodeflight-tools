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

use eframe::egui::{Button, Label, Response, RichText, Role, Ui, WidgetInfo};
use nf_core::Shown;
use nf_record::Name;

use super::record::{AddError, Asked, Attempt, Fault, channels, groups, plain, show_list};
use crate::plot::{Act, Behind, Files, MAX_SIGNALS, PlotPanel, Signal, Signals};
use crate::simulation::{Curves, Recorded, is_type};

/// Completed run of a scenario.
pub struct Simulated {
    /// Path of the scenario, relative to the directory of the project.
    scenario: String,
    /// Its samples are those of files, one per schedule. The run before is behind them.
    panel: PlotPanel,
    /// Signals of the scenario in the records, the checked ones first.
    recorded: Vec<Recorded>,
    /// Channels that repeat one of `recorded`. The list has them, and nothing shows them at first.
    copies: Vec<Name>,
}

impl Simulated {
    /// Shows the curves of a run; `None` when it has recorded nothing. When `last` is of the same
    /// scenario, the plot keeps its signals and times, and shows its lines behind the new ones.
    /// Otherwise, the plot begins with the signals `plotted` of the project.
    pub fn new(curves: Curves, last: Option<Self>, plotted: &Signals) -> Option<Self> {
        let Curves {
            scenario,
            files,
            signals: recorded,
            copies,
        } = curves;
        let mut own = Self {
            scenario,
            panel: PlotPanel::of_files(Files::new(files)?),
            recorded,
            copies,
        };
        match last.filter(|last| last.scenario == own.scenario) {
            Some(last) => own.follow(last, plotted),
            None => own.choose(plotted),
        }
        Some(own)
    }

    /// Adds the signal of a source of the project.
    pub fn add(&mut self, source: &Name) -> Result<(), AddError> {
        let recorded = self.recorded.iter().find(|own| own.is_of(source));
        let recorded = recorded.ok_or_else(|| AddError::NotRecorded(source.clone()))?;
        let signal = recorded.signal.clone();
        self.panel.add(signal).map_err(AddError::Full)
    }

    /// Shows the panel with the controls of the simulation. `is_current` tells that the project
    /// and the scenario are those of the run.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        attempt: &mut Attempt,
        is_current: bool,
    ) -> (Vec<Act>, Asked) {
        let groups = groups(&self.panel);
        let faults = self.panel.files().iter().filter_map(|file| {
            let fault = Fault::of(file)?;
            Some(fault.of_schedule(file.name()))
        });
        let faults: Vec<_> = faults.collect();
        let behind = self.panel.shows_behind();
        let (mut asked, mut chosen, mut toggles) = (Asked::default(), None, false);
        let controls = |ui: &mut Ui| {
            let hint = "Return to the samples of the device";
            let close = ui.button("Close simulation").on_hover_text(hint);
            asked.closes = close.clicked();
            asked.show_open(ui);
            (chosen, asked.list) = show_list(ui, &groups);
            toggles = show_behind(ui, behind).clicked();
        };
        let notes = |ui: &mut Ui| {
            attempt.show(ui);
            for fault in faults {
                fault.show(ui);
            }
            show_source(ui, &self.scenario, is_current);
        };
        let acts = if self.panel.signals().is_empty() {
            ui.horizontal_wrapped(controls);
            ui.horizontal(notes);
            ui.weak("No signals to plot. The list Signals has those of the record");
            Vec::new()
        } else {
            self.panel.show_with(ui, controls, notes)
        };
        if let Some(name) = chosen {
            self.toggle(&name);
        }
        if let Some(is_shown) = behind.filter(|_| toggles) {
            self.panel.show_behind(!is_shown);
        }
        (acts, asked)
    }

    /// Returns the channel with a name as a signal, with the unit in the scenario. A graph can
    /// record channels of its own, which have none.
    fn signal(&self, name: &Name) -> Option<Signal> {
        let mut channels = self.panel.files().iter().flat_map(channels);
        let channel = channels.find(|channel| channel.name == *name)?;
        let mut recorded = self.recorded.iter().map(|own| &own.signal);
        let recorded = recorded.find(|own| own.name == *name);
        let recorded = recorded.filter(|own| is_type(&own.values, channel.value_type));
        Some(recorded.cloned().unwrap_or_else(|| plain(channel)))
    }

    /// Returns the names of all channels.
    fn names(&self) -> Vec<Name> {
        let channels = self.panel.files().iter().flat_map(channels);
        channels.map(|channel| channel.name.clone()).collect()
    }

    /// Shows the signals of the project, then those of the scenario, then the other channels,
    /// as many as fit.
    fn choose(&mut self, plotted: &Signals) {
        let is_plotted = |own: &&Recorded| plotted.iter().any(|signal| own.is_of(&signal.name));
        let first = self.recorded.iter().filter(is_plotted);
        let recorded = first.chain(&self.recorded);
        let recorded = recorded.map(|own| own.signal.name.clone());
        let others = self.names().into_iter();
        let others = others.filter(|name| !self.copies.contains(name));
        let names: Vec<_> = recorded.chain(others).collect();
        for name in names {
            if self.panel.signals().iter().count() == MAX_SIGNALS {
                break;
            }
            self.add_channel(&name);
        }
    }

    /// Shows the signals and the times of the run before, and its lines behind the own ones.
    fn follow(&mut self, last: Self, plotted: &Signals) {
        let shown = last.panel.signals().iter().map(|own| own.name.clone());
        let shown: Vec<_> = shown.collect();
        let is_comparable = |name: &Name| {
            let signals = self.signal(name).zip(last.signal(name));
            signals.is_some_and(|(own, last)| own.values.is_comparable(&last.values))
        };
        let mut comparable = self.names();
        comparable.retain(is_comparable);
        let shows_behind = last.panel.shows_behind().unwrap_or(true);
        for name in &shown {
            self.add_channel(name);
        }
        // The scenario can have lost every one of them.
        if self.panel.signals().is_empty() && !shown.is_empty() {
            self.choose(plotted);
        }
        self.panel.view_as(&last.panel);
        let files = last.panel.into_files();
        let behind = files.and_then(|files| Behind::new(files, comparable, shows_behind));
        self.panel.set_behind(behind);
    }

    /// Adds a channel. One that the plot has stays as it is.
    fn add_channel(&mut self, name: &Name) {
        if let Some(signal) = self.signal(name) {
            // The callers add no more than fit.
            let _ = self.panel.add(signal);
        }
    }

    fn toggle(&mut self, name: &Name) {
        if self.panel.signals().iter().any(|own| own.name == *name) {
            self.panel.remove(name);
        } else {
            self.add_channel(name);
        }
    }
}

#[cfg(test)]
impl Simulated {
    pub fn panel(&mut self) -> &mut PlotPanel {
        &mut self.panel
    }
}

/// Shows the button for the lines of the run before. `is_shown` is `None` without such a run.
fn show_behind(ui: &mut Ui, is_shown: Option<bool>) -> Response {
    let is_chosen = is_shown.unwrap_or(false);
    let button = Button::selectable(is_chosen, "Run before");
    let button = ui.add_enabled(is_shown.is_some(), button);
    let name = "Show run before";
    button.widget_info(|| WidgetInfo::selected(Role::Button, is_shown.is_some(), is_chosen, name));
    button
        .on_hover_text("Show the completed run of the same scenario before this one as faint lines")
        .on_disabled_hover_text(
            "No completed run of the same scenario before this one with these signals",
        )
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
