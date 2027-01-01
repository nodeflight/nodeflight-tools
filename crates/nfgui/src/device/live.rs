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

//! Present values of a device at the wires of the graph on the screen.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::Context;
use nf_app::Snapshot;
use nf_core::catalog::{self, DisplayUnit, LinkType, Measure, Module, Quantity, ValueType};
use nf_core::compile::{Computed, Instance, Signal, Signals};
use nf_core::model::{
    self, BlockKind, GraphReference, HierarchicalName, Name, SignalParts, SignalReference,
    WireReference,
};
use nf_device::live::Event;
use nf_diagram::{ItemId, Picture, WireId, WireValue, WireValues};
use nfcp::monitor::Source;
use nfcp::param::Value;

use super::worker::{Run, Sought};
use crate::document::{Compiled, Document, Place};
use crate::inspector::declared;
use crate::plot;

/// Age from which a value is not the present one.
const EXPIRY: Duration = Duration::from_secs(2);

/// Graph on the screen.
pub struct Scene {
    pub picture: Arc<Picture>,
    pub place: Place,
}

/// Values at the wires, as the user has switched them.
#[derive(Default)]
pub enum Live {
    #[default]
    Off,
    /// There are none, for this reason.
    Waiting(&'static str),
    /// The compiler runs on a change. The device goes on, since most changes keep the values.
    Held(Stream),
    Shown(Stream),
}

/// Values of one run of a device for the wires of one graph.
pub struct Stream {
    run: Run,
    wires: Wires,
    samples: HashMap<Source, Sample>,
    /// Sources without a value, with the reason of the device.
    refused: BTreeMap<String, String>,
    flow: Flow,
}

struct Sample {
    value: Value,
    at: Instant,
}

impl Sample {
    /// Returns for how long the value is still the present one; `None` when it is too old.
    fn rest(&self, now: Instant) -> Option<Duration> {
        let rest = EXPIRY.checked_sub(now.saturating_duration_since(self.at))?;
        (!rest.is_zero()).then_some(rest)
    }
}

/// What the device has told last.
enum Flow {
    Nothing,
    Values,
    NoSamples,
    NoMonitor,
    Failed(String),
}

/// What keeps the values away.
#[derive(Debug, Clone, Copy)]
pub(super) enum Barrier {
    /// The compiler runs on the present texts.
    Checking,
    Other(&'static str),
}

/// Wires of a graph in one of its instances, with the sources of their values.
struct Wires {
    /// It is another one after each change of the graph and each result of the compiler.
    picture: Arc<Picture>,
    /// `None` for the top graph.
    instance: Option<HierarchicalName>,
    /// By the starts of the wires.
    readings: HashMap<WireId, Reading>,
}

/// Value of a wire and its form for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Reading {
    source: Source,
    value_type: ValueType,
    /// Unit that the project has chosen in place of rad/s.
    chosen: Option<DisplayUnit>,
    /// Empty without one.
    unit: String,
}

impl Live {
    /// Switches the values. Returns what the thread has to know.
    pub(super) fn switch(&mut self, is_on: bool) -> Option<Sought> {
        if is_on == self.is_on() {
            return None;
        }
        let next = match is_on {
            true => Self::Waiting("No values yet"),
            false => Self::Off,
        };
        self.end(next)
    }

    pub fn is_on(&self) -> bool {
        !matches!(self, Self::Off)
    }

    /// Ends the values of a run that is over, before the window follows the next one.
    pub(super) fn interrupt(&mut self) {
        if let Self::Held(_) | Self::Shown(_) = self {
            *self = Self::Waiting("No connected device");
        }
    }

    fn end(&mut self, next: Self) -> Option<Sought> {
        match std::mem::replace(self, next) {
            Self::Off | Self::Waiting(_) => None,
            Self::Held(stream) | Self::Shown(stream) => Some(Sought {
                run: stream.run,
                sources: Vec::new(),
            }),
        }
    }

    /// Adapts the values to the device, the project and the graph on the screen. Returns what
    /// the thread has to know.
    pub(super) fn follow(
        &mut self,
        document: Option<&Document>,
        scene: Option<Scene>,
        run: Result<&Run, Barrier>,
    ) -> Option<Sought> {
        if !self.is_on() {
            return None;
        }
        let found = run.and_then(|run| Ok((run, Aim::find(document, scene)?)));
        let (run, aim) = match found {
            Ok(found) => found,
            Err(Barrier::Checking) => {
                *self = match std::mem::take(self) {
                    Self::Shown(stream) | Self::Held(stream) => Self::Held(stream),
                    Self::Off | Self::Waiting(_) => Self::Waiting(CHECKING),
                };
                return None;
            }
            Err(Barrier::Other(reason)) => return self.end(Self::Waiting(reason)),
        };
        let last = match self {
            Self::Held(stream) | Self::Shown(stream) => Some(&*stream),
            Self::Off | Self::Waiting(_) => None,
        };
        let last = last.filter(|own| own.run == *run);
        let new = match last {
            Some(last) if last.wires.is_of(&aim) => None,
            _ => Some(Wires::new(&aim)),
        };
        if new.as_ref().is_some_and(|new| new.readings.is_empty()) {
            return self.end(Self::Waiting("No wire of the graph has a value to show"));
        }
        let last = match std::mem::take(self) {
            Self::Held(stream) | Self::Shown(stream) if stream.run == *run => Some(stream),
            _ => None,
        };
        let (stream, is_sought) = match (last, new) {
            (last, Some(wires)) => {
                let is_known = |own: &Stream| own.wires.sources() == wires.sources();
                let is_sought = !last.as_ref().is_some_and(is_known);
                let stream = match last {
                    Some(last) => last.with(wires),
                    None => Stream::new(run.clone(), wires),
                };
                (Some(stream), is_sought)
            }
            (last, None) => (last, false),
        };
        let stream = stream?;
        let sought = is_sought.then(|| Sought {
            run: stream.run.clone(),
            sources: stream.wires.sources(),
        });
        *self = Self::Shown(stream);
        sought
    }

    /// Takes news of the thread, unless they are about another run.
    pub(super) fn take(&mut self, run: &Run, at: Instant, news: Result<Vec<Event>, String>) {
        let (Self::Held(stream) | Self::Shown(stream)) = self else {
            return;
        };
        if stream.run != *run {
            return;
        }
        let events = match news {
            Ok(events) => events,
            Err(reason) => {
                stream.samples.clear();
                stream.flow = Flow::Failed(reason);
                return;
            }
        };
        for event in events {
            match event {
                Event::Reading { source, value } => {
                    stream.flow = Flow::Values;
                    stream.refused.remove(source.as_str());
                    if stream.wires.has(source.as_str()) {
                        stream.samples.insert(source, Sample { value, at });
                    }
                }
                Event::Refused { source, failure } => {
                    if stream.wires.has(source.as_str()) {
                        let (source, reason) = (source.to_string(), failure.to_string());
                        stream.refused.insert(source, reason);
                    }
                }
                Event::NoSamples => stream.flow = Flow::NoSamples,
                Event::NoMonitor => stream.flow = Flow::NoMonitor,
            }
        }
    }

    /// Returns why the wires have no values; `None` while they have some, and without the
    /// switch.
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Off => None,
            Self::Waiting(reason) => Some(reason),
            Self::Held(_) => Some(CHECKING),
            Self::Shown(stream) => match &stream.flow {
                // The link of a silent device counts as lost only some time after its values
                // have gone.
                Flow::Values if stream.is_silent() => Some("No fresh values from the device"),
                Flow::Values => None,
                Flow::Nothing => Some("Waiting for the first values"),
                Flow::NoSamples => Some("No values: a schedule of the device does not run"),
                Flow::NoMonitor => Some("No values: every monitor of the device is in use"),
                Flow::Failed(reason) => Some(reason),
            },
        }
    }

    /// Returns the sources that the device has no value for, each with the reason.
    pub fn refused(&self) -> impl Iterator<Item = (&str, &str)> {
        let refused = match self {
            Self::Off | Self::Waiting(_) => None,
            Self::Held(stream) | Self::Shown(stream) => Some(stream.refused.iter()),
        };
        let refused = refused.into_iter().flatten();
        refused.map(|(source, reason)| (source.as_str(), reason.as_str()))
    }

    /// Returns the values for a picture, and lets the window draw again when the first of
    /// them is too old.
    pub fn values(&self, ctx: &Context, picture: &Arc<Picture>) -> WireValues {
        let Self::Shown(stream) = self else {
            return WireValues::new();
        };
        if !Arc::ptr_eq(&stream.wires.picture, picture) {
            return WireValues::new();
        }
        let now = Instant::now();
        let readings = stream.wires.readings.iter();
        let values = readings.map(|(start, reading)| {
            let sample = stream.samples.get(&reading.source);
            let fresh = sample.and_then(|own| Some((own, own.rest(now)?)));
            if let Some((_, rest)) = fresh {
                ctx.request_repaint_after(rest);
            }
            let value = WireValue {
                text: fresh.map(|(own, _)| reading.text(own.value)),
                widest: reading.widest(),
                unit: reading.unit.clone(),
            };
            (start.clone(), value)
        });
        values.collect()
    }
}

const CHECKING: &str = "Checking the project, values follow";

/// Graph on the screen with what the compiler knows of it.
struct Aim<'a> {
    picture: Arc<Picture>,
    instance: Option<HierarchicalName>,
    computed: &'a Computed,
    signals: &'a Signals,
}

/// Returns the signal of the wires from a start for a plot, or why it has none.
pub fn plotted(
    document: Option<&Document>,
    scene: Option<Scene>,
    start: &WireReference,
) -> Result<plot::Signal, &'static str> {
    let aim = match Aim::find(document, scene) {
        Ok(aim) => aim,
        Err(Barrier::Other(reason)) => return Err(reason),
        Err(Barrier::Checking) => {
            return Err(match document.map(Document::compiled) {
                Some(Compiled::Errors | Compiled::Invalid(_)) => "The project has errors",
                _ => "Check of project runs",
            });
        }
    };
    let instance = aim.instance.as_ref();
    let signal = aim.signals.get(instance, start);
    let signal = signal.ok_or("No source of wire")?;
    let units = &aim.picture.project().project().catalog().units;
    let starts = aim.picture.wire_starts();
    let mut wires = starts.filter(|(_, _, own)| aim.signals.get(instance, own) == Some(signal));
    let known = wires.find_map(|(wire, _, _)| quantity(aim.computed, instance, wire));
    let known = known.map(|own| units.symbol_of(own));
    let reading = Reading::new(aim.picture.project(), signal, known);
    let signal = reading.and_then(|own| own.plotted());
    signal.ok_or("Signal without single value")
}

/// Returns a signal of the present project by the name of its source, with the unit `unit` when
/// its declaration has none; `None` for a source that the project does not have.
pub fn plotted_again(project: &Snapshot, name: &str, unit: &str) -> Option<plot::Signal> {
    let signal = match name.strip_prefix('@') {
        Some(param) => Signal::Param(HierarchicalName::new(param)?),
        None => {
            let (block, output) = name.rsplit_once('.')?;
            let block = HierarchicalName::new(block)?;
            let mut outputs = module_of(project, &block)?.outputs.iter();
            let link_type = outputs.find(|own| own.name == *output)?.signal.link_type();
            Signal::Output {
                block,
                output: output.to_owned(),
                link_type,
            }
        }
    };
    let reading = Reading::new(project, &signal, None)?;
    let is_open = reading.unit.is_empty() && reading.value_type == ValueType::Float;
    let reading = match is_open {
        true => Reading::new(project, &signal, Some(unit.to_owned()))?,
        false => reading,
    };
    reading.plotted()
}

/// Returns a signal of the present project by the name of its source, with the unit that the
/// compiler has found at its readers when its declaration has none.
pub fn plotted_by_name(document: &Document, name: &str) -> Option<plot::Signal> {
    let project = document.shown()?;
    let known = read_quantity(project, document, name);
    let known = known.map(|own| project.project().catalog().units.symbol_of(own));
    plotted_again(project, name, &known.unwrap_or_default())
}

/// Returns the measure of a float that a graph reads, by its name in the graph; `None` while it
/// is not known. Of several instances of the graph, the first one counts.
pub fn measure_of(
    document: &Document,
    graph: Option<&GraphReference>,
    name: &SignalReference,
) -> Option<Measure> {
    let instance = match graph {
        None => None,
        Some(graph) => Some(&first_instance(document, graph)?.name),
    };
    let start = match name.parts() {
        SignalParts::Port(port) => WireReference::Inport(Name::new(port)?),
        SignalParts::Output { block, output } => WireReference::Output {
            block: Name::new(block)?,
            output: Name::new(output)?,
        },
    };
    let source = document.signals()?.get(instance, &start)?.to_string();
    match plotted_by_name(document, &source)?.values {
        plot::Values::Float(plot::Unit::AngularVelocity(unit)) => {
            Some(Measure::AngularVelocity(unit))
        }
        plot::Values::Float(plot::Unit::Stored(_)) => {
            let quantity = read_quantity(document.shown()?, document, &source)?;
            Some(Measure::Quantity(quantity.clone()))
        }
        plot::Values::Int | plot::Values::Bool => None,
    }
}

/// Returns the rates of the schedules of a graph in Hz, as far as the project tells them and a
/// scenario can have them. Of several instances of the graph, the first one counts.
pub fn rates(document: &Document, graph: Option<&GraphReference>) -> BTreeMap<Name, u32> {
    let Some(computed) = document.computed() else {
        return BTreeMap::new();
    };
    let whole = |name: &Name, schedule: &Name| {
        let rate: f64 = computed.rates.get(schedule)?.parse().ok()?;
        let is_whole = rate.fract() == 0.0 && (1.0..=1e6).contains(&rate);
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        is_whole.then_some((name.clone(), rate as u32))
    };
    match graph {
        None => {
            let names = computed.rates.keys();
            names.filter_map(|name| whole(name, name)).collect()
        }
        Some(graph) => {
            let instance = first_instance(document, graph).into_iter();
            let schedules = instance.flat_map(|own| &own.schedules);
            schedules
                .filter_map(|(port, schedule)| whole(port, schedule))
                .collect()
        }
    }
}

fn first_instance<'a>(document: &'a Document, graph: &GraphReference) -> Option<&'a Instance> {
    let graphs = document.shown()?.graphs();
    let file = graphs
        .iter()
        .find(|file| file.owner.reference().as_ref() == Some(graph))?;
    document.computed()?.instances.get(file.path)?.first()
}

/// Returns the quantity of an input or an outport that reads the source with this name.
fn read_quantity<'a>(
    project: &Snapshot,
    document: &'a Document,
    name: &str,
) -> Option<&'a Quantity> {
    let (computed, signals) = (document.computed()?, document.signals()?);
    let top = (project.project().top().path(), None);
    let below = computed.instances.iter().flat_map(|(path, instances)| {
        let instances = instances.iter();
        instances.map(move |instance| (path.as_str(), Some(&instance.name)))
    });
    let mut places = std::iter::once(top).chain(below);
    places.find_map(|(path, instance)| {
        // Most graphs do not have the source.
        let mut starts = signals.iter(instance);
        if !starts.any(|(_, signal)| signal.to_string() == name) {
            return None;
        }
        let is_own = |start: &WireReference| {
            let signal = signals.get(instance, start);
            signal.is_some_and(|own| own.to_string() == name)
        };
        let (_, graph) = project.graph(path)?;
        let mut inputs = graph.blocks.iter().flat_map(|block| {
            let own = block.inputs.iter();
            own.map(move |input| (block, input))
        });
        let input = inputs.find_map(|(block, input)| {
            let model::Source::Wire { from, .. } = &input.source else {
                return None;
            };
            if !is_own(&from.value) {
                return None;
            }
            let block = block.name.value.as_str();
            let block = match instance {
                Some(instance) => HierarchicalName::new(&format!("{instance}/{block}")),
                None => HierarchicalName::new(block),
            };
            computed
                .quantities
                .get(&(block?, input.name.value.to_string()))
        });
        let mut outports = graph.outports.iter();
        input.or_else(|| {
            outports.find_map(|outport| {
                let from = outport.from.as_ref()?;
                let key = (instance?.clone(), outport.name.value.to_string());
                let quantity = computed.outport_quantities.get(&key)?;
                is_own(&from.value).then_some(quantity)
            })
        })
    })
}

impl<'a> Aim<'a> {
    fn find(document: Option<&'a Document>, scene: Option<Scene>) -> Result<Self, Barrier> {
        let Some(scene) = scene else {
            return Err(Barrier::Other("No open graph"));
        };
        let found = document.and_then(|own| Some((own.computed()?, own.signals()?)));
        let Some((computed, signals)) = found else {
            return Err(Barrier::Checking);
        };
        Ok(Self {
            instance: instance(&scene, computed).map_err(Barrier::Other)?,
            picture: scene.picture,
            computed,
            signals,
        })
    }
}

impl Stream {
    /// Returns whether it has had values, and all of them are too old.
    fn is_silent(&self) -> bool {
        let now = Instant::now();
        let mut samples = self.samples.values();
        !self.samples.is_empty() && samples.all(|own| own.rest(now).is_none())
    }

    fn new(run: Run, wires: Wires) -> Self {
        Self {
            run,
            wires,
            samples: HashMap::new(),
            refused: BTreeMap::new(),
            flow: Flow::Nothing,
        }
    }

    /// Goes on with other wires. A source that stays keeps its value.
    fn with(mut self, wires: Wires) -> Self {
        self.samples.retain(|source, _| wires.has(source.as_str()));
        self.refused.retain(|source, _| wires.has(source));
        Self { wires, ..self }
    }
}

impl Wires {
    fn is_of(&self, aim: &Aim<'_>) -> bool {
        Arc::ptr_eq(&self.picture, &aim.picture) && self.instance == aim.instance
    }

    fn new(aim: &Aim<'_>) -> Self {
        let Aim {
            picture,
            instance,
            computed,
            signals,
        } = aim;
        let units = &picture.project().project().catalog().units;
        // Every wire of a source has its quantity, and the compiler knows it at some of them.
        let mut quantities: HashMap<String, &Quantity> = HashMap::new();
        let mut found: HashMap<WireId, &Signal> = HashMap::new();
        for (wire, start, reference) in picture.wire_starts() {
            let Some(signal) = signals.get(instance.as_ref(), &reference) else {
                continue;
            };
            if let Some(quantity) = quantity(computed, instance.as_ref(), wire) {
                quantities.insert(signal.to_string(), quantity);
            }
            found.insert(start.clone(), signal);
        }
        let readings = found.into_iter().filter_map(|(start, signal)| {
            let name = signal.to_string();
            let known = quantities.get(&name).map(|own| units.symbol_of(own));
            Some((start, Reading::new(picture.project(), signal, known)?))
        });
        Self {
            readings: readings.collect(),
            picture: picture.clone(),
            instance: instance.clone(),
        }
    }

    fn has(&self, source: &str) -> bool {
        let mut readings = self.readings.values();
        readings.any(|own| own.source.as_str() == source)
    }

    /// Returns the sources without repetitions, sorted.
    fn sources(&self) -> Vec<Source> {
        let sources = self.readings.values().map(|own| own.source.clone());
        let mut sources: Vec<Source> = sources.collect();
        sources.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        sources.dedup();
        sources
    }
}

impl Reading {
    /// Finds the form of a value; `None` for a value that no monitor shows. `known` is the
    /// unit that the compiler has found at a reader.
    fn new(project: &Snapshot, signal: &Signal, known: Option<String>) -> Option<Self> {
        // The device refuses longer names.
        let source = Source::new(signal.to_string()).ok()?;
        let (value_type, chosen, unit) = match signal {
            Signal::Output {
                block,
                output,
                link_type,
            } => {
                let LinkType::Value(value_type) = *link_type else {
                    return None;
                };
                let output = module_of(project, block)
                    .and_then(|own| own.outputs.iter().find(|own| own.name == *output));
                let measure = output.and_then(|own| match &own.signal {
                    catalog::Signal::Float(own) => Some(&own.quantity),
                    _ => None,
                });
                let chosen = measure.and_then(|own| own.unit());
                let declared = measure
                    .map(|own| own.quantity())
                    .filter(|own| own.variables().next().is_none());
                let units = &project.project().catalog().units;
                let unit = match chosen {
                    Some(unit) => Some(unit.to_string()),
                    None => known.or_else(|| Some(units.symbol_of(declared?))),
                };
                (value_type, chosen, unit.unwrap_or_default())
            }
            Signal::Param(name) => {
                let (kind, unit) = declared(project, name.as_str())?;
                (kind.value_type(), kind.unit(), unit)
            }
        };
        Some(Self {
            source,
            value_type,
            chosen,
            unit,
        })
    }

    /// Returns the signal for a plot; `None` for a name that no record can have.
    fn plotted(self) -> Option<plot::Signal> {
        let values = match self.value_type {
            ValueType::Bool => plot::Values::Bool,
            ValueType::Int => plot::Values::Int,
            ValueType::Float => plot::Values::Float(match self.chosen {
                Some(unit) => plot::Unit::AngularVelocity(unit),
                None => plot::Unit::Stored(self.unit),
            }),
        };
        Some(plot::Signal {
            name: nf_record::Name::new(self.source.as_str())?,
            values,
        })
    }

    fn text(&self, value: Value) -> String {
        match value {
            Value::Bool(value) => value.to_string(),
            Value::Int(value) => integer(value),
            Value::Float(value) => number(match self.chosen {
                Some(unit) => unit.number(f64::from(value)),
                None => value.into(),
            }),
        }
    }

    /// Returns the widest text of the type.
    fn widest(&self) -> &'static str {
        match self.value_type {
            ValueType::Bool => "false",
            ValueType::Int => "-000000",
            ValueType::Float => "-0.0e-0",
        }
    }
}

/// Returns the instance whose values the graph on the screen has, `None` for the top graph,
/// or why there is not exactly one.
fn instance(scene: &Scene, computed: &Computed) -> Result<Option<HierarchicalName>, &'static str> {
    const NO_INSTANCE: &str = "No instance of the graph in the project";
    let Place { root, instance } = &scene.place;
    let name = if root == scene.picture.project().project().top().path() {
        if instance.is_empty() {
            return Ok(None);
        }
        instance.clone()
    } else {
        let instances = computed.instances.get(root).map_or(&[][..], Vec::as_slice);
        match instances {
            [] => return Err(NO_INSTANCE),
            [own] if instance.is_empty() => own.name.to_string(),
            [own] => format!("{}/{instance}", own.name),
            _ => return Err("Several instances of the graph: open one from the graph above"),
        }
    };
    HierarchicalName::new(&name).map(Some).ok_or(NO_INSTANCE)
}

/// Returns the quantity that the compiler has found for a wire in an instance.
fn quantity<'a>(
    computed: &'a Computed,
    instance: Option<&HierarchicalName>,
    wire: &WireId,
) -> Option<&'a Quantity> {
    match &wire.block {
        ItemId::Block(block) => {
            let name = match instance {
                Some(instance) => HierarchicalName::new(&format!("{instance}/{block}")),
                None => HierarchicalName::new(block),
            };
            let nf_diagram::PortId::Input(input) = &wire.port else {
                return None;
            };
            computed.quantities.get(&(name?, input.to_string()))
        }
        ItemId::Outport(name) => {
            let key = (instance?.clone(), name.to_string());
            computed.outport_quantities.get(&key)
        }
        ItemId::Note(_) | ItemId::Inport(_) | ItemId::Label(_) | ItemId::Tag { .. } => None,
    }
}

/// Returns the module of a block of the netlist.
fn module_of<'a>(project: &'a Snapshot, block: &HierarchicalName) -> Option<&'a Module> {
    let mut path = project.project().top().path();
    let (instances, block) = match block.as_str().rsplit_once('/') {
        Some((instances, block)) => (Some(instances), block),
        None => (None, block.as_str()),
    };
    for instance in instances.into_iter().flat_map(|own| own.split('/')) {
        path = project.target(path, instance)?;
    }
    let (_, graph) = project.graph(path)?;
    match &graph.blocks.get(block)?.kind {
        BlockKind::Module(name) => project.project().catalog().modules.get(&name.value),
        BlockKind::Graph { .. } => None,
    }
}

/// Most characters of a number without its sign, and of one with an exponent.
const DIGITS: usize = 5;
const EXPONENT_DIGITS: usize = 6;
/// Largest integer with all of its digits.
const LARGEST: u32 = 999_999;

/// Writes a number with as many decimals as there is room for, three at most.
fn number(value: f64) -> String {
    if !value.is_finite() {
        // `NaN`, `inf` or `-inf`.
        return value.to_string();
    }
    if value == 0.0 {
        return "0.000".to_owned();
    }
    if value.abs() < 0.001 {
        return exponent(value);
    }
    let mut texts = (0..=3).rev().map(|decimals| format!("{value:.decimals$}"));
    let fitting = texts.find(|text| text.trim_start_matches('-').len() <= DIGITS);
    fitting.unwrap_or_else(|| exponent(value))
}

fn exponent(value: f64) -> String {
    let long = format!("{value:.1e}");
    if long.trim_start_matches('-').len() <= EXPONENT_DIGITS {
        return long;
    }
    format!("{value:.0e}")
}

fn integer(value: i32) -> String {
    if value.unsigned_abs() <= LARGEST {
        value.to_string()
    } else {
        exponent(value.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_has_as_many_decimals_as_fit() {
        let expected = [
            (0.0, "0.000"),
            (-0.0, "0.000"),
            (1.0, "1.000"),
            (-9.9996, "-10.00"),
            (12.3456, "12.35"),
            (-123.456, "-123.5"),
            (1234.56, "1235"),
            (99_999.4, "99999"),
            (99_999.6, "1.0e5"),
            (-1.5e12, "-1.5e12"),
            (0.001, "0.001"),
            (-0.000_123_4, "-1.2e-4"),
            (1.2e-38, "1e-38"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "inf"),
            (f64::NEG_INFINITY, "-inf"),
        ];
        for (value, text) in expected {
            assert_eq!(number(value), text);
            assert!(text.len() <= "-0.0e-0".len());
        }
    }

    #[test]
    fn a_value_has_the_unit_of_the_project() {
        let reading = |value_type, chosen: Option<DisplayUnit>| Reading {
            source: Source::new("turn.out").expect("source is valid"),
            value_type,
            chosen,
            unit: chosen.map(|own| own.to_string()).unwrap_or_default(),
        };
        let turns = Value::Float(std::f32::consts::TAU);
        let float = ValueType::Float;
        assert_eq!(reading(float, None).text(turns), "6.283");
        assert_eq!(
            reading(float, Some(DisplayUnit::Hertz)).text(turns),
            "1.000"
        );
        assert_eq!(reading(float, Some(DisplayUnit::Rpm)).text(turns), "60.00");
        let bool = reading(ValueType::Bool, None);
        assert_eq!(bool.text(Value::Bool(true)), "true");
        assert_eq!(bool.text(Value::Bool(false)), bool.widest());
    }

    #[test]
    fn an_integer_is_exact_up_to_six_digits() {
        let expected = [
            (0, "0"),
            (-999_999, "-999999"),
            (1_000_000, "1.0e6"),
            (i32::MIN, "-2.1e9"),
        ];
        for (value, text) in expected {
            assert_eq!(integer(value), text);
        }
    }
}
