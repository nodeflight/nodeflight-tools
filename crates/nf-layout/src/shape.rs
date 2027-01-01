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

//! Default geometry: sizes and ports.

use std::collections::BTreeSet;

use nf_core::catalog::symbol::{self, Symbol};
use nf_core::catalog::{Direction, Module};
use nf_core::model::{
    Argument, ArgumentValue, Block, Graph, Inport, Label, MovedOutput, Named, Orientation, Outport,
    Point, Side, Size, Source, Tag, WireReference,
};

use crate::flag;

/// Distance of two ports of a block with the default size.
const PORT_PITCH: i32 = 20;
/// Least default size of a block that faces right.
const MIN_BLOCK: (i32, i32) = (120, 40);
const PORT_NODE: (i32, i32) = (30, 20);

/// Rectangle in the diagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rectangle {
    /// Top left corner.
    pub position: Point,
    pub size: Size,
}

/// End of the wires of an input or an output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    pub name: String,
    /// Side of the block in the diagram, where the wires leave.
    pub side: Side,
    pub position: Point,
}

/// Block, inport, outport, label or tag as the diagram shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape {
    pub rectangle: Rectangle,
    /// Every input that no param feeds, with a wire or without.
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
}

/// Description of what a block instantiates.
#[derive(Debug, Clone, Copy)]
pub enum Interface<'a> {
    /// Module, and the symbol that the block has with its present inputs, if any.
    Module(&'a Module, Option<&'a Symbol>),
    Graph(&'a Graph),
    /// Neither the catalog nor the project has it. The ports are those that the
    /// graph shows, which holds the block: the inputs of the block in the order
    /// of the file, then the outputs that it places on a side, then the others
    /// that a wire reads, sorted by name.
    Unknown(&'a Graph),
}

impl<'a> Interface<'a> {
    /// Returns the symbol of the block; `None` for a rectangle with its name.
    pub fn symbol(self) -> Option<&'a Symbol> {
        match self {
            Self::Module(_, symbol) => symbol,
            Self::Graph(_) | Self::Unknown(_) => None,
        }
    }

    /// Returns what the symbol has for an input; every input of a list has the port of
    /// the list.
    pub(crate) fn symbol_port(self, input: &str) -> Option<&'a symbol::Port> {
        match self {
            Self::Module(module, symbol) => symbol?.port(&module.input(input)?.name),
            Self::Graph(_) | Self::Unknown(_) => None,
        }
    }

    /// Returns the side of an input without a wire while the block faces right.
    pub fn open_side(self, input: &str) -> Side {
        let port = self.symbol_port(input);
        port.and_then(symbol::Port::side).unwrap_or(Side::INPUT)
    }

    /// Returns the inputs of `block` that have a port, in the order of the
    /// description, with their sides while the block faces right. A list has one more
    /// input after the present ones.
    pub(crate) fn inputs(self, block: &'a Block) -> Vec<(&'a str, Side)> {
        let port = |name: &'a str| match block.inputs.get(name).map(|input| &input.source) {
            Some(Source::Wire { side, .. }) => Some((name, *side)),
            Some(Source::Param(_)) => None,
            Some(Source::Open) | None => Some((name, self.open_side(name))),
        };
        match self {
            Self::Module(module, _) => {
                let operands = module.operands(block.input_names());
                let inputs = operands.filter(|own| own.is_input()).map(|own| own.name);
                let inputs = inputs.chain(module.free_input(block.input_names()));
                inputs.filter_map(port).collect()
            }
            Self::Graph(graph) => {
                let inports = graph.inports.iter();
                inports.filter_map(|i| port(i.name())).collect()
            }
            Self::Unknown(_) => {
                let inputs = block.inputs.iter();
                inputs.filter_map(|i| port(i.name())).collect()
            }
        }
    }

    /// Returns whether an input is the free one of a list that needs no further input.
    pub(crate) fn is_spare_input(self, block: &Block, input: &str) -> bool {
        match self {
            Self::Module(module, _) => module.spare_input(block.input_names()) == Some(input),
            Self::Graph(_) | Self::Unknown(_) => false,
        }
    }

    /// Returns the outputs in the order of the description, with their sides
    /// while the block faces right.
    pub(crate) fn outputs(self, block: &'a Block) -> Vec<(&'a str, Side)> {
        let port = |name: &'a str| (name, block.output_side(name));
        match self {
            Self::Module(module, _) => module.outputs.iter().map(|o| port(&o.name)).collect(),
            Self::Graph(graph) => graph.outports.iter().map(|o| port(o.name())).collect(),
            Self::Unknown(graph) => {
                let moved = block.moved_outputs.iter().map(MovedOutput::name);
                let read = sources(graph).filter_map(|source| match source {
                    WireReference::Output { block: own, output } if **own == *block.name() => {
                        Some(output.as_str())
                    }
                    _ => None,
                });
                let read = read.filter(|name| block.moved_outputs.get(name).is_none());
                let read: BTreeSet<&str> = read.collect();
                moved.chain(read).map(port).collect()
            }
        }
    }

    /// Returns the size of a new block, which has every input and no wire.
    pub fn default_size(self) -> Size {
        let (inputs, outputs): (Vec<&str>, Vec<&str>) = match self {
            Self::Module(module, _) => {
                let links = module.links();
                let outputs = module.outputs.iter().map(|o| o.name.as_str());
                (links.map(|a| a.name.as_str()).collect(), outputs.collect())
            }
            Self::Graph(graph) => {
                let inports = graph.inports.iter().map(Named::name);
                let outports = graph.outports.iter().map(Named::name);
                (inports.collect(), outports.collect())
            }
            Self::Unknown(_) => (Vec::new(), Vec::new()),
        };
        let inputs = inputs.into_iter().map(|name| (name, self.open_side(name)));
        let outputs = outputs.into_iter().map(|name| (name, Side::OUTPUT));
        default_size(
            self,
            &inputs.collect::<Vec<_>>(),
            &outputs.collect::<Vec<_>>(),
        )
    }

    /// Returns the schedules that the outputs of `block` belong to, sorted by
    /// name: of a module the one that runs it, else the one that it is the source
    /// of, and of an instance those at its schedule ports.
    pub(crate) fn schedules_of_outputs(self, block: &'a Block) -> BTreeSet<&'a str> {
        match self {
            Self::Module(..) => {
                let run_by = self.schedules(block, Direction::In);
                let drives = self.schedules(block, Direction::Out);
                run_by.into_iter().chain(drives).take(1).collect()
            }
            Self::Graph(graph) => {
                let ports = graph.schedules.iter();
                let names = ports.filter_map(|port| {
                    let argument = block.arguments.get(port.name())?;
                    match &argument.value.value {
                        ArgumentValue::Text(name) => Some(name.as_str()),
                        _ => None,
                    }
                });
                names.collect()
            }
            Self::Unknown(_) => BTreeSet::new(),
        }
    }

    /// Returns the schedules that `block` names in arguments with a direction.
    pub(crate) fn schedules(self, block: &'a Block, direction: Direction) -> Vec<&'a str> {
        let Self::Module(module, _) = self else {
            return Vec::new();
        };
        let arguments = module
            .arguments
            .iter()
            .filter(|argument| argument.kind.direction() == Some(direction));
        let names = arguments.filter_map(|argument| match block.arguments.get(&argument.name) {
            Some(Argument { value, .. }) => match &value.value {
                ArgumentValue::Text(name) => Some(name.as_str()),
                _ => None,
            },
            None => None,
        });
        names.collect()
    }
}

/// Returns the size of a block of `interface` with these ports while it faces right. It is
/// the only one of a block with a symbol, and the default of another block.
fn default_size(
    interface: Interface<'_>,
    inputs: &[(&str, Side)],
    outputs: &[(&str, Side)],
) -> Size {
    let count = |side| {
        let ports = inputs.iter().chain(outputs);
        ports.filter(|(_, own)| *own == side).count()
    };
    // Length of two opposite sides.
    let length = |a, b, min: i32| {
        let count = i32::try_from(count(a).max(count(b))).unwrap_or(i32::MAX);
        let length = count.saturating_add(1).saturating_mul(PORT_PITCH);
        length.max(min)
    };
    let height = |min| length(Side::Left, Side::Right, min);
    let (width, height) = match interface.symbol().map(Symbol::outline) {
        None => (
            length(Side::Top, Side::Bottom, MIN_BLOCK.0),
            height(MIN_BLOCK.1),
        ),
        Some(outline) => {
            // Multiples of 20 up to 200.
            let symbol::Size { width, height: own } = outline.size();
            let own = own as i32;
            let height = match outline.height() {
                symbol::Height::Fixed => own,
                symbol::Height::Stretched => height(own),
            };
            (width as i32, height)
        }
    };
    size(width, height)
}

/// Returns the source of every wire of a graph, of one to a label as well.
fn sources(graph: &Graph) -> impl Iterator<Item = &WireReference> {
    let read = graph
        .read_references()
        .map(|from| graph.direct(&from.value));
    read.chain(graph.label_references().map(|from| &from.value))
}

impl Rectangle {
    /// Returns the first coordinate right of the rectangle.
    pub fn right(&self) -> i32 {
        self.position.x.saturating_add(self.size.width())
    }

    /// Returns the first coordinate below the rectangle.
    pub fn bottom(&self) -> i32 {
        self.position.y.saturating_add(self.size.height())
    }

    /// Returns whether the rectangles share an area. Ones that touch do not.
    pub fn overlaps(&self, other: &Self) -> bool {
        self.position.x < other.right()
            && other.position.x < self.right()
            && self.position.y < other.bottom()
            && other.position.y < self.bottom()
    }

    /// Returns the place of port `index`, counted from 1, of the `count` ports
    /// of a side: at equal distances from each other and from the corners,
    /// rounded down.
    fn port(&self, side: Side, index: usize, count: usize) -> Point {
        let along = |start: i32, end: i32| {
            let length = i64::from(end) - i64::from(start);
            // Between the ends, so in the range of the type.
            let offset = length * index as i64 / (count as i64 + 1);
            start.saturating_add(i32::try_from(offset).unwrap_or(i32::MAX))
        };
        let Point { x, y } = self.position;
        let (right, bottom) = (self.right(), self.bottom());
        match side {
            Side::Left | Side::Right => Point {
                x: if side == Side::Left { x } else { right },
                y: along(y, bottom),
            },
            Side::Top | Side::Bottom => Point {
                x: along(x, right),
                y: if side == Side::Top { y } else { bottom },
            },
        }
    }
}

impl Shape {
    /// Returns the shape of a block. A symbol determines the size; for a block without
    /// one, the stored size and orientation count before the defaults.
    pub fn of_block(block: &Block, interface: Interface<'_>) -> Self {
        let inputs = interface.inputs(block);
        let outputs = interface.outputs(block);
        let size = match (interface.symbol(), &block.size) {
            (None, Some(stored)) => stored.value,
            _ => {
                let default = default_size(interface, &inputs, &outputs);
                match block.orientation {
                    Orientation::Right | Orientation::Left => default,
                    Orientation::Up | Orientation::Down => size(default.height(), default.width()),
                }
            }
        };
        let rectangle = Rectangle {
            position: block.position,
            size,
        };
        Self::new(rectangle, block.orientation, &inputs, &outputs)
    }

    /// Returns the shape of an inport, whose port is an output in the diagram.
    pub fn of_inport(port: &Inport) -> Self {
        let rectangle = port_node(port.position);
        Self::new(
            rectangle,
            Orientation::Right,
            &[],
            &[(port.name(), Side::OUTPUT)],
        )
    }

    /// Returns the shape of an outport, whose port is an input in the diagram.
    pub fn of_outport(port: &Outport) -> Self {
        let rectangle = port_node(port.position);
        Self::new(
            rectangle,
            Orientation::Right,
            &[(port.name(), Side::INPUT)],
            &[],
        )
    }

    /// Returns the shape of a label, whose port is an input at its position.
    pub fn of_label(label: &Label) -> Self {
        let input = (label.name(), Side::INPUT);
        Self::new(flag::of_label(label), label.orientation, &[input], &[])
    }

    /// Returns the shape of a tag of `label`, whose port is an output at its position.
    pub fn of_tag(label: &Label, tag: &Tag) -> Self {
        let output = (tag.name(), Side::OUTPUT);
        Self::new(flag::of_tag(label, tag), tag.orientation, &[], &[output])
    }

    /// Returns the shape moved to the origin of the diagram.
    pub(crate) fn at_origin(mut self) -> Self {
        let Point { x, y } = self.rectangle.position;
        for port in self.inputs.iter_mut().chain(&mut self.outputs) {
            port.position.x -= x;
            port.position.y -= y;
        }
        self.rectangle.position = Point { x: 0, y: 0 };
        self
    }

    /// Spaces the ports of each side evenly, inputs before outputs. The sides
    /// of the ports are those of a block that faces right; the order from the
    /// top or left is the same for every orientation.
    fn new(
        rectangle: Rectangle,
        orientation: Orientation,
        inputs: &[(&str, Side)],
        outputs: &[(&str, Side)],
    ) -> Self {
        let ports = inputs.iter().chain(outputs).map(|(name, side)| Port {
            name: (*name).to_owned(),
            side: side.turned(orientation),
            position: rectangle.position,
        });
        let mut ports: Vec<Port> = ports.collect();
        for side in Side::ALL {
            let on_side = ports.iter_mut().filter(|port| port.side == side);
            let on_side: Vec<&mut Port> = on_side.collect();
            let count = on_side.len();
            for (port, index) in on_side.into_iter().zip(1..) {
                port.position = rectangle.port(side, index, count);
            }
        }
        let outputs = ports.split_off(inputs.len());
        Self {
            rectangle,
            inputs: ports,
            outputs,
        }
    }
}

fn port_node(position: Point) -> Rectangle {
    Rectangle {
        position,
        size: size(PORT_NODE.0, PORT_NODE.1),
    }
}

/// Builds a size from sides that are at least 1.
fn size(width: i32, height: i32) -> Size {
    Size::new(width, height).expect("default sizes are positive")
}
