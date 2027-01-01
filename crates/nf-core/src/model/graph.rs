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

//! Graph, `.nfgraph`.

use std::fmt;

use nf_kdl::Node;

use super::items::named;
use super::{
    ArgumentValue, At, GraphReference, Items, Key, Name, Named, Orientation, ParamValue, Place,
    QuantityText, Real, Side, WireReference,
};
use crate::catalog::{Bounds, DisplayUnit, Measure, ValueType};
use crate::schema::field::{Field, Keyword};
use crate::schema::types::ParamType;
use crate::schema::{Build, Model, Schema, View, doc_node, tables};

/// One diagram: interface, blocks, wires and layout.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Graph {
    pub doc: Option<String>,
    /// Schedules of a hardware patch before the ports of a control loop.
    pub schedules: Items<Schedule>,
    pub params: Items<Param>,
    pub inports: Items<Inport>,
    pub outports: Items<Outport>,
    /// Labels, sorted by name. None has the name of a block in a graph without
    /// errors.
    pub labels: Items<Label>,
    /// Blocks, sorted by name.
    pub blocks: Items<Block>,
    pub notes: Vec<Note>,
}

/// Schedule of a graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    pub node: Place,
    pub name: At<Name>,
    pub role: ScheduleRole,
    pub doc: Option<String>,
}

/// Role of a [`Schedule`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleRole {
    /// Schedule of the hardware patch.
    Definition {
        /// From 0 to 7.
        priority: At<u8>,
    },
    /// Port of a control loop, which its instances connect.
    Port,
}

/// Tunable value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub node: Place,
    pub name: At<Name>,
    pub kind: ParamKind,
    pub doc: Option<String>,
}

/// Type of a [`Param`] with the values that depend on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamKind {
    Float(NumericParam<Real, FloatQuantity>),
    Int(NumericParam<i32>),
    Bool { default: At<bool> },
}

/// Quantity of a float param as it is written, with the unit that tools show the
/// values in. [`new`](Self::new) keeps out a unit that the quantity does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloatQuantity {
    text: At<QuantityText>,
    unit: Option<At<DisplayUnit>>,
}

/// Declaration of a param that is a number. The quantity of a float is a
/// [`FloatQuantity`], since only a float can have a unit of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumericParam<T, Q = At<QuantityText>> {
    pub quantity: Q,
    /// Value without a variables file.
    pub default: At<T>,
    /// `None` for the range of the type.
    pub limits: Option<Limits<T>>,
}

/// Inclusive range of a param.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits<T> {
    pub min: At<T>,
    pub max: At<T>,
}

/// Input of a control loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inport {
    pub node: Place,
    pub name: At<Name>,
    pub quantity: Option<At<QuantityText>>,
    pub position: Point,
    pub doc: Option<String>,
}

/// Output of a control loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outport {
    pub node: Place,
    pub name: At<Name>,
    /// Block output, inport or tag that drives the outport. `None` while the diagram
    /// is edited.
    pub from: Option<At<WireReference>>,
    pub position: Point,
    pub doc: Option<String>,
}

/// Name of a source in the diagram, in place of the wires to its readers.
///
/// An input or an outport reads the source by a [`Tag`]: `<label>.<tag>` stands for
/// the reference of the source, which [`Graph::direct`] returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub node: Place,
    pub name: At<Name>,
    /// `None` while the diagram is edited.
    pub source: Option<LabelSource>,
    /// Tags in the order of the file.
    pub tags: Items<Tag>,
    pub position: Point,
    pub orientation: Orientation,
    pub doc: Option<String>,
}

/// Wire to a [`Label`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelSource {
    /// Block output or inport.
    pub from: At<WireReference>,
    /// Bends from the source to the label. Without one, the editor routes the
    /// wire.
    pub via: Vec<Point>,
}

/// Place of the diagram where wires leave a [`Label`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub node: Place,
    pub name: At<Name>,
    pub position: Point,
    pub orientation: Orientation,
}

/// Instance of a module or of a graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub node: Place,
    pub name: At<Name>,
    pub kind: BlockKind,
    /// Arguments other than wires, in the order of the file.
    pub arguments: Items<Argument>,
    /// Names whose values the block shows in the drawing, in the order of the
    /// file. Part of the layout.
    pub shown: Vec<At<Name>>,
    /// Inputs in the order of the file.
    pub inputs: Items<Input>,
    /// Outputs on another side than [`Side::OUTPUT`], in the order of the
    /// file.
    pub moved_outputs: Items<MovedOutput>,
    pub position: Point,
    pub orientation: Orientation,
    /// `None` leaves the size to the editor.
    pub size: Option<At<Size>>,
    pub doc: Option<String>,
}

/// What a [`Block`] instantiates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind {
    /// Module type of the catalog.
    Module(At<Name>),
    Graph {
        reference: At<GraphReference>,
        /// Params of the instance that follow params of this graph.
        bindings: Items<Binding>,
    },
}

/// Value of an argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Argument {
    pub name: Key,
    /// Its place is the name.
    pub value: At<ArgumentValue>,
}

/// Param of an instance that takes its value from a param of the graph that
/// holds the block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub node: Place,
    /// Param of the instance.
    pub name: At<Name>,
    pub from: At<Name>,
}

/// Input of a block with its source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub node: Place,
    pub name: At<Name>,
    pub source: Source,
}

/// What feeds an [`Input`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Wire {
        from: At<WireReference>,
        /// Side of the input while the block faces right.
        side: Side,
        /// Bends from the source to the input. Without one, the editor
        /// routes the wire.
        via: Vec<Point>,
    },
    /// Param of the graph.
    Param(At<Name>),
    /// None while the diagram is edited. The input keeps its place, that in a list
    /// for example.
    Open,
}

/// Output of a block on another side than [`Side::OUTPUT`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovedOutput {
    pub name: At<Name>,
    side: Side,
}

/// Text in the diagram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub text: String,
    pub position: Point,
}

/// Place in the diagram, in diagram units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// Size of a block in diagram units, each at least 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    width: i32,
    height: i32,
}

named!(
    Schedule,
    Param,
    Inport,
    Outport,
    Label,
    Tag,
    Block,
    Binding,
    Input,
    MovedOutput
);

impl super::Named for Argument {
    fn name(&self) -> &str {
        self.name.as_str()
    }
}

impl Size {
    /// Checks a size; `None` when a side is less than 1.
    pub fn new(width: i32, height: i32) -> Option<Self> {
        (width >= 1 && height >= 1).then_some(Self { width, height })
    }

    pub fn width(self) -> i32 {
        self.width
    }

    pub fn height(self) -> i32 {
        self.height
    }
}

impl MovedOutput {
    /// Places an output; `None` for the side that it has without a node.
    pub fn new(name: At<Name>, side: Side) -> Option<Self> {
        (side != Side::OUTPUT).then_some(Self { name, side })
    }

    /// Returns the side while the block faces right.
    pub fn side(&self) -> Side {
        self.side
    }
}

impl Source {
    /// Returns the reference of a wire; `None` for a param and without a source.
    pub fn wire(&self) -> Option<&At<WireReference>> {
        match self {
            Self::Wire { from, .. } => Some(from),
            Self::Param(_) | Self::Open => None,
        }
    }

    /// Returns the reference of a wire to change it, as [`wire`](Self::wire) does.
    pub fn wire_mut(&mut self) -> Option<&mut At<WireReference>> {
        match self {
            Self::Wire { from, .. } => Some(from),
            Self::Param(_) | Self::Open => None,
        }
    }
}

impl FloatQuantity {
    /// Joins a quantity and a unit; `None` when the quantity does not have the unit.
    pub fn new(text: At<QuantityText>, unit: Option<At<DisplayUnit>>) -> Option<Self> {
        let is_valid = unit.is_none() || DisplayUnit::fits(&text.value.quantity());
        is_valid.then_some(Self { text, unit })
    }

    /// Returns the quantity as it is written.
    pub fn text(&self) -> &At<QuantityText> {
        &self.text
    }

    /// Returns the unit that the declaration chooses; `None` without a choice.
    pub fn unit(&self) -> Option<DisplayUnit> {
        self.unit.map(|unit| unit.value)
    }

    /// Returns the quantity that the expression means, with the unit.
    pub fn measure(&self) -> Measure {
        match self.unit() {
            Some(unit) => Measure::AngularVelocity(unit),
            None => Measure::Quantity(self.text.value.quantity()),
        }
    }
}

impl From<QuantityText> for FloatQuantity {
    fn from(text: QuantityText) -> Self {
        Self {
            text: text.into(),
            unit: None,
        }
    }
}

impl<Q> NumericParam<Real, Q> {
    /// Returns the range of the binary32 values.
    pub fn bounds(&self) -> Bounds<f32> {
        let limits = self.limits.as_ref();
        Bounds {
            min: limits.map(|limits| limits.min.value.get()),
            max: limits.map(|limits| limits.max.value.get()),
        }
    }
}

impl NumericParam<i32> {
    /// Returns the range of the values.
    pub fn bounds(&self) -> Bounds<i32> {
        let limits = self.limits.as_ref();
        Bounds {
            min: limits.map(|limits| limits.min.value),
            max: limits.map(|limits| limits.max.value),
        }
    }
}

impl fmt::Display for ParamKind {
    /// Writes the type as in the file.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.param_type().word())
    }
}

impl ParamKind {
    /// Returns the structural type.
    pub fn value_type(&self) -> ValueType {
        match self {
            Self::Float(_) => ValueType::Float,
            Self::Int(_) => ValueType::Int,
            Self::Bool { .. } => ValueType::Bool,
        }
    }

    /// Returns the value without a variables file.
    pub fn default_value(&self) -> ParamValue {
        match self {
            Self::Float(param) => ParamValue::Number(param.default.value.clone()),
            Self::Int(param) => ParamValue::Number(param.default.value.into()),
            Self::Bool { default } => ParamValue::Bool(default.value),
        }
    }

    /// Returns the quantity of a number; `None` for a bool.
    pub fn quantity(&self) -> Option<&QuantityText> {
        match self {
            Self::Float(param) => Some(&param.quantity.text.value),
            Self::Int(param) => Some(&param.quantity.value),
            Self::Bool { .. } => None,
        }
    }

    /// Returns the unit that the declaration of a float chooses; `None` without a
    /// choice and for another type.
    pub fn unit(&self) -> Option<DisplayUnit> {
        match self {
            Self::Float(param) => param.quantity.unit(),
            Self::Int(_) | Self::Bool { .. } => None,
        }
    }

    /// Returns the text of a stored value in the unit of the declaration, without the
    /// unit.
    pub fn text(&self, value: &ParamValue) -> String {
        match (self, value) {
            (Self::Float(param), ParamValue::Number(number)) => {
                param.quantity.measure().text(number.literal())
            }
            _ => value.to_string(),
        }
    }

    fn param_type(&self) -> ParamType {
        match self {
            Self::Float(_) => ParamType::Float,
            Self::Int(_) => ParamType::Int,
            Self::Bool { .. } => ParamType::Bool,
        }
    }

    fn read(node: &View<'_>) -> Option<Self> {
        let kind: At<ParamType> = node.property("type")?;
        Some(match kind.value {
            ParamType::Float => {
                let quantity =
                    FloatQuantity::new(node.property("quantity")?, node.property("unit"));
                Self::Float(NumericParam::read(node, quantity?)?)
            }
            ParamType::Int => Self::Int(NumericParam::read(node, node.property("quantity")?)?),
            ParamType::Bool => Self::Bool {
                default: node.property("default")?,
            },
        })
    }

    fn write(&self, node: Node) -> Node {
        let node = node.with("type", &self.param_type());
        match self {
            Self::Float(number) => {
                let FloatQuantity { text, unit } = &number.quantity;
                let unit = unit.as_ref().map(|unit| &unit.value);
                let node = node.with("quantity", &text.value);
                number.write(node.with_optional("unit", unit))
            }
            Self::Int(number) => number.write(node.with("quantity", &number.quantity.value)),
            Self::Bool { default } => node.with("default", &default.value),
        }
    }
}

impl<T, Q> NumericParam<T, Q> {
    /// Reads default and range.
    fn read(node: &View<'_>, quantity: Q) -> Option<Self>
    where
        T: Field,
    {
        let limits = match (node.property("min"), node.property("max")) {
            (Some(min), Some(max)) => Some(Limits { min, max }),
            _ => None,
        };
        Some(Self {
            quantity,
            default: node.property("default")?,
            limits,
        })
    }

    /// Adds default and range.
    fn write(&self, node: Node) -> Node
    where
        T: Field,
    {
        let limits = self.limits.as_ref();
        node.with("default", &self.default.value)
            .with_optional("min", limits.map(|limits| &limits.min.value))
            .with_optional("max", limits.map(|limits| &limits.max.value))
    }
}

impl Point {
    /// Reads the two arguments of a node.
    fn read(node: &View<'_>) -> Option<Self> {
        Some(Self {
            x: node.argument(0)?.value,
            y: node.argument(1)?.value,
        })
    }

    /// Reads the `at` node of a node.
    fn of(node: &View<'_>) -> Option<Self> {
        Self::read(&node.child("at")?)
    }

    fn write(self, name: &str) -> Node {
        Node::build(name).argument(&self.x).argument(&self.y)
    }
}

impl Graph {
    /// Returns the names whose values an instance of the graph can show: the
    /// inports, which can read a param, then the params. A name of both stands
    /// for the param.
    pub fn showable(&self) -> impl Iterator<Item = &str> {
        let inports = self.inports.iter().map(Named::name);
        let inports = inports.filter(|name| self.params.get(name).is_none());
        inports.chain(self.params.iter().map(Named::name))
    }

    /// Returns the label that a wire reads by one of its tags; `None` for a wire
    /// that names no tag.
    pub fn label_of(&self, reference: &WireReference) -> Option<&Label> {
        let WireReference::Output { block, output } = reference else {
            return None;
        };
        let label = self.labels.get(block)?;
        label.tags.get(output).map(|_| label)
    }

    /// Returns the label that names the signal of a source. A graph with a second one for
    /// the signal has an error there; the first one is the name.
    pub fn label_from(&self, source: &WireReference) -> Option<&Label> {
        self.labels.iter().find(|label| {
            let own = label.source.as_ref();
            own.is_some_and(|own| own.from.value == *source)
        })
    }

    /// Returns the reference of the direct wire: for a tag the source of its label,
    /// else `reference` itself.
    ///
    /// Everything that depends on what a wire reads takes its reference from here.
    /// The tag of a label without a source stands for itself, so it leads nowhere,
    /// like the output of an unknown block. So does the source of a label that names
    /// another label, which is an error.
    pub fn direct<'a>(&'a self, reference: &'a WireReference) -> &'a WireReference {
        let label = self.label_of(reference);
        let source = label.and_then(|label| label.source.as_ref());
        source.map_or(reference, |source| &source.from.value)
    }

    /// Returns the references of the inputs and the outports, as the file has them.
    pub fn read_references(&self) -> impl Iterator<Item = &At<WireReference>> {
        let inputs = self.blocks.iter().flat_map(|block| &block.inputs);
        let inputs = inputs.filter_map(|input| input.source.wire());
        inputs.chain(self.outports.iter().filter_map(|port| port.from.as_ref()))
    }

    /// Returns the references of the labels.
    pub fn label_references(&self) -> impl Iterator<Item = &At<WireReference>> {
        let sources = self.labels.iter().filter_map(|label| label.source.as_ref());
        sources.map(|source| &source.from)
    }

    /// Replaces each label by direct wires. An input or outport that reads a label
    /// without a source keeps its reference, which leads nowhere.
    pub fn connect_labels(&mut self) {
        let labelled = Self {
            labels: std::mem::take(&mut self.labels),
            ..Self::default()
        };
        let inputs = self
            .blocks
            .iter_mut()
            .flat_map(|block| block.inputs.iter_mut());
        let inputs = inputs.filter_map(|input| input.source.wire_mut());
        let outports = self.outports.iter_mut();
        for from in inputs.chain(outports.filter_map(|port| port.from.as_mut())) {
            if labelled.label_of(&from.value).is_some() {
                from.value = labelled.direct(&from.value).clone();
            }
        }
    }
}

impl Model for Graph {
    const SCHEMA: &'static Schema = &tables::GRAPH;

    fn read(file: &View<'_>) -> Option<Self> {
        let schedule = |node: &View<'_>| {
            Some(Schedule {
                node: node.place(),
                name: node.argument(0)?,
                role: match node.property("priority") {
                    Some(priority) => ScheduleRole::Definition { priority },
                    None => ScheduleRole::Port,
                },
                doc: node.doc(),
            })
        };
        let param = |node: &View<'_>| {
            Some(Param {
                node: node.place(),
                name: node.argument(0)?,
                kind: ParamKind::read(node)?,
                doc: node.doc(),
            })
        };
        let inport = |node: &View<'_>| {
            Some(Inport {
                node: node.place(),
                name: node.argument(0)?,
                quantity: node.property("quantity"),
                position: Point::of(node)?,
                doc: node.doc(),
            })
        };
        let outport = |node: &View<'_>| {
            Some(Outport {
                node: node.place(),
                name: node.argument(0)?,
                from: node.property("from"),
                position: Point::of(node)?,
                doc: node.doc(),
            })
        };
        let note = |node: &View<'_>| {
            Some(Note {
                text: node.argument(0)?.value,
                position: Point::of(node)?,
            })
        };
        Some(Self {
            doc: file.doc(),
            schedules: Items::new(file.read_all("schedule", schedule)?)?,
            params: Items::new(file.read_all("param", param)?)?,
            inports: Items::new(file.read_all("inport", inport)?)?,
            outports: Items::new(file.read_all("outport", outport)?)?,
            labels: Items::new(file.read_all("label", Label::read)?)?,
            blocks: Items::new(file.read_all("block", Block::read)?)?,
            notes: file.read_all("note", note)?,
        })
    }

    fn write(&self) -> Vec<Node> {
        let mut nodes: Vec<Node> = doc_node(&self.doc).into_iter().collect();
        nodes.extend(self.schedules.iter().map(|schedule| {
            let priority = match &schedule.role {
                ScheduleRole::Definition { priority } => Some(&priority.value),
                ScheduleRole::Port => None,
            };
            Node::build("schedule")
                .argument(&schedule.name.value)
                .with_optional("priority", priority)
                .with_doc(&schedule.doc)
        }));
        nodes.extend(self.params.iter().map(|param| {
            let node = Node::build("param").argument(&param.name.value);
            param.kind.write(node).with_doc(&param.doc)
        }));
        nodes.extend(self.inports.iter().map(|port| {
            let quantity = port.quantity.as_ref().map(|quantity| &quantity.value);
            Node::build("inport")
                .argument(&port.name.value)
                .with_optional("quantity", quantity)
                .containing([port.position.write("at")])
                .with_doc(&port.doc)
        }));
        nodes.extend(self.outports.iter().map(|port| {
            Node::build("outport")
                .argument(&port.name.value)
                .with_optional("from", port.from.as_ref().map(|from| &from.value))
                .containing([port.position.write("at")])
                .with_doc(&port.doc)
        }));
        nodes.extend(self.labels.iter().map(Label::write));
        nodes.extend(self.blocks.iter().map(Block::write));
        nodes.extend(self.notes.iter().map(|note| {
            Node::build("note")
                .argument(&note.text)
                .containing([note.position.write("at")])
        }));
        nodes
    }
}

impl Label {
    fn read(node: &View<'_>) -> Option<Self> {
        let source = match node.property("from") {
            Some(from) => Some(LabelSource {
                from,
                via: node.read_all("via", Point::read)?,
            }),
            None => None,
        };
        let tag = |node: &View<'_>| {
            Some(Tag {
                node: node.place(),
                name: node.argument(0)?,
                position: Point::of(node)?,
                orientation: orientation(node)?,
            })
        };
        Some(Self {
            node: node.place(),
            name: node.argument(0)?,
            source,
            tags: Items::new(node.read_all("tag", tag)?)?,
            position: Point::of(node)?,
            orientation: orientation(node)?,
            doc: node.doc(),
        })
    }

    fn write(&self) -> Node {
        let source = self.source.as_ref();
        let via = source.into_iter().flat_map(|source| &source.via);
        Node::build("label")
            .argument(&self.name.value)
            .with_optional("from", source.map(|source| &source.from.value))
            .containing([oriented(self.position, self.orientation)])
            .with_doc(&self.doc)
            .containing(via.map(|point| point.write("via")))
            .containing(self.tags.iter().map(|tag| {
                Node::build("tag")
                    .argument(&tag.name.value)
                    .containing([oriented(tag.position, tag.orientation)])
            }))
    }
}

/// Reads the orientation in the `at` node of a node.
fn orientation(node: &View<'_>) -> Option<Orientation> {
    let word = node.child("at")?.property("orient");
    Some(word.map_or(Orientation::default(), |word| word.value))
}

/// Returns the `at` node of an item with an orientation.
fn oriented(position: Point, orientation: Orientation) -> Node {
    position.write("at").with("orient", &orientation)
}

impl Block {
    /// Returns the names of the inputs in the order of the file, which is that of the
    /// links of a list.
    pub fn input_names(&self) -> impl Iterator<Item = &str> + Clone {
        self.inputs.iter().map(|input| input.name.value.as_str())
    }

    fn read(node: &View<'_>) -> Option<Self> {
        let kind = match node.property("module") {
            Some(module) => BlockKind::Module(module),
            None => BlockKind::Graph {
                reference: node.property("graph")?,
                bindings: Items::new(node.read_all("param", |node| {
                    Some(Binding {
                        node: node.place(),
                        name: node.argument(0)?,
                        from: node.property("from")?,
                    })
                })?)?,
            },
        };
        let arguments = match node.child("arg") {
            Some(node) => {
                let keys = node.open_keys().into_iter();
                let read = |key: &Key| {
                    Some(Argument {
                        name: key.clone(),
                        value: node.property(key.as_str())?,
                    })
                };
                keys.map(read).collect::<Option<_>>()?
            }
            None => Vec::new(),
        };
        let size = match node.child("size") {
            Some(node) => {
                let (width, height) = (node.argument(0)?, node.argument(1)?);
                Some(At {
                    value: Size::new(width.value, height.value)?,
                    span: node.place().span,
                })
            }
            None => None,
        };
        let outputs: Vec<Option<MovedOutput>> = node.read_all("output", |node| {
            let side = node
                .property("side")
                .map_or(Side::OUTPUT, |side| side.value);
            Some(MovedOutput::new(node.argument(0)?, side))
        })?;
        Some(Self {
            node: node.place(),
            name: node.argument(0)?,
            kind,
            arguments: Items::new(arguments)?,
            shown: match node.child("show") {
                Some(node) => node.arguments()?,
                None => Vec::new(),
            },
            inputs: Items::new(node.read_all("input", Input::read)?)?,
            moved_outputs: Items::new(outputs.into_iter().flatten().collect())?,
            position: Point::of(node)?,
            orientation: orientation(node)?,
            size,
            doc: node.doc(),
        })
    }

    fn write(&self) -> Node {
        let node = Node::build("block").argument(&self.name.value);
        let node = match &self.kind {
            BlockKind::Module(module) => node.with("module", &module.value),
            BlockKind::Graph {
                reference,
                bindings,
            } => {
                let bindings = bindings.iter().map(|binding| {
                    Node::build("param")
                        .argument(&binding.name.value)
                        .with("from", &binding.from.value)
                });
                node.with("graph", &reference.value).containing(bindings)
            }
        };
        let at = oriented(self.position, self.orientation);
        let size = self.size.map(|size| {
            Node::build("size")
                .argument(&size.value.width)
                .argument(&size.value.height)
        });
        let arguments = (!self.arguments.is_empty()).then(|| {
            let arguments = self.arguments.iter();
            arguments.fold(Node::build("arg"), |node, argument| {
                node.with(argument.name.as_str(), &argument.value.value)
            })
        });
        let shown = (!self.shown.is_empty()).then(|| {
            let names = self.shown.iter();
            names.fold(Node::build("show"), |node, name| node.argument(&name.value))
        });
        node.containing([at])
            .containing(size)
            .with_doc(&self.doc)
            .containing(arguments)
            .containing(shown)
            .containing(self.inputs.iter().map(Input::write))
            .containing(self.moved_outputs.iter().map(|output| {
                Node::build("output")
                    .argument(&output.name.value)
                    .with("side", &output.side)
            }))
    }

    /// Returns the side of the output `name` while the block faces right.
    pub fn output_side(&self, name: &str) -> Side {
        let moved = self.moved_outputs.get(name);
        moved.map_or(Side::OUTPUT, MovedOutput::side)
    }
}

impl Input {
    fn read(node: &View<'_>) -> Option<Self> {
        let source = match node.property("from") {
            Some(from) => Source::Wire {
                from,
                side: node.property("side").map_or(Side::INPUT, |side| side.value),
                via: node.read_all("via", Point::read)?,
            },
            None => node.property("param").map_or(Source::Open, Source::Param),
        };
        Some(Self {
            node: node.place(),
            name: node.argument(0)?,
            source,
        })
    }

    fn write(&self) -> Node {
        let node = Node::build("input").argument(&self.name.value);
        match &self.source {
            Source::Wire { from, side, via } => node
                .with("from", &from.value)
                .with("side", side)
                .containing(via.iter().map(|point| point.write("via"))),
            Source::Param(param) => node.with("param", &param.value),
            Source::Open => node,
        }
    }
}
