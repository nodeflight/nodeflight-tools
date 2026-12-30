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

//! Plot of the signals that the user has chosen in the graphs of the project.

use std::num::{NonZeroU32, NonZeroUsize};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::Instant;

use eframe::egui::{ComboBox, Label, RichText, Ui};
use nf_app::{Snapshot, Version};
use nf_device::signals::DEFAULT_RATE;
use nf_trace::{Live, Trace};

use crate::bars::{counted, name};
use crate::device::{self, Arrival, Plotting, Wanted};
use crate::host::Wake;
use crate::kept::PlottedSignal;
use crate::plot::{Act, Excerpt, Full, PlotPanel, Signal};

/// Samples that the plot holds. The oldest ones go first.
const MAX_SAMPLES: NonZeroUsize = NonZeroUsize::new(300_000).expect("limit is above 0");

/// Rates that the user can choose, in samples per second.
const RATES: [NonZeroU32; 5] = [
    DEFAULT_RATE,
    NonZeroU32::new(1000).expect("rate is above 0"),
    NonZeroU32::new(2000).expect("rate is above 0"),
    NonZeroU32::new(4000).expect("rate is above 0"),
    NonZeroU32::new(8000).expect("rate is above 0"),
];

/// Plot with the signals of one project.
pub struct Plotter {
    panel: PlotPanel,
    /// Signals of the last run of the program, until a state of the project has loaded.
    left: Vec<PlottedSignal>,
    /// State of the project that the units come from.
    version: Option<Version>,
    /// What the user has asked for in the last frame.
    acts: Vec<Act>,
    /// Largest rate of the samples.
    rate: NonZeroU32,
    /// The panel was on the screen. A device gives no samples for one that nobody has seen.
    was_shown: bool,
    /// Time at which the axis begins, from the first run on.
    epoch: Option<Instant>,
}

impl Plotter {
    /// Returns the plot of a project, with the signals of its last plot.
    pub fn new(left: Vec<PlottedSignal>) -> Self {
        Self {
            panel: PlotPanel::new(Trace::Live(Live::new(MAX_SAMPLES))),
            left,
            version: None,
            acts: Vec::new(),
            rate: DEFAULT_RATE,
            was_shown: false,
            epoch: None,
        }
    }

    pub fn has_samples(&self) -> bool {
        !self.panel.history().is_empty()
    }

    /// Lets the units follow the declarations of the project. A signal that the project has no
    /// longer stays until the user removes it.
    pub fn follow(&mut self, project: &Snapshot) {
        let version = Some(project.version());
        if self.version == version {
            return;
        }
        self.version = version;
        for own in std::mem::take(&mut self.left) {
            if let Some(signal) = device::plotted_again(project, &own.name, &own.unit) {
                // The file can have more signals than fit.
                let _ = self.panel.add(signal);
            }
        }
        let present: Vec<Signal> = self.panel.signals().iter().cloned().collect();
        for own in present {
            let unit = own.values.symbol();
            let new = device::plotted_again(project, own.name.as_str(), &unit);
            if let Some(new) = new.filter(|new| *new != own) {
                self.panel.remove(&own.name);
                let is_added = self.panel.add(new);
                debug_assert!(is_added.is_ok(), "a signal has left its place");
            }
        }
    }

    /// Adds a signal. One that the plot has stays as it is.
    pub fn add(&mut self, signal: Signal) -> Result<(), Full> {
        self.panel.add(signal)
    }

    /// Returns the signals for the next run of the program.
    pub fn plotted(&self) -> Vec<PlottedSignal> {
        let present = self.panel.signals().iter().map(|own| PlottedSignal {
            name: own.name.to_string(),
            unit: own.values.symbol(),
        });
        present.chain(self.left.iter().cloned()).collect()
    }

    /// Returns what the panel wants of a device, once it was on the screen.
    pub fn wanted(&self) -> Option<Wanted> {
        let signals = self.panel.signals();
        (self.was_shown && !signals.is_empty()).then(|| Wanted {
            signals: signals.iter().map(|own| own.name.to_string()).collect(),
            rate: self.rate,
        })
    }

    /// Adds samples of a device.
    pub fn take(&mut self, arrivals: Vec<Arrival>) {
        for arrival in arrivals {
            match arrival {
                Arrival::Run { header, start } => {
                    let epoch = *self.epoch.get_or_insert(start);
                    let start = start.saturating_duration_since(epoch);
                    self.panel.begin(header, start);
                }
                Arrival::Samples(samples) => {
                    for sample in &samples {
                        let is_added = self.panel.push(sample);
                        debug_assert!(is_added.is_ok(), "sample is not one of the run");
                    }
                }
            }
        }
    }

    /// Shows the panel. `plotting` is the state of the samples.
    pub fn show(&mut self, ui: &mut Ui, plotting: &Plotting) {
        self.was_shown = true;
        if self.panel.signals().is_empty() {
            ui.weak("No signals to plot. The menu of a wire has the entry Plot signal");
            return;
        }
        let rate = &mut self.rate;
        let controls = |ui: &mut Ui| show_rates(ui, rate);
        let acts = self
            .panel
            .show_with(ui, controls, |ui| show_notes(ui, plotting));
        self.acts.extend(acts);
    }

    /// Takes what the user has asked for in the last frame.
    pub fn take_acts(&mut self) -> Vec<Act> {
        std::mem::take(&mut self.acts)
    }
}

/// Shows the list with the largest rate.
fn show_rates(ui: &mut Ui, present: &mut NonZeroU32) {
    let text = |rate: NonZeroU32| format!("{rate} samples/s");
    let list = ComboBox::from_id_salt("rate").selected_text(text(*present));
    let list = list.show_ui(ui, |ui| {
        for rate in RATES {
            ui.selectable_value(present, rate, text(rate));
        }
    });
    name(&list.response, "Largest rate of samples");
    list.response.on_hover_text(
        "Largest rate. The device takes every n-th run without a filter, and each sample takes \
         time of its processor",
    );
}

/// Shows why the signals have no samples, and which ones have no value.
fn show_notes(ui: &mut Ui, plotting: &Plotting) {
    let refused = plotting.refused();
    let refused = refused.map(|(source, reason)| format!("No value of {source}: {reason}"));
    let refused: Vec<_> = refused.collect();
    if !refused.is_empty() {
        let count = counted(refused.len(), "signal");
        let label = ui.weak(format!("{count} without a value"));
        label.on_hover_text(refused.join("\n"));
        ui.separator();
    }
    if let Some(reason) = plotting.reason() {
        ui.add(Label::new(RichText::new(reason).weak()).truncate());
        ui.separator();
    }
}

/// Records that threads write.
#[derive(Default)]
pub struct Saves(Vec<Receiver<Result<usize, String>>>);

impl Saves {
    /// Writes samples to a path.
    pub fn start(&mut self, excerpt: Excerpt, path: PathBuf, wake: Wake) {
        let (sender, result) = mpsc::channel();
        thread::spawn(move || {
            let saved = excerpt.save(&path);
            let saved = saved.map(|paths| paths.len());
            // The window can have closed.
            let _ = sender.send(saved.map_err(|error| error.to_string()));
            wake();
        });
        self.0.push(result);
    }

    /// Returns what the threads that have ended tell the user.
    pub fn poll(&mut self) -> Vec<Result<String, String>> {
        let mut ended = Vec::new();
        self.0.retain(|result| {
            let result = match result.try_recv() {
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => {
                    Err("[internal error]: Record not written".to_owned())
                }
                Ok(result) => result,
            };
            ended.push(result.map(|count| match count {
                1 => "Saved record".to_owned(),
                count => format!("Saved {}", counted(count, "record")),
            }));
            false
        });
        ended
    }
}
