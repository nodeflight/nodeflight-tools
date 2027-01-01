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

//! Graphs and blocks.

use std::collections::BTreeMap;

use nf_core::catalog::{ArgumentKind, DisplayUnit};
use nf_core::compile::{self, Allocation, Computed, Transfer, computed};
use nf_core::model::{
    self, ArgumentValue, GraphReference, HierarchicalName, Name, Named, Orientation, Point,
    ProjectPath, QuantityText, ScheduleRole, Side, Size, Source, WireReference,
};
use nf_layout::Shape;
use serde::Serialize;

use super::hardware::Module;
use super::sources::{Described, Found, Sources, names};
use super::{Query, shown, unknown};
use crate::command::json::{self, Scalar};
use crate::command::{NewInput, NewOutput, NewTag, is_right};
use crate::error::{Error, PROJECT};
use crate::labels::{self, tag_readers};
use crate::revision::Revisions;
use crate::storage::Storage;

/// Graph with what its blocks instantiate and what the compiler computes for
/// it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Graph {
    #[serde(flatten)]
    pub head: GraphHead,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub label: Vec<Label>,
    /// Readers of the tags of each label, by label and tag. One without a reader is
    /// left out.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub reader: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub block: Vec<Block>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub note: Vec<Note>,
    pub interface: Interfaces,
    /// Sizes of the blocks that the file leaves to the editor.
    #[serde(with = "json::map", skip_serializing_if = "BTreeMap::is_empty")]
    pub default_size: BTreeMap<Name, Size>,
    /// One item per instance, the top graph being one of itself; `None` when it
    /// is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computed: Option<Vec<Instance>>,
    /// Revisions of the graph and of the graphs that its blocks instantiate.
    pub revision: Revisions,
}

/// Interface of a graph.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GraphHead {
    /// Path of the file, the field `in` of a command.
    #[serde(rename = "in")]
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub schedule: Vec<Schedule>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub param: Vec<Param>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inport: Vec<Inport>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub outport: Vec<Outport>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Schedule {
    #[serde(with = "json::one")]
    pub name: Name,
    /// `None` for a schedule port.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// Declaration of a param.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Param {
    #[serde(with = "json::one")]
    pub name: Name,
    #[serde(flatten)]
    pub kind: ParamKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// Type of a param with what depends on it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ParamKind {
    Float {
        #[serde(flatten)]
        number: Number<f32>,
        /// Unit that tools show the values in, which are in rad/s here.
        #[serde(skip_serializing_if = "Option::is_none", with = "json::optional")]
        unit: Option<DisplayUnit>,
    },
    Int(Number<i32>),
    Bool {
        default: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Number<T> {
    #[serde(serialize_with = "shown")]
    pub quantity: QuantityText,
    pub default: T,
    /// `None` for the range of the type.
    #[serde(flatten)]
    pub limits: Option<Limits<T>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Limits<T> {
    pub min: T,
    pub max: T,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Inport {
    #[serde(with = "json::one")]
    pub name: Name,
    #[serde(skip_serializing_if = "Option::is_none", with = "json::optional")]
    pub quantity: Option<QuantityText>,
    #[serde(with = "json::one")]
    pub at: Point,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Outport {
    #[serde(with = "json::one")]
    pub name: Name,
    /// `None` for an outport without a source.
    #[serde(skip_serializing_if = "Option::is_none", with = "json::optional")]
    pub from: Option<WireReference>,
    #[serde(with = "json::one")]
    pub at: Point,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// Label as the file has it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Label {
    #[serde(with = "json::one")]
    pub name: Name,
    /// `None` for a label without a source.
    #[serde(skip_serializing_if = "Option::is_none", with = "json::optional")]
    pub from: Option<WireReference>,
    /// Bends from the source to the label.
    #[serde(skip_serializing_if = "Vec::is_empty", with = "json::many")]
    pub via: Vec<Point>,
    #[serde(with = "json::one")]
    pub at: Point,
    #[serde(skip_serializing_if = "is_right", with = "json::one")]
    pub orient: Orientation,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    #[serde(with = "json::map", skip_serializing_if = "BTreeMap::is_empty")]
    pub tag: BTreeMap<Name, NewTag>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Note {
    pub text: String,
    #[serde(with = "json::one")]
    pub at: Point,
}

/// Block as the file has it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Block {
    #[serde(with = "json::one")]
    pub name: Name,
    #[serde(flatten)]
    pub kind: BlockKind,
    #[serde(with = "json::one")]
    pub at: Point,
    #[serde(skip_serializing_if = "is_right", with = "json::one")]
    pub orient: Orientation,
    #[serde(skip_serializing_if = "Option::is_none", with = "json::optional")]
    pub size: Option<Size>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    #[serde(with = "json::map", skip_serializing_if = "BTreeMap::is_empty")]
    pub arg: BTreeMap<String, ArgumentValue>,
    /// Names whose values the block shows, in the order of the file.
    #[serde(skip_serializing_if = "Vec::is_empty", with = "json::many")]
    pub show: Vec<Name>,
    #[serde(with = "json::map", skip_serializing_if = "BTreeMap::is_empty")]
    pub input: BTreeMap<Name, NewInput>,
    /// Outputs on another side than the default.
    #[serde(with = "json::map", skip_serializing_if = "BTreeMap::is_empty")]
    pub output: BTreeMap<Name, NewOutput>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum BlockKind {
    Module {
        #[serde(with = "json::one")]
        module: Name,
    },
    Graph {
        #[serde(with = "json::one")]
        graph: GraphReference,
        /// Bindings by the param of the instance.
        #[serde(with = "json::map", skip_serializing_if = "BTreeMap::is_empty")]
        param: BTreeMap<Name, Binding>,
    },
}

pub use crate::command::NewBinding as Binding;

/// Names that the blocks of a graph can use, by module and by graph reference.
/// One that is not known is left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Interfaces {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub module: BTreeMap<String, Ports>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub graph: BTreeMap<String, Ports>,
}

/// Names of an interface, in its order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Ports {
    /// Arguments other than wires.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub arg: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub param: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub input: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub output: Vec<String>,
}

/// One block with the description of what it instantiates.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlockAnswer {
    #[serde(rename = "in")]
    pub path: String,
    pub block: Block,
    /// `None` when it is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interface: Option<BlockInterface>,
    /// Readers of each output that has one: `<block>.<input>`, or the name of
    /// an outport.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub reader: BTreeMap<String, Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none", with = "json::optional")]
    pub default_size: Option<Size>,
    /// The items of the graph with the values of this block.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computed: Option<Vec<Instance>>,
    /// Revisions of the graph and of the one that the block instantiates.
    pub revision: Revisions,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum BlockInterface {
    Module(Module),
    Graph(GraphHead),
}

/// What the compiler computes for one instance of a graph.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Instance {
    #[serde(flatten)]
    pub role: Role,
    /// Rates in Hz of the schedules that run the instance, by the name in the
    /// top graph. One that is not known is left out.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub rate: BTreeMap<String, Scalar>,
    /// `None` when a block of the project cannot be resolved.
    #[serde(flatten)]
    pub execution: Option<Execution>,
    /// Quantities of the inputs that read a number, by `<block>.<input>`. One
    /// that the wires leave open is left out.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub quantity: BTreeMap<String, String>,
    /// Ranges of the numbers that reach the inputs, by `<block>.<input>`, as `<min> to <max>`.
    /// One without a known limit is left out.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub range: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Role {
    Top {},
    Below {
        #[serde(serialize_with = "shown")]
        name: HierarchicalName,
        /// Schedules of the top graph by schedule port.
        schedule: BTreeMap<String, String>,
        /// Names in the netlist by param.
        param: BTreeMap<String, String>,
    },
}

/// Order of the blocks with its effects on the wires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Execution {
    /// Places in the execution order, counted from 1 over all graphs, by
    /// schedule and block.
    pub place: BTreeMap<String, BTreeMap<String, usize>>,
    /// Inputs that read the value of the previous run.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub delay: Vec<String>,
    /// Inputs that read an output of another schedule.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub transition: BTreeMap<String, Transition>,
}

/// Schedules of the top graph at the ends of a wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Transition {
    pub from: String,
    pub to: String,
}

impl<S: Storage> Query<'_, '_, S> {
    /// Returns the graph `reference`: a path or a name as the field `in` of a
    /// command, or `<library>/<graph>`. `None` is the top graph.
    pub fn graph(&self, reference: Option<&str>) -> Result<Graph, Error> {
        let (path, graph) = self.find(reference)?;
        let mut interface = Interfaces::default();
        let mut default_size = BTreeMap::new();
        let mut files = vec![path];
        for block in &graph.blocks {
            if let Some(described) = self.sources.interface(path, block) {
                files.extend(described.graph_path());
                let kind = match described {
                    Described::Module(..) => &mut interface.module,
                    Described::Graph(..) => &mut interface.graph,
                };
                let ports = kind.entry(Sources::shown(block));
                ports.or_insert_with(|| Ports::of(described));
            }
            let size = self.default_size(path, graph, block);
            default_size.extend(size.map(|size| (block.name.value.clone(), size)));
        }
        let labels = graph.labels.iter().map(|label| {
            let readers = tag_readers(graph, label).map(|(tag, readers)| {
                let readers = readers.iter().map(ToString::to_string);
                (tag.to_string(), readers.collect())
            });
            (label.name().to_owned(), readers.collect())
        });
        Ok(Graph {
            head: GraphHead::new(path, graph),
            label: graph.labels.iter().map(Label::new).collect(),
            reader: labels
                .filter(|(_, tags): &(_, BTreeMap<_, _>)| !tags.is_empty())
                .collect(),
            revision: self.sources.revisions(files),
            block: graph.blocks.iter().map(Block::new).collect(),
            note: graph.notes.iter().map(Note::new).collect(),
            interface,
            default_size,
            computed: self.instances(path, graph, None),
        })
    }

    /// Returns the block `name` of the graph `reference`.
    pub fn block(&self, reference: &str, name: &str) -> Result<BlockAnswer, Error> {
        let (path, graph) = self.find(Some(reference))?;
        let block = graph.blocks.get(name);
        let block = block.ok_or_else(|| unknown("block", name))?;
        let interface = self.sources.interface(path, block);
        let target = interface.and_then(Described::graph_path);
        Ok(BlockAnswer {
            path: path.to_string(),
            revision: self.sources.revisions([path].into_iter().chain(target)),
            block: Block::new(block),
            interface: interface.map(|described| match described {
                Described::Module(module, _) => BlockInterface::Module(Module::new(module)),
                Described::Graph(path, graph) => BlockInterface::Graph(GraphHead::new(path, graph)),
            }),
            reader: readers(graph, name),
            default_size: self.default_size(path, graph, block),
            computed: self.instances(path, graph, Some(name)),
        })
    }

    pub(super) fn find(
        &self,
        reference: Option<&str>,
    ) -> Result<(&ProjectPath, &model::Graph), Error> {
        match self.look_up(reference)? {
            Found::Graph(path, graph) => Ok((path, graph)),
            Found::Invalid(path, _) => {
                let headline = format!("Cannot read {path}, file with errors");
                Err(Error::new(PROJECT, headline))
            }
        }
    }

    pub(super) fn look_up(&self, reference: Option<&str>) -> Result<Found<'_>, Error> {
        match reference {
            Some(target) => {
                let found = self.sources.find(target);
                found.ok_or_else(|| unknown("graph", target))
            }
            None => {
                let found = self.sources.top().and_then(|top| self.sources.find(top));
                found.ok_or_else(|| Error::new(PROJECT, "Unknown top graph".to_owned()))
            }
        }
    }

    /// Returns the size of a block that does not have it from the file.
    fn default_size(
        &self,
        path: &ProjectPath,
        graph: &model::Graph,
        block: &model::Block,
    ) -> Option<Size> {
        let interface = self.sources.interface(path, block);
        let interface = interface.map_or(nf_layout::Interface::Unknown(graph), Into::into);
        if block.size.is_some() && interface.symbol().is_none() {
            return None;
        }
        Some(Shape::of_block(block, interface).rectangle.size)
    }

    /// Returns the path of the top graph and what the compiler computes; `None`
    /// for a project that does not load.
    pub(super) fn computed(&self) -> Option<(&str, Computed)> {
        let project = self.view.workspace.loaded()?;
        Some((project.top().path(), computed(project)))
    }

    /// Returns the peripherals with their pins; `None` for a project that does not load.
    pub(super) fn allocation(&self) -> Option<Allocation> {
        self.view.workspace.loaded().map(Allocation::of)
    }

    /// Returns the computed values of a graph, or of one block of it; `None`
    /// for a project that does not load.
    fn instances(
        &self,
        path: &ProjectPath,
        graph: &model::Graph,
        block: Option<&str>,
    ) -> Option<Vec<Instance>> {
        let (top, computed) = self.computed()?;
        let blocks: Vec<&str> = match block {
            Some(name) => vec![name],
            None => graph.blocks.iter().map(Named::name).collect(),
        };
        // The project can list its top graph under a name as well.
        let top = (**path == *top).then(|| Instance::new(&computed, None, graph, &blocks));
        let below = computed.instances.get(path.as_str()).into_iter().flatten();
        let below = below.map(|i| Instance::new(&computed, Some(i), graph, &blocks));
        Some(top.into_iter().chain(below).collect())
    }
}

/// Returns the inputs and outports that read the outputs of a block, directly or by a
/// label.
fn readers(graph: &model::Graph, name: &str) -> BTreeMap<String, Vec<String>> {
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (reader, from) in labels::readers(graph) {
        if let WireReference::Output { block, output } = graph.direct(from)
            && **block == *name
        {
            let readers = found.entry(output.to_string()).or_default();
            readers.push(reader.to_string());
        }
    }
    found
}

impl Instance {
    /// Collects the values of `blocks`, which are of `graph`. `instance` is
    /// `None` for the top graph.
    fn new(
        computed: &Computed,
        instance: Option<&compile::Instance>,
        graph: &model::Graph,
        blocks: &[&str],
    ) -> Self {
        let rate =
            |schedule: &str| Some((schedule.to_owned(), number(computed.rates.get(schedule)?)?));
        let (role, rate) = match instance {
            None => {
                let rates = computed.rates.keys().filter_map(|name| rate(name));
                (Role::Top {}, rates.collect())
            }
            Some(instance) => {
                let texts = |(a, b): (&Name, &str)| (a.to_string(), b.to_owned());
                let schedules = instance.schedules.iter().map(|(a, b)| (a, b.as_str()));
                let params = instance.params.iter().map(|(a, b)| (a, b.as_str()));
                let role = Role::Below {
                    name: instance.name.clone(),
                    schedule: schedules.map(texts).collect(),
                    param: params.map(texts).collect(),
                };
                let rates = instance.schedules.values().filter_map(|name| rate(name));
                (role, rates.collect())
            }
        };
        let mut execution = Execution {
            place: BTreeMap::new(),
            delay: Vec::new(),
            transition: BTreeMap::new(),
        };
        let (mut quantity, mut range) = (BTreeMap::new(), BTreeMap::new());
        for &block in blocks {
            let name = match instance {
                Some(instance) => HierarchicalName::new(&format!("{}/{block}", instance.name)),
                None => HierarchicalName::new(block),
            };
            // A longer name is an error.
            let Some(name) = name else { continue };
            if let Some(placement) = computed.places.get(&name) {
                let places = execution.place.entry(placement.schedule.to_string());
                let places = places.or_default();
                places.insert(block.to_owned(), placement.place);
            }
            let inputs = graph.blocks.get(block).into_iter().flat_map(|b| &b.inputs);
            for input in inputs {
                let key = (name.clone(), input.name().to_owned());
                let shown = format!("{block}.{}", input.name());
                match computed.transfers.get(&key) {
                    Some(Transfer::Delay) => execution.delay.push(shown.clone()),
                    Some(Transfer::Rate { producer, consumer }) => {
                        let transition = Transition {
                            from: producer.to_string(),
                            to: consumer.to_string(),
                        };
                        execution.transition.insert(shown.clone(), transition);
                    }
                    None => {}
                }
                if let Some(found) = computed.ranges.get(&key) {
                    range.insert(shown.clone(), found.to_string());
                }
                if let Some(found) = computed.quantities.get(&key) {
                    quantity.insert(shown, found.to_string());
                }
            }
        }
        Self {
            role,
            rate,
            execution: (!computed.places.is_empty()).then_some(execution),
            quantity,
            range,
        }
    }
}

/// Reads a number of the output.
pub(super) fn number(text: &str) -> Option<Scalar> {
    match text.parse() {
        Ok(integer) => Some(Scalar::Integer(integer)),
        Err(_) => text.parse().ok().map(Scalar::Float),
    }
}

impl Ports {
    fn of(described: Described<'_>) -> Self {
        match described {
            Described::Module(module, _) => {
                let is_link = |kind: &ArgumentKind| matches!(kind, ArgumentKind::Link { .. });
                let arguments = module.arguments.iter();
                let (input, arg): (Vec<_>, Vec<_>) = arguments.partition(|a| is_link(&a.kind));
                let texts = |arguments: Vec<&nf_core::catalog::Argument>| {
                    arguments.into_iter().map(|a| a.name.clone()).collect()
                };
                Self {
                    arg: texts(arg),
                    param: Vec::new(),
                    input: texts(input),
                    output: module.outputs.iter().map(|o| o.name.clone()).collect(),
                }
            }
            Described::Graph(_, graph) => Self {
                arg: names(&graph.schedules),
                param: names(&graph.params),
                input: names(&graph.inports),
                output: names(&graph.outports),
            },
        }
    }
}

impl GraphHead {
    fn new(path: &ProjectPath, graph: &model::Graph) -> Self {
        let schedules = graph.schedules.iter().map(|schedule| Schedule {
            name: schedule.name.value.clone(),
            priority: match &schedule.role {
                ScheduleRole::Definition { priority } => Some(priority.value),
                ScheduleRole::Port => None,
            },
            doc: schedule.doc.clone(),
        });
        let params = graph.params.iter().map(|param| Param {
            name: param.name.value.clone(),
            kind: ParamKind::new(&param.kind),
            doc: param.doc.clone(),
        });
        let inports = graph.inports.iter().map(|port| Inport {
            name: port.name.value.clone(),
            quantity: port.quantity.as_ref().map(|q| q.value.clone()),
            at: port.position,
            doc: port.doc.clone(),
        });
        let outports = graph.outports.iter().map(|port| Outport {
            name: port.name.value.clone(),
            from: port.from.as_ref().map(|from| from.value.clone()),
            at: port.position,
            doc: port.doc.clone(),
        });
        Self {
            path: path.to_string(),
            doc: graph.doc.clone(),
            schedule: schedules.collect(),
            param: params.collect(),
            inport: inports.collect(),
            outport: outports.collect(),
        }
    }
}

impl ParamKind {
    pub(super) fn new(kind: &model::ParamKind) -> Self {
        fn number<T, U, Q>(
            param: &model::NumericParam<T, Q>,
            quantity: &QuantityText,
            get: impl Fn(&T) -> U,
        ) -> Number<U> {
            let limits = param.limits.as_ref().map(|limits| Limits {
                min: get(&limits.min.value),
                max: get(&limits.max.value),
            });
            Number {
                quantity: quantity.clone(),
                default: get(&param.default.value),
                limits,
            }
        }
        match kind {
            model::ParamKind::Float(param) => Self::Float {
                number: number(param, &param.quantity.text().value, model::Real::get),
                unit: param.quantity.unit(),
            },
            model::ParamKind::Int(param) => {
                Self::Int(number(param, &param.quantity.value, |value| *value))
            }
            model::ParamKind::Bool { default } => Self::Bool {
                default: default.value,
            },
        }
    }

    pub(super) fn default(&self) -> Scalar {
        match self {
            Self::Float { number, .. } => Scalar::Float(number.default),
            Self::Int(number) => Scalar::Integer(number.default.into()),
            Self::Bool { default } => Scalar::Bool(*default),
        }
    }
}

impl Label {
    fn new(label: &model::Label) -> Self {
        let (from, via) = match &label.source {
            Some(source) => (Some(source.from.value.clone()), source.via.clone()),
            None => (None, Vec::new()),
        };
        let tags = label.tags.iter().map(|tag| {
            let place = NewTag {
                at: tag.position,
                orient: tag.orientation,
            };
            (tag.name.value.clone(), place)
        });
        Self {
            name: label.name.value.clone(),
            from,
            via,
            at: label.position,
            orient: label.orientation,
            doc: label.doc.clone(),
            tag: tags.collect(),
        }
    }
}

impl Note {
    fn new(note: &model::Note) -> Self {
        Self {
            text: note.text.clone(),
            at: note.position,
        }
    }
}

impl Block {
    fn new(block: &model::Block) -> Self {
        let kind = match &block.kind {
            model::BlockKind::Module(module) => BlockKind::Module {
                module: module.value.clone(),
            },
            model::BlockKind::Graph {
                reference,
                bindings,
            } => {
                let bindings = bindings.iter().map(|binding| {
                    let from = binding.from.value.clone();
                    (binding.name.value.clone(), Binding { from })
                });
                BlockKind::Graph {
                    graph: reference.value.clone(),
                    param: bindings.collect(),
                }
            }
        };
        let arguments = block.arguments.iter().map(|argument| {
            let name = argument.name().to_owned();
            (name, argument.value.value.clone())
        });
        let inputs = block.inputs.iter().map(|input| {
            let source = match &input.source {
                Source::Wire { from, side, via } => NewInput::Wire {
                    from: from.value.clone(),
                    side: *side,
                    via: via.clone(),
                },
                Source::Param(param) => NewInput::Param(param.value.clone()),
                Source::Open => NewInput::Open,
            };
            (input.name.value.clone(), source)
        });
        let outputs = block.moved_outputs.iter().map(|output| {
            let side: Side = output.side();
            (output.name.value.clone(), NewOutput { side })
        });
        Self {
            name: block.name.value.clone(),
            kind,
            at: block.position,
            orient: block.orientation,
            size: block.size.map(|size| size.value),
            doc: block.doc.clone(),
            arg: arguments.collect(),
            show: block.shown.iter().map(|name| name.value.clone()).collect(),
            input: inputs.collect(),
            output: outputs.collect(),
        }
    }
}
