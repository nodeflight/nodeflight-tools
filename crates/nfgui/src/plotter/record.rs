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

/// Line of the list with the channels of a record.
struct Entry {
    name: Name,
    is_shown: bool,
    /// The plot has no space for another signal otherwise.
    is_enabled: bool,
}

/// What the user has to know about an open record.
struct Description {
    name: String,
    /// Reason why samples of the file are missing, with an explanation.
    fault: Option<(String, String)>,
    has_units: bool,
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

    fn header(&self) -> Option<&Header> {
        // A file has one run, also without samples.
        self.panel
            .history()
            .runs()
            .next()
            .map(nf_trace::Run::header)
    }

    fn channels(&self) -> &[Channel] {
        self.header().map_or(&[], |header| &header.channels)
    }

    /// Lets the units follow the project while the record is of its configuration.
    pub fn follow(&mut self, document: &Document) {
        let digest = self.header().and_then(|header| header.config_digest);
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
            let is_same = matches!(
                (&found.values, channel.value_type),
                (Values::Float(_), Type::Float)
                    | (Values::Int, Type::Int)
                    | (Values::Bool, Type::Bool)
            );
            is_same.then_some(found)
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
        let (entries, state) = (self.entries(), self.state());
        let (mut asked, mut chosen) = (Asked::default(), None);
        let controls = |ui: &mut Ui| {
            let hint = "Return to the samples of the device";
            asked.closes = ui.button("Close record").on_hover_text(hint).clicked();
            asked.show_open(ui);
            (chosen, asked.list) = show_list(ui, &entries);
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

    fn entries(&self) -> Vec<Entry> {
        let signals = self.panel.signals();
        let is_full = signals.iter().count() >= MAX_SIGNALS;
        let entries = self.channels().iter().map(|channel| {
            let is_shown = signals.iter().any(|signal| signal.name == channel.name);
            Entry {
                name: channel.name.clone(),
                is_shown,
                is_enabled: is_shown || !is_full,
            }
        });
        entries.collect()
    }

    fn state(&self) -> Description {
        let count = self.panel.history().len();
        let file = self.panel.file();
        let fault = file.and_then(|file| match file.ending() {
            Ending::Complete => None,
            Ending::Limit => Some(format!("Only first {count} samples")),
            Ending::Cut => Some("[format error]: Truncated last sample".to_owned()),
            Ending::Damaged(error) => Some(error.to_string()),
        });
        let name = file.map_or("", File::name);
        Description {
            name: Shown(name).to_string(),
            fault: fault.map(|text| (text, format!("The plot has the {count} samples before it"))),
            has_units: self.origin != Origin::Other,
        }
    }
}

impl Description {
    fn show(self, ui: &mut Ui) {
        if let Some((text, hint)) = self.fault {
            let text = RichText::new(text).color(ui.visuals().warn_fg_color);
            ui.add(Label::new(text).truncate()).on_hover_text(hint);
            ui.separator();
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
fn show_list(ui: &mut Ui, entries: &[Entry]) -> (Option<Name>, Option<Rect>) {
    let config = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    let button = MenuButton::new("Signals").config(config);
    let mut chosen = None;
    let (button, list) = button.ui(ui, |ui| {
        let scrolled = ScrollArea::vertical().max_height(LIST_HEIGHT);
        scrolled.show(ui, |ui| {
            for entry in entries {
                let mut is_shown = entry.is_shown;
                let text = Shown(entry.name.as_str()).to_string();
                let line = ui.add_enabled(entry.is_enabled, Checkbox::new(&mut is_shown, text));
                if line.on_disabled_hover_text(Full.to_string()).changed() {
                    chosen = Some(entry.name.clone());
                }
            }
        });
        ui.min_rect().expand(LIST_MARGIN)
    });
    button.on_hover_text("Choose the signals of the record that the plot shows");
    (chosen, list.map(|list| list.inner))
}

/// Returns the signal of a channel without a unit.
fn plain(channel: &Channel) -> Signal {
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
        }
    }
}

impl std::error::Error for AddError {}
