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

//! Record that the plot shows in place of the samples of the device.

use std::fmt;
use std::fs;
use std::io::{self, BufReader};
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use eframe::egui::{
    Button, Checkbox, Label, PopupCloseBehavior, Rect, RichText, ScrollArea, Ui,
    containers::menu::{MenuButton, MenuConfig},
};
use egui_phosphor::regular as icon;
use nf_app::Version;
use nf_core::Shown;
use nf_record::{Channel, Header, Name, ReadError, Type};
use nf_trace::{Ending, File, Trace};

use crate::bars;
use crate::device;
use crate::document::{Compiled, Document};
use crate::host::Wake;
use crate::plot::{Act, Full, MAX_SIGNALS, PlotPanel, Signal, Signals, Unit, Values};
use crate::simulation::is_type;

/// Distance between the entries of a list and the edge of its window.
const LIST_MARGIN: f32 = 8.0;
/// Largest height of the list of signals.
const LIST_HEIGHT: f32 = 320.0;

/// File that the user has chosen last.
pub enum Attempt {
    /// There is none, or it is the open record.
    None,
    Reading {
        name: String,
        result: Receiver<Result<File, ReadError>>,
    },
    Failed {
        name: String,
        error: ReadError,
    },
}

/// What the user asks for with the controls of the records.
#[derive(Debug, Default)]
pub struct Asked {
    pub opens: bool,
    pub closes: bool,
    /// Place of the open list of the signals.
    pub list: Option<Rect>,
}

/// Open record with the signals that the user sees of it.
pub struct Record {
    /// Its samples are those of a file.
    panel: PlotPanel,
    origin: Origin,
}

/// Part of the list with the channels of one record.
pub struct Group {
    /// Heading when the list has several.
    pub name: String,
    pub entries: Vec<Entry>,
}

/// Line of the list with the channels of a record.
pub struct Entry {
    name: Name,
    is_shown: bool,
    /// The plot has no space for another signal otherwise.
    is_enabled: bool,
}

/// What the user has to know about an open record.
struct Description {
    name: String,
    fault: Option<Fault>,
    has_units: bool,
}

/// Reason why samples of a file are missing.
pub struct Fault {
    text: String,
    /// Number of samples before it.
    count: usize,
}

/// Relation of a record to the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// The units wait for the next look at the project.
    Unknown,
    /// The record is of the configuration of this state of the project.
    Project(Version),
    /// The project does not tell the units.
    Other,
}

/// Reason why a plot does not take the signal of a wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddError {
    Full(Full),
    /// The open record has no channel with the name.
    Missing(Name),
    /// The scenario of the shown simulation does not record the source with the name.
    NotRecorded(Name),
}

impl Attempt {
    pub fn start(path: &Path, limit: NonZeroUsize, wake: Wake) -> Self {
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = name.to_string_lossy().into_owned();
        let (sender, result) = mpsc::channel();
        let (path, own) = (path.to_owned(), name.clone());
        thread::spawn(move || {
            let file = fs::File::open(path).map_err(ReadError::Io);
            let file = file.and_then(|file| File::read(own, BufReader::new(file), limit));
            // The user can have chosen another file.
            let _ = sender.send(file);
            wake();
        });
        Self::Reading { name, result }
    }

    /// Takes the record once it is read.
    pub fn take(&mut self) -> Option<File> {
        let Self::Reading { name, result } = self else {
            return None;
        };
        let result = match result.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                Err(ReadError::Io(io::Error::other("internal error")))
            }
            Ok(result) => result,
        };
        let (next, file) = match result {
            Ok(file) => (Self::None, Some(file)),
            Err(error) => {
                let name = std::mem::take(name);
                (Self::Failed { name, error }, None)
            }
        };
        *self = next;
        file
    }

    /// Shows the read that runs or has failed. The text stays in the panel, which pictures for
    /// AI clients cover: it has the name of the file.
    pub fn show(&mut self, ui: &mut Ui) {
        match self {
            Self::None => return,
            Self::Reading { name, .. } => {
                ui.weak(format!("Reading {}", Shown(name)));
            }
            Self::Failed { name, error } => {
                let button = Button::new(RichText::new(icon::X).small());
                let button = ui.add(button.frame_when_inactive(false));
                bars::name(&button, "Hide error of record");
                let text = format!("{error}, file {}", Shown(name));
                let text = RichText::new(text).color(ui.visuals().error_fg_color);
                ui.add(Label::new(text).truncate());
                if button.clicked() {
                    *self = Self::None;
                }
            }
        }
        ui.separator();
    }
}

impl Asked {
    pub fn show_open(&mut self, ui: &mut Ui) {
        let hint = "Show a record in place of the samples of the device";
        self.opens |= ui.button("Open record...").on_hover_text(hint).clicked();
    }
}

impl Record {
    /// Shows the signals of the plot of the device that the record has. Without one, shows its
    /// first channels.
    pub fn new(file: File, plotted: &Signals) -> Self {
        let mut own = Self {
            panel: PlotPanel::new(Trace::File(file)),
            origin: Origin::Unknown,
        };
        let has = |channel: &&Channel| plotted.iter().any(|signal| signal.name == channel.name);
        let channels = own.channels();
        let mut chosen: Vec<_> = channels.iter().filter(has).cloned().collect();
        if chosen.is_empty() {
            chosen = channels.iter().take(MAX_SIGNALS).cloned().collect();
        }
        for channel in chosen {
            // No more than fit: the plot of the device has the same limit.
            let _ = own.panel.add(plain(&channel));
        }
        own
    }

    fn channels(&self) -> &[Channel] {
        self.panel.files().first().map_or(&[], channels)
    }

    /// Lets the units follow the project while the record is of its configuration.
    pub fn follow(&mut self, document: &Document) {
        let digest = self.panel.files().first().and_then(header);
        let digest = digest.and_then(|header| header.config_digest);
        let (origin, project) = match (document.compiled(), document.shown()) {
            // The next result tells more.
            (Compiled::Checking(_), _) => return,
            (Compiled::Built(build), Some(project))
                if digest.is_some_and(|own| {
                    own.as_bytes() == build.manifest.config_digest.as_bytes()
                }) =>
            {
                (Origin::Project(project.version()), Some(document))
            }
            _ => (Origin::Other, None),
        };
        if self.origin == origin {
            return;
        }
        self.origin = origin;
        let signals = self.panel.signals().iter();
        let new: Vec<_> = signals.map(|own| self.signal(own, project)).collect();
        if self.panel.signals().iter().eq(&new) {
            return;
        }
        for signal in &new {
            self.panel.remove(&signal.name);
        }
        for signal in new {
            let is_added = self.panel.add(signal);
            debug_assert!(is_added.is_ok(), "the signals have left their places");
        }
    }

    /// Returns a signal with the unit in the project, or without one.
    fn signal(&self, own: &Signal, project: Option<&Document>) -> Signal {
        let mut channels = self.channels().iter();
        let Some(channel) = channels.find(|channel| channel.name == own.name) else {
            return own.clone();
        };
        let found = project.and_then(|project| {
            let found = device::plotted_by_name(project, channel.name.as_str())?;
            is_type(&found.values, channel.value_type).then_some(found)
        });
        found.unwrap_or_else(|| plain(channel))
    }

    /// Adds the channel with a name. The next look at the project gives it its unit.
    pub fn add(&mut self, name: &Name) -> Result<(), AddError> {
        let mut channels = self.channels().iter();
        let channel = channels.find(|channel| channel.name == *name);
        let channel = channel.ok_or_else(|| AddError::Missing(name.clone()))?;
        self.panel.add(plain(channel)).map_err(AddError::Full)?;
        self.origin = Origin::Unknown;
        Ok(())
    }

    fn toggle(&mut self, name: &Name) {
        if self.panel.signals().iter().any(|own| own.name == *name) {
            self.panel.remove(name);
        } else {
            // The list has no entry to add one more than fit.
            let _ = self.add(name);
        }
    }

    /// Shows the panel with the controls of the record.
    pub fn show(&mut self, ui: &mut Ui, attempt: &mut Attempt) -> (Vec<Act>, Asked) {
        let (groups, state) = (groups(&self.panel), self.state());
        let (mut asked, mut chosen) = (Asked::default(), None);
        let controls = |ui: &mut Ui| {
            let hint = "Return to the samples of the device";
            asked.closes = ui.button("Close record").on_hover_text(hint).clicked();
            asked.show_open(ui);
            (chosen, asked.list) = show_list(ui, &groups);
        };
        let notes = |ui: &mut Ui| {
            attempt.show(ui);
            state.show(ui);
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
        (acts, asked)
    }

    fn state(&self) -> Description {
        let file = self.panel.files().first();
        let name = file.map_or("", File::name);
        Description {
            name: Shown(name).to_string(),
            fault: file.and_then(Fault::of),
            has_units: self.origin != Origin::Other,
        }
    }
}

/// Returns the header of a file. It has one run, also without samples.
fn header(file: &File) -> Option<&Header> {
    file.history().runs().next().map(nf_trace::Run::header)
}

/// Returns the channels of a file.
pub fn channels(file: &File) -> &[Channel] {
    header(file).map_or(&[], |header| &header.channels)
}

/// Returns the list with the channels of the open files.
pub fn groups(panel: &PlotPanel) -> Vec<Group> {
    let groups = panel.files().iter().map(|file| Group {
        name: file.name().to_owned(),
        entries: entries(panel, file),
    });
    groups.collect()
}

fn entries(panel: &PlotPanel, file: &File) -> Vec<Entry> {
    let signals = panel.signals();
    let is_full = signals.iter().count() >= MAX_SIGNALS;
    let entries = channels(file).iter().map(|channel| {
        let is_shown = signals.iter().any(|signal| signal.name == channel.name);
        Entry {
            name: channel.name.clone(),
            is_shown,
            is_enabled: is_shown || !is_full,
        }
    });
    entries.collect()
}

impl Fault {
    /// Returns the fault of a file; `None` for a complete one.
    pub fn of(file: &File) -> Option<Self> {
        let count = file.history().len();
        let text = match file.ending() {
            Ending::Complete => return None,
            Ending::Limit => format!("Only first {count} samples"),
            Ending::Cut => "[format error]: Truncated last sample".to_owned(),
            Ending::Damaged(error) => error.to_string(),
        };
        Some(Self { text, count })
    }

    /// Names the schedule of the file.
    pub fn of_schedule(self, name: &str) -> Self {
        let text = format!("{}, schedule {name}", self.text);
        Self { text, ..self }
    }

    pub fn show(self, ui: &mut Ui) {
        let text = RichText::new(self.text).color(ui.visuals().warn_fg_color);
        let hint = format!("The plot has the {} samples before it", self.count);
        ui.add(Label::new(text).truncate()).on_hover_text(hint);
        ui.separator();
    }
}

impl Description {
    fn show(self, ui: &mut Ui) {
        if let Some(fault) = self.fault {
            fault.show(ui);
        }
        let text = format!("Record {} in place of device", self.name);
        let label = ui.add(Label::new(RichText::new(text).weak()).truncate());
        label.on_hover_text("The device sends no samples for the plot while a record is open");
        ui.separator();
        if !self.has_units {
            let hint = "The record has another configuration than the project, or tells none";
            ui.weak("No units, other configuration").on_hover_text(hint);
            ui.separator();
        }
    }
}

/// Shows the button for the list of the channels. Returns the one that the user chooses, and the
/// place of the open list.
pub fn show_list(ui: &mut Ui, groups: &[Group]) -> (Option<Name>, Option<Rect>) {
    let config = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    let button = MenuButton::new("Signals").config(config);
    let mut chosen = None;
    let (button, list) = button.ui(ui, |ui| {
        let scrolled = ScrollArea::vertical().max_height(LIST_HEIGHT);
        scrolled.show(ui, |ui| {
            for group in groups {
                if groups.len() > 1 {
                    ui.weak(format!("Schedule {}", Shown(&group.name)));
                }
                for entry in &group.entries {
                    let mut is_shown = entry.is_shown;
                    let text = Shown(entry.name.as_str()).to_string();
                    let line = ui.add_enabled(entry.is_enabled, Checkbox::new(&mut is_shown, text));
                    if line.on_disabled_hover_text(Full.to_string()).changed() {
                        chosen = Some(entry.name.clone());
                    }
                }
            }
        });
        ui.min_rect().expand(LIST_MARGIN)
    });
    button.on_hover_text("Choose the signals of the record that the plot shows");
    (chosen, list.map(|list| list.inner))
}

/// Returns the signal of a channel without a unit.
pub fn plain(channel: &Channel) -> Signal {
    Signal {
        name: channel.name.clone(),
        values: match channel.value_type {
            Type::Float => Values::Float(Unit::Stored(String::new())),
            Type::Int => Values::Int,
            Type::Bool => Values::Bool,
        },
    }
}

impl fmt::Display for AddError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full(error) => error.fmt(f),
            Self::Missing(name) => {
                let name = Shown(name.as_str());
                write!(f, "[plot error]: Missing signal {name} in open record")
            }
            Self::NotRecorded(name) => {
                let name = Shown(name.as_str());
                write!(
                    f,
                    "[plot error]: Missing signal {name} in records of simulation"
                )
            }
        }
    }
}

impl std::error::Error for AddError {}
