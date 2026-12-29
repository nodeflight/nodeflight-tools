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

//! Drawing of a module or a graph for a list of parts.

use std::iter;

use egui_flowgraph::egui::{self, Painter, Visuals, vec2};
use egui_flowgraph::geom::{
    BlockOf, CanConnect, Diagram, PORT_MARK_LENGTH, PortRef, PortRefOf, Rect, Vec2, WireOf,
};
use egui_flowgraph::{Appearance, BlockPainter, View, paint_blocks};
use nf_app::{Part, Snapshot};
use nf_core::model;
use nf_layout::Text;

use crate::paint;
use crate::picture::{Block, ItemId, PortId, WireId};

/// Module or graph as a new block shows it in a diagram, without a schedule. The block
/// has the name of the part.
///
/// Belongs to the state of the project that it was made from.
#[derive(Debug, Clone, PartialEq)]
pub struct PartDrawing {
    block: Block,
    /// Area of the block without its sign, for the layout of the list in each frame.
    extent: Rect,
}

/// Look of the block, which is the one in a [`Picture`](crate::Picture).
struct Look<'a>(&'a Block);

impl PartDrawing {
    /// Draws `part` for the graph at a project path; `None` when the project does not
    /// have the graph or the part.
    pub fn new(project: &Snapshot, path: &str, part: &Part<'_>) -> Option<Self> {
        let graph = project.sample(part)?;
        let diagram = project.diagram_of(path, &graph)?.with_names_only();
        let (block, body) = diagram.blocks().zip(diagram.bodies()).next()?;
        let origin = model::Point { x: 0, y: 0 };
        let block = Block::new(block, body, origin);
        Some(Self {
            extent: extent(&block),
            block,
        })
    }

    /// Returns the size on the screen at a scale, with the texts, the sign and the marks
    /// of the ports.
    pub fn size(&self, scale: f32) -> egui::Vec2 {
        let size = self.bounds(scale).size();
        vec2(size.x, size.y) * scale
    }

    /// Returns the largest scale up to `scale` at which the drawing is at most `width`
    /// wide.
    pub fn scale_to_fit(&self, width: f32, scale: f32) -> f32 {
        // The sign of a dangerous block has a least size, so the width does not follow
        // the scale exactly. The error is far below a point after some rounds.
        let narrowed = |scale: f32| scale * (width / self.size(scale).x).min(1.0);
        let mut scales = iter::successors(Some(scale), |scale| Some(narrowed(*scale)));
        scales.nth(8).unwrap_or(scale)
    }

    /// Paints the block in the middle of an area of the screen.
    pub fn paint(&self, painter: &Painter, area: egui::Rect, scale: f32, visuals: &Visuals) {
        let view = View::new(self.bounds(scale).center(), scale);
        paint_blocks(
            self,
            &Look(&self.block),
            painter,
            view.transform(area),
            visuals,
        );
    }

    /// Returns the area of everything that belongs to the block. Its sign has a least size
    /// on the screen, so the area depends on the scale.
    fn bounds(&self, scale: f32) -> Rect {
        match &self.block.sign {
            Some(sign) => {
                let sign = paint::shown_sign(sign, scale, Vec2::default());
                self.extent.union(&sign.rect())
            }
            None => self.extent,
        }
    }
}

/// Returns the area of a block with its outline, the marks of its ports and the texts
/// beside it.
fn extent(block: &Block) -> Rect {
    let drawn = block.drawn();
    let length = Appearance::<PartDrawing>::font_size(&Look(block)) * PORT_MARK_LENGTH;
    let marks = drawn.ports.iter().map(|port| {
        let port = PortRef {
            block: &drawn,
            port,
        };
        let [a, tip, b] = port.mark(length);
        Rect::from_corners(a, b).union(&Rect::from_corners(tip, tip))
    });
    let parts = marks.chain(block.beside.iter().map(Text::rect));
    let all = parts.fold(block.rect, |all, part| all.union(&part));
    all.expanded(block.outline.width() / 2.0)
}

impl Appearance<PartDrawing> for Look<'_> {
    fn paint_block(&self, painter: &BlockPainter<'_, PartDrawing>) {
        paint::paint_body(painter, self.0);
    }
}

impl Diagram for PartDrawing {
    type BlockId = ItemId;
    type PortId = PortId;
    type WireId = WireId;
    type PortType = ();

    fn blocks(&self) -> impl Iterator<Item = BlockOf<'_, Self>> {
        iter::once(self.block.drawn())
    }

    fn wires(&self) -> impl Iterator<Item = WireOf<'_, Self>> {
        iter::empty()
    }

    /// Allows nothing: the drawing takes no wires.
    fn can_connect(
        &self,
        _source: PortRefOf<'_, Self>,
        _target: PortRefOf<'_, Self>,
        _replaced: Option<&WireId>,
    ) -> CanConnect {
        CanConnect::No
    }
}

#[cfg(test)]
mod tests;
