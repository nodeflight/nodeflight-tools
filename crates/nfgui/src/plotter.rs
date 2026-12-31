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

mod record;

use std::num::{NonZeroU32, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::Instant;

use eframe::egui::{ComboBox, Label, Rect, RichText, Ui};
use nf_app::{Snapshot, Version};
use nf_device::signals::DEFAULT_RATE;
use nf_trace::{Live, Trace};

use crate::bars::{counted, name};
use crate::device::{self, Arrival, Plotting, Wanted};
use crate::document::Document;
use crate::host::Wake;
use crate::kept::PlottedSignal;
use crate::plot::{self, Excerpt, PlotPanel, Signal};
use record::{Asked, Attempt, Record};

pub use record::AddError;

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

/// Largest number of signals times samples per second.
///
/// Each signal of a sample takes time of the processor of the device. Both ends of this limit
/// are measured on an STM32F746: one signal at 8000 samples per second takes 14 percentage
/// points, and 16 signals at 500 take 9. Without the limit, 16 signals at 8000 would take
/// more than the whole processor, by calculation.
const MAX_VALUES_PER_SECOND: u32 = 8000;

/// What the user asks for in the panel.
#[derive(Debug)]
pub enum Act {
    Plot(plot::Act),
    /// The window asks for a record and [opens](Plotter::open) it.
    OpenRecord,
}

/// Plot with the signals of one project.
pub struct Plotter {
    /// Samples of the device. They stay while a record is open.
    panel: PlotPanel,
    /// Shown in place of the samples of the device.
    record: Option<Record>,
    /// Last file that the user has chosen, unless it is open.
    attempt: Attempt,
    /// Signals of the last run of the program, until a state of the project has loaded.
    left: Vec<PlottedSignal>,
    /// State of the project that the units come from.
    version: Option<Version>,
    /// What the user has asked for in the last frame.
    acts: Vec<Act>,
    /// Largest rate that the user has chosen. The number of signals can [limit](limited) it.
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
            record: None,
            attempt: Attempt::None,
            left,
            version: None,
            acts: Vec::new(),
            rate: DEFAULT_RATE,
            was_shown: false,
            epoch: None,
        }
    }

    /// Returns whether the panel shows something of a device, or of a file that can come from
    /// one.
    pub fn is_private(&self) -> bool {
        let has_file = self.record.is_some() || !matches!(self.attempt, Attempt::None);
        has_file || !self.panel.history().is_empty()
    }

    /// Reads a record in a thread and shows it in place of the samples of the device. Until
    /// then, and after an error, the panel shows what it has.
    pub fn open(&mut self, path: &Path, wake: Wake) {
        self.attempt = Attempt::start(path, MAX_SAMPLES, wake);
    }

    /// Takes a record that a thread has read, and lets the units of the open one follow the
    /// project.
    pub fn follow_record(&mut self, document: Option<&Document>) {
        if let Some(file) = self.attempt.take() {
            self.record = Some(Record::new(file, self.panel.signals()));
        }
        if let (Some(record), Some(document)) = (&mut self.record, document) {
            record.follow(document);
        }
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

    /// Adds a signal to the open record, or else to the plot of the device. One that the plot
    /// has stays as it is.
    pub fn add(&mut self, signal: Signal) -> Result<(), AddError> {
        match &mut self.record {
            Some(record) => record.add(&signal.name),
            None => self.panel.add(signal).map_err(AddError::Full),
        }
    }

    /// Returns the signals for the next run of the program.
    pub fn plotted(&self) -> Vec<PlottedSignal> {
        let present = self.panel.signals().iter().map(|own| PlottedSignal {
            name: own.name.to_string(),
            unit: own.values.symbol(),
        });
        present.chain(self.left.iter().cloned()).collect()
    }

    /// Returns what the panel wants of a device, once it was on the screen. An open record needs
    /// none, so the plot has no samples of both.
    pub fn wanted(&self) -> Option<Wanted> {
        let signals = self.panel.signals();
        let is_wanted = self.was_shown && self.record.is_none() && !signals.is_empty();
        is_wanted.then(|| Wanted {
            signals: signals.iter().map(|own| own.name.to_string()).collect(),
            rate: self.rate.min(limited(signals.iter().count())),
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

    /// Shows the panel. `plotting` is the state of the samples. Returns the place of an open
    /// list, which can lie outside of the panel.
    pub fn show(&mut self, ui: &mut Ui, plotting: &Plotting) -> Option<Rect> {
        self.was_shown = true;
        let (acts, asked) = match &mut self.record {
            Some(record) => record.show(ui, &mut self.attempt),
            None => self.show_device(ui, plotting),
        };
        self.acts.extend(acts.into_iter().map(Act::Plot));
        if asked.opens {
            self.acts.push(Act::OpenRecord);
        }
        if asked.closes {
            self.record = None;
            self.attempt = Attempt::None;
        }
        asked.list
    }

    fn show_device(&mut self, ui: &mut Ui, plotting: &Plotting) -> (Vec<plot::Act>, Asked) {
        let mut asked = Asked::default();
        let (rate, attempt) = (&mut self.rate, &mut self.attempt);
        if self.panel.signals().is_empty() {
            ui.horizontal(|ui| {
                asked.show_open(ui);
                attempt.show(ui);
            });
            ui.weak("No signals to plot. The menu of a wire has the entry Plot signal");
            return (Vec::new(), asked);
        }
        let count = self.panel.signals().iter().count();
        let controls = |ui: &mut Ui| {
            show_rates(ui, rate, count);
            asked.show_open(ui);
        };
        let notes = |ui: &mut Ui| {
            attempt.show(ui);
            show_notes(ui, plotting);
        };
        let acts = self.panel.show_with(ui, controls, notes);
        (acts, asked)
    }

    /// Takes what the user has asked for in the last frame.
    pub fn take_acts(&mut self) -> Vec<Act> {
        std::mem::take(&mut self.acts)
    }
}

/// Returns the largest rate of [`RATES`] for a number of signals.
fn limited(signals: usize) -> NonZeroU32 {
    let is_permitted = |rate: &NonZeroU32| {
        let values = usize::try_from(rate.get()).map(|rate| rate.saturating_mul(signals));
        values.is_ok_and(|values| values <= MAX_VALUES_PER_SECOND as usize)
    };
    let permitted = RATES.into_iter().rev().find(is_permitted);
    permitted.unwrap_or(DEFAULT_RATE)
}

/// Shows the list with the largest rate, and whether the number of signals limits the choice.
/// The choice stays, and applies again when the plot has fewer signals.
fn show_rates(ui: &mut Ui, chosen: &mut NonZeroU32, signals: usize) {
    let text = |rate: NonZeroU32| format!("{rate} samples/s");
    let limit = limited(signals);
    let reason = format!(
        "{} permit at most {limit} samples/s",
        counted(signals, "signal")
    );
    let list = ComboBox::from_id_salt("rate").selected_text(text((*chosen).min(limit)));
    let list = list.show_ui(ui, |ui| {
        for rate in RATES {
            ui.add_enabled_ui(rate <= limit, |ui| {
                let entry = ui.selectable_value(chosen, rate, text(rate));
                entry.on_disabled_hover_text(&reason);
            });
        }
    });
    if *chosen > limit {
        ui.weak(format!("limited from {chosen}"))
            .on_hover_text(&reason);
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot::MAX_SIGNALS;

    #[test]
    fn the_rate_falls_with_the_number_of_signals() {
        let limits = [1, 2, 3, 4, 5, 8, 9, MAX_SIGNALS].map(|signals| limited(signals).get());
        assert_eq!(limits, [8000, 4000, 2000, 2000, 1000, 1000, 500, 500]);
    }

    #[test]
    fn every_number_of_signals_keeps_the_limit() {
        for signals in 1..=MAX_SIGNALS {
            let values = limited(signals).get() as usize * signals;
            assert!(
                values <= MAX_VALUES_PER_SECOND as usize,
                "{signals} signals"
            );
        }
    }
}
