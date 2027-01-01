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

//! Draft of a scenario that the user makes in the panel.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufReader};
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use nf_app::{ChangeError, Draft, DraftNeeds, Extent, Missing, Storage, Version};
use nf_core::catalog::{Bounds, Measure, Quantity};
use nf_core::compile::scenario::{NeededInput, NeededType, SignalType};
use nf_core::diagnostic::Diagnostic;
use nf_core::format::Format;
use nf_core::model::{
    self, BoolWaveform, ChannelName, FloatWaveform, GraphReference, ProjectPath, Real,
    RecordedChannel, SignalReference, SourceFile, Waveform,
};
use nf_core::netlist::Directory;
use nf_record::{ReadError, Reader, Type};

use crate::device;
use crate::document::Document;
use crate::host::Wake;

/// What a draft is of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Beginning {
    /// `None` for the top graph of the project.
    pub graph: Option<GraphReference>,
    pub extent: Extent,
}

/// Draft of the panel.
pub enum Drafting {
    None,
    /// The draft needs a catalog of the native firmware.
    Catalog(Beginning),
    Open(Box<Sketch>),
}

/// Draft with what the window knows of it.
pub struct Sketch {
    pub draft: Draft,
    /// Draft as it began or as its file has it, which is no loss.
    kept: Draft,
    place: Place,
    study: Study,
    /// Texts of fields that are no values, by the name of the field.
    pub refused: BTreeMap<String, Refusal>,
    measures: Measures,
    /// Channels of the chosen records.
    records: BTreeMap<ProjectPath, Channels>,
}

/// Channels of a record that a scenario can name.
pub type Channels = Vec<(ChannelName, Type)>;

/// Where a draft is beside the window.
enum Place {
    Unsaved,
    File {
        path: ProjectPath,
        /// Content as of the last save, to find a change by another program.
        written: Vec<u8>,
    },
}

/// State of a draft without a file.
pub const UNSAVED: &str = "not saved";

/// Text that a field did not take.
pub struct Refusal {
    pub text: String,
    pub reason: String,
}

/// Look at the project for a draft, in a thread beside the window.
struct Study {
    last: Option<(Matter, Examined)>,
    running: Option<(Matter, Receiver<Examined>)>,
    /// A file that only the draft names can have changed.
    is_due: bool,
}

type Examined = Result<DraftNeeds, Vec<Diagnostic>>;

/// What the needs of a draft depend on.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Matter {
    version: Version,
    graph: Option<GraphReference>,
    extent: Extent,
    catalog: ProjectPath,
}

/// Units of the inputs. The compiler finds them later than the needs.
#[derive(Default)]
struct Measures {
    of: Option<(Matter, bool)>,
    list: BTreeMap<SignalReference, Scale>,
}

/// Unit of the numbers in a field.
#[derive(Debug, Clone)]
pub struct Scale {
    measure: Measure,
    symbol: String,
}

impl Beginning {
    pub fn title(&self) -> String {
        title(self.graph.as_ref())
    }
}

fn title(graph: Option<&GraphReference>) -> String {
    match graph {
        Some(graph) => format!("Draft of {graph}"),
        None => "Draft of top graph".to_owned(),
    }
}

impl Scale {
    /// Returns the scale of numbers that are stored as they are entered.
    fn plain(symbol: &str) -> Self {
        Self {
            measure: Measure::Quantity(Quantity::parse("1").expect("text is a quantity")),
            symbol: symbol.to_owned(),
        }
    }

    pub fn time() -> Self {
        Self::plain("s")
    }

    pub fn frequency() -> Self {
        Self::plain("Hz")
    }

    pub fn symbol(&self) -> &str {
        &self.symbol
    }

    pub fn text(&self, value: &Real) -> String {
        self.measure.text(value.literal())
    }

    pub fn read(&self, name: &str, text: &str) -> Result<Real, String> {
        let all = Bounds {
            min: None,
            max: None,
        };
        let value = self.measure.read(name, text, &all);
        let value = value.map_err(|error| error.to_string())?;
        Real::from_literal(value).ok_or_else(|| format!("[type error]: Expected number for {name}"))
    }
}

impl Sketch {
    pub fn new(beginning: Beginning, catalog: ProjectPath) -> Self {
        let draft = Draft::new(beginning.graph, beginning.extent, catalog);
        Self {
            kept: draft.clone(),
            place: Place::Unsaved,
            draft,
            study: Study {
                last: None,
                running: None,
                is_due: false,
            },
            refused: BTreeMap::new(),
            measures: Measures::default(),
            records: BTreeMap::new(),
        }
    }

    pub fn title(&self) -> String {
        title(self.draft.graph.as_ref())
    }

    /// Returns whether the user has put work into the draft.
    pub fn has_changes(&self) -> bool {
        self.draft != self.kept || !self.refused.is_empty()
    }

    /// Looks at the project again, also when its open texts are the same. The last result stays
    /// until then, and the form with it.
    pub fn outdate(&mut self) {
        self.study.is_due = true;
    }

    fn matter(&self, document: &Document) -> Matter {
        Matter {
            version: document.version(),
            graph: self.draft.graph.clone(),
            extent: self.draft.extent.clone(),
            catalog: self.draft.catalog.clone(),
        }
    }

    /// Takes the result of the thread, and starts another look when it is of an earlier state.
    pub fn follow(&mut self, document: &Document, wake: &Wake) {
        if let Some((matter, result)) = self.study.running.take() {
            match result.try_recv() {
                Ok(needs) => self.study.last = Some((matter, needs)),
                Err(TryRecvError::Empty) => self.study.running = Some((matter, result)),
                Err(TryRecvError::Disconnected) => {}
            }
        }
        let matter = self.matter(document);
        if self.study.running.is_none() && (self.study.is_due || !self.study.is_of(&matter)) {
            self.study.is_due = false;
            let (sender, result) = channel();
            let (scenarios, draft) = (document.scenarios(), self.draft.clone());
            let storage = Directory(document.directory().to_owned());
            let wake = wake.clone();
            thread::spawn(move || {
                // The draft can be gone by now.
                let _ = sender.send(scenarios.examine(&storage, &draft));
                wake();
            });
            self.study.running = Some((matter.clone(), result));
        }
        let is_compiled = document.problems().is_current;
        if self.study.is_of(&matter) && self.measures.of != Some((matter.clone(), is_compiled)) {
            let inputs = self.needs().map(|needs| needs.needs.inputs.as_slice());
            let measures = inputs.unwrap_or_default().iter().filter_map(|input| {
                let graph = self.draft.graph.as_ref();
                let measure = device::measure_of(document, graph, &input.signal)?;
                let units = &document.shown()?.project().catalog().units;
                let symbol = measure.symbol(units);
                Some((input.signal.clone(), Scale { measure, symbol }))
            });
            self.measures = Measures {
                list: measures.collect(),
                of: Some((matter, is_compiled)),
            };
        }
    }

    /// Returns the needs as of the last look, which can be of an earlier state.
    pub fn needs(&self) -> Option<&DraftNeeds> {
        self.study.last.as_ref()?.1.as_ref().ok()
    }

    /// Returns the errors that keep the graph from being known.
    pub fn errors(&self) -> &[Diagnostic] {
        match &self.study.last {
            Some((_, Err(errors))) => errors,
            _ => &[],
        }
    }

    /// Returns the scale of the values of an input, without a unit while that is not known.
    pub fn scale(&self, input: &NeededInput) -> Scale {
        let scale = self.measures.list.get(&input.signal);
        scale.cloned().unwrap_or_else(|| Scale::plain(""))
    }

    /// Gives an input the values of a record: the channel with the name of the signal, else the
    /// first one of its type.
    pub fn play(
        &mut self,
        signal: &SignalReference,
        path: ProjectPath,
        channels: Channels,
    ) -> Result<(), String> {
        let inputs = self.needs().map(|needs| needs.needs.inputs.iter());
        let input = inputs.and_then(|mut inputs| inputs.find(|input| input.signal == *signal));
        // The project can have changed during the dialog.
        let Some(value_type) = input.and_then(channel_type) else {
            return Ok(());
        };
        let mut fitting = channels.iter().filter(|(_, own)| *own == value_type);
        let first = fitting.clone().next();
        let named = fitting.find(|(name, _)| name.as_str() == signal.as_str());
        let Some((channel, _)) = named.or(first) else {
            return Err(format!(
                "[type error]: Missing channel for {signal} in record"
            ));
        };
        let curve = Waveform::Playback(RecordedChannel {
            path: path.clone().into(),
            channel: channel.clone().into(),
            start: Real::from(0).into(),
        });
        self.draft.curves.insert(signal.clone(), curve);
        self.records.insert(path, channels);
        Ok(())
    }

    /// Adds a signal to the recorded ones. One that they have stays.
    pub fn record(&mut self, signal: &SignalReference) -> Result<(), &'static str> {
        let needs = self
            .study
            .last
            .as_ref()
            .and_then(|(_, own)| own.as_ref().ok());
        let needs = &needs.ok_or("The draft is being checked")?.needs;
        if !self.draft.recorded(needs).contains(signal) {
            self.draft.toggle_record(needs, signal);
        }
        Ok(())
    }

    /// Returns the channels of a chosen record that an input can take.
    pub fn channels(&self, path: &ProjectPath, input: &NeededInput) -> Vec<ChannelName> {
        let channels = self.records.get(path).into_iter().flatten();
        let fitting = channels.filter(|(_, own)| Some(*own) == channel_type(input));
        fitting.map(|(name, _)| name.clone()).collect()
    }

    /// Returns the draft with the rates of the project where the user has given none.
    fn complete(&self, document: &Document) -> Draft {
        let mut draft = self.draft.clone();
        for (name, rate) in device::rates(document, draft.graph.as_ref()) {
            draft.frequencies.entry(name).or_insert(rate);
        }
        draft
    }

    /// Returns the scenario of the present project as a file below no directory; `None` while
    /// its needs are not known.
    pub fn file(&self, document: &Document) -> Option<SourceFile> {
        if !self.study.is_of(&self.matter(document)) {
            return None;
        }
        let draft = self.complete(document);
        Some(document.scenarios().write(&draft, self.needs()?, None))
    }

    /// Returns the path of the file of the draft, relative to the directory of the project.
    pub fn path(&self) -> Option<&ProjectPath> {
        match &self.place {
            Place::Unsaved => None,
            Place::File { path, .. } => Some(path),
        }
    }

    /// Returns where the draft is, for the user.
    pub fn state(&self) -> String {
        match &self.place {
            Place::Unsaved => UNSAVED.to_owned(),
            Place::File { path, .. } if self.has_changes() => format!("{path}, changed"),
            Place::File { path, .. } => path.to_string(),
        }
    }

    /// Writes the draft to the file that it has. Fails when another program has changed the file.
    pub fn save(&mut self, document: &Document) -> Result<String, String> {
        let Place::File { path, written } = &self.place else {
            return Err("[io error]: Missing file of draft".to_owned());
        };
        let (path, written) = (path.clone(), written.clone());
        self.write(document, path, Some(written))
    }

    /// Writes the draft to a file in place of what the file has.
    pub fn save_to(&mut self, document: &Document, path: ProjectPath) -> Result<String, String> {
        let present = match fs::read(document.directory().join(path.as_str())) {
            Ok(present) => Some(present),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(format!("[io error]: Cannot read {path}: {error}")),
        };
        self.write(document, path, present)
    }

    /// Writes the draft to a file with the content `old`; `None` for a new file.
    fn write(
        &mut self,
        document: &Document,
        path: ProjectPath,
        old: Option<Vec<u8>>,
    ) -> Result<String, String> {
        if let Some(barrier) = self.barrier(document) {
            return Err(format!("[scenario error]: Cannot save draft: {barrier}"));
        }
        let needs = self.needs().ok_or("[scenario error]: Cannot save draft")?;
        let draft = self.complete(document);
        let bytes = document.scenarios().write(&draft, needs, Some(&path)).bytes;
        let mut storage = Directory(document.directory().to_owned());
        let result = match old {
            Some(old) => storage.replace(path.as_str(), &old, &bytes),
            None => storage.create(path.as_str(), &bytes),
        };
        result.map_err(|error| match error {
            ChangeError::Changed => {
                format!("[conflict error]: Cannot save, {path} changed on disk")
            }
            ChangeError::Io(error) => format!("[io error]: Cannot write {path}: {error}"),
        })?;
        self.kept = self.draft.clone();
        let name = path.to_string();
        self.place = Place::File {
            path,
            written: bytes,
        };
        Ok(name)
    }

    /// Returns the errors of the values, such as a time after the end.
    pub fn faults(&self, document: &Document) -> Vec<String> {
        let file = self.file(document);
        let faults = file.map(|file| model::check(&file, Format::Scenario));
        let faults = faults.into_iter().flatten();
        // The user does not see the lines of the text.
        faults
            .map(|fault| format!("[{}]: {}", fault.code, fault.headline))
            .collect()
    }

    /// Returns the reason why the draft cannot run now.
    pub fn barrier(&self, document: &Document) -> Option<String> {
        if !self.errors().is_empty() {
            return Some("The draft has errors".to_owned());
        }
        let Some(needs) = self
            .needs()
            .filter(|_| self.study.is_of(&self.matter(document)))
        else {
            return Some("The draft is being checked".to_owned());
        };
        if let Some(field) = self.refused.keys().next() {
            return Some(format!("Invalid value of {field}"));
        }
        if let Some(missing) = self.complete(document).missing(needs) {
            return Some(match missing {
                Missing::Block => "No block runs".to_owned(),
                Missing::Curve(signal) => format!("Input {signal} has no curve"),
                Missing::Type(signal, link_type) => {
                    format!("Input {signal} has the type {link_type}, for which there is no curve")
                }
                Missing::Frequency(schedule) => format!("Schedule {schedule} has no rate"),
                Missing::Priority(schedule) => format!("Schedule {schedule} has no priority"),
                Missing::Record => "No signal is recorded".to_owned(),
            });
        }
        let has_faults = !self.faults(document).is_empty();
        has_faults.then(|| "The draft has errors".to_owned())
    }
}

/// Returns the type of a channel for an input, as the scenario reads it.
fn channel_type(input: &NeededInput) -> Option<Type> {
    match input.signal_type {
        NeededType::Unsupported(_) => None,
        NeededType::Known(SignalType::Bool) => Some(Type::Bool),
        NeededType::Known(SignalType::Float) | NeededType::Open => Some(Type::Float),
    }
}

/// Reads the channels of a record. Its samples stay unread.
pub fn channels(record: &Path) -> Result<Channels, String> {
    let file = fs::File::open(record).map_err(ReadError::Io);
    let reader = file.and_then(|file| Reader::new(BufReader::new(file)));
    let reader = reader.map_err(|error| error.to_string())?;
    let channels = reader.header().channels.iter();
    let named = channels
        .filter_map(|channel| Some((ChannelName::new(channel.name.as_str())?, channel.value_type)));
    Ok(named.collect())
}

impl Study {
    fn is_of(&self, matter: &Matter) -> bool {
        self.last.as_ref().is_some_and(|(own, _)| own == matter)
    }
}

/// Form of a curve in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Constant,
    Step,
    Ramp,
    Sine,
    ConstantBool,
    Switch,
}

impl Form {
    pub const FLOAT: [Self; 4] = [Self::Constant, Self::Step, Self::Ramp, Self::Sine];
    pub const BOOL: [Self; 2] = [Self::ConstantBool, Self::Switch];

    pub fn text(self) -> &'static str {
        match self {
            Self::Constant | Self::ConstantBool => "constant",
            Self::Step => "step",
            Self::Ramp => "ramp",
            Self::Sine => "sine",
            Self::Switch => "switch",
        }
    }

    /// Returns a curve of the form that a user can go on from.
    pub fn curve(self, duration: &Real) -> Waveform {
        let zero = || Real::from(0).into();
        let one = || Real::from(1).into();
        // A tenth of the time leaves room for the values before and after.
        let part = |factor: f32| {
            let time = Real::new(duration.get() * factor);
            time.unwrap_or_else(|| 0.into()).into()
        };
        match self {
            Self::Constant => Waveform::Float(FloatWaveform::Constant(zero())),
            Self::Step => Waveform::Float(FloatWaveform::Step {
                at: part(0.1),
                from: zero(),
                to: one(),
            }),
            Self::Ramp => Waveform::Float(FloatWaveform::Ramp {
                at: part(0.1),
                until: part(0.5),
                from: zero(),
                to: one(),
            }),
            Self::Sine => Waveform::Float(FloatWaveform::Sine {
                frequency: one(),
                amplitude: one(),
                offset: zero(),
            }),
            Self::ConstantBool => Waveform::Bool(BoolWaveform::Constant(false.into())),
            Self::Switch => Waveform::Bool(BoolWaveform::Switch {
                from: false.into(),
                times: vec![part(0.5)],
            }),
        }
    }
}

/// Reads whole numbers for a schedule. The rules of the scenario check their ranges.
pub fn whole<T: std::str::FromStr>(name: &str, text: &str) -> Result<T, String> {
    let number = text.trim().parse();
    number.map_err(|_| format!("[type error]: Expected whole number for {name}"))
}
