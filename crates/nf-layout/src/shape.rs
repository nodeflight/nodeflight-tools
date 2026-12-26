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

use nf_core::catalog::{ArgumentKind, Direction, Module};
use nf_core::model::{
    Argument, ArgumentValue, Block, Graph, Inport, Named, Orientation, Outport, Point, Size, Source,
};

/// Distance of two ports of a block with the default size.
const PORT_PITCH: i32 = 20;
/// Side of a block across its ports.
const BLOCK_WIDTH: i32 = 60;
const MIN_BLOCK_HEIGHT: i32 = 40;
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
    pub position: Point,
}

/// Block, inport or outport as the diagram shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape {
    pub rectangle: Rectangle,
    /// Inputs with a wire.
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
}

/// Description of what a block instantiates.
#[derive(Debug, Clone, Copy)]
pub enum Interface<'a> {
    Module(&'a Module),
    Graph(&'a Graph),
    /// Neither the catalog nor the project has it. The inputs are those of the
    /// block, in the order of the file; the outputs are not known.
    Unknown,
}

impl<'a> Interface<'a> {
    /// Returns the wired inputs of `block`, in the order of the description.
    fn wired_inputs(self, block: &'a Block) -> Vec<&'a str> {
        let is_wired = |name: &&str| {
            let input = block.inputs.get(name);
            input.is_some_and(|input| matches!(input.source, Source::Wire { .. }))
        };
        match self {
            Self::Module(module) => {
                let arguments = module.arguments.iter();
                let links = arguments.filter(|a| matches!(a.kind, ArgumentKind::Link { .. }));
                links.map(|a| a.name.as_str()).filter(is_wired).collect()
            }
            Self::Graph(graph) => {
                let inports = graph.inports.iter();
                inports.map(Named::name).filter(is_wired).collect()
            }
            Self::Unknown => {
                let inputs = block.inputs.iter();
                inputs.map(Named::name).filter(is_wired).collect()
            }
        }
    }

    fn outputs(self) -> Vec<&'a str> {
        match self {
            Self::Module(module) => module.outputs.iter().map(|o| o.name.as_str()).collect(),
            Self::Graph(graph) => graph.outports.iter().map(Named::name).collect(),
            Self::Unknown => Vec::new(),
        }
    }

    /// Returns the schedules that `block` names in arguments with a direction.
    pub(crate) fn schedules(self, block: &'a Block, direction: Direction) -> Vec<&'a str> {
        let Self::Module(module) = self else {
            return Vec::new();
        };
        let arguments = module.arguments.iter().filter(|argument| {
            matches!(argument.kind, ArgumentKind::Schedule { direction: own, .. } if own == direction)
        });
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
}

impl Shape {
    /// Returns the shape of a block. Its stored size and orientation count
    /// before the defaults.
    pub fn of_block(block: &Block, interface: Interface<'_>) -> Self {
        let inputs = interface.wired_inputs(block);
        let outputs = interface.outputs();
        let size = block.size.unwrap_or_else(|| {
            let count = i32::try_from(inputs.len().max(outputs.len())).unwrap_or(i32::MAX);
            let along = count.saturating_add(1).saturating_mul(PORT_PITCH);
            let along = along.max(MIN_BLOCK_HEIGHT);
            match block.orientation {
                Orientation::Right | Orientation::Left => size(BLOCK_WIDTH, along),
                Orientation::Up | Orientation::Down => size(along, BLOCK_WIDTH),
            }
        });
        let rectangle = Rectangle {
            position: block.position,
            size,
        };
        Self::new(rectangle, block.orientation, &inputs, &outputs)
    }

    /// Returns the shape of an inport, whose port is an output in the diagram.
    pub fn of_inport(port: &Inport) -> Self {
        let rectangle = port_node(port.position);
        Self::new(rectangle, Orientation::Right, &[], &[port.name()])
    }

    /// Returns the shape of an outport, whose port is an input in the diagram.
    pub fn of_outport(port: &Outport) -> Self {
        let rectangle = port_node(port.position);
        Self::new(rectangle, Orientation::Right, &[port.name()], &[])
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

    /// Spaces the ports evenly on the sides where the signal enters and leaves.
    fn new(
        rectangle: Rectangle,
        orientation: Orientation,
        inputs: &[&str],
        outputs: &[&str],
    ) -> Self {
        let Point { x, y } = rectangle.position;
        let (right, bottom) = (rectangle.right(), rectangle.bottom());
        let on_vertical = |x, names| spread(names, y, bottom, |y| Point { x, y });
        let on_horizontal = |y, names| spread(names, x, right, |x| Point { x, y });
        let (inputs, outputs) = match orientation {
            Orientation::Right => (on_vertical(x, inputs), on_vertical(right, outputs)),
            Orientation::Left => (on_vertical(right, inputs), on_vertical(x, outputs)),
            Orientation::Up => (on_horizontal(bottom, inputs), on_horizontal(y, outputs)),
            Orientation::Down => (on_horizontal(y, inputs), on_horizontal(bottom, outputs)),
        };
        Self {
            rectangle,
            inputs,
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

/// Places ports between `start` and `end`, with equal distances between each
/// other and to the ends, rounded down.
fn spread(names: &[&str], start: i32, end: i32, point: impl Fn(i32) -> Point) -> Vec<Port> {
    let length = i64::from(end) - i64::from(start);
    let parts = names.len() as i64 + 1;
    let ports = names.iter().zip(1..).map(|(name, index)| {
        // Between the ends, so in the range of the type.
        let offset = i32::try_from(length * index / parts).unwrap_or(i32::MAX);
        Port {
            name: (*name).to_owned(),
            position: point(start.saturating_add(offset)),
        }
    });
    ports.collect()
}
