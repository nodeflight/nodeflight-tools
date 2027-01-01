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
mod simulated;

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
use crate::simulation::Curves;
use record::{Asked, Attempt, Record};
use simulated::Simulated;

pub use record::AddError;

/// Samples that the plot holds. The oldest ones go first.
pub const MAX_SAMPLES: NonZeroUsize = NonZeroUsize::new(300_000).expect("limit is above 0");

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

/// What the panel shows.
enum Shown {
    /// Samples of the device.
    Device(Last),
    Record(Box<Record>, Last),
    Simulation(Box<Simulated>),
}

/// Last completed run while the panel shows something else.
#[derive(Default)]
enum Last {
    #[default]
    None,
    /// It waits until the user asks for it.
    Waiting(Box<Simulated>),
    /// A later run has no results. The next completed one of the scenario is compared with it.
    Past(Box<Simulated>),
}

impl Last {
    fn into_run(self) -> Option<Box<Simulated>> {
        match self {
            Self::None => None,
            Self::Waiting(run) | Self::Past(run) => Some(run),
        }
    }

    fn into_past(self) -> Self {
        self.into_run().map_or(Self::None, Self::Past)
    }
}

impl Shown {
    /// Returns the last run, and leaves the samples of the device.
    fn take_last(&mut self) -> Last {
        match std::mem::replace(self, Self::Device(Last::None)) {
            Self::Device(last) | Self::Record(_, last) => last,
            Self::Simulation(run) => Last::Waiting(run),
        }
    }
}

/// Plot with the signals of one project.
pub struct Plotter {
    /// Samples of the device. They stay while the panel shows something else.
    panel: PlotPanel,
    shown: Shown,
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
            shown: Shown::Device(Last::None),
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
        let is_device = matches!(self.shown, Shown::Device(_));
        let has_file = !is_device || !matches!(self.attempt, Attempt::None);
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
            let record = Box::new(Record::new(file, self.panel.signals()));
            self.shown = Shown::Record(record, self.shown.take_last());
        }
        if let (Shown::Record(record, _), Some(document)) = (&mut self.shown, document) {
            record.follow(document);
        }
    }

    /// Takes the signals of a run. The panel shows them if it has a simulation. Samples of the
    /// device and a record stay, and the run waits for [`Self::show_simulation`].
    pub fn take_run(&mut self, curves: Curves) {
        let plotted = self.panel.signals();
        let new = |last: Last| {
            let last = last.into_run().map(|last| *last);
            Simulated::new(curves, last, plotted).map(Box::new)
        };
        match &mut self.shown {
            Shown::Device(last) | Shown::Record(_, last) => {
                *last = new(std::mem::take(last)).map_or(Last::None, Last::Waiting);
            }
            Shown::Simulation(_) => {
                let new = new(self.shown.take_last());
                self.shown = new.map_or(Shown::Device(Last::None), Shown::Simulation);
            }
        }
    }

    /// Returns whether the last run has signals to show.
    pub fn has_simulation(&self) -> bool {
        match &self.shown {
            Shown::Device(last) | Shown::Record(_, last) => matches!(last, Last::Waiting(_)),
            Shown::Simulation(_) => true,
        }
    }

    /// Shows the last run in place of what the panel has.
    pub fn show_simulation(&mut self) {
        if self.has_simulation()
            && let Some(run) = self.shown.take_last().into_run()
        {
            self.shown = Shown::Simulation(run);
        }
    }

    /// Ends the view of the last run, once a later one has no results.
    pub fn end_simulation(&mut self) {
        match &mut self.shown {
            Shown::Device(last) | Shown::Record(_, last) => {
                *last = std::mem::take(last).into_past();
            }
            Shown::Simulation(_) => self.shown = Shown::Device(self.shown.take_last().into_past()),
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

    /// Adds a signal to the open record or simulation, or else to the plot of the device. One
    /// that the plot has stays as it is.
    pub fn add(&mut self, signal: Signal) -> Result<(), AddError> {
        match &mut self.shown {
            Shown::Record(record, _) => record.add(&signal.name),
            Shown::Simulation(simulated) => simulated.add(&signal.name),
            Shown::Device(_) => self.panel.add(signal).map_err(AddError::Full),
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

    /// Returns what the panel wants of a device, once it was on the screen. A record and a
    /// simulation need none, so the plot never mixes them with samples of a device.
    pub fn wanted(&self) -> Option<Wanted> {
        let signals = self.panel.signals();
        let is_device = matches!(self.shown, Shown::Device(_));
        let is_wanted = self.was_shown && is_device && !signals.is_empty();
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

    /// Shows the panel. `plotting` is the state of the samples of the device. `is_current` tells
    /// that the last simulation is of the present project and scenario. Returns the place of an
    /// open list, which can lie outside of the panel.
    pub fn show(&mut self, ui: &mut Ui, plotting: &Plotting, is_current: bool) -> Option<Rect> {
        self.was_shown = true;
        let attempt = &mut self.attempt;
        let (acts, asked) = match &mut self.shown {
            Shown::Record(record, _) => record.show(ui, attempt),
            Shown::Simulation(simulated) => simulated.show(ui, attempt, is_current),
            Shown::Device(_) => self.show_device(ui, plotting),
        };
        self.acts.extend(acts.into_iter().map(Act::Plot));
        if asked.opens {
            self.acts.push(Act::OpenRecord);
        }
        if asked.closes {
            self.shown = Shown::Device(self.shown.take_last());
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
    use std::ops::RangeInclusive;
    use std::time::Duration;

    use nf_record::{Channel, Channels, Header, Name, Sample, Type, Value, Writer};
    use nf_trace::File;

    use super::*;
    use crate::plot::MAX_SIGNALS;
    use crate::simulation::Recorded;

    /// Returns curves of one signal with a sample per second.
    fn curves(scenario: &str, seconds: u64) -> Curves {
        let name = Name::new("x").expect("name is valid");
        let channel = Channel {
            name: name.clone(),
            value_type: Type::Bool,
        };
        let channels = Channels::new(vec![channel]).expect("channels are valid");
        let header = Header::new(channels);
        let mut writer = Writer::new(Vec::new(), &header).expect("header is written");
        for number in 0..=seconds {
            let sample = Sample {
                number: number.try_into().expect("number fits"),
                time_us: if number == 0 { 0 } else { 1_000_000 },
                values: vec![Value::Bool(true)],
            };
            writer.write(&sample).expect("sample is written");
        }
        let bytes = writer.finish().expect("record is flushed");
        let file = File::read("fast".to_owned(), bytes.as_slice(), MAX_SAMPLES);
        let values = plot::Values::Bool;
        Curves {
            scenario: scenario.to_owned(),
            files: vec![file.expect("record is valid")],
            signals: vec![Recorded {
                signal: Signal { name, values },
                sources: Vec::new(),
            }],
            copies: Vec::new(),
        }
    }

    /// Returns the panel of the shown simulation.
    fn simulation(plotter: &mut Plotter) -> &mut PlotPanel {
        match &mut plotter.shown {
            Shown::Simulation(simulated) => simulated.panel(),
            _ => panic!("the plot shows no simulation"),
        }
    }

    fn seconds(start: u64, end: u64) -> RangeInclusive<Duration> {
        Duration::from_secs(start)..=Duration::from_secs(end)
    }

    #[test]
    fn a_simulation_is_private_and_wants_no_samples() {
        let mut plotter = Plotter::new(Vec::new());
        let signal = Signal {
            name: Name::new("x").expect("name is valid"),
            values: plot::Values::Bool,
        };
        plotter.add(signal).expect("plot has space");
        plotter.was_shown = true;
        assert!(!plotter.is_private() && plotter.wanted().is_some());
        plotter.take_run(curves("a.nfscen", 10));
        assert!(!plotter.is_private() && plotter.wanted().is_some());
        plotter.show_simulation();
        assert!(plotter.is_private() && plotter.wanted().is_none());
        plotter.end_simulation();
        assert!(!plotter.is_private() && plotter.wanted().is_some());
        assert!(!plotter.has_simulation());
    }

    #[test]
    fn the_next_run_of_a_scenario_keeps_the_times() {
        let mut plotter = Plotter::new(Vec::new());
        plotter.take_run(curves("a.nfscen", 10));
        plotter.show_simulation();
        assert_eq!(simulation(&mut plotter).range(), seconds(0, 10));
        simulation(&mut plotter).zoom(seconds(4, 6));
        plotter.take_run(curves("a.nfscen", 20));
        assert_eq!(simulation(&mut plotter).range(), seconds(4, 6));
        // The record ends before.
        plotter.take_run(curves("a.nfscen", 3));
        assert_eq!(simulation(&mut plotter).range(), seconds(0, 3));
        simulation(&mut plotter).zoom(seconds(1, 2));
        plotter.take_run(curves("b.nfscen", 10));
        assert_eq!(simulation(&mut plotter).range(), seconds(0, 10));
    }

    #[test]
    fn the_run_before_is_the_last_completed_one_of_the_scenario() {
        let mut plotter = Plotter::new(Vec::new());
        let mut run = |scenario, is_completed| {
            if is_completed {
                plotter.take_run(curves(scenario, 10));
                plotter.show_simulation();
            } else {
                plotter.end_simulation();
                assert!(!plotter.has_simulation());
                return None;
            }
            simulation(&mut plotter).shows_behind()
        };
        assert_eq!(run("a.nfscen", true), None);
        assert_eq!(run("a.nfscen", true), Some(true));
        // Several runs without results keep it.
        run("a.nfscen", false);
        run("a.nfscen", false);
        assert_eq!(run("a.nfscen", true), Some(true));
        assert_eq!(run("b.nfscen", true), None);
        assert_eq!(run("a.nfscen", true), None);
    }

    #[test]
    fn a_hidden_run_before_stays_hidden() {
        let mut plotter = Plotter::new(Vec::new());
        plotter.take_run(curves("a.nfscen", 10));
        plotter.take_run(curves("a.nfscen", 10));
        plotter.show_simulation();
        simulation(&mut plotter).show_behind(false);
        plotter.end_simulation();
        plotter.take_run(curves("a.nfscen", 10));
        plotter.show_simulation();
        assert_eq!(simulation(&mut plotter).shows_behind(), Some(false));
    }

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
